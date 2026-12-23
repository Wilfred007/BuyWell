//! `PgMediaRepository`: the Postgres adapter for owner-scoped media objects.

use async_trait::async_trait;
use kudicall_common::{MediaId, UserId};
use kudicall_domain::error::DomainError;
use kudicall_domain::media::{ContentType, Media, MediaKind, MediaRepository, MediaStatus};
use sqlx::PgPool;

use crate::postgres::map_sqlx;

fn parse_kind(raw: &str) -> Result<MediaKind, DomainError> {
    MediaKind::parse(raw)
        .ok_or_else(|| DomainError::Storage("unknown stored media kind".to_string()))
}

fn parse_status(raw: &str) -> Result<MediaStatus, DomainError> {
    MediaStatus::parse(raw)
        .ok_or_else(|| DomainError::Storage("unknown stored media status".to_string()))
}

/// Postgres-backed [`MediaRepository`].
pub struct PgMediaRepository {
    pool: PgPool,
}

impl PgMediaRepository {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl MediaRepository for PgMediaRepository {
    async fn create(&self, media: &Media) -> Result<(), DomainError> {
        sqlx::query!(
            r#"
            INSERT INTO media (id, owner_id, kind, status, content_type, provider_ref, url, created_at, updated_at)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $8)
            "#,
            media.id.as_uuid(),
            media.owner_id.as_uuid(),
            media.kind.as_str(),
            media.status.as_str(),
            media.content_type.as_str(),
            media.provider_ref,
            media.url,
            media.created_at,
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }

