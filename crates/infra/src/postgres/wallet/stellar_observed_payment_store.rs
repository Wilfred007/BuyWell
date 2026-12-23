//! `PgStellarObservedPaymentStore`: the audit trail of everything seen on the
//! platform's Stellar account.

use async_trait::async_trait;
use kudicall_common::LedgerTransactionId;
use kudicall_domain::error::DomainError;
use kudicall_domain::wallet::entity::StellarObservedPayment;
use kudicall_domain::wallet::port::{
    ObservationClaim, ObservationStatus, RecordedObservation, StellarObservedPaymentStore,
};
use kudicall_domain::wallet::service::stellar_deposit::DepositDecision;
use kudicall_domain::wallet::value_object::StellarTxHash;
use sqlx::PgPool;
use uuid::Uuid;

use crate::postgres::map_sqlx;

/// Postgres-backed [`StellarObservedPaymentStore`].
pub struct PgStellarObservedPaymentStore {
    pool: PgPool,
}

impl PgStellarObservedPaymentStore {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

fn parse_status(raw: &str) -> Result<ObservationStatus, DomainError> {
    match raw {
        "credited" => Ok(ObservationStatus::Credited),
        "pending_review" => Ok(ObservationStatus::PendingReview),
        "unmatched" => Ok(ObservationStatus::Unmatched),
        "rejected" => Ok(ObservationStatus::Rejected),
        other => Err(DomainError::Storage(format!(
            "unknown stellar observation status `{other}`"
        ))),
    }
}

/// The funding intent a decision concerns, if it concerned one.
fn funding_reference(decision: &DepositDecision) -> Option<&str> {
    match decision {
        DepositDecision::Credit(credit) => Some(&credit.funding_reference),
        DepositDecision::PendingReview {
            funding_reference, ..
        } => Some(funding_reference),
        DepositDecision::Unmatched { .. } | DepositDecision::Rejected { .. } => None,
    }
}

#[async_trait]
impl StellarObservedPaymentStore for PgStellarObservedPaymentStore {
    async fn find(
        &self,
        tx_hash: &StellarTxHash,
        op_index: u32,
    ) -> Result<Option<RecordedObservation>, DomainError> {
        let row = sqlx::query!(
            r#"
            SELECT status, ledger_transaction_id
            FROM stellar_observed_payments
            WHERE tx_hash = $1 AND op_index = $2
            "#,
            tx_hash.as_str(),
            i32::try_from(op_index).map_err(|_| DomainError::InvalidStellarPayment)?,
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?;

        row.map(|row| {
            Ok(RecordedObservation {
                status: parse_status(&row.status)?,
                ledger_transaction_id: row
                    .ledger_transaction_id
                    .map(LedgerTransactionId::from_uuid),
            })
        })
        .transpose()
    }

    async fn record(
        &self,
        payment: &StellarObservedPayment,
        decision: &DepositDecision,
        ledger_transaction_id: Option<LedgerTransactionId>,
    ) -> Result<ObservationClaim, DomainError> {
        let inserted = sqlx::query!(
            r#"
            INSERT INTO stellar_observed_payments
                (id, tx_hash, op_index, paging_token, source_account, destination_account,
                 asset_code, asset_issuer, amount, memo_type, memo, ledger_closed_at,
                 status, reason, funding_reference, ledger_transaction_id)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16)
            ON CONFLICT (tx_hash, op_index) DO NOTHING
            "#,
            Uuid::new_v4(),
            payment.tx_hash().as_str(),
            i32::try_from(payment.op_index()).map_err(|_| DomainError::InvalidStellarPayment)?,
            payment.paging_token(),
            payment.source().as_str(),
            payment.destination().as_str(),
            payment.asset().code(),
            payment.asset().issuer().map(|issuer| issuer.as_str()),
            payment.amount(),
            payment.memo().memo_type(),
            payment.memo().value(),
            payment.ledger_closed_at(),
            decision.status(),
            decision.reason(),
            funding_reference(decision),
            ledger_transaction_id.map(|id| id.as_uuid()),
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?;

        // `DO NOTHING` + rows_affected, not a SELECT first: two handlers racing on
        // the same payment cannot both see "new".
        Ok(if inserted.rows_affected() == 1 {
            ObservationClaim::New
        } else {
            ObservationClaim::AlreadyRecorded
        })
    }
}
