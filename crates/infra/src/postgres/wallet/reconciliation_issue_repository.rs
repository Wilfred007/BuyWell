//! `PgReconciliationIssueRepository`: persistence for detected reconciliation
//! mismatches (P9-04).

use async_trait::async_trait;
use kudicall_domain::error::DomainError;
use kudicall_domain::wallet::entity::ReconciliationIssue;
use kudicall_domain::wallet::port::{PaymentProvider, ReconciliationIssueRepository};
use kudicall_domain::wallet::service::reconciliation::{Mismatch, Severity};
use serde_json::json;
use sqlx::PgPool;

use crate::postgres::map_sqlx;

/// The `kind` column value, the `severity` column value, and the JSONB
/// `details` for a [`Mismatch`] — the one place a `Mismatch` variant is
/// turned into its stored shape, so the domain type itself never needs
/// `serde`.
fn stored_shape(mismatch: Mismatch) -> (&'static str, &'static str, serde_json::Value) {
    let severity = match mismatch.severity() {
        Severity::Critical => "critical",
        Severity::High => "high",
        Severity::Medium => "medium",
    };

    match mismatch {
        Mismatch::MissingFromLedger => ("missing_from_ledger", severity, json!({})),
        Mismatch::MissingFromProvider => ("missing_from_provider", severity, json!({})),
        Mismatch::AmountMismatch { ledger, provider } => (
            "amount_mismatch",
            severity,
            json!({
                "ledger_amount": ledger.amount().to_string(),
                "ledger_currency": ledger.currency().code(),
                "provider_amount": provider.amount().to_string(),
                "provider_currency": provider.currency().code(),
            }),
        ),
        Mismatch::StuckPending => ("stuck_pending", severity, json!({})),
        Mismatch::StatusMismatch { ledger, provider } => (
            "status_mismatch",
            severity,
            json!({
                "ledger_status": ledger.as_str(),
                "provider_status": format!("{provider:?}"),
            }),
        ),
    }
}

/// Postgres-backed [`ReconciliationIssueRepository`].
pub struct PgReconciliationIssueRepository {
    pool: PgPool,
}

impl PgReconciliationIssueRepository {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl ReconciliationIssueRepository for PgReconciliationIssueRepository {
    async fn record(&self, issue: &ReconciliationIssue) -> Result<(), DomainError> {
        let (kind, severity, details) = stored_shape(issue.mismatch());
        let provider = match issue.provider() {
            PaymentProvider::Paystack => "paystack",
            PaymentProvider::Monnify => "monnify",
            PaymentProvider::Stellar => "stellar",
        };
        // Bound as text and cast in SQL, the same way `outbox`'s `payload`
        // column is written — avoids taking on sqlx's `json` feature for one
        // column.
        let details = details.to_string();

        sqlx::query!(
            r#"
            INSERT INTO reconciliation_issues
                (id, provider, provider_reference, ledger_transaction_id, kind,
                 severity, details, detected_at)
            VALUES ($1, $2, $3, $4, $5, $6, $7::text::jsonb, $8)
            "#,
            issue.id().as_uuid(),
            provider,
            issue.provider_reference(),
            issue.ledger_transaction_id().map(|id| id.as_uuid()),
            kind,
            severity,
            details,
            issue.detected_at(),
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }
}
