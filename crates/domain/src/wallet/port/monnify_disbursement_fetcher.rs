//! The [`MonnifyDisbursementFetcher`] port: what Monnify says happened to one
//! disbursement we dispatched, normalized (P9-02).
//!
//! Unlike [`PaystackTransactionFetcher`](crate::wallet::port::PaystackTransactionFetcher),
//! this fetches **by reference**, one disbursement at a time, rather than
//! listing everything since a timestamp. Monnify's list endpoint has no
//! verifiable response schema; its per-reference summary endpoint does. This
//! is sound specifically for disbursements — Monnify never initiates one we
//! did not dispatch, so the ledger's own view of what it sent is always the
//! complete set of references worth asking about.

use async_trait::async_trait;
use kudicall_common::Money;

use crate::error::DomainError;
use crate::wallet::service::reconciliation::ProviderStatus;

/// One disbursement as Monnify reports it, already normalized: `domain`
/// never sees Monnify's own `SUCCESS`/`PENDING`/`FAILED` vocabulary — the
/// infra adapter owns that mapping.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FetchedDisbursement {
    /// Normalized settlement state.
    pub status: ProviderStatus,
    /// What Monnify says it disbursed.
    pub amount: Money,
}

/// Fetches Monnify's own record of one disbursement, by the reference we
/// minted for it, for reconciliation against the ledger.
#[async_trait]
pub trait MonnifyDisbursementFetcher: Send + Sync {
    /// Monnify's record of the disbursement with this reference, if it has
    /// one.
    ///
    /// `None` means Monnify has never heard of this reference — since Monnify
    /// never originates a disbursement unprompted, that can only mean our own
    /// dispatch never reached them, not a provider-side transaction we have
    /// yet to learn about.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`] — an HTTP/parse failure at the provider
    /// boundary. As with
    /// [`PaystackTransactionFetcher::list_since`](crate::wallet::port::PaystackTransactionFetcher::list_since),
    /// the caller must not treat a failed fetch as `None`: a transport error
    /// is not proof Monnify has no record, only that this attempt could not
    /// find out.
    async fn fetch_by_reference(
        &self,
        reference: &str,
    ) -> Result<Option<FetchedDisbursement>, DomainError>;
}
