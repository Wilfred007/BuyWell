//! Dry-run-only reconciliation report between the legacy monolith's `users`
//! table and the new stack's `users` table (`crates/server` composition
//! root, not a library, so this binary lives here rather than in `infra`).
//!
//! This is C3's "data migration tooling/report" deliverable in report form
//! only. It never writes to either database. The actual seed/adoption of
//! legacy user ids into a shared production schema (ADR 0005, option A) is
//! explicitly deferred: it needs the Phase-0 archive (P0-03) and owner
//! sign-off (P0-01), and no shared/live schema exists yet to apply against
//! (see `docs/adr/0007-legacy-traffic-cutover-architecture.md` point 7).
//! Running this against two genuinely independent databases today is only
//! useful as a readiness check, not a real reconciliation — it becomes load-
//! bearing once both stacks share one schema.

use std::collections::HashMap;
use std::env;
use std::process::ExitCode;

use sqlx::postgres::PgPoolOptions;
use uuid::Uuid;

/// A minimal projection of a `users` row — only the fields this report
/// diffs on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserRow {
    pub id: Uuid,
    pub phone_number: String,
}

/// The result of comparing a legacy and a new-stack user snapshot.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ReconciliationReport {
    /// A legacy user id with no matching row in the new stack.
    pub missing_in_new_stack: Vec<UserRow>,
    /// An id that appears more than once within a single input slice — a
    /// data-integrity problem in that source, independent of the other side.
    pub duplicate_ids: Vec<Uuid>,
    /// Same id present on both sides, but with a different phone number —
    /// never silently resolved, always surfaced.
    pub phone_mismatches: Vec<(Uuid, String, String)>,
}

fn find_duplicate_ids(rows: &[UserRow]) -> Vec<Uuid> {
    let mut seen: HashMap<Uuid, u32> = HashMap::new();
    for row in rows {
        *seen.entry(row.id).or_insert(0) += 1;
    }
    let mut duplicates: Vec<Uuid> = seen
        .into_iter()
        .filter(|(_, count)| *count > 1)
        .map(|(id, _)| id)
        .collect();
    duplicates.sort();
    duplicates
}

/// Compare a legacy and a new-stack user snapshot. Pure, no I/O — the
/// binary's `main` is the only caller that touches a database.
pub fn diff_users(legacy: &[UserRow], new_stack: &[UserRow]) -> ReconciliationReport {
    let mut duplicate_ids = find_duplicate_ids(legacy);
    duplicate_ids.extend(find_duplicate_ids(new_stack));
    duplicate_ids.sort();
    duplicate_ids.dedup();

    let new_stack_by_id: HashMap<Uuid, &UserRow> =
        new_stack.iter().map(|row| (row.id, row)).collect();

    let mut missing_in_new_stack = Vec::new();
    let mut phone_mismatches = Vec::new();
    for legacy_row in legacy {
        match new_stack_by_id.get(&legacy_row.id) {
            None => missing_in_new_stack.push(legacy_row.clone()),
            Some(new_stack_row) if new_stack_row.phone_number != legacy_row.phone_number => {
                phone_mismatches.push((
                    legacy_row.id,
                    legacy_row.phone_number.clone(),
                    new_stack_row.phone_number.clone(),
                ));
            }
            Some(_) => {}
        }
    }

    ReconciliationReport {
        missing_in_new_stack,
        duplicate_ids,
        phone_mismatches,
    }
}

async fn fetch_users(database_url: &str) -> Result<Vec<UserRow>, sqlx::Error> {
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect(database_url)
        .await?;
    let rows = sqlx::query!("SELECT id, phone_number FROM users")
        .fetch_all(&pool)
        .await?;
    Ok(rows
        .into_iter()
        .map(|row| UserRow {
            id: row.id,
            phone_number: row.phone_number,
        })
        .collect())
}

