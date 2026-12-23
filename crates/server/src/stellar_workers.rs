//! The Stellar background passes, run one replica at a time.
//!
//! Small generic functions on purpose. The loops in `http::run` are glue — spawn,
//! sleep, log — and the behaviour worth testing is what happens *inside* a pass: that
//! it runs only when it holds the lock, that it releases it however it ends, and that a
//! deposit poll drains a backlog without running forever. Taking the work as a closure
//! means those rules are tested directly, without a Horizon, a ledger or an HTTP server.

use std::future::Future;

use kudicall_domain::error::DomainError;
use kudicall_infra::postgres::advisory_lock::PgAdvisoryLock;

/// Why an exclusive pass did not complete.
#[derive(Debug)]
pub enum PassError<E> {
    /// The lock could not be asked for at all (the database is unreachable).
    Lock(DomainError),
    /// The pass itself failed. The lock was held for it and has been released.
    Work(E),
}

impl<E: std::fmt::Display> std::fmt::Display for PassError<E> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PassError::Lock(error) => write!(f, "could not take the pass lock: {error}"),
            PassError::Work(error) => write!(f, "{error}"),
        }
    }
}

/// Run `work` only if no other replica is running it right now.
///
/// `Ok(None)` means another replica holds the lock and this pass was **skipped** — the
/// normal outcome on all but one replica, not a fault. It is not retried in a tight
/// loop; the caller sleeps its usual interval and tries again.
///
/// The lock is held across `work` and released when this returns, on every path:
/// success, failure, or the future being dropped.
///
/// # Errors
///
/// [`PassError::Lock`] if the lock could not be attempted, [`PassError::Work`] if the
/// work failed.
pub async fn exclusive<T, E, Fut>(
    lock: &PgAdvisoryLock,
    work: impl FnOnce() -> Fut,
) -> Result<Option<T>, PassError<E>>
where
    Fut: Future<Output = Result<T, E>>,
{
    let Some(_guard) = lock.try_acquire().await.map_err(PassError::Lock)? else {
        return Ok(None);
    };
    work().await.map(Some).map_err(PassError::Work)
}

/// What a deposit poll accomplished in total.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DrainReport {
    /// Pages read.
    pub pages: usize,
    /// Wallets credited.
    pub credited: u32,
    /// Payments recorded and held.
    pub held: u32,
    /// Payments already handled — replays.
    pub already_handled: u32,
    /// Whether the feed ended: nothing newer was waiting.
    pub caught_up: bool,
}

/// What one page of deposits came to, as far as draining needs to know.
pub struct PageResult {
    pub credited: u32,
    pub held: u32,
    pub already_handled: u32,
    pub caught_up: bool,
}

/// Read pages until the feed is caught up, or `max_pages` have been read.
///
/// A backlog — the server was down for an hour — is read straight through, without a
/// sleep between pages. The cap is what stops a feed that never reports "caught up"
/// from holding the lock, and a database connection with it, forever. When the cap
/// ends a drain the caller's next interval resumes from the saved cursor.
///
/// # Errors
///
/// The first page that fails. Pages already handled keep their effects (the cursor was
/// saved after each), so the next pass resumes after them.
pub async fn drain_deposits<E, F, Fut>(max_pages: usize, mut next_page: F) -> Result<DrainReport, E>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<PageResult, E>>,
{
    let mut report = DrainReport::default();
    for _ in 0..max_pages {
        let page = next_page().await?;
        report.pages += 1;
        report.credited += page.credited;
        report.held += page.held;
        report.already_handled += page.already_handled;
        if page.caught_up {
            report.caught_up = true;
            break;
        }
    }
    Ok(report)
}

