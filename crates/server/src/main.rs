//! The KudiCall server binary and composition root: it parses configuration,
//! builds the Postgres pool, mounts the api, and serves it. Later slices wire
//! infra adapters into app use cases and add background workers here.
//!
//! Run with no arguments to serve, or `migrate` to apply pending migrations
//! and exit — the pre-rollout Job's entrypoint (P17-09; see `db.rs`'s module
//! docs for why the two are separate).

mod config;
mod db;
mod http;
mod shutdown;
mod stellar_workers;
mod telemetry;
mod wiring;

use config::Config;

/// What this invocation of the binary should do.
#[derive(Debug, PartialEq, Eq)]
enum Mode {
    /// The normal path: build the pool (checking, not migrating, the
    /// schema) and serve HTTP.
    Serve,
    /// Apply every pending migration, then exit. Never serves.
    Migrate,
}

/// Decide the run mode from argv, excluding the binary name (i.e.
/// `std::env::args().skip(1)`). An unrecognised argument is rejected rather
/// than falling back to `Serve` — a typo in a Job's command must fail loudly,
/// not silently start an HTTP server where a migration was expected.
fn mode_from_args(mut args: impl Iterator<Item = String>) -> Result<Mode, String> {
    match args.next().as_deref() {
        None => Ok(Mode::Serve),
        Some("migrate") => Ok(Mode::Migrate),
        Some(other) => Err(format!(
            "unrecognised argument {other:?} — expected no argument (serve) or `migrate`"
        )),
    }
}

#[actix_web::main]
async fn main() -> std::io::Result<()> {
    // Held for the process lifetime — dropping it flushes Sentry's queue.
    // `None` when SENTRY_DSN is unset; not a fail-fast secret (§2.3 governs
    // credentials the system cannot run without, error tracking isn't one).
    let _sentry_guard = telemetry::init_sentry();

    // JSON so logs are machine-parseable in production (P9-07). The
    // correlation-id middleware (crates/api/src/middleware) attaches
    // request_id/method/path to each request's span; the JSON formatter
    // includes the current span's fields on every event by default, so
    // every log line for a request carries the same request_id.
    tracing_subscriber::fmt()
        .json()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();

    let mode = mode_from_args(std::env::args().skip(1)).map_err(|e| {
        eprintln!("{e}");
        std::io::Error::new(std::io::ErrorKind::InvalidInput, e)
    })?;

    match mode {
        Mode::Migrate => run_migrate().await,
        Mode::Serve => {
            let config = Config::from_env().map_err(|e| {
                // Fail fast and loudly: a misconfigured server must not start.
                eprintln!("configuration error: {e}");
                std::io::Error::new(std::io::ErrorKind::InvalidInput, e.to_string())
            })?;

            // Operationally load-bearing, not decorative: this is what makes
            // a pod running against the wrong ENVIRONMENT (and so, e.g., a
            // sandbox Paystack key nobody expected) visible from the logs
            // rather than only from the boot-time sk_live_ assertion's
            // absence.
            tracing::info!(environment = ?config.environment, "starting kudicall-server");

            http::run(config).await
        }
    }
}

/// Apply every pending migration and exit. Reads only `DATABASE_URL`, not the
/// rest of `Config` — the pre-rollout Job's blast radius should be the one
/// thing it touches, not every secret the serving process eventually needs.
async fn run_migrate() -> std::io::Result<()> {
    let database_url = db::database_url_from_env().map_err(|e| {
        eprintln!("configuration error: {e}");
        std::io::Error::new(std::io::ErrorKind::InvalidInput, e.to_string())
    })?;

    db::run_migrations(database_url.expose_secret())
        .await
        .map_err(|e| {
            eprintln!("migration failed: {e}");
            std::io::Error::other(e)
        })?;

    println!("migrations applied");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_arguments_means_serve() {
        assert_eq!(mode_from_args(std::iter::empty()), Ok(Mode::Serve));
    }

    #[test]
    fn migrate_argument_means_migrate() {
        assert_eq!(
            mode_from_args(vec!["migrate".to_string()].into_iter()),
            Ok(Mode::Migrate)
        );
    }

    #[test]
    fn unrecognised_argument_is_rejected_rather_than_silently_serving() {
        let err = mode_from_args(vec!["mgirate".to_string()].into_iter())
            .expect_err("a typo must not silently fall through to serving");
        assert!(err.contains("mgirate"));
    }
}
