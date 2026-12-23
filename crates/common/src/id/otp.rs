//! The [`OtpChallengeId`] newtype.

use crate::id::macros::newtype_id;

newtype_id! {
    /// Unique identifier for a one-time-password challenge (a single
    /// request-otp/verify-otp attempt). Distinct from [`UserId`](crate::UserId):
    /// a challenge is short-lived and belongs to a phone number, not yet a user.
    OtpChallengeId
}
