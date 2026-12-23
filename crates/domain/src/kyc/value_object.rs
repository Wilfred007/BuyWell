//! Closed value sets used by the KYC context.

use super::BvnIdentity;

/// Lifecycle state persisted for a KYC verification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KycStatus {
    /// A verification has been created but not completed.
    Pending,
    /// The provider confirmed the identifier.
    Verified,
    /// The provider rejected the identifier.
    Failed,
}

impl KycStatus {
    /// Stable lowercase representation stored in Postgres.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Verified => "verified",
            Self::Failed => "failed",
        }
    }

    /// Parse the stable Postgres representation.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "pending" => Some(Self::Pending),
            "verified" => Some(Self::Verified),
            "failed" => Some(Self::Failed),
            _ => None,
        }
    }
}

/// A provider's semantic response to a well-formed BVN lookup.
#[derive(Clone, PartialEq, Eq)]
pub enum BvnVerificationOutcome {
    /// Paystack confirmed the BVN and returned its registered identity.
    Verified(BvnIdentity),
    /// Paystack processed but rejected the BVN.
    Rejected,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_round_trips_through_stable_text() {
        for status in [KycStatus::Pending, KycStatus::Verified, KycStatus::Failed] {
            assert_eq!(KycStatus::parse(status.as_str()), Some(status));
        }
        assert_eq!(KycStatus::parse("unknown"), None);
    }
}
