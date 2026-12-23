//! `PgKeywordRepository`: the Postgres adapter for the keyword taxonomy.

use async_trait::async_trait;
use kudicall_common::KeywordId;
use kudicall_domain::catalog::{Keyword, KeywordRepository};
use kudicall_domain::error::DomainError;
use sqlx::PgPool;

use crate::postgres::map_sqlx;

/// Postgres-backed [`KeywordRepository`].
pub struct PgKeywordRepository {
    pool: PgPool,
}

impl PgKeywordRepository {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl KeywordRepository for PgKeywordRepository {
    async fn list_active(&self) -> Result<Vec<Keyword>, DomainError> {
        let rows = sqlx::query!(
            r#"
            SELECT id, name, description, icon, image_url, is_active, created_at
            FROM keywords
            WHERE is_active
            ORDER BY name
            "#
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;

        Ok(rows
            .into_iter()
            .map(|row| Keyword {
                id: KeywordId::from_uuid(row.id),
                name: row.name,
                description: row.description,
                icon: row.icon,
                image_url: row.image_url,
                is_active: row.is_active,
                created_at: row.created_at,
            })
            .collect())
    }

    async fn find_by_id(&self, id: KeywordId) -> Result<Option<Keyword>, DomainError> {
        let row = sqlx::query!(
            r#"
            SELECT id, name, description, icon, image_url, is_active, created_at
            FROM keywords
            WHERE id = $1
            "#,
            id.as_uuid(),
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?;

        Ok(row.map(|row| Keyword {
            id: KeywordId::from_uuid(row.id),
            name: row.name,
            description: row.description,
            icon: row.icon,
            image_url: row.image_url,
            is_active: row.is_active,
            created_at: row.created_at,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn insert_keyword(pool: &PgPool, id: KeywordId, name: &str, is_active: bool) {
        sqlx::query!(
            "INSERT INTO keywords (id, name, is_active) VALUES ($1, $2, $3)",
            id.as_uuid(),
            name,
            is_active,
        )
        .execute(pool)
        .await
        .unwrap();
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn list_active_excludes_inactive_rows(pool: PgPool) {
        let active = KeywordId::generate();
        let inactive = KeywordId::generate();
        insert_keyword(&pool, active, "Jollof Rice", true).await;
        insert_keyword(&pool, inactive, "Retired", false).await;
        let repo = PgKeywordRepository::new(pool);

        let keywords = repo.list_active().await.unwrap();

        assert_eq!(keywords.len(), 1);
        assert_eq!(keywords[0].id, active);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn find_by_id_returns_none_for_an_unknown_id(pool: PgPool) {
        let repo = PgKeywordRepository::new(pool);
        let found = repo.find_by_id(KeywordId::generate()).await.unwrap();
        assert!(found.is_none());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn find_by_id_returns_an_inactive_keyword_too(pool: PgPool) {
        let id = KeywordId::generate();
        insert_keyword(&pool, id, "Retired", false).await;
        let repo = PgKeywordRepository::new(pool);

        let found = repo.find_by_id(id).await.unwrap().unwrap();
        assert!(!found.is_active);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn the_picture_url_is_read_back_beside_the_icon(pool: PgPool) {
        let id = KeywordId::generate();
        insert_keyword(&pool, id, "PPE", true).await;
        sqlx::query!(
            "UPDATE keywords SET icon = 'img-id', image_url = 'https://img.test/ppe' WHERE id = $1",
            id.as_uuid()
        )
        .execute(&pool)
        .await
        .unwrap();
        let repo = PgKeywordRepository::new(pool);

        let listed = repo.list_active().await.unwrap();
        let found = repo.find_by_id(id).await.unwrap().unwrap();
        for keyword in [&listed[0], &found] {
            assert_eq!(keyword.icon.as_deref(), Some("img-id"));
            assert_eq!(keyword.image_url.as_deref(), Some("https://img.test/ppe"));
        }
    }
}
