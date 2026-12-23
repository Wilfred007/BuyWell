//! Postgres pool construction and boot-time schema verification for the
//! composition root. Migrations live in the workspace-root `migrations/` dir
//! (the sqlx-CLI convention) and are owned by this
//! workspace (see the A0 plan for the shared-DB reconciliation note). The
//! `migrate!` path is relative to this crate's manifest dir, so repo root is
//! `../../migrations`.
//!
//! # This binary does not migrate itself (P17-09)
//!
//! `build_pool` used to run `sqlx::migrate!(...).run(&pool)` on every boot.
//! With more than one replica that races, and it couples a rollout to a
//! schema change the worst way: a failed migration takes down serving pods
//! instead of failing a pre-rollout Job before any new pod starts.
//!
//! Migrations now run exactly once, via `kudicall-server migrate` (see
//! `main.rs`), invoked by a Kubernetes Job before the new deployment rolls
//! out. `build_pool` only *checks*: it fails fast, before binding a socket,
//! if the schema is not fully caught up with the migrations this binary was
//! compiled against. This is what makes expand/contract the
//! actual safety mechanism instead of a convention — the Job runs while the
//! previous generation of pods is still serving, so every migration must
//! already be safe to run underneath the old code.

use crate::config::Config;
use kudicall_common::SecretString;
use sqlx::migrate::{Migrate, MigrateError, Migrator};
use sqlx::postgres::PgPoolOptions;
use sqlx::PgPool;
use std::collections::HashSet;

/// The migration set embedded in this binary at compile time. Shared by the
/// boot-time check in `build_pool` and by `run_migrations`, so the two can
/// never disagree about which migrations exist.
static MIGRATOR: Migrator = sqlx::migrate!("../../migrations");

/// Why the server refused to boot against, or failed to migrate, this
/// database.
#[derive(Debug, thiserror::Error)]
pub enum DbError {
    /// `DATABASE_URL` was absent from the environment.
    #[error("DATABASE_URL must be set")]
    MissingDatabaseUrl,
    /// `DATABASE_URL` was present but too short or a recognisable placeholder.
    #[error(transparent)]
    Secret(#[from] kudicall_common::SecretError),
    /// The pool could not be established.
    #[error("could not connect to the database: {0}")]
    Connect(#[source] sqlx::Error),
    /// A migration this binary knows about has not been applied yet.
    #[error(
        "database schema is behind: migration {0} has not been applied. Run the pre-rollout \
         migration Job (`kudicall-server migrate`) before starting this pod."
    )]
    SchemaBehind(i64),
    /// A previous migration failed partway through and was never rolled back.
    #[error(
        "database schema is dirty: migration {0} failed partway through and was not rolled \
         back. This needs manual intervention — do not restart the pod expecting it to self-heal."
    )]
    Dirty(i64),
    /// Any other failure surfaced by sqlx's migration machinery (a checksum
    /// mismatch, an applied migration this binary no longer knows about, or
    /// an error while actually applying one in `run_migrations`).
    #[error(transparent)]
    Migrate(#[from] MigrateError),
}

/// Build the Postgres pool. Fails fast — before binding a socket — if the
/// database is unreachable or the schema is behind this binary's migrations.
/// Does **not** migrate; see the module docs.
pub async fn build_pool(config: &Config) -> Result<PgPool, DbError> {
    let pool = PgPoolOptions::new()
        .max_connections(config.database_max_connections)
        .connect(config.database_url.expose_secret())
        .await
        .map_err(DbError::Connect)?;

    assert_schema_current(&pool).await?;

    Ok(pool)
}

/// Fail if the schema is dirty, or if any non-down migration this binary
/// knows about has not been applied. Never applies anything itself.
async fn assert_schema_current(pool: &PgPool) -> Result<(), DbError> {
    let mut conn = pool.acquire().await.map_err(DbError::Connect)?;

    conn.ensure_migrations_table().await?;

    if let Some(dirty) = conn.dirty_version().await? {
        return Err(DbError::Dirty(dirty));
    }

    let applied: HashSet<i64> = conn
        .list_applied_migrations()
        .await?
        .into_iter()
        .map(|m| m.version)
        .collect();

    for migration in MIGRATOR
        .iter()
        .filter(|m| !m.migration_type.is_down_migration())
    {
        if !applied.contains(&migration.version) {
            return Err(DbError::SchemaBehind(migration.version));
        }
    }

    Ok(())
}

