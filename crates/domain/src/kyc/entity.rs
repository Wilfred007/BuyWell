//! KYC verification records and provider-confirmed BVN identity data.

use chrono::{DateTime, Utc};
use kudicall_common::UserId;
use uuid::Uuid;

use super::KycStatus;

/// Identity attributes returned by Paystack after a successful BVN check.
///
/// The raw BVN is deliberately absent: callers already supplied it, and
/// retaining another plaintext copy would increase the impact of a data leak.
#[derive(Clone, PartialEq, Eq)]
pub struct BvnIdentity {
    /// Given name registered against the BVN.
    pub first_name: String,
    /// Optional middle name registered against the BVN.
    pub middle_name: Option<String>,
    /// Family name registered against the BVN.
    pub last_name: String,
    /// Provider-supplied date of birth.
    pub date_of_birth: String,
    /// Provider-supplied mobile number.
    pub mobile: String,
    /// Provider-supplied formatted date of birth.
    pub formatted_date_of_birth: String,
    /// Provider-supplied blacklist indicator.
    pub is_blacklisted: String,
}

/// The latest BVN verification record for one user.
#[derive(Clone, PartialEq, Eq)]
pub struct KycVerification {
    /// Stable record identifier.
    pub id: Uuid,
    /// User whose identity was checked.
    pub user_id: UserId,
    /// Audit-only, per-attempt salted hash; never used to compare identities.
    pub identifier_hash: Option<String>,
    /// Current verification state.
    pub status: KycStatus,
    /// Confirmed attributes, present only after successful verification.
    pub identity: Option<BvnIdentity>,
    /// When verification succeeded.
    pub verified_at: Option<DateTime<Utc>>,
    /// When this record was first created.
    pub created_at: DateTime<Utc>,
    /// When the latest attempt completed.
    pub updated_at: DateTime<Utc>,
}
