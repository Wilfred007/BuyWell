use crate::errors::AppError;
use chrono::{Duration, Utc};
use serde::Deserialize;
use sqlx::PgPool;
use tracing::{error, info, warn};

/// Simplified representation of a Paystack transaction used for reconciliation.

/// In production you should align this with the actual Paystack API response
/// shape for the endpoint you are using (e.g. transaction list).
#[derive(Debug, Deserialize)]
pub struct PaystackTransaction {
    pub reference: String,
    pub amount: f64,
    pub status: String,
    pub paid_at: Option<chrono::DateTime<Utc>>,
    pub channel: Option<String>,
}

/// Service responsible for reconciling Paystack transactions with the local ledger.
pub struct PaystackReconciliationService {
    pool: PgPool,
}

impl PaystackReconciliationService {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Reconcile Paystack transactions for the last `days_back` days.
    ///
    /// Note: This implementation assumes an external caller/job is responsible
    /// for actually fetching Paystack data and passing it in. This avoids
    /// hard-coding HTTP client and secrets usage in this module and keeps it
    /// testable in environments without network access.
    pub async fn reconcile_transactions(
        &self,
        external_transactions: Vec<PaystackTransaction>,
        days_back: i64,
    ) -> Result<u64, AppError> {
        let since = Utc::now() - Duration::days(days_back);
        info!(
            "Starting Paystack reconciliation job for last {} days (since {}) with {} external records",
            days_back,
            since,
            external_transactions.len()
        );

        let mut issues_created: u64 = 0;

        for tx in external_transactions {
            // Only reconcile successful transactions
            if tx.status.to_lowercase() != "success" {
                continue;
            }

            if tx.reference.is_empty() {
                warn!("Skipping Paystack transaction without reference");
                continue;
            }

            let local_row = sqlx::query!(
                r#"
                SELECT 
                    reference,
                    amount,
                    status,
                    created_at
                FROM wallet_transactions
                WHERE reference = $1
                ORDER BY created_at DESC
                LIMIT 1
                "#,
                tx.reference
            )
            .fetch_optional(&self.pool)
            .await?;

            if let Some(local) = local_row {
                // Compare amounts (allow a small tolerance)
                let local_amount: f64 = local.amount;
                let external_amount_naira = tx.amount / 100.0; // Paystack sends kobo
                let diff = (local_amount - external_amount_naira).abs();

                if diff > 0.01 {
                    // Amount mismatch
                    self.record_issue(
                        Some(&tx.reference),
                        local.reference.as_deref(),
                        "amount_mismatch",
                        serde_json::json!({
                            "external_amount_naira": external_amount_naira,
                            "local_amount": local_amount,
                            "difference": diff
                        }),
                    )
                    .await?;
                    issues_created += 1;
                    continue;
                }

                // Status mismatch
                if local.status.to_lowercase() != "success" {
                    self.record_issue(
                        Some(&tx.reference),
                        local.reference.as_deref(),
                        "status_mismatch",
                        serde_json::json!({
                            "local_status": local.status,
                            "external_status": tx.status
                        }),
                    )
                    .await?;
                    issues_created += 1;
                }
            } else {
                // Missing local ledger entry
                self.record_issue(
                    Some(&tx.reference),
                    None,
                    "missing_local",
                    serde_json::json!({
                        "external_amount_kobo": tx.amount,
                        "external_status": tx.status,
                        "paid_at": tx.paid_at,
                        "channel": tx.channel
                    }),
                )
                .await?;
                issues_created += 1;
            }
        }

        info!(
            "Paystack reconciliation job completed. Issues created: {}",
            issues_created
        );
        Ok(issues_created)
    }

    async fn record_issue(
        &self,
        paystack_reference: Option<&str>,
        local_reference: Option<&str>,
        kind: &str,
        details: serde_json::Value,
    ) -> Result<(), AppError> {
        if let Err(e) = sqlx::query!(
            r#"
            INSERT INTO reconciliation_issues (
                paystack_reference,
                local_reference,
                kind,
                details
            )
            VALUES ($1, $2, $3, $4)
            "#,
            paystack_reference,
            local_reference,
            kind,
            details
        )
        .execute(&self.pool)
        .await
        {
            error!(
                "Failed to insert reconciliation issue for reference {:?} (kind={}): {}",
                paystack_reference, kind, e
            );
        }

        Ok(())
    }
}
