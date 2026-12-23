//! `PgDeviceTokenRepository`: the Postgres adapter for device-token
//! registration, listing, and revocation.

use async_trait::async_trait;
use kudicall_common::{DeviceTokenId, UserId};
use kudicall_domain::error::DomainError;
use kudicall_domain::notification::{
    DeviceIdentifier, DeviceToken, DeviceTokenRepository, Platform, PushToken, TokenKind,
};
use sqlx::PgPool;

use crate::postgres::map_sqlx;

/// Postgres-backed [`DeviceTokenRepository`].
pub struct PgDeviceTokenRepository {
    pool: PgPool,
}

impl PgDeviceTokenRepository {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

fn parse_platform(raw: &str) -> Result<Platform, DomainError> {
    Platform::parse(raw).ok_or_else(|| DomainError::Storage("unknown stored platform".to_string()))
}

fn parse_push_token(raw: &str) -> Result<PushToken, DomainError> {
    PushToken::parse(raw)
        .map_err(|_| DomainError::Storage("stored push token failed to parse".to_string()))
}

fn parse_device_identifier(raw: &str) -> Result<DeviceIdentifier, DomainError> {
    DeviceIdentifier::parse(raw)
        .map_err(|_| DomainError::Storage("stored device_identifier failed to parse".to_string()))
}

/// A VoIP token is always iOS: the table has no platform column.
fn voip_platform() -> Platform {
    Platform::Ios
}

#[async_trait]
impl DeviceTokenRepository for PgDeviceTokenRepository {
    async fn register(&self, token: &DeviceToken) -> Result<DeviceToken, DomainError> {
        match token.kind {
            TokenKind::Regular => {
                let row = sqlx::query!(
                    r#"
                    INSERT INTO device_tokens (id, user_id, platform, token, device_identifier, created_at, updated_at)
                    VALUES ($1, $2, $3, $4, $5, $6, $7)
                    ON CONFLICT (user_id, device_identifier) DO UPDATE
                        SET platform = EXCLUDED.platform, token = EXCLUDED.token, updated_at = EXCLUDED.updated_at
                    RETURNING id, user_id, platform, token, device_identifier, created_at, updated_at
                    "#,
                    token.id.as_uuid(),
                    token.user_id.as_uuid(),
                    token.platform.as_str(),
                    token.token.as_str(),
                    token.device_identifier.as_str(),
                    token.created_at,
                    token.updated_at,
                )
                .fetch_one(&self.pool)
                .await
                .map_err(map_sqlx)?;

                Ok(DeviceToken {
                    id: DeviceTokenId::from_uuid(row.id),
                    user_id: UserId::from_uuid(row.user_id),
                    platform: parse_platform(&row.platform)?,
                    kind: TokenKind::Regular,
                    token: parse_push_token(&row.token)?,
                    device_identifier: parse_device_identifier(&row.device_identifier)?,
                    created_at: row.created_at,
                    updated_at: row.updated_at,
                })
            }
            TokenKind::Voip => {
                let row = sqlx::query!(
                    r#"
                    INSERT INTO voip_device_tokens (id, user_id, token, device_identifier, created_at, updated_at)
                    VALUES ($1, $2, $3, $4, $5, $6)
                    ON CONFLICT (user_id, device_identifier) DO UPDATE
                        SET token = EXCLUDED.token, updated_at = EXCLUDED.updated_at
                    RETURNING id, user_id, token, device_identifier, created_at, updated_at
                    "#,
                    token.id.as_uuid(),
                    token.user_id.as_uuid(),
                    token.token.as_str(),
                    token.device_identifier.as_str(),
                    token.created_at,
                    token.updated_at,
                )
                .fetch_one(&self.pool)
                .await
                .map_err(map_sqlx)?;

                Ok(DeviceToken {
                    id: DeviceTokenId::from_uuid(row.id),
                    user_id: UserId::from_uuid(row.user_id),
                    platform: voip_platform(),
                    kind: TokenKind::Voip,
                    token: parse_push_token(&row.token)?,
                    device_identifier: parse_device_identifier(&row.device_identifier)?,
                    created_at: row.created_at,
                    updated_at: row.updated_at,
                })
            }
        }
    }

