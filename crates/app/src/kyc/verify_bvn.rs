//! [`VerifyBvn`]: validate and verify one user's BVN.

use std::sync::Arc;

use kudicall_common::{Clock, UserId};
use kudicall_domain::kyc::{
    BvnVerificationOutcome, BvnVerifier, KycIdentifierHasher, KycRepository, KycStatus,
    KycVerification,
};
use uuid::Uuid;

use crate::error::UseCaseError;

/// Input to BVN verification.
pub struct VerifyBvnCommand {
    /// Authenticated user requesting verification.
    pub user_id: UserId,
    /// Eleven-digit bank verification number. Never log this field.
    pub bvn: String,
}

/// Successful BVN verification response.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VerifyBvnResult {
    /// Always true for a successful use-case return.
    pub verified: bool,
    /// Whether an existing verified record avoided another provider call.
    pub already_verified: bool,
}

/// Verifies a BVN and persists the latest outcome.
pub struct VerifyBvn {
    repository: Arc<dyn KycRepository>,
    verifier: Arc<dyn BvnVerifier>,
    hasher: Arc<dyn KycIdentifierHasher>,
    clock: Arc<dyn Clock>,
}

impl VerifyBvn {
    /// Build the workflow from its domain ports and clock.
    pub fn new(
        repository: Arc<dyn KycRepository>,
        verifier: Arc<dyn BvnVerifier>,
        hasher: Arc<dyn KycIdentifierHasher>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            repository,
            verifier,
            hasher,
            clock,
        }
    }

    /// Validate, resolve, hash, and store a BVN verification.
    ///
    /// # Transaction boundary
    ///
    /// Validation, the provider call, and Argon2 hashing happen outside any
    /// database transaction. The repository atomically upserts the verification
    /// and updates the user's audit hash only after those operations complete.
    ///
    /// # Errors
    ///
    /// - [`UseCaseError::InvalidBvn`] for anything other than eleven ASCII digits.
    /// - [`UseCaseError::BvnVerificationFailed`] when the provider rejects the BVN.
    /// - [`UseCaseError::Domain`] when a port cannot complete its operation.
    pub async fn execute(
        &self,
        command: VerifyBvnCommand,
    ) -> Result<VerifyBvnResult, UseCaseError> {
        if command.bvn.len() != 11 || !command.bvn.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(UseCaseError::InvalidBvn);
        }

        if self.repository.find_bvn_status(command.user_id).await? == Some(KycStatus::Verified) {
            return Ok(VerifyBvnResult {
                verified: true,
                already_verified: true,
            });
        }

        let now = self.clock.now();
        match self.verifier.verify(&command.bvn).await? {
            BvnVerificationOutcome::Verified(identity) => {
                let identifier_hash = self.hasher.hash(&command.bvn).await?;
                self.repository
                    .upsert_bvn(&KycVerification {
                        id: Uuid::new_v4(),
                        user_id: command.user_id,
                        identifier_hash: Some(identifier_hash),
                        status: KycStatus::Verified,
                        identity: Some(identity),
                        verified_at: Some(now),
                        created_at: now,
                        updated_at: now,
                    })
                    .await?;
                Ok(VerifyBvnResult {
                    verified: true,
                    already_verified: false,
                })
            }
            BvnVerificationOutcome::Rejected => {
                self.repository
                    .upsert_bvn(&KycVerification {
                        id: Uuid::new_v4(),
                        user_id: command.user_id,
                        identifier_hash: None,
                        status: KycStatus::Failed,
                        identity: None,
                        verified_at: None,
                        created_at: now,
                        updated_at: now,
                    })
                    .await?;
                Err(UseCaseError::BvnVerificationFailed)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use async_trait::async_trait;
    use chrono::{DateTime, Utc};
    use kudicall_common::TestClock;
    use kudicall_domain::{kyc::BvnIdentity, DomainError};

    use super::*;

    struct FakeRepository {
        status: Mutex<Option<KycStatus>>,
        saved: Mutex<Vec<KycVerification>>,
    }

    #[async_trait]
    impl KycRepository for FakeRepository {
        async fn find_bvn_status(
            &self,
            _user_id: UserId,
        ) -> Result<Option<KycStatus>, DomainError> {
            Ok(*self.status.lock().expect("test repository mutex"))
        }

        async fn upsert_bvn(&self, verification: &KycVerification) -> Result<(), DomainError> {
            *self.status.lock().expect("test repository mutex") = Some(verification.status);
            self.saved
                .lock()
                .expect("test repository mutex")
                .push(verification.clone());
            Ok(())
        }
    }

    struct FakeVerifier {
        outcome: BvnVerificationOutcome,
        calls: Mutex<usize>,
    }

    #[async_trait]
    impl BvnVerifier for FakeVerifier {
        async fn verify(&self, _bvn: &str) -> Result<BvnVerificationOutcome, DomainError> {
            *self.calls.lock().expect("test verifier mutex") += 1;
            Ok(self.outcome.clone())
        }
    }

    struct FakeHasher;

    #[async_trait]
    impl KycIdentifierHasher for FakeHasher {
        async fn hash(&self, _identifier: &str) -> Result<String, DomainError> {
            Ok("argon2-audit-hash".to_string())
        }
    }

    fn identity() -> BvnIdentity {
        BvnIdentity {
            first_name: "Ada".to_string(),
            middle_name: None,
            last_name: "Okafor".to_string(),
            date_of_birth: "1990-01-01".to_string(),
            mobile: "+2348012345678".to_string(),
            formatted_date_of_birth: "01-Jan-1990".to_string(),
            is_blacklisted: "NO".to_string(),
        }
    }

    fn build(
        status: Option<KycStatus>,
        outcome: BvnVerificationOutcome,
    ) -> (VerifyBvn, Arc<FakeRepository>, Arc<FakeVerifier>) {
        let repository = Arc::new(FakeRepository {
            status: Mutex::new(status),
            saved: Mutex::new(Vec::new()),
        });
        let verifier = Arc::new(FakeVerifier {
            outcome,
            calls: Mutex::new(0),
        });
        let now = DateTime::<Utc>::from_timestamp(1_700_000_000, 0).expect("valid test instant");
        let use_case = VerifyBvn::new(
            repository.clone(),
            verifier.clone(),
            Arc::new(FakeHasher),
            Arc::new(TestClock::new(now)),
        );
        (use_case, repository, verifier)
    }

    fn command(bvn: &str) -> VerifyBvnCommand {
        VerifyBvnCommand {
            user_id: UserId::generate(),
            bvn: bvn.to_string(),
        }
    }

    #[tokio::test]
    async fn rejects_malformed_bvn_before_any_provider_call() {
        for invalid in ["123", "1234567890x", "１２３４５６７８９０１"] {
            let (use_case, repository, verifier) =
                build(None, BvnVerificationOutcome::Verified(identity()));
            let result = use_case.execute(command(invalid)).await;
            assert!(matches!(result, Err(UseCaseError::InvalidBvn)));
            assert_eq!(*verifier.calls.lock().expect("test verifier mutex"), 0);
            assert!(repository
                .saved
                .lock()
                .expect("test repository mutex")
                .is_empty());
        }
    }

    #[tokio::test]
    async fn verified_status_short_circuits_idempotently() {
        let (use_case, repository, verifier) =
            build(Some(KycStatus::Verified), BvnVerificationOutcome::Rejected);
        let result = use_case
            .execute(command("12345678901"))
            .await
            .expect("already verified succeeds");
        assert!(result.verified);
        assert!(result.already_verified);
        assert_eq!(*verifier.calls.lock().expect("test verifier mutex"), 0);
        assert!(repository
            .saved
            .lock()
            .expect("test repository mutex")
            .is_empty());
    }

    #[tokio::test]
    async fn successful_verification_hashes_and_persists_identity() {
        let (use_case, repository, _verifier) =
            build(None, BvnVerificationOutcome::Verified(identity()));
        let result = use_case
            .execute(command("12345678901"))
            .await
            .expect("provider confirms BVN");
        assert!(result.verified);
        assert!(!result.already_verified);
        let saved = repository.saved.lock().expect("test repository mutex");
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].status, KycStatus::Verified);
        assert_eq!(
            saved[0].identifier_hash.as_deref(),
            Some("argon2-audit-hash")
        );
        assert!(saved[0].identity.is_some());
    }

    #[tokio::test]
    async fn provider_rejection_persists_failure_and_returns_expected_error() {
        let (use_case, repository, _verifier) = build(None, BvnVerificationOutcome::Rejected);
        let result = use_case.execute(command("12345678901")).await;
        assert!(matches!(result, Err(UseCaseError::BvnVerificationFailed)));
        let saved = repository.saved.lock().expect("test repository mutex");
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].status, KycStatus::Failed);
        assert!(saved[0].identifier_hash.is_none());
    }
}