    async fn find_by_id(
        &self,
        owner_id: UserId,
        id: MediaId,
    ) -> Result<Option<Media>, DomainError> {
        let row = sqlx::query!(
            r#"
            SELECT id, owner_id, kind, status, content_type, provider_ref, url, created_at
            FROM media
            WHERE owner_id = $1 AND id = $2
            "#,
            owner_id.as_uuid(),
            id.as_uuid(),
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?;

        let Some(row) = row else {
            return Ok(None);
        };

        Ok(Some(Media {
            id: MediaId::from_uuid(row.id),
            owner_id: UserId::from_uuid(row.owner_id),
            kind: parse_kind(&row.kind)?,
            status: parse_status(&row.status)?,
            content_type: ContentType::from_stored(row.content_type),
            provider_ref: row.provider_ref,
            url: row.url,
            created_at: row.created_at,
        }))
    }

    async fn save(&self, media: &Media) -> Result<(), DomainError> {
        let result = sqlx::query!(
            r#"
            UPDATE media
            SET status = $3, url = $4, updated_at = now()
            WHERE owner_id = $1 AND id = $2
            "#,
            media.owner_id.as_uuid(),
            media.id.as_uuid(),
            media.status.as_str(),
            media.url,
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?;

        if result.rows_affected() == 0 {
            return Err(DomainError::MediaNotFound);
        }
        Ok(())
    }

    async fn delete(&self, owner_id: UserId, id: MediaId) -> Result<(), DomainError> {
        let result = sqlx::query!(
            "DELETE FROM media WHERE owner_id = $1 AND id = $2",
            owner_id.as_uuid(),
            id.as_uuid(),
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?;

        if result.rows_affected() == 0 {
            return Err(DomainError::MediaNotFound);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    fn sample_pending(owner_id: UserId) -> Media {
        let now = chrono::DateTime::from_timestamp(1_700_000_000, 0).unwrap();
        Media::new_pending(
            MediaId::generate(),
            owner_id,
            MediaKind::Image,
            ContentType::parse(MediaKind::Image, "image/png").unwrap(),
            "cf-image-id".to_string(),
            now,
        )
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn create_then_find_round_trips_every_field(pool: PgPool) {
        let owner_id = UserId::generate();
        insert_user(&pool, owner_id, "+2348012340000").await;
        let repo = PgMediaRepository::new(pool);
        let media = sample_pending(owner_id);

        repo.create(&media).await.unwrap();
        let found = repo.find_by_id(owner_id, media.id).await.unwrap().unwrap();

        assert_eq!(found.id, media.id);
        assert_eq!(found.owner_id, owner_id);
        assert_eq!(found.kind, MediaKind::Image);
        assert_eq!(found.status, MediaStatus::Pending);
        assert_eq!(found.content_type.as_str(), "image/png");
        assert_eq!(found.provider_ref, "cf-image-id");
        assert_eq!(found.url, None);
        assert_eq!(found.created_at, media.created_at);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn find_by_id_returns_none_for_an_unknown_id(pool: PgPool) {
        let repo = PgMediaRepository::new(pool);
        let found = repo
            .find_by_id(UserId::generate(), MediaId::generate())
            .await
            .unwrap();
        assert!(found.is_none());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn find_by_id_returns_none_for_another_users_media(pool: PgPool) {
        let owner = UserId::generate();
        let attacker = UserId::generate();
        insert_user(&pool, owner, "+2348012340001").await;
        let repo = PgMediaRepository::new(pool);
        let media = sample_pending(owner);
        repo.create(&media).await.unwrap();

        let found = repo.find_by_id(attacker, media.id).await.unwrap();
        assert!(found.is_none());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn save_persists_the_ready_transition(pool: PgPool) {
        let owner_id = UserId::generate();
        insert_user(&pool, owner_id, "+2348012340002").await;
        let repo = PgMediaRepository::new(pool);
        let mut media = sample_pending(owner_id);
        repo.create(&media).await.unwrap();

        media
            .mark_ready("https://imagedelivery.net/acct/cf-image-id/public".to_string())
            .unwrap();
        repo.save(&media).await.unwrap();

        let found = repo.find_by_id(owner_id, media.id).await.unwrap().unwrap();
        assert_eq!(found.status, MediaStatus::Ready);
        assert_eq!(
            found.url,
            Some("https://imagedelivery.net/acct/cf-image-id/public".to_string())
        );
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn save_on_a_foreign_id_returns_not_found(pool: PgPool) {
        let owner = UserId::generate();
        let attacker = UserId::generate();
        insert_user(&pool, owner, "+2348012340003").await;
        let repo = PgMediaRepository::new(pool);
        let mut media = sample_pending(owner);
        repo.create(&media).await.unwrap();

        media.owner_id = attacker;
        let err = repo.save(&media).await.unwrap_err();
        assert!(matches!(err, DomainError::MediaNotFound));
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn delete_on_an_unknown_or_foreign_id_returns_not_found(pool: PgPool) {
        let owner = UserId::generate();
        let attacker = UserId::generate();
        insert_user(&pool, owner, "+2348012340004").await;
        let repo = PgMediaRepository::new(pool);
        let media = sample_pending(owner);
        repo.create(&media).await.unwrap();

        let err = repo
            .delete(UserId::generate(), MediaId::generate())
            .await
            .unwrap_err();
        assert!(matches!(err, DomainError::MediaNotFound));

        let err = repo.delete(attacker, media.id).await.unwrap_err();
        assert!(matches!(err, DomainError::MediaNotFound));

        assert!(repo.find_by_id(owner, media.id).await.unwrap().is_some());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn delete_then_find_returns_none(pool: PgPool) {
        let owner_id = UserId::generate();
        insert_user(&pool, owner_id, "+2348012340005").await;
        let repo = PgMediaRepository::new(pool);
        let media = sample_pending(owner_id);
        repo.create(&media).await.unwrap();

        repo.delete(owner_id, media.id).await.unwrap();

        let found = repo.find_by_id(owner_id, media.id).await.unwrap();
        assert!(found.is_none());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn deleting_the_owning_user_cascades(pool: PgPool) {
        let owner_id = UserId::generate();
        insert_user(&pool, owner_id, "+2348012340006").await;
        let repo = PgMediaRepository::new(pool);
        repo.create(&sample_pending(owner_id)).await.unwrap();

        sqlx::query!("DELETE FROM users WHERE id = $1", owner_id.as_uuid())
            .execute(&repo.pool)
            .await
            .unwrap();

        let row = sqlx::query!(
            r#"SELECT COUNT(*) AS "count!" FROM media WHERE owner_id = $1"#,
            owner_id.as_uuid(),
        )
        .fetch_one(&repo.pool)
        .await
        .unwrap();
        assert_eq!(row.count, 0);
    }
}
