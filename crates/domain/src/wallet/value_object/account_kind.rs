//! The [`LedgerAccountKind`] value object: what an account *is*, and the two
//! rules that follow from it — which side it grows on, and whether it may go
//! negative.

use std::fmt;

use crate::wallet::value_object::NormalBalance;

/// The kind of a ledger account. Mirrors the Postgres `ledger_account_kind`
/// enum (architecture reference §4.3) one variant at a time.
///
/// Loyalty points are deliberately absent: points are a separate unit with a
/// conversion rate that is a business rule, not an engineering choice, and
/// [`Money`](kudicall_common::Money) cannot express them. They
/// arrive with the rewards phase, not before.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LedgerAccountKind {
    /// Liability: money we owe a specific user. One per user per currency.
    UserWallet,
    /// Liability: a buyer's money held pending order release.
    Escrow,
    /// Income: fees and commission the platform keeps.
    PlatformRevenue,
    /// Asset: funds in transit at Paystack/Monnify, not yet settled to us.
    PaymentGateway,
    /// Asset: our disbursement float at the settlement bank.
    SettlementBank,
}

impl LedgerAccountKind {
    /// The side this kind of account increases on.
    ///
    /// Liabilities and income are credit-normal; assets are debit-normal. This
    /// is derived, never stored beside the kind, so the two cannot disagree.
    pub const fn normal_balance(self) -> NormalBalance {
        match self {
            LedgerAccountKind::UserWallet
            | LedgerAccountKind::Escrow
            | LedgerAccountKind::PlatformRevenue => NormalBalance::Credit,
            LedgerAccountKind::PaymentGateway | LedgerAccountKind::SettlementBank => {
                NormalBalance::Debit
            }
        }
    }

    /// Whether this kind of account is permitted to hold a negative balance.
    ///
    /// `false` for [`UserWallet`](Self::UserWallet) — a user spending money they
    /// do not have is the failure this whole subsystem exists to prevent — and
    /// for [`Escrow`](Self::Escrow), where a negative balance means we released
    /// more than was ever deposited.
    ///
    /// `true` for the asset and income accounts: a gateway or settlement account
    /// legitimately goes negative while funds are in transit, and constraining
    /// them would reject correct transactions.
    pub const fn may_go_negative(self) -> bool {
        match self {
            LedgerAccountKind::UserWallet | LedgerAccountKind::Escrow => false,
            LedgerAccountKind::PlatformRevenue
            | LedgerAccountKind::PaymentGateway
            | LedgerAccountKind::SettlementBank => true,
        }
    }

    /// Whether an account of this kind belongs to a specific user, and so must
    /// carry an owner. Platform accounts must not.
    pub const fn is_user_owned(self) -> bool {
        matches!(self, LedgerAccountKind::UserWallet)
    }

    /// The lowercase wire form, matching the Postgres `ledger_account_kind`
    /// enum labels.
    pub const fn as_str(self) -> &'static str {
        match self {
            LedgerAccountKind::UserWallet => "user_wallet",
            LedgerAccountKind::Escrow => "escrow",
            LedgerAccountKind::PlatformRevenue => "platform_revenue",
            LedgerAccountKind::PaymentGateway => "payment_gateway",
            LedgerAccountKind::SettlementBank => "settlement_bank",
        }
    }
}

impl fmt::Display for LedgerAccountKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn liabilities_and_income_are_credit_normal() {
        assert_eq!(
            LedgerAccountKind::UserWallet.normal_balance(),
            NormalBalance::Credit
        );
        assert_eq!(
            LedgerAccountKind::Escrow.normal_balance(),
            NormalBalance::Credit
        );
        assert_eq!(
            LedgerAccountKind::PlatformRevenue.normal_balance(),
            NormalBalance::Credit
        );
    }

    #[test]
    fn assets_are_debit_normal() {
        assert_eq!(
            LedgerAccountKind::PaymentGateway.normal_balance(),
            NormalBalance::Debit
        );
        assert_eq!(
            LedgerAccountKind::SettlementBank.normal_balance(),
            NormalBalance::Debit
        );
    }

    #[test]
    fn only_user_wallets_and_escrow_are_barred_from_going_negative() {
        assert!(!LedgerAccountKind::UserWallet.may_go_negative());
        assert!(!LedgerAccountKind::Escrow.may_go_negative());
        assert!(LedgerAccountKind::PlatformRevenue.may_go_negative());
        assert!(LedgerAccountKind::PaymentGateway.may_go_negative());
        assert!(LedgerAccountKind::SettlementBank.may_go_negative());
    }

    #[test]
    fn only_a_user_wallet_has_an_owner() {
        assert!(LedgerAccountKind::UserWallet.is_user_owned());
        assert!(!LedgerAccountKind::Escrow.is_user_owned());
        assert!(!LedgerAccountKind::PlatformRevenue.is_user_owned());
        assert!(!LedgerAccountKind::PaymentGateway.is_user_owned());
        assert!(!LedgerAccountKind::SettlementBank.is_user_owned());
    }

    #[test]
    fn wire_form_matches_the_postgres_enum_labels() {
        assert_eq!(LedgerAccountKind::UserWallet.as_str(), "user_wallet");
        assert_eq!(LedgerAccountKind::Escrow.as_str(), "escrow");
        assert_eq!(
            LedgerAccountKind::PlatformRevenue.as_str(),
            "platform_revenue"
        );
        assert_eq!(
            LedgerAccountKind::PaymentGateway.as_str(),
            "payment_gateway"
        );
        assert_eq!(
            LedgerAccountKind::SettlementBank.as_str(),
            "settlement_bank"
        );
    }
}
