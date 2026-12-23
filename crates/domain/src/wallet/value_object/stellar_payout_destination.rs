//! [`StellarPayoutDestination`]: where a Stellar withdrawal is going.

use crate::error::DomainError;
use crate::wallet::value_object::{StellarAddress, StellarMemo};

/// A Stellar account and the memo to send with the payment.
///
/// # Why a memo at all
///
/// Exchanges and custodial wallets share one Stellar address among all their
/// customers and tell them apart by memo. A withdrawal to such a destination
/// without its memo is a payment the recipient cannot attribute — money gone to
/// the exchange and not to the user. So the memo is part of the destination, not
/// an optional extra bolted on.
///
/// # Which memos are accepted
///
/// `none`, an id, or short text — the three a person can be asked to type. A
/// `hash` or `return` memo is something a program generates, never something a
/// user enters, so accepting one here could only be a mistake.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StellarPayoutDestination {
    address: StellarAddress,
    memo: StellarMemo,
}

impl StellarPayoutDestination {
    /// A text memo is limited to 28 bytes by the protocol.
    pub const MAX_TEXT_MEMO_BYTES: usize = 28;

    /// Build a destination.
    ///
    /// # Errors
    ///
    /// [`DomainError::InvalidPayoutDestination`] for a `hash` or `return` memo, or
    /// a text memo that is empty or longer than 28 bytes.
    pub fn new(address: StellarAddress, memo: StellarMemo) -> Result<Self, DomainError> {
        let memo_ok = match &memo {
            StellarMemo::None | StellarMemo::Id(_) => true,
            StellarMemo::Text(text) => !text.is_empty() && text.len() <= Self::MAX_TEXT_MEMO_BYTES,
            StellarMemo::Hash(_) | StellarMemo::Return(_) => false,
        };
        if memo_ok {
            Ok(Self { address, memo })
        } else {
            Err(DomainError::InvalidPayoutDestination)
        }
    }

    /// The account to pay.
    pub fn address(&self) -> &StellarAddress {
        &self.address
    }

    /// The memo to attach.
    pub fn memo(&self) -> &StellarMemo {
        &self.memo
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn address() -> StellarAddress {
        StellarAddress::parse("GBRPYHIL2CI3FNQ4BXLFMNDLFJUNPU2HY3ZMFSHONUCEOASW7QC7OX2H").unwrap()
    }

    #[test]
    fn none_id_and_short_text_memos_are_accepted() {
        for memo in [
            StellarMemo::None,
            StellarMemo::Id(0),
            StellarMemo::Id(u64::MAX),
            StellarMemo::Text("a".into()),
            StellarMemo::Text("x".repeat(28)),
        ] {
            assert!(
                StellarPayoutDestination::new(address(), memo.clone()).is_ok(),
                "{memo:?}"
            );
        }
    }

    #[test]
    fn a_memo_a_user_could_not_have_typed_is_refused() {
        for memo in [
            StellarMemo::Hash("ab".into()),
            StellarMemo::Return("ab".into()),
            StellarMemo::Text(String::new()),
            StellarMemo::Text("x".repeat(29)),
        ] {
            assert_eq!(
                StellarPayoutDestination::new(address(), memo.clone()),
                Err(DomainError::InvalidPayoutDestination),
                "{memo:?}"
            );
        }
    }

    #[test]
    fn the_text_limit_is_in_bytes_not_characters() {
        // Fourteen two-byte characters is 28 bytes; fifteen is 30.
        assert!(
            StellarPayoutDestination::new(address(), StellarMemo::Text("é".repeat(14))).is_ok()
        );
        assert!(
            StellarPayoutDestination::new(address(), StellarMemo::Text("é".repeat(15))).is_err()
        );
    }
}
