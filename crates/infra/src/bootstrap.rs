//! Boot-time seeding helpers. `seed_first_admin` creates the first admin from
//! configuration on an empty `admins` table so a fresh deployment has a way in;
//! admin-creates-admin is a later slice. It composes the `AdminRepository` and
//! `PasswordHasher` ports (no SQL of its own) and is idempotent: if any admin
//! already exists it does nothing. The server calls it once at boot with the
//! `ADMIN_EMAIL` / `ADMIN_PASSWORD` config (both required — fail-fast, §2.3).

use chrono::{DateTime, Utc};
use kudicall_common::AdminId;
use kudicall_domain::error::DomainError;
use kudicall_domain::identity::{
    Admin, AdminRepository, AdminRole, Email, PasswordHasher, PlaintextPassword,
};

/// Seed the first admin if the `admins` table is empty.
///
/// The seeded admin is always a **superadmin** — it is the break-glass
/// account, and the function deliberately takes no role parameter because no
/// other value would be safe as the only way in.
///
/// The password is Argon2id-hashed here; the plaintext is never stored or
/// logged. Returns `true` if an admin was created, `false` if one already
/// existed (idempotent — a redeploy re-runs this harmlessly).
///
/// # Errors
/// [`DomainError::Storage`] if the existence check or the insert fails.
pub async fn seed_first_admin(
    admins: &dyn AdminRepository,
    hasher: &dyn PasswordHasher,
    email: Email,
    password: PlaintextPassword,
    now: DateTime<Utc>,
) -> Result<bool, DomainError> {
    // Idempotency guard: seed only when no admin exists at all.
    if admins.any_exists().await? {
        return Ok(false);
    }
    let password_hash = hasher.hash(&password);
    let admin = Admin::register(
        AdminId::generate(),
        email,
        password_hash,
        AdminRole::SuperAdmin,
        now,
    );
    admins.insert(&admin).await?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::Argon2PasswordHasher;
    use crate::postgres::identity::PgAdminRepository;
    use sqlx::PgPool;

    fn email(s: &str) -> Email {
        Email::parse(s).unwrap()
    }

    fn password(s: &str) -> PlaintextPassword {
        PlaintextPassword::parse(s).unwrap()
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn seeds_exactly_one_admin_when_empty(pool: PgPool) {
        let repo = PgAdminRepository::new(pool.clone());
        let hasher = Argon2PasswordHasher::new();

        let created = seed_first_admin(
            &repo,
            &hasher,
            email("admin@kudicall.com"),
            password("correcthorse1"),
            Utc::now(),
        )
        .await
        .unwrap();
        assert!(created, "an empty table should be seeded");

        let admin = repo
            .find_by_email(&email("admin@kudicall.com"))
            .await
            .unwrap()
            .expect("seeded admin present");
        // The stored hash is the real password's — and only that password verifies.
        assert!(hasher.verify("correcthorse1", &admin.password_hash));
        assert!(!hasher.verify("wrongpassword1", &admin.password_hash));
        assert_eq!(admin.role, AdminRole::SuperAdmin);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn is_idempotent_when_an_admin_already_exists(pool: PgPool) {
        let repo = PgAdminRepository::new(pool.clone());
        let hasher = Argon2PasswordHasher::new();

        seed_first_admin(
            &repo,
            &hasher,
            email("first@kudicall.com"),
            password("correcthorse1"),
            Utc::now(),
        )
        .await
        .unwrap();

        // A second run (even with a different email) must be a no-op.
        let created_again = seed_first_admin(
            &repo,
            &hasher,
            email("second@kudicall.com"),
            password("differentpw12"),
            Utc::now(),
        )
        .await
        .unwrap();
        assert!(!created_again, "a non-empty table must not be re-seeded");

        let count = sqlx::query_scalar!(r#"SELECT COUNT(*) AS "c!" FROM admins"#)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(count, 1);
        assert!(repo
            .find_by_email(&email("second@kudicall.com"))
            .await
            .unwrap()
            .is_none());
    }
}
