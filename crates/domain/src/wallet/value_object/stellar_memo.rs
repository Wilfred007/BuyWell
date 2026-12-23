//! [`StellarMemo`]: the note attached to a Stellar transaction.

use crate::error::DomainError;

/// A transaction memo, as Stellar defines them.
///
/// Only [`Id`](StellarMemo::Id) can attribute a deposit: it is the one type the
/// funding intent allocates and the payer is told to send. The others exist so a
/// payment carrying one is **recorded faithfully** rather than dropped — a
/// deposit with a text memo is real money that somebody will ask about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StellarMemo {
    /// No memo.
    None,
    /// `MEMO_ID`: an unsigned 64-bit number.
    Id(u64),
    /// `MEMO_TEXT`: up to 28 bytes of text.
    Text(String),
    /// `MEMO_HASH`: a 32-byte hash, hex-encoded.
    Hash(String),
    /// `MEMO_RETURN`: a 32-byte refund hash, hex-encoded.
    Return(String),
}

impl StellarMemo {
    /// Build a memo from Horizon's two fields: `memo_type` and `memo`.
    ///
    /// # Errors
    ///
    /// [`DomainError::InvalidStellarMemo`] for an unknown type, a missing value
    /// where one is required, or an `id` that is not an unsigned 64-bit integer.
    pub fn from_horizon(memo_type: &str, memo: Option<&str>) -> Result<Self, DomainError> {
        match (memo_type, memo) {
            ("none", _) => Ok(Self::None),
            ("id", Some(value)) => value
                .parse::<u64>()
                .map(Self::Id)
                .map_err(|_| DomainError::InvalidStellarMemo),
            ("text", Some(value)) => Ok(Self::Text(value.to_string())),
            ("hash", Some(value)) => Ok(Self::Hash(value.to_string())),
            ("return", Some(value)) => Ok(Self::Return(value.to_string())),
            _ => Err(DomainError::InvalidStellarMemo),
        }
    }

    /// The type label stored in `stellar_observed_payments.memo_type`.
    pub const fn memo_type(&self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Id(_) => "id",
            Self::Text(_) => "text",
            Self::Hash(_) => "hash",
            Self::Return(_) => "return",
        }
    }

    /// The memo's value as text, for storage. `None` for [`StellarMemo::None`].
    pub fn value(&self) -> Option<String> {
        match self {
            Self::None => None,
            Self::Id(n) => Some(n.to_string()),
            Self::Text(s) | Self::Hash(s) | Self::Return(s) => Some(s.clone()),
        }
    }

    /// The number a funding intent would have been allocated, if this memo could
    /// be one.
    ///
    /// `funding_intents.stellar_memo` is a signed `BIGINT` constrained to be
    /// positive, so an id of zero or above `i64::MAX` cannot match any intent —
    /// and must not be passed to a lookup that would overflow or wrap.
    pub fn intent_memo(&self) -> Option<i64> {
        match self {
            Self::Id(n) => i64::try_from(*n).ok().filter(|n| *n > 0),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn horizons_memo_types_are_all_understood() {
        assert_eq!(
            StellarMemo::from_horizon("none", None).unwrap(),
            StellarMemo::None
        );
        assert_eq!(
            StellarMemo::from_horizon("id", Some("42")).unwrap(),
            StellarMemo::Id(42)
        );
        assert_eq!(
            StellarMemo::from_horizon("text", Some("hi")).unwrap(),
            StellarMemo::Text("hi".into())
        );
        assert_eq!(
            StellarMemo::from_horizon("hash", Some("ab"))
                .unwrap()
                .memo_type(),
            "hash"
        );
        assert_eq!(
            StellarMemo::from_horizon("return", Some("ab"))
                .unwrap()
                .memo_type(),
            "return"
        );
    }

    #[test]
    fn a_malformed_memo_is_an_error_not_a_silent_none() {
        assert!(StellarMemo::from_horizon("id", Some("abc")).is_err());
        assert!(StellarMemo::from_horizon("id", Some("-1")).is_err());
        assert!(StellarMemo::from_horizon("id", None).is_err());
        assert!(StellarMemo::from_horizon("banana", Some("x")).is_err());
        // u64::MAX + 1
        assert!(StellarMemo::from_horizon("id", Some("18446744073709551616")).is_err());
    }

    #[test]
    fn only_an_id_in_the_intent_range_can_name_an_intent() {
        assert_eq!(StellarMemo::Id(42).intent_memo(), Some(42));
        assert_eq!(
            StellarMemo::Id(i64::MAX as u64).intent_memo(),
            Some(i64::MAX)
        );
        assert_eq!(StellarMemo::Id(0).intent_memo(), None);
        assert_eq!(StellarMemo::Id(i64::MAX as u64 + 1).intent_memo(), None);
        assert_eq!(StellarMemo::Id(u64::MAX).intent_memo(), None);
        assert_eq!(StellarMemo::Text("42".into()).intent_memo(), None);
        assert_eq!(StellarMemo::None.intent_memo(), None);
    }

    #[test]
    fn storage_form_matches_the_columns() {
        assert_eq!(StellarMemo::None.value(), None);
        assert_eq!(StellarMemo::Id(7).value().as_deref(), Some("7"));
        assert_eq!(StellarMemo::Id(7).memo_type(), "id");
    }
}