/// Start the Stellar background loops: deposits, payouts and reconciliation.
///
/// Each loop is the same shape as the outbox worker's in `http::run` — a pass, a sleep,
/// repeat — with the pass wrapped in [`exclusive`], so on any number of replicas only
/// one is working at a time and the rest skip quietly.
///
/// `actix_web::rt`, not raw `tokio`, for the reason `http::run` gives: this binary runs
/// on actix's own runtime.
pub fn spawn(services: crate::wiring::StellarServices) {
    let crate::wiring::StellarServices {
        poll_stellar_deposits,
        dispatch_stellar_payouts,
        reconcile_stellar_payments,
        deposit_lock,
        payout_lock,
        reconciliation_lock,
        timing,
        start_stellar_funding: _,
    } = services;

    // ── deposits ──────────────────────────────────────────────────────────
    actix_web::rt::spawn(async move {
        loop {
            let pass = exclusive(&deposit_lock, || {
                drain_deposits(timing.max_pages_per_poll, || async {
                    poll_stellar_deposits
                        .execute()
                        .await
                        .map(|outcome| PageResult {
                            credited: outcome.credited,
                            held: outcome.held,
                            already_handled: outcome.already_handled,
                            caught_up: outcome.caught_up,
                        })
                })
            })
            .await;

            match pass {
                Ok(Some(report)) if report.credited > 0 || report.held > 0 => {
                    tracing::info!(
                        pages = report.pages,
                        credited = report.credited,
                        held = report.held,
                        already_handled = report.already_handled,
                        caught_up = report.caught_up,
                        "stellar deposit poll"
                    );
                }
                // Idle, or another replica's turn. Neither is worth a line every few
                // seconds for the life of the process.
                Ok(_) => {}
                Err(error) => {
                    // Horizon being briefly unreachable is routine; the cursor has not
                    // moved, so the next poll resumes exactly here.
                    tracing::error!(%error, "stellar deposit poll failed");
                }
            }
            actix_web::rt::time::sleep(timing.deposit_poll_interval).await;
        }
    });

    // ── payouts ───────────────────────────────────────────────────────────
    if let Some(dispatch) = dispatch_stellar_payouts {
        actix_web::rt::spawn(async move {
            loop {
                let pass =
                    exclusive(&payout_lock, || dispatch.run_once(timing.payout_batch_size)).await;

                match pass {
                    Ok(Some(report)) if report.claimed > 0 => {
                        tracing::info!(
                            claimed = report.claimed,
                            settled = report.settled,
                            compensated = report.compensated,
                            already_resolved = report.already_resolved,
                            still_pending = report.still_pending,
                            retried = report.retried,
                            dead = report.dead,
                            "stellar payout pass"
                        );
                        if report.dead > 0 {
                            // The one outcome that needs a person. The debit is still
                            // pending and has NOT been refunded, because the payment may
                            // have landed. The RUNBOOK says how to look the transaction up.
                            sentry::capture_message(
                                &format!(
                                    "{} stellar payout(s) gave up with the outcome unknown; \
                                     the debit is still pending and was NOT refunded",
                                    report.dead
                                ),
                                sentry::Level::Error,
                            );
                        }
                    }
                    Ok(_) => {}
                    Err(error) => {
                        tracing::error!(%error, "stellar payout pass failed");
                    }
                }
                actix_web::rt::time::sleep(timing.payout_poll_interval).await;
            }
        });
    }

    // ── reconciliation ────────────────────────────────────────────────────
    actix_web::rt::spawn(async move {
        loop {
            let pass = exclusive(&reconciliation_lock, || {
                reconcile_stellar_payments.execute(timing.reconciliation_window)
            })
            .await;

            match pass {
                Ok(Some(outcome)) if !outcome.is_healthy() => {
                    tracing::warn!(
                        critical = outcome.critical,
                        high = outcome.high,
                        medium = outcome.medium,
                        "Stellar reconciliation found a mismatch"
                    );
                    if outcome.critical > 0 {
                        sentry::capture_message(
                            &format!(
                                "Stellar reconciliation: {} critical mismatch(es)",
                                outcome.critical
                            ),
                            sentry::Level::Error,
                        );
                    }
                    if outcome.high > 0 {
                        sentry::capture_message(
                            &format!(
                                "Stellar reconciliation: {} stuck-pending mismatch(es)",
                                outcome.high
                            ),
                            sentry::Level::Warning,
                        );
                    }
                }
                Ok(_) => {}
                Err(error) => {
                    tracing::error!(%error, "Stellar reconciliation pass failed to run");
                    sentry::capture_message(
                        &format!("Stellar reconciliation pass failed to run: {error}"),
                        sentry::Level::Error,
                    );
                }
            }
            actix_web::rt::time::sleep(timing.reconciliation_interval).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use kudicall_infra::postgres::advisory_lock::keys;
    use sqlx::PgPool;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn page(credited: u32, caught_up: bool) -> PageResult {
        PageResult {
            credited,
            held: 0,
            already_handled: 0,
            caught_up,
        }
    }

    // ── exclusive ─────────────────────────────────────────────────────────

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_free_lock_runs_the_work_and_returns_its_result(pool: PgPool) {
        let lock = PgAdvisoryLock::new(pool, keys::STELLAR_PAYOUT_DISPATCHER);

        let result: Result<Option<u32>, PassError<String>> =
            exclusive(&lock, || async { Ok(7) }).await;

        assert_eq!(result.unwrap(), Some(7));
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_held_lock_skips_the_work_entirely(pool: PgPool) {
        let lock = PgAdvisoryLock::new(pool.clone(), keys::STELLAR_PAYOUT_DISPATCHER);
        let _other_replica = lock.try_acquire().await.unwrap().expect("held elsewhere");
        let ran = AtomicUsize::new(0);

        let result: Result<Option<()>, PassError<String>> = exclusive(&lock, || async {
            ran.fetch_add(1, Ordering::SeqCst);
            Ok(())
        })
        .await;

        assert_eq!(result.unwrap(), None, "skipped, not failed");
        assert_eq!(
            ran.load(Ordering::SeqCst),
            0,
            "the work must not run without the lock"
        );
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn the_lock_is_held_while_the_work_runs(pool: PgPool) {
        let lock = PgAdvisoryLock::new(pool.clone(), keys::STELLAR_PAYOUT_DISPATCHER);
        let rival = PgAdvisoryLock::new(pool, keys::STELLAR_PAYOUT_DISPATCHER);

        let during: Result<Option<bool>, PassError<String>> = exclusive(&lock, || async {
            // Another replica tries to run at the same moment.
            Ok(rival.try_acquire().await.unwrap().is_some())
        })
        .await;

        assert_eq!(
            during.unwrap(),
            Some(false),
            "a rival must be refused mid-pass"
        );
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_failing_pass_still_releases_the_lock(pool: PgPool) {
        let lock = PgAdvisoryLock::new(pool, keys::STELLAR_DEPOSIT_WATCHER);

        let failed: Result<Option<()>, PassError<String>> =
            exclusive(&lock, || async { Err("horizon is down".to_string()) }).await;

        assert!(matches!(failed, Err(PassError::Work(_))));
        assert!(
            lock.try_acquire().await.unwrap().is_some(),
            "an error must not leave the lock held until the process restarts"
        );
    }

    // ── drain_deposits ────────────────────────────────────────────────────

    #[tokio::test]
    async fn a_caught_up_feed_is_read_once() {
        let calls = AtomicUsize::new(0);

        let report: Result<DrainReport, String> = drain_deposits(20, || async {
            calls.fetch_add(1, Ordering::SeqCst);
            Ok(page(2, true))
        })
        .await;

        let report = report.unwrap();
        assert_eq!(
            (report.pages, report.credited, report.caught_up),
            (1, 2, true)
        );
    }

    #[tokio::test]
    async fn a_backlog_is_read_straight_through_until_caught_up() {
        let mut remaining = vec![false, false, true];

        let report: Result<DrainReport, String> = drain_deposits(20, || {
            let caught_up = remaining.remove(0);
            async move { Ok(page(10, caught_up)) }
        })
        .await;

        let report = report.unwrap();
        assert_eq!(report.pages, 3);
        assert_eq!(report.credited, 30);
        assert!(report.caught_up);
    }

    #[tokio::test]
    async fn a_feed_that_never_ends_is_cut_off_at_the_page_limit() {
        let report: Result<DrainReport, String> =
            drain_deposits(5, || async { Ok(page(1, false)) }).await;

        let report = report.unwrap();
        assert_eq!(report.pages, 5, "bounded, so the lock is not held forever");
        assert!(!report.caught_up, "and it says so: more is waiting");
    }

    #[tokio::test]
    async fn a_failing_page_stops_the_drain_and_reports_the_error() {
        let mut script = vec![Ok(page(3, false)), Err("boom".to_string())];

        let report = drain_deposits(20, || {
            let next = script.remove(0);
            async move { next }
        })
        .await;

        assert_eq!(report.unwrap_err(), "boom");
    }

    #[test]
    fn a_pass_error_names_what_failed() {
        let lock: PassError<String> = PassError::Lock(DomainError::Storage("db".into()));
        let work: PassError<String> = PassError::Work("horizon".into());
        assert!(lock.to_string().contains("lock"));
        assert_eq!(work.to_string(), "horizon");
    }
}
