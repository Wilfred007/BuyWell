//! `PgNotificationRepository`: the Postgres adapter for the in-app
//! notification feed.

use std::collections::BTreeMap;

use async_trait::async_trait;
use kudicall_common::{NotificationId, UserId};
use kudicall_domain::error::DomainError;
use kudicall_domain::notification::{
    FeedFilter, FeedPage, FeedPageRequest, Notification, NotificationCategory,
    NotificationRepository,
};
use sqlx::{PgPool, QueryBuilder, Row};

use crate::postgres::map_sqlx;

/// Postgres-backed [`NotificationRepository`].
pub struct PgNotificationRepository {
    pool: PgPool,
}

impl PgNotificationRepository {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

fn parse_category(raw: &str) -> Result<NotificationCategory, DomainError> {
    NotificationCategory::parse(raw)
        .ok_or_else(|| DomainError::Storage("unknown stored notification category".to_string()))
}

fn parse_metadata(raw: &str) -> Result<BTreeMap<String, String>, DomainError> {
    serde_json::from_str(raw).map_err(|_| {
        DomainError::Storage("stored notification metadata failed to parse".to_string())
    })
}

#[async_trait]
impl NotificationRepository for PgNotificationRepository {
    async fn create(&self, notification: &Notification) -> Result<Notification, DomainError> {
        let metadata_json = serde_json::to_string(&notification.metadata).map_err(|_| {
            DomainError::Storage("notification metadata failed to encode".to_string())
        })?;

        let row = sqlx::query!(
            r#"
            INSERT INTO notifications (id, user_id, category, title, message, metadata, read_at, created_at)
            VALUES ($1, $2, $3, $4, $5, $6::text::jsonb, $7, $8)
            RETURNING id, user_id, category, title, message, metadata::text AS "metadata!", read_at, created_at
            "#,
            notification.id.as_uuid(),
            notification.user_id.as_uuid(),
            notification.category.as_str(),
            notification.title,
            notification.message,
            metadata_json,
            notification.read_at,
            notification.created_at,
        )
        .fetch_one(&self.pool)
        .await
        .map_err(map_sqlx)?;

        Ok(Notification {
            id: NotificationId::from_uuid(row.id),
            user_id: UserId::from_uuid(row.user_id),
            category: parse_category(&row.category)?,
            title: row.title,
            message: row.message,
            metadata: parse_metadata(&row.metadata)?,
            read_at: row.read_at,
            created_at: row.created_at,
        })
    }

    async fn list_for_user(
        &self,
        user_id: UserId,
        filter: FeedFilter,
        page: FeedPageRequest,
    ) -> Result<FeedPage<Notification>, DomainError> {
        let mut query = QueryBuilder::new(
            r#"SELECT id, user_id, category, title, message, metadata::text AS metadata,
                      read_at, created_at
               FROM notifications WHERE user_id = "#,
        );
        query.push_bind(user_id.as_uuid());
        match filter.is_read {
            Some(true) => {
                query.push(" AND read_at IS NOT NULL");
            }
            Some(false) => {
                query.push(" AND read_at IS NULL");
            }
            None => {}
        }
        query.push(" ORDER BY created_at DESC, id DESC LIMIT ");
        query.push_bind(i64::from(page.per_page()));
        query.push(" OFFSET ");
        query.push_bind(i64::from(page.offset()));

        let rows = query
            .build()
            .fetch_all(&self.pool)
            .await
            .map_err(map_sqlx)?;

        let mut items = Vec::with_capacity(rows.len());
        for row in rows {
            let category: String = row.try_get("category").map_err(map_sqlx)?;
            let metadata: String = row.try_get("metadata").map_err(map_sqlx)?;
            items.push(Notification {
                id: NotificationId::from_uuid(row.try_get("id").map_err(map_sqlx)?),
                user_id: UserId::from_uuid(row.try_get("user_id").map_err(map_sqlx)?),
                category: parse_category(&category)?,
                title: row.try_get("title").map_err(map_sqlx)?,
                message: row.try_get("message").map_err(map_sqlx)?,
                metadata: parse_metadata(&metadata)?,
                read_at: row.try_get("read_at").map_err(map_sqlx)?,
                created_at: row.try_get("created_at").map_err(map_sqlx)?,
            });
        }

        let mut count_query =
            QueryBuilder::new("SELECT COUNT(*) FROM notifications WHERE user_id = ");
        count_query.push_bind(user_id.as_uuid());
        match filter.is_read {
            Some(true) => {
                count_query.push(" AND read_at IS NOT NULL");
            }
            Some(false) => {
                count_query.push(" AND read_at IS NULL");
            }
            None => {}
        }
        let total: i64 = count_query
            .build_query_scalar()
            .fetch_one(&self.pool)
            .await
            .map_err(map_sqlx)?;

        let unread_total = sqlx::query_scalar!(
            r#"SELECT COUNT(*) AS "count!" FROM notifications WHERE user_id = $1 AND read_at IS NULL"#,
            user_id.as_uuid(),
        )
        .fetch_one(&self.pool)
        .await
        .map_err(map_sqlx)?;

        Ok(FeedPage {
            items,
            page: page.page(),
            per_page: page.per_page(),
            total: total as u64,
            unread_total: unread_total as u64,
        })
    }

