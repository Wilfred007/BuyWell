//! `PgAdminRepository`: the Postgres adapter for the non-transactional admin
//! reads/writes — lookup by email, auth-state persistence (lockout), the
//! bootstrap insert, and the "any admin exists" check. The transactional verify
//! path uses [`PgAdminUnitOfWork`](super::PgAdminUnitOfWork) instead.

use async_trait::async_trait;
use kudicall_common::AdminId;
use kudicall_domain::error::DomainError;
use kudicall_domain::identity::{
    Admin, AdminRepository, AdminRole, AdminStatus, Email, PasswordHash,
};
use sqlx::PgPool;

use crate::postgres::map_sqlx;

/// Postgres-backed [`AdminRepository`].
pub struct PgAdminRepository {
    pool: PgPool,
}

impl PgAdminRepository {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl AdminRepository for PgAdminRepository {
    async fn find_by_email(&self, email: &Email) -> Result<Option<Admin>, DomainError> {
        let row = sqlx::query!(
            r#"
            SELECT id, email, password_hash, role, status,
                   failed_attempts, locked_until, created_at, updated_at
            FROM admins
            WHERE email = $1
            "#,
            email.as_str(),
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?;

        let Some(row) = row else {
            return Ok(None);
        };
        let status = AdminStatus::parse(&row.status)
            .ok_or_else(|| DomainError::Storage(format!("unknown admin status: {}", row.status)))?;
        let role = AdminRole::parse(&row.role)
            .ok_or_else(|| DomainError::Storage(format!("unknown admin role: {}", row.role)))?;
        let email = Email::parse(&row.email)
            .map_err(|_| DomainError::Storage("invalid email in admins".to_string()))?;
        Ok(Some(Admin {
            id: AdminId::from_uuid(row.id),
            email,
            password_hash: PasswordHash::new(row.password_hash),
            role,
            status,
            failed_attempts: row.failed_attempts,
            locked_until: row.locked_until,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }))
    }

    async fn save_auth_state(&self, admin: &Admin) -> Result<(), DomainError> {
        sqlx::query!(
            r#"
            UPDATE admins
            SET failed_attempts = $2, locked_until = $3, status = $4, updated_at = $5
            WHERE id = $1
            "#,
            admin.id.as_uuid(),
            admin.failed_attempts,
            admin.locked_until,
            admin.status.as_str(),
            admin.updated_at,
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }

    async fn insert(&self, admin: &Admin) -> Result<(), DomainError> {
        sqlx::query!(
            r#"
            INSERT INTO admins
                (id, email, password_hash, role, status,
                 failed_attempts, locked_until, created_at, updated_at)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
            "#,
            admin.id.as_uuid(),
            admin.email.as_str(),
            admin.password_hash.as_str(),
            admin.role.as_str(),
            admin.status.as_str(),
            admin.failed_attempts,
            admin.locked_until,
            admin.created_at,
            admin.updated_at,
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }

    async fn any_exists(&self) -> Result<bool, DomainError> {
        let row = sqlx::query!(r#"SELECT EXISTS(SELECT 1 FROM admins) AS "exists!""#)
            .fetch_one(&self.pool)
            .await
            .map_err(map_sqlx)?;
        Ok(row.exists)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, Utc};

    fn admin(email: &str) -> Admin {
        Admin::register(
            AdminId::generate(),
            Email::parse(email).unwrap(),
            PasswordHash::new("$argon2id$v=19$stub".to_string()),
            AdminRole::SuperAdmin,
            Utc::now(),
        )
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn insert_then_find_by_email_round_trips(pool: PgPool) {
        let repo = PgAdminRepository::new(pool);
        let a = admin("admin@kudicall.com");
        repo.insert(&a).await.unwrap();

        let found = repo
            .find_by_email(&Email::parse("admin@kudicall.com").unwrap())
            .await
            .unwrap()
            .expect("admin present");
        assert_eq!(found.id, a.id);
        assert_eq!(found.email, a.email);
        assert_eq!(found.password_hash.as_str(), a.password_hash.as_str());
        assert_eq!(found.role, a.role);
        assert_eq!(found.status, AdminStatus::Active);
        assert_eq!(found.failed_attempts, 0);
        assert!(found.locked_until.is_none());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn find_by_email_unknown_is_none(pool: PgPool) {
        let repo = PgAdminRepository::new(pool);
        let out = repo
            .find_by_email(&Email::parse("nobody@kudicall.com").unwrap())
            .await
            .unwrap();
        assert!(out.is_none());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn save_auth_state_persists_lockout(pool: PgPool) {
        let repo = PgAdminRepository::new(pool);
        let mut a = admin("admin@kudicall.com");
        repo.insert(&a).await.unwrap();

        // Trip the lockout (threshold 1 locks immediately) and persist it.
        a.register_failed_attempt(Utc::now(), 1, Duration::minutes(15));
        repo.save_auth_state(&a).await.unwrap();

        let found = repo
            .find_by_email(&a.email)
            .await
            .unwrap()
            .expect("admin present");
        assert!(found.locked_until.is_some());
        assert_eq!(found.failed_attempts, a.failed_attempts);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn any_exists_reflects_presence(pool: PgPool) {
        let repo = PgAdminRepository::new(pool);
        assert!(!repo.any_exists().await.unwrap());
        repo.insert(&admin("admin@kudicall.com")).await.unwrap();
        assert!(repo.any_exists().await.unwrap());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn insert_duplicate_email_is_a_storage_error(pool: PgPool) {
        let repo = PgAdminRepository::new(pool);
        repo.insert(&admin("admin@kudicall.com")).await.unwrap();
        let err = repo.insert(&admin("admin@kudicall.com")).await.unwrap_err();
        assert!(matches!(err, DomainError::Storage(_)));
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn every_role_round_trips(pool: PgPool) {
        let repo = PgAdminRepository::new(pool);
        for (i, role) in AdminRole::ALL.into_iter().enumerate() {
            let email = format!("admin{i}@kudicall.com");
            let a = Admin::register(
                AdminId::generate(),
                Email::parse(&email).unwrap(),
                PasswordHash::new("$argon2id$v=19$stub".to_string()),
                role,
                Utc::now(),
            );
            repo.insert(&a).await.unwrap();
            let found = repo
                .find_by_email(&Email::parse(&email).unwrap())
                .await
                .unwrap()
                .expect("admin present");
            assert_eq!(found.role, role);
        }
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn an_unknown_role_string_is_a_storage_error(pool: PgPool) {
        let repo = PgAdminRepository::new(pool.clone());
        let a = admin("admin@kudicall.com");
        repo.insert(&a).await.unwrap();
        sqlx::query!(
            "UPDATE admins SET role = 'root' WHERE id = $1",
            a.id.as_uuid()
        )
        .execute(&pool)
        .await
        .unwrap();

        let err = repo.find_by_email(&a.email).await.unwrap_err();
        assert!(matches!(err, DomainError::Storage(_)));
    }
}