    async fn list_for_user(&self, user_id: UserId) -> Result<Vec<DeviceToken>, DomainError> {
        let regular = sqlx::query!(
            r#"
            SELECT id, user_id, platform, token, device_identifier, created_at, updated_at
            FROM device_tokens
            WHERE user_id = $1
            "#,
            user_id.as_uuid(),
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;

        let voip = sqlx::query!(
            r#"
            SELECT id, user_id, token, device_identifier, created_at, updated_at
            FROM voip_device_tokens
            WHERE user_id = $1
            "#,
            user_id.as_uuid(),
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;

        let mut tokens = Vec::with_capacity(regular.len() + voip.len());
        for row in regular {
            tokens.push(DeviceToken {
                id: DeviceTokenId::from_uuid(row.id),
                user_id: UserId::from_uuid(row.user_id),
                platform: parse_platform(&row.platform)?,
                kind: TokenKind::Regular,
                token: parse_push_token(&row.token)?,
                device_identifier: parse_device_identifier(&row.device_identifier)?,
                created_at: row.created_at,
                updated_at: row.updated_at,
            });
        }
        for row in voip {
            tokens.push(DeviceToken {
                id: DeviceTokenId::from_uuid(row.id),
                user_id: UserId::from_uuid(row.user_id),
                platform: voip_platform(),
                kind: TokenKind::Voip,
                token: parse_push_token(&row.token)?,
                device_identifier: parse_device_identifier(&row.device_identifier)?,
                created_at: row.created_at,
                updated_at: row.updated_at,
            });
        }
        // Two tables, one list: keep the order the single-table query gave.
        tokens.sort_by_key(|t| t.created_at);
        Ok(tokens)
    }

    async fn revoke(&self, user_id: UserId, id: DeviceTokenId) -> Result<(), DomainError> {
        // The id could be in either table (uuids do not collide in practice,
        // and both deletes are scoped to the caller), so try each.
        let regular = sqlx::query!(
            "DELETE FROM device_tokens WHERE user_id = $1 AND id = $2",
            user_id.as_uuid(),
            id.as_uuid(),
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?;
        if regular.rows_affected() > 0 {
            return Ok(());
        }

        let voip = sqlx::query!(
            "DELETE FROM voip_device_tokens WHERE user_id = $1 AND id = $2",
            user_id.as_uuid(),
            id.as_uuid(),
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?;
        if voip.rows_affected() == 0 {
            return Err(DomainError::DeviceTokenNotFound);
        }
        Ok(())
    }

    async fn revoke_by_device_identifier(
        &self,
        user_id: UserId,
        device_identifier: &DeviceIdentifier,
        kind: Option<TokenKind>,
    ) -> Result<(), DomainError> {
        let mut deleted = 0;
        if kind != Some(TokenKind::Voip) {
            deleted += sqlx::query!(
                "DELETE FROM device_tokens WHERE user_id = $1 AND device_identifier = $2",
                user_id.as_uuid(),
                device_identifier.as_str(),
            )
            .execute(&self.pool)
            .await
            .map_err(map_sqlx)?
            .rows_affected();
        }
        if kind != Some(TokenKind::Regular) {
            deleted += sqlx::query!(
                "DELETE FROM voip_device_tokens WHERE user_id = $1 AND device_identifier = $2",
                user_id.as_uuid(),
                device_identifier.as_str(),
            )
            .execute(&self.pool)
            .await
            .map_err(map_sqlx)?
            .rows_affected();
        }
        if deleted == 0 {
            return Err(DomainError::DeviceTokenNotFound);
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

    fn sample_token(user_id: UserId, device_identifier: &str, push_token: &str) -> DeviceToken {
        let now = chrono::DateTime::from_timestamp(1_700_000_000, 0).unwrap();
        DeviceToken::new(
            DeviceTokenId::generate(),
            user_id,
            Platform::Android,
            PushToken::parse(push_token).unwrap(),
            DeviceIdentifier::parse(device_identifier).unwrap(),
            now,
        )
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn register_then_list_round_trips(pool: PgPool) {
        let user_id = UserId::generate();
        insert_user(&pool, user_id, "+2348012340000").await;
        let repo = PgDeviceTokenRepository::new(pool);

        let registered = repo
            .register(&sample_token(user_id, "device-a", "token-a"))
            .await
            .unwrap();

        let tokens = repo.list_for_user(user_id).await.unwrap();
        assert_eq!(tokens.len(), 1);
        assert_eq!(tokens[0].id, registered.id);
        assert_eq!(tokens[0].token.as_str(), "token-a");
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn reregistering_the_same_device_updates_in_place_and_keeps_the_id(pool: PgPool) {
        let user_id = UserId::generate();
        insert_user(&pool, user_id, "+2348012340001").await;
        let repo = PgDeviceTokenRepository::new(pool);

        let first = repo
            .register(&sample_token(user_id, "device-a", "token-one"))
            .await
            .unwrap();
        let second = repo
            .register(&sample_token(user_id, "device-a", "token-two"))
            .await
            .unwrap();

        assert_eq!(first.id, second.id);
        assert_eq!(second.token.as_str(), "token-two");

        let row = sqlx::query!(
            r#"SELECT COUNT(*) AS "count!" FROM device_tokens WHERE user_id = $1"#,
            user_id.as_uuid(),
        )
        .fetch_one(&repo.pool)
        .await
        .unwrap();
        assert_eq!(row.count, 1);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn revoke_on_an_unknown_id_returns_not_found(pool: PgPool) {
        let repo = PgDeviceTokenRepository::new(pool);
        let err = repo
            .revoke(UserId::generate(), DeviceTokenId::generate())
            .await
            .unwrap_err();
        assert!(matches!(err, DomainError::DeviceTokenNotFound));
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn revoke_scoped_to_the_wrong_user_returns_not_found(pool: PgPool) {
        let owner = UserId::generate();
        let attacker = UserId::generate();
        insert_user(&pool, owner, "+2348012340002").await;
        let repo = PgDeviceTokenRepository::new(pool);
        let token = repo
            .register(&sample_token(owner, "device-a", "token-a"))
            .await
            .unwrap();

        let err = repo.revoke(attacker, token.id).await.unwrap_err();
        assert!(matches!(err, DomainError::DeviceTokenNotFound));
        assert_eq!(repo.list_for_user(owner).await.unwrap().len(), 1);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn deleting_the_owning_user_cascades(pool: PgPool) {
        let user_id = UserId::generate();
        insert_user(&pool, user_id, "+2348012340003").await;
        let repo = PgDeviceTokenRepository::new(pool);
        repo.register(&sample_token(user_id, "device-a", "token-a"))
            .await
            .unwrap();

        sqlx::query!("DELETE FROM users WHERE id = $1", user_id.as_uuid())
            .execute(&repo.pool)
            .await
            .unwrap();

        let row = sqlx::query!(
            r#"SELECT COUNT(*) AS "count!" FROM device_tokens WHERE user_id = $1"#,
            user_id.as_uuid(),
        )
        .fetch_one(&repo.pool)
        .await
        .unwrap();
        assert_eq!(row.count, 0);
    }

    fn voip_token(user_id: UserId, device_identifier: &str, push_token: &str) -> DeviceToken {
        let now = chrono::DateTime::from_timestamp(1_700_000_000, 0).unwrap();
        DeviceToken::new(
            DeviceTokenId::generate(),
            user_id,
            Platform::Ios,
            PushToken::parse(push_token).unwrap(),
            DeviceIdentifier::parse(device_identifier).unwrap(),
            now,
        )
        .with_kind(TokenKind::Voip)
    }

    fn ios_regular(user_id: UserId, device_identifier: &str, push_token: &str) -> DeviceToken {
        let now = chrono::DateTime::from_timestamp(1_700_000_000, 0).unwrap();
        DeviceToken::new(
            DeviceTokenId::generate(),
            user_id,
            Platform::Ios,
            PushToken::parse(push_token).unwrap(),
            DeviceIdentifier::parse(device_identifier).unwrap(),
            now,
        )
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_voip_token_never_overwrites_the_regular_token_for_the_same_device(pool: PgPool) {
        let user_id = UserId::generate();
        insert_user(&pool, user_id, "+2348012340010").await;
        let repo = PgDeviceTokenRepository::new(pool);

        let regular = repo
            .register(&ios_regular(user_id, "iphone-1", "apns-regular"))
            .await
            .unwrap();
        let voip = repo
            .register(&voip_token(user_id, "iphone-1", "pushkit-voip"))
            .await
            .unwrap();

        assert_ne!(regular.id, voip.id);
        assert_eq!(voip.kind, TokenKind::Voip);
        assert_eq!(voip.platform, Platform::Ios);

        let listed = repo.list_for_user(user_id).await.unwrap();
        assert_eq!(listed.len(), 2);
        let listed_regular = listed
            .iter()
            .find(|t| t.kind == TokenKind::Regular)
            .unwrap();
        assert_eq!(listed_regular.token.as_str(), "apns-regular");
        let listed_voip = listed.iter().find(|t| t.kind == TokenKind::Voip).unwrap();
        assert_eq!(listed_voip.token.as_str(), "pushkit-voip");
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn reregistering_a_voip_token_updates_in_place_and_keeps_the_id(pool: PgPool) {
        let user_id = UserId::generate();
        insert_user(&pool, user_id, "+2348012340011").await;
        let repo = PgDeviceTokenRepository::new(pool);

        let first = repo
            .register(&voip_token(user_id, "iphone-1", "voip-one"))
            .await
            .unwrap();
        let second = repo
            .register(&voip_token(user_id, "iphone-1", "voip-two"))
            .await
            .unwrap();

        assert_eq!(first.id, second.id);
        assert_eq!(second.token.as_str(), "voip-two");
        assert_eq!(repo.list_for_user(user_id).await.unwrap().len(), 1);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn revoke_by_id_removes_a_voip_token_and_only_for_its_owner(pool: PgPool) {
        let owner = UserId::generate();
        let other = UserId::generate();
        insert_user(&pool, owner, "+2348012340012").await;
        let repo = PgDeviceTokenRepository::new(pool);
        let voip = repo
            .register(&voip_token(owner, "iphone-1", "voip-a"))
            .await
            .unwrap();

        let err = repo.revoke(other, voip.id).await.unwrap_err();
        assert!(matches!(err, DomainError::DeviceTokenNotFound));
        assert_eq!(repo.list_for_user(owner).await.unwrap().len(), 1);

        repo.revoke(owner, voip.id).await.unwrap();
        assert!(repo.list_for_user(owner).await.unwrap().is_empty());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn revoke_by_device_identifier_without_a_kind_removes_both_kinds(pool: PgPool) {
        let user_id = UserId::generate();
        insert_user(&pool, user_id, "+2348012340013").await;
        let repo = PgDeviceTokenRepository::new(pool);
        repo.register(&ios_regular(user_id, "iphone-1", "apns-regular"))
            .await
            .unwrap();
        repo.register(&voip_token(user_id, "iphone-1", "pushkit-voip"))
            .await
            .unwrap();
        repo.register(&ios_regular(user_id, "ipad-1", "apns-ipad"))
            .await
            .unwrap();

        let device = DeviceIdentifier::parse("iphone-1").unwrap();
        repo.revoke_by_device_identifier(user_id, &device, None)
            .await
            .unwrap();

        let left = repo.list_for_user(user_id).await.unwrap();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].device_identifier.as_str(), "ipad-1");
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn revoke_by_device_identifier_with_a_kind_removes_only_that_kind(pool: PgPool) {
        let user_id = UserId::generate();
        insert_user(&pool, user_id, "+2348012340014").await;
        let repo = PgDeviceTokenRepository::new(pool);
        repo.register(&ios_regular(user_id, "iphone-1", "apns-regular"))
            .await
            .unwrap();
        repo.register(&voip_token(user_id, "iphone-1", "pushkit-voip"))
            .await
            .unwrap();

        let device = DeviceIdentifier::parse("iphone-1").unwrap();
        repo.revoke_by_device_identifier(user_id, &device, Some(TokenKind::Voip))
            .await
            .unwrap();

        let left = repo.list_for_user(user_id).await.unwrap();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].kind, TokenKind::Regular);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn revoke_by_device_identifier_is_scoped_to_the_caller_and_reports_not_found(
        pool: PgPool,
    ) {
        let owner = UserId::generate();
        let attacker = UserId::generate();
        insert_user(&pool, owner, "+2348012340015").await;
        let repo = PgDeviceTokenRepository::new(pool);
        repo.register(&ios_regular(owner, "iphone-1", "apns-regular"))
            .await
            .unwrap();

        let device = DeviceIdentifier::parse("iphone-1").unwrap();
        let err = repo
            .revoke_by_device_identifier(attacker, &device, None)
            .await
            .unwrap_err();
        assert!(matches!(err, DomainError::DeviceTokenNotFound));
        assert_eq!(repo.list_for_user(owner).await.unwrap().len(), 1);

        let unknown = DeviceIdentifier::parse("no-such-device").unwrap();
        let err = repo
            .revoke_by_device_identifier(owner, &unknown, None)
            .await
            .unwrap_err();
        assert!(matches!(err, DomainError::DeviceTokenNotFound));
    }
}
