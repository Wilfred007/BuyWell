//! [`StellarAsset`]: what a Stellar payment moves.

use crate::error::DomainError;
use crate::wallet::value_object::StellarAddress;

/// An asset on Stellar.
///
/// # Why the issuer is part of the value
///
/// Anyone can issue a token named `USDC`. The code alone identifies nothing; it
/// is the (code, issuer) pair that names Circle's USDC rather than a lookalike.
/// A deposit check that compares the code and not the issuer credits whatever
/// the sender chose to mint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StellarAsset {
    /// Lumens, the network's native asset. Has no issuer.
    Native,
    /// An asset issued by an account.
    Credit {
        /// The asset code, 1 to 12 alphanumeric characters.
        code: String,
        /// The account that issued it.
        issuer: StellarAddress,
    },
}

impl StellarAsset {
    /// The label stored in `stellar_observed_payments.asset_code` for lumens.
    pub const NATIVE_CODE: &'static str = "native";

    /// An issued asset.
    ///
    /// # Errors
    ///
    /// [`DomainError::InvalidStellarAsset`] if the code is not 1 to 12 ASCII
    /// alphanumeric characters, or is the reserved word `native`.
    pub fn credit(code: &str, issuer: StellarAddress) -> Result<Self, DomainError> {
        let valid = (1..=12).contains(&code.len())
            && code.bytes().all(|b| b.is_ascii_alphanumeric())
            && code != Self::NATIVE_CODE;

        if valid {
            Ok(Self::Credit {
                code: code.to_string(),
                issuer,
            })
        } else {
            Err(DomainError::InvalidStellarAsset)
        }
    }

    /// The code as stored: the asset code, or `native` for lumens.
    pub fn code(&self) -> &str {
        match self {
            Self::Native => Self::NATIVE_CODE,
            Self::Credit { code, .. } => code,
        }
    }

    /// The issuer, absent for lumens.
    pub fn issuer(&self) -> Option<&StellarAddress> {
        match self {
            Self::Native => None,
            Self::Credit { issuer, .. } => Some(issuer),
        }
    }

    /// Whether this is exactly `code` issued by `issuer`.
    pub fn is(&self, code: &str, issuer: &StellarAddress) -> bool {
        matches!(
            self,
            Self::Credit { code: c, issuer: i } if c == code && i == issuer
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn issuer() -> StellarAddress {
        StellarAddress::parse("GA5ZSEJYB37JRC5AVCIA5MOP4RHTM335X2KGX3IHOJAPP5RE34K4KZVN").unwrap()
    }

    fn impostor() -> StellarAddress {
        StellarAddress::parse("GAAZI4TCR3TY5OJHCTJC2A4QSY6CJWJH5IAJTGKIN2ER7LBNVKOCCWN7").unwrap()
    }

    #[test]
    fn the_same_code_from_a_different_issuer_is_a_different_asset() {
        let real = StellarAsset::credit("USDC", issuer()).unwrap();
        let fake = StellarAsset::credit("USDC", impostor()).unwrap();
        assert!(real.is("USDC", &issuer()));
        assert!(!fake.is("USDC", &issuer()));
    }

    #[test]
    fn lumens_have_no_issuer_and_are_never_usdc() {
        assert_eq!(StellarAsset::Native.code(), "native");
        assert_eq!(StellarAsset::Native.issuer(), None);
        assert!(!StellarAsset::Native.is("USDC", &issuer()));
    }

    #[test]
    fn codes_are_one_to_twelve_alphanumerics_and_never_native() {
        assert!(StellarAsset::credit("", issuer()).is_err());
        assert!(StellarAsset::credit("ABCDEFGHIJKLM", issuer()).is_err());
        assert!(StellarAsset::credit("US-DC", issuer()).is_err());
        assert!(StellarAsset::credit("native", issuer()).is_err());
        assert!(StellarAsset::credit("ABCDEFGHIJKL", issuer()).is_ok());
    }
}
