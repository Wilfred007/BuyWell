//! The [`OtpPurpose`] value object: what an OTP challenge is for. User
//! authentication and PIN reset. Stored
//! as text so the set grows without a schema change.

/// Why an OTP challenge was issued.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OtpPurpose {
    /// Passwordless user sign-in / registration.
    UserAuth,
    /// Proof of phone possession before choosing a new transaction PIN.
    PinReset,
}

impl OtpPurpose {
    /// The stable text form persisted in the `purpose` column.
    pub fn as_str(&self) -> &'static str {
        match self {
            OtpPurpose::UserAuth => "user_auth",
            OtpPurpose::PinReset => "pin_reset",
        }
    }

    /// Parse the persisted text form back into a purpose. Unknown text → `None`.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "user_auth" => Some(OtpPurpose::UserAuth),
            "pin_reset" => Some(OtpPurpose::PinReset),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_through_str() {
        assert_eq!(OtpPurpose::UserAuth.as_str(), "user_auth");
        assert_eq!(OtpPurpose::parse("user_auth"), Some(OtpPurpose::UserAuth));
        assert_eq!(OtpPurpose::PinReset.as_str(), "pin_reset");
        assert_eq!(OtpPurpose::parse("pin_reset"), Some(OtpPurpose::PinReset));
        assert_eq!(OtpPurpose::parse("nonsense"), None);
    }
}
