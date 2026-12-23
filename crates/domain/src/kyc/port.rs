//! Ports required to verify and persist BVN KYC checks.

use kudicall_common::UserId;

use crate::DomainError;

use super::{BvnVerificationOutcome, KycStatus, KycVerification};

/// Resolves a raw BVN through an identity provider.
#[async_trait::async_trait]
pub trait BvnVerifier: Send + Sync {
    /// Return the provider's semantic outcome without retaining the raw BVN.
    async fn verify(&self, bvn: &str) -> Result<BvnVerificationOutcome, DomainError>;
}

/// Produces a per-attempt salted audit hash for a sensitive identifier.
#[async_trait::async_trait]
pub trait KycIdentifierHasher: Send + Sync {
    /// Hash an identifier without storing or logging its plaintext form.
    async fn hash(&self, identifier: &str) -> Result<String, DomainError>;
}

/// Persists the latest verification for each user and identifier type.
#[async_trait::async_trait]
pub trait KycRepository: Send + Sync {
    /// Return the user's current BVN verification status, if attempted.
    async fn find_bvn_status(&self, user_id: UserId) -> Result<Option<KycStatus>, DomainError>;

    /// Upsert the BVN record and atomically update the user's audit hash when
    /// the record is verified.
    async fn upsert_bvn(&self, verification: &KycVerification) -> Result<(), DomainError>;
}
