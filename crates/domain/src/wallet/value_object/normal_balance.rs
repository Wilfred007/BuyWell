//! The [`NormalBalance`] value object: the side an account increases on.

use std::fmt;

/// The side of the ledger an account's balance *increases* on.
///
/// This is the accounting concept, not a preference: an asset account (cash at
/// the payment gateway) grows when it is debited, while a liability account (a
/// user's wallet — money we owe them) grows when it is credited. Getting this
/// backwards inverts every balance the account will ever report, which is why it
/// is derived from
/// [`LedgerAccountKind`](crate::wallet::value_object::LedgerAccountKind) and
/// never stored independently of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NormalBalance {
    /// Increases on debit. Assets: gateway float, settlement bank.
    Debit,
    /// Increases on credit. Liabilities and income: user wallets, escrow,
    /// platform revenue.
    Credit,
}

impl NormalBalance {
    /// The lowercase wire form, matching the Postgres `normal_balance` enum.
    pub const fn as_str(self) -> &'static str {
        match self {
            NormalBalance::Debit => "debit",
            NormalBalance::Credit => "credit",
        }
    }
}

impl fmt::Display for NormalBalance {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_form_matches_the_postgres_enum_labels() {
        assert_eq!(NormalBalance::Debit.as_str(), "debit");
        assert_eq!(NormalBalance::Credit.as_str(), "credit");
    }

    #[test]
    fn display_is_the_wire_form() {
        assert_eq!(NormalBalance::Credit.to_string(), "credit");
    }
}
