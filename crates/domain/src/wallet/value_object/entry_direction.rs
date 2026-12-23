//! The [`EntryDirection`] value object: which side a single entry posts to.

use std::fmt;

use crate::wallet::value_object::NormalBalance;

/// The side a [`LedgerEntry`](crate::wallet::entity::LedgerEntry) posts to.
///
/// Direction — not the sign of the amount — carries the sense of a movement in
/// double-entry bookkeeping. Entry amounts are always strictly positive; a
/// "negative debit" is not representable, and does not need to be, because it is
/// a credit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EntryDirection {
    /// Left side. Increases assets; decreases liabilities and income.
    Debit,
    /// Right side. Increases liabilities and income; decreases assets.
    Credit,
}

impl EntryDirection {
    /// The opposite side. This is the whole of a reversal: a compensating
    /// transaction is the original with every direction flipped.
    pub const fn flip(self) -> Self {
        match self {
            EntryDirection::Debit => EntryDirection::Credit,
            EntryDirection::Credit => EntryDirection::Debit,
        }
    }

    /// Whether posting to this side *increases* an account whose normal balance
    /// is `normal`. This single predicate is the whole balance-orientation rule:
    /// a matching side adds, an opposing side subtracts.
    pub const fn increases(self, normal: NormalBalance) -> bool {
        matches!(
            (self, normal),
            (EntryDirection::Debit, NormalBalance::Debit)
                | (EntryDirection::Credit, NormalBalance::Credit)
        )
    }

    /// The lowercase wire form, matching the Postgres `entry_direction` enum.
    pub const fn as_str(self) -> &'static str {
        match self {
            EntryDirection::Debit => "debit",
            EntryDirection::Credit => "credit",
        }
    }
}

impl fmt::Display for EntryDirection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flip_is_its_own_inverse() {
        assert_eq!(EntryDirection::Debit.flip(), EntryDirection::Credit);
        assert_eq!(EntryDirection::Credit.flip(), EntryDirection::Debit);
        assert_eq!(EntryDirection::Debit.flip().flip(), EntryDirection::Debit);
    }

    #[test]
    fn a_matching_side_increases_the_account() {
        // A user wallet is credit-normal: crediting it grows what we owe.
        assert!(EntryDirection::Credit.increases(NormalBalance::Credit));
        assert!(!EntryDirection::Debit.increases(NormalBalance::Credit));
        // The gateway float is debit-normal: debiting it grows the asset.
        assert!(EntryDirection::Debit.increases(NormalBalance::Debit));
        assert!(!EntryDirection::Credit.increases(NormalBalance::Debit));
    }

    #[test]
    fn wire_form_matches_the_postgres_enum_labels() {
        assert_eq!(EntryDirection::Debit.as_str(), "debit");
        assert_eq!(EntryDirection::Credit.as_str(), "credit");
    }
}