    async fn mark_read(
        &self,
        user_id: UserId,
        id: NotificationId,
    ) -> Result<Notification, DomainError> {
        let row = sqlx::query!(
            r#"
            UPDATE notifications
            SET read_at = COALESCE(read_at, now())
            WHERE id = $1 AND user_id = $2
            RETURNING id, user_id, category, title, message, metadata::text AS "metadata!", read_at, created_at
            "#,
            id.as_uuid(),
            user_id.as_uuid(),
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?
        .ok_or(DomainError::NotificationNotFound)?;

        Ok(Notification {
            id: NotificationId::from_uuid(row.id),
            user_id: UserId::from_uuid(row.user_id),
            category: parse_category(&row.category)?,
            title: row.title,
            message: row.message,
            metadata: parse_metadata(&row.metadata)?,
            read_at: row.read_at,
            created_at: row.created_at,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kudicall_domain::notification::NotificationCategory as Category;

    async fn insert_user(pool: &PgPool, id: UserId, phone: &str) {
        sqlx::query!(
            "INSERT INTO users (id, phone_number) VALUES ($1, $2)",
            id.as_uuid(),
            phone
        )
        .execute(pool)
        .await
        .unwrap();
    }

    fn new_notification(
        user_id: UserId,
        category: Category,
        created_at: chrono::DateTime<chrono::Utc>,
    ) -> Notification {
        Notification::new(
            NotificationId::generate(),
            user_id,
            category,
            "title".to_string(),
            "message".to_string(),
            BTreeMap::from([("order_id".to_string(), "abc".to_string())]),
            created_at,
        )
    }

    fn t(offset_secs: i64) -> chrono::DateTime<chrono::Utc> {
        chrono::DateTime::from_timestamp(1_700_000_000 + offset_secs, 0).unwrap()
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn create_then_list_round_trips(pool: PgPool) {
        let user_id = UserId::generate();
        insert_user(&pool, user_id, "+2348012345001").await;
        let repo = PgNotificationRepository::new(pool);

        let n = new_notification(user_id, Category::SystemAlert, t(0));
        let created = repo.create(&n).await.unwrap();
        assert_eq!(created.metadata.get("order_id"), Some(&"abc".to_string()));
        assert!(!created.is_read());

        let page = repo
            .list_for_user(
                user_id,
                FeedFilter::default(),
                FeedPageRequest::new(1, 10).unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(page.items.len(), 1);
        assert_eq!(page.items[0].id, created.id);
        assert_eq!(page.total, 1);
        assert_eq!(page.unread_total, 1);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn list_only_returns_the_calling_users_notifications(pool: PgPool) {
        let owner = UserId::generate();
        let other = UserId::generate();
        insert_user(&pool, owner, "+2348012345002").await;
        insert_user(&pool, other, "+2348012345003").await;
        let repo = PgNotificationRepository::new(pool);

        repo.create(&new_notification(owner, Category::SystemAlert, t(0)))
            .await
            .unwrap();
        repo.create(&new_notification(other, Category::SystemAlert, t(0)))
            .await
            .unwrap();

        let page = repo
            .list_for_user(
                owner,
                FeedFilter::default(),
                FeedPageRequest::new(1, 10).unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(page.items.len(), 1);
        assert_eq!(page.items[0].user_id, owner);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn list_orders_newest_first(pool: PgPool) {
        let user_id = UserId::generate();
        insert_user(&pool, user_id, "+2348012345004").await;
        let repo = PgNotificationRepository::new(pool);

        repo.create(&new_notification(user_id, Category::SystemAlert, t(0)))
            .await
            .unwrap();
        repo.create(&new_notification(user_id, Category::SystemAlert, t(10)))
            .await
            .unwrap();

        let page = repo
            .list_for_user(
                user_id,
                FeedFilter::default(),
                FeedPageRequest::new(1, 10).unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(page.items[0].created_at, t(10));
        assert_eq!(page.items[1].created_at, t(0));
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn is_read_filter_narrows_the_page_but_not_the_unread_total(pool: PgPool) {
        let user_id = UserId::generate();
        insert_user(&pool, user_id, "+2348012345005").await;
        let repo = PgNotificationRepository::new(pool);

        let unread = repo
            .create(&new_notification(user_id, Category::SystemAlert, t(0)))
            .await
            .unwrap();
        let to_read = repo
            .create(&new_notification(user_id, Category::SystemAlert, t(1)))
            .await
            .unwrap();
        repo.mark_read(user_id, to_read.id).await.unwrap();

        let unread_page = repo
            .list_for_user(
                user_id,
                FeedFilter {
                    is_read: Some(false),
                },
                FeedPageRequest::new(1, 10).unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(unread_page.items.len(), 1);
        assert_eq!(unread_page.items[0].id, unread.id);
        assert_eq!(unread_page.unread_total, 1);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn pagination_offsets_correctly(pool: PgPool) {
        let user_id = UserId::generate();
        insert_user(&pool, user_id, "+2348012345006").await;
        let repo = PgNotificationRepository::new(pool);

        for i in 0..5 {
            repo.create(&new_notification(user_id, Category::SystemAlert, t(i)))
                .await
                .unwrap();
        }

        let page1 = repo
            .list_for_user(
                user_id,
                FeedFilter::default(),
                FeedPageRequest::new(1, 2).unwrap(),
            )
            .await
            .unwrap();
        let page2 = repo
            .list_for_user(
                user_id,
                FeedFilter::default(),
                FeedPageRequest::new(2, 2).unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(page1.items.len(), 2);
        assert_eq!(page2.items.len(), 2);
        assert_ne!(page1.items[0].id, page2.items[0].id);
        assert_eq!(page1.total, 5);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn mark_read_is_idempotent_and_preserves_the_first_read_at(pool: PgPool) {
        let user_id = UserId::generate();
        insert_user(&pool, user_id, "+2348012345007").await;
        let repo = PgNotificationRepository::new(pool);
        let n = repo
            .create(&new_notification(user_id, Category::SystemAlert, t(0)))
            .await
            .unwrap();

        let first = repo.mark_read(user_id, n.id).await.unwrap();
        let second = repo.mark_read(user_id, n.id).await.unwrap();
        assert_eq!(first.read_at, second.read_at);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn mark_read_on_an_unknown_id_returns_not_found(pool: PgPool) {
        let user_id = UserId::generate();
        insert_user(&pool, user_id, "+2348012345008").await;
        let repo = PgNotificationRepository::new(pool);

        let err = repo
            .mark_read(user_id, NotificationId::generate())
            .await
            .unwrap_err();
        assert_eq!(err, DomainError::NotificationNotFound);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn mark_read_on_another_users_notification_returns_not_found_not_silent_success(
        pool: PgPool,
    ) {
        let owner = UserId::generate();
        let attacker = UserId::generate();
        insert_user(&pool, owner, "+2348012345009").await;
        insert_user(&pool, attacker, "+2348012345010").await;
        let repo = PgNotificationRepository::new(pool);
        let n = repo
            .create(&new_notification(owner, Category::SystemAlert, t(0)))
            .await
            .unwrap();

        let err = repo.mark_read(attacker, n.id).await.unwrap_err();
        assert_eq!(err, DomainError::NotificationNotFound);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn deleting_the_owning_user_cascades(pool: PgPool) {
        let user_id = UserId::generate();
        insert_user(&pool, user_id, "+2348012345011").await;
        let repo = PgNotificationRepository::new(pool);
        repo.create(&new_notification(user_id, Category::SystemAlert, t(0)))
            .await
            .unwrap();

        sqlx::query!("DELETE FROM users WHERE id = $1", user_id.as_uuid())
            .execute(&repo.pool)
            .await
            .unwrap();

        let row = sqlx::query!(
            r#"SELECT COUNT(*) AS "count!" FROM notifications WHERE user_id = $1"#,
            user_id.as_uuid(),
        )
        .fetch_one(&repo.pool)
        .await
        .unwrap();
        assert_eq!(row.count, 0);
    }
}