fn print_report(report: &ReconciliationReport) {
    println!(
        "duplicate ids (within one source): {}",
        report.duplicate_ids.len()
    );
    for id in &report.duplicate_ids {
        println!("  duplicate: {id}");
    }
    println!(
        "legacy users missing from new stack: {}",
        report.missing_in_new_stack.len()
    );
    for row in &report.missing_in_new_stack {
        println!("  missing: {} ({})", row.id, row.phone_number);
    }
    println!("phone number mismatches: {}", report.phone_mismatches.len());
    for (id, legacy_phone, new_stack_phone) in &report.phone_mismatches {
        println!("  mismatch: {id} legacy={legacy_phone} new_stack={new_stack_phone}");
    }
}

// `actix_web::main`, not `tokio::main`: `kudicall-server` doesn't depend on
// `tokio` directly in production code (see `main.rs`), and this binary
// shouldn't be the one exception.
#[actix_web::main]
async fn main() -> ExitCode {
    let legacy_url = match env::var("LEGACY_DATABASE_URL") {
        Ok(url) => url,
        Err(_) => {
            eprintln!(
                "LEGACY_DATABASE_URL is not set — refusing to run a partial/misleading report. \
                 This tool compares legacy's users table against the new stack's; set both \
                 LEGACY_DATABASE_URL and DATABASE_URL before running it."
            );
            return ExitCode::FAILURE;
        }
    };
    let new_stack_url = match env::var("DATABASE_URL") {
        Ok(url) => url,
        Err(_) => {
            eprintln!("DATABASE_URL is not set.");
            return ExitCode::FAILURE;
        }
    };

    let legacy_users = match fetch_users(&legacy_url).await {
        Ok(rows) => rows,
        Err(err) => {
            eprintln!("failed to fetch legacy users: {err}");
            return ExitCode::FAILURE;
        }
    };
    let new_stack_users = match fetch_users(&new_stack_url).await {
        Ok(rows) => rows,
        Err(err) => {
            eprintln!("failed to fetch new-stack users: {err}");
            return ExitCode::FAILURE;
        }
    };

    let report = diff_users(&legacy_users, &new_stack_users);
    print_report(&report);
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: Uuid, phone: &str) -> UserRow {
        UserRow {
            id,
            phone_number: phone.to_string(),
        }
    }

    #[test]
    fn identical_rows_produce_an_empty_report() {
        let id = Uuid::new_v4();
        let legacy = vec![row(id, "+2348012345678")];
        let new_stack = vec![row(id, "+2348012345678")];
        assert_eq!(
            diff_users(&legacy, &new_stack),
            ReconciliationReport::default()
        );
    }

    #[test]
    fn empty_inputs_produce_an_empty_report() {
        assert_eq!(diff_users(&[], &[]), ReconciliationReport::default());
    }

    #[test]
    fn a_legacy_row_absent_from_new_stack_is_reported_missing() {
        let id = Uuid::new_v4();
        let legacy = vec![row(id, "+2348012345678")];
        let report = diff_users(&legacy, &[]);
        assert_eq!(report.missing_in_new_stack, vec![row(id, "+2348012345678")]);
        assert!(report.duplicate_ids.is_empty());
        assert!(report.phone_mismatches.is_empty());
    }

    #[test]
    fn a_duplicate_id_within_one_slice_is_reported() {
        let id = Uuid::new_v4();
        let legacy = vec![row(id, "+2348012345678"), row(id, "+2348012345678")];
        let report = diff_users(&legacy, &[]);
        assert_eq!(report.duplicate_ids, vec![id]);
    }

    #[test]
    fn same_id_different_phone_is_reported_as_a_mismatch_not_silently_resolved() {
        let id = Uuid::new_v4();
        let legacy = vec![row(id, "+2348012345678")];
        let new_stack = vec![row(id, "+2348099999999")];
        let report = diff_users(&legacy, &new_stack);
        assert_eq!(
            report.phone_mismatches,
            vec![(
                id,
                "+2348012345678".to_string(),
                "+2348099999999".to_string()
            )]
        );
        assert!(report.missing_in_new_stack.is_empty());
    }
}
