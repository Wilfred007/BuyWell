//! Privacy Postgres adapters: user blocks and presence settings.

pub mod block_repository;
pub mod presence_settings_repository;

pub use block_repository::PgBlockRepository;
pub use presence_settings_repository::PgPresenceSettingsRepository;

/// Shared fixtures for the privacy adapters' tests.
#[cfg(test)]
pub(crate) mod fixture {
    use kudicall_common::UserId;
    use sqlx::PgPool;

    /// Inserts a user with a unique phone number built from `n`.
    pub async fn user(pool: &PgPool, n: u32) -> UserId {
        let id = UserId::generate();
        sqlx::query("INSERT INTO users (id, phone_number) VALUES ($1, $2)")
            .bind(id.as_uuid())
            .bind(format!("+23480126{n:05}"))
            .execute(pool)
            .await
            .expect("insert user");
        id
    }
}
