//! [`CheckKycStatus`]: read the authenticated user's BVN verification state.

use std::sync::Arc;

use kudicall_common::UserId;
use kudicall_domain::kyc::{KycRepository, KycStatus};

use crate::error::UseCaseError;

/// Client-facing projection of the user's KYC state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KycStatusResult {
    /// Whether the latest BVN verification is confirmed.
    pub verified: bool,
}

/// Reads a user's current BVN verification status.
pub struct CheckKycStatus {
    repository: Arc<dyn KycRepository>,
}

impl CheckKycStatus {
    /// Build the use case over the KYC repository.
    pub fn new(repository: Arc<dyn KycRepository>) -> Self {
        Self { repository }
    }

    /// Return `verified = true` only for a persisted verified BVN.
    ///
    /// # Transaction boundary
    ///
    /// This is one read and opens no application-managed transaction.
    ///
    /// # Errors
    ///
    /// Returns [`UseCaseError::Domain`] when storage cannot be read.
    pub async fn execute(&self, user_id: UserId) -> Result<KycStatusResult, UseCaseError> {
        let status = self.repository.find_bvn_status(user_id).await?;
        Ok(KycStatusResult {
            verified: status == Some(KycStatus::Verified),
        })
    }
}

#[cfg(test)]
mod tests {
    use async_trait::async_trait;
    use kudicall_domain::{kyc::KycVerification, DomainError};

    use super::*;

    struct StatusRepository(Option<KycStatus>);

    #[async_trait]
    impl KycRepository for StatusRepository {
        async fn find_bvn_status(
            &self,
            _user_id: UserId,
        ) -> Result<Option<KycStatus>, DomainError> {
            Ok(self.0)
        }

        async fn upsert_bvn(&self, _verification: &KycVerification) -> Result<(), DomainError> {
            Ok(())
        }
    }

    #[tokio::test]
    async fn only_verified_status_reports_complete() {
        for (status, expected) in [
            (None, false),
            (Some(KycStatus::Pending), false),
            (Some(KycStatus::Failed), false),
            (Some(KycStatus::Verified), true),
        ] {
            let use_case = CheckKycStatus::new(Arc::new(StatusRepository(status)));
            let result = use_case
                .execute(UserId::generate())
                .await
                .expect("fake repository succeeds");
            assert_eq!(result.verified, expected);
        }
    }
}
