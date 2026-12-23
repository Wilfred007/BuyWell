//! The [`FundingIntentRepository`] port: what a user asked to pay, before they
//! paid it.

use async_trait::async_trait;

use crate::error::DomainError;
use crate::wallet::entity::FundingIntent;

/// Persistence for funding intents.
///
/// Deliberately outside the wallet unit of work. An intent is written long
/// before any money exists and read by a webhook that may arrive minutes later,
/// so the two never share a transaction — and the credit that follows is made
/// exactly-once by its derived idempotency key, not by holding this row.
#[async_trait]
pub trait FundingIntentRepository: Send + Sync {
    /// Record a new intent.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`], including the unique violation if the reference
    /// is already taken.
    async fn create(&self, intent: &FundingIntent) -> Result<(), DomainError>;

    /// Find the intent a provider's reference belongs to.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`].
    async fn find_by_reference(
        &self,
        reference: &str,
    ) -> Result<Option<FundingIntent>, DomainError>;

    /// Persist an intent's changed status.
    ///
    /// Implementations must only move an intent **out of pending**, so two
    /// concurrent deliveries cannot both believe they fulfilled it.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`], or [`DomainError::InvalidStatusTransition`] if
    /// the row was no longer pending.
    async fn save(&self, intent: &FundingIntent) -> Result<(), DomainError>;
}