/// Apply every pending migration against `database_url`. This is the only
/// place migrations are ever applied — called by the `migrate` subcommand
/// (`main.rs`), run once by a pre-rollout Job, never by a normal server boot.
pub async fn run_migrations(database_url: &str) -> Result<(), DbError> {
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect(database_url)
        .await
        .map_err(DbError::Connect)?;

    MIGRATOR.run(&pool).await?;

    Ok(())
}

/// Read and validate `DATABASE_URL` from the process environment. Used by the
/// `migrate` subcommand, which needs nothing else from `Config` — narrowing
/// its required environment to the one variable it actually touches.
pub fn database_url_from_env() -> Result<SecretString, DbError> {
    let raw = std::env::var("DATABASE_URL").map_err(|_| DbError::MissingDatabaseUrl)?;
    Ok(SecretString::validated("DATABASE_URL", raw)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::migrate::Migrate;

    /// The last migration in the embedded set — the one `assert_schema_current`
    /// must complain about when it alone is missing.
    fn last_migration_version() -> i64 {
        MIGRATOR
            .iter()
            .rfind(|m| !m.migration_type.is_down_migration())
            .expect("the workspace has at least one migration")
            .version
    }

    #[sqlx::test(migrations = false)]
    async fn refuses_to_boot_against_an_unmigrated_database(pool: PgPool) {
        let err = assert_schema_current(&pool)
            .await
            .expect_err("a database with no migrations table is behind");

        match err {
            DbError::SchemaBehind(version) => {
                let first = MIGRATOR
                    .iter()
                    .next()
                    .expect("at least one migration")
                    .version;
                assert_eq!(version, first);
            }
            other => panic!("expected DbError::SchemaBehind, got {other:?}"),
        }
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn boots_cleanly_once_every_migration_is_applied(pool: PgPool) {
        assert_schema_current(&pool)
            .await
            .expect("a fully-migrated database is current");
    }

    #[sqlx::test(migrations = false)]
    async fn refuses_to_boot_when_the_last_migration_is_still_pending(pool: PgPool) {
        let mut conn = pool.acquire().await.expect("acquire");
        conn.ensure_migrations_table()
            .await
            .expect("ensure migrations table");

        let all: Vec<_> = MIGRATOR
            .iter()
            .filter(|m| !m.migration_type.is_down_migration())
            .collect();
        for migration in &all[..all.len() - 1] {
            conn.apply(migration).await.expect("apply migration");
        }

        let err = assert_schema_current(&pool)
            .await
            .expect_err("the last migration is still pending");

        match err {
            DbError::SchemaBehind(version) => assert_eq!(version, last_migration_version()),
            other => panic!("expected DbError::SchemaBehind, got {other:?}"),
        }
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn refuses_to_boot_against_a_dirty_schema(pool: PgPool) {
        // Simulate a migration that started applying and failed partway
        // through: a row in `_sqlx_migrations` with `success = false`. sqlx
        // itself writes exactly this shape when `apply` fails mid-transaction.
        sqlx::query(
            "INSERT INTO _sqlx_migrations (version, description, success, checksum, execution_time) \
             VALUES (999999999999, 'simulated dirty migration', false, '\\x00', -1)",
        )
        .execute(&pool)
        .await
        .expect("insert simulated dirty row");

        let err = assert_schema_current(&pool)
            .await
            .expect_err("a dirty schema must not be treated as current");

        assert!(matches!(err, DbError::Dirty(999999999999)));
    }

    #[sqlx::test(migrations = false)]
    async fn run_migrations_applies_every_migration(pool: PgPool) {
        // `pool` already points at sqlx::test's per-test throwaway database;
        // re-derive its URL (rather than reading the process DATABASE_URL,
        // which names the shared template database) so this exercises the
        // exact function the `migrate` subcommand calls, against the same
        // database `pool` reads back from afterwards.
        let database_url = sqlx::ConnectOptions::to_url_lossy(&*pool.connect_options()).to_string();

        run_migrations(&database_url)
            .await
            .expect("run_migrations applies cleanly");

        assert_schema_current(&pool)
            .await
            .expect("schema is current immediately after run_migrations");
    }
}
