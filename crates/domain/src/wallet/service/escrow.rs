//! Domain service: build the escrow purchase and release transactions.
//!
//! Escrow is not a special case in this ledger — it is an account. A purchase
//! moves the buyer's money into it; a release moves that money on to the seller.
//! Because both are ordinary balanced transactions, a fee needs no second,
//! unreconciled write (which is what the single-balance-column model forced).
//!
//! # Fees are amounts here, never rates
//!
//! `build_purchase` takes the fee as a `Money` the caller already computed. The
//! rate — flat, tiered, per-vendor — is a commercial rule that belongs to the
//! use case and its configuration. Baking one in here would put an unratified
//! business number in the layer that is hardest to change, and would make the
//! rounding boundary invisible.

use kudicall_common::Money;

use crate::error::DomainError;
use crate::wallet::entity::{LedgerAccount, LedgerEntry, LedgerTransactionDraft};
use crate::wallet::value_object::{InitiatedVia, LedgerAccountKind, LedgerTransactionKind};

/// Build a purchase: the buyer pays `gross`, the platform keeps `fee`, and the
/// remainder is held in escrow until delivery.
///
/// ```text
/// debit  buyer_wallet     gross
/// credit escrow           gross − fee
/// credit platform_revenue fee
/// ```
///
/// A zero fee yields two legs rather than a zero-amount third: an entry that
/// moves nothing is noise in the journal, and every leg here is strictly
/// positive. A fee equal to `gross` likewise yields two legs, with nothing held
/// in escrow — unusual, but it balances, and whether such a fee is *sensible* is
/// the caller's rule to enforce, not this service's to guess.
///
/// # Errors
///
/// - [`DomainError::UnexpectedAccountKind`] if `escrow` is not an escrow account
///   or `revenue` is not the platform revenue account. Crediting the wrong kind
///   would balance perfectly and be wrong, which is the hardest sort of wrong to
///   find later.
/// - [`DomainError::FeeExceedsGross`] if `fee` is larger than `gross`.
/// - [`DomainError::NonPositiveEntryAmount`] if `gross` is not strictly positive
///   or `fee` is negative.
/// - [`DomainError::InactiveAccount`] / [`DomainError::AccountCurrencyMismatch`]
///   from any leg.
pub fn build_purchase(
    buyer: &LedgerAccount,
    escrow: &LedgerAccount,
    revenue: &LedgerAccount,
    gross: Money,
    fee: Money,
    initiated_via: InitiatedVia,
) -> Result<LedgerTransactionDraft, DomainError> {
    if escrow.kind() != LedgerAccountKind::Escrow
        || revenue.kind() != LedgerAccountKind::PlatformRevenue
    {
        return Err(DomainError::UnexpectedAccountKind);
    }
    if fee.is_negative() {
        return Err(DomainError::NonPositiveEntryAmount);
    }
    let held = (gross - fee)?;
    if held.is_negative() {
        return Err(DomainError::FeeExceedsGross);
    }

    let mut draft = LedgerTransactionDraft::new(LedgerTransactionKind::Purchase, initiated_via)
        .entry(LedgerEntry::debit(buyer, gross)?)
        .description("purchase held in escrow");

    if !held.is_zero() {
        draft = draft.entry(LedgerEntry::credit(escrow, held)?);
    }
    if !fee.is_zero() {
        draft = draft.entry(LedgerEntry::credit(revenue, fee)?);
    }
    Ok(draft)
}

/// Build a release: escrow pays the seller on delivery.
///
/// ```text
/// debit  escrow        amount
/// credit seller_wallet amount
/// ```
///
/// Whether escrow actually holds `amount` is not checked here — that is a
/// balance, and this service performs no I/O. It is
/// [`non_negative`](crate::wallet::invariant::non_negative), which bars escrow
/// from going negative precisely so a release cannot pay out more than was
/// deposited.
///
/// # Errors
///
/// - [`DomainError::UnexpectedAccountKind`] if `escrow` is not an escrow account
///   or `seller` is not a user wallet.
/// - [`DomainError::NonPositiveEntryAmount`] if `amount` is not strictly
///   positive.
/// - [`DomainError::InactiveAccount`] / [`DomainError::AccountCurrencyMismatch`]
///   from either leg.
pub fn build_release(
    escrow: &LedgerAccount,
    seller: &LedgerAccount,
    amount: Money,
    initiated_via: InitiatedVia,
) -> Result<LedgerTransactionDraft, DomainError> {
    if escrow.kind() != LedgerAccountKind::Escrow || seller.kind() != LedgerAccountKind::UserWallet
    {
        return Err(DomainError::UnexpectedAccountKind);
    }
    Ok(
        LedgerTransactionDraft::new(LedgerTransactionKind::EscrowRelease, initiated_via)
            .entry(LedgerEntry::debit(escrow, amount)?)
            .entry(LedgerEntry::credit(seller, amount)?)
            .description("escrow released to seller"),
    )
}

/// Build a cancellation: undo an unreleased purchase in full, fee included.
///
/// ```text
/// debit  escrow           held     (gross − fee, mirrors what `build_purchase` credited)
/// debit  platform_revenue fee      (only if fee != 0 — mirrors the zero-fee two-leg rule)
/// credit buyer_wallet     gross    (held + fee)
/// ```
///
/// This is the commerce phase's owner-confirmed policy: cancelling an order
/// before delivery leaves the ledger as if the purchase never happened — the
/// platform fee reverses too, not just the escrowed remainder. Kind is
/// [`LedgerTransactionKind::Reversal`], the existing compensating-transaction
/// kind — no new kind was needed for this.
///
/// # Errors
///
/// - [`DomainError::UnexpectedAccountKind`] if `escrow` is not an escrow
///   account, `revenue` is not the platform revenue account, or `buyer` is
///   not a user wallet.
/// - [`DomainError::NonPositiveEntryAmount`] if `held` is not strictly
///   positive or `fee` is negative — same shape as `build_purchase`'s checks,
///   since this is that transaction's mirror image.
/// - [`DomainError::InactiveAccount`] / [`DomainError::AccountCurrencyMismatch`]
///   from any leg.
pub fn build_cancellation(
    escrow: &LedgerAccount,
    revenue: &LedgerAccount,
    buyer: &LedgerAccount,
    held: Money,
    fee: Money,
    initiated_via: InitiatedVia,
) -> Result<LedgerTransactionDraft, DomainError> {
    if escrow.kind() != LedgerAccountKind::Escrow
        || revenue.kind() != LedgerAccountKind::PlatformRevenue
    {
        return Err(DomainError::UnexpectedAccountKind);
    }
    if fee.is_negative() {
        return Err(DomainError::NonPositiveEntryAmount);
    }
    let gross = (held + fee)?;

    let mut draft = LedgerTransactionDraft::new(LedgerTransactionKind::Reversal, initiated_via)
        .description("order cancelled before delivery: full refund");

    if !held.is_zero() {
        draft = draft.entry(LedgerEntry::debit(escrow, held)?);
    }
    if !fee.is_zero() {
        draft = draft.entry(LedgerEntry::debit(revenue, fee)?);
    }
    draft = draft.entry(LedgerEntry::credit(buyer, gross)?);
    Ok(draft)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wallet::value_object::EntryDirection;
    use chrono::{DateTime, Utc};
    use kudicall_common::{Currency, LedgerAccountId, LedgerTransactionId, UserId};
    use rust_decimal::{dec, Decimal};

    fn ngn(v: Decimal) -> Money {
        Money::new(v, Currency::Ngn).expect("test fixture within scale")
    }

    fn now() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-08-05T09:00:00Z")
            .expect("fixed test instant parses")
            .with_timezone(&Utc)
    }

    fn wallet() -> LedgerAccount {
        LedgerAccount::user_wallet(
            LedgerAccountId::generate(),
            UserId::generate(),
            Currency::Ngn,
        )
    }

    fn platform(kind: LedgerAccountKind) -> LedgerAccount {
        LedgerAccount::platform(LedgerAccountId::generate(), kind, Currency::Ngn).unwrap()
    }

    #[test]
    fn a_purchase_splits_gross_into_escrow_and_revenue() {
        let (buyer, escrow, revenue) = (
            wallet(),
            platform(LedgerAccountKind::Escrow),
            platform(LedgerAccountKind::PlatformRevenue),
        );
        let tx = build_purchase(
            &buyer,
            &escrow,
            &revenue,
            ngn(dec!(5000.00)),
            ngn(dec!(250.00)),
            InitiatedVia::Api,
        )
        .unwrap()
        .post(LedgerTransactionId::generate(), now())
        .unwrap();

        assert_eq!(tx.kind(), LedgerTransactionKind::Purchase);
        assert_eq!(tx.entries().len(), 3);
        assert_eq!(
            tx.raw_signed_effect_on(buyer.id()).unwrap(),
            ngn(dec!(5000.00))
        );
        assert_eq!(
            tx.raw_signed_effect_on(escrow.id()).unwrap(),
            ngn(dec!(-4750.00))
        );
        assert_eq!(
            tx.raw_signed_effect_on(revenue.id()).unwrap(),
            ngn(dec!(-250.00))
        );
        assert_eq!(tx.total_debits().unwrap(), tx.total_credits().unwrap());
    }

    #[test]
    fn a_zero_fee_purchase_has_two_legs_not_a_zero_amount_third() {
        let (buyer, escrow, revenue) = (
            wallet(),
            platform(LedgerAccountKind::Escrow),
            platform(LedgerAccountKind::PlatformRevenue),
        );
        let tx = build_purchase(
            &buyer,
            &escrow,
            &revenue,
            ngn(dec!(5000.00)),
            Money::zero(Currency::Ngn),
            InitiatedVia::Api,
        )
        .unwrap()
        .post(LedgerTransactionId::generate(), now())
        .unwrap();

        assert_eq!(tx.entries().len(), 2);
        assert_eq!(
            tx.raw_signed_effect_on(escrow.id()).unwrap(),
            ngn(dec!(-5000.00))
        );
    }

    #[test]
    fn a_fee_equal_to_gross_holds_nothing_in_escrow() {
        let (buyer, escrow, revenue) = (
            wallet(),
            platform(LedgerAccountKind::Escrow),
            platform(LedgerAccountKind::PlatformRevenue),
        );
        let tx = build_purchase(
            &buyer,
            &escrow,
            &revenue,
            ngn(dec!(100.00)),
            ngn(dec!(100.00)),
            InitiatedVia::Api,
        )
        .unwrap()
        .post(LedgerTransactionId::generate(), now())
        .unwrap();

        assert_eq!(tx.entries().len(), 2);
        assert_eq!(
            tx.raw_signed_effect_on(escrow.id()).unwrap(),
            Money::zero(Currency::Ngn)
        );
        assert_eq!(tx.total_debits().unwrap(), tx.total_credits().unwrap());
    }

    #[test]
    fn a_fee_larger_than_gross_is_refused() {
        let (buyer, escrow, revenue) = (
            wallet(),
            platform(LedgerAccountKind::Escrow),
            platform(LedgerAccountKind::PlatformRevenue),
        );
        assert_eq!(
            build_purchase(
                &buyer,
                &escrow,
                &revenue,
                ngn(dec!(100.00)),
                ngn(dec!(100.0001)),
                InitiatedVia::Api,
            )
            .unwrap_err(),
            DomainError::FeeExceedsGross
        );
    }

    #[test]
    fn a_negative_fee_is_refused() {
        // It would credit the buyer more than they paid.
        let (buyer, escrow, revenue) = (
            wallet(),
            platform(LedgerAccountKind::Escrow),
            platform(LedgerAccountKind::PlatformRevenue),
        );
        assert_eq!(
            build_purchase(
                &buyer,
                &escrow,
                &revenue,
                ngn(dec!(100.00)),
                ngn(dec!(-10.00)),
                InitiatedVia::Api,
            )
            .unwrap_err(),
            DomainError::NonPositiveEntryAmount
        );
    }

    #[test]
    fn escrow_and_revenue_legs_must_be_the_right_kind_of_account() {
        let buyer = wallet();
        let escrow = platform(LedgerAccountKind::Escrow);
        let revenue = platform(LedgerAccountKind::PlatformRevenue);
        let gross = ngn(dec!(100.00));
        let fee = ngn(dec!(10.00));

        // A user wallet standing in for escrow: balances perfectly, and is wrong.
        assert_eq!(
            build_purchase(&buyer, &wallet(), &revenue, gross, fee, InitiatedVia::Api).unwrap_err(),
            DomainError::UnexpectedAccountKind
        );
        // The settlement float standing in for revenue.
        assert_eq!(
            build_purchase(
                &buyer,
                &escrow,
                &platform(LedgerAccountKind::SettlementBank),
                gross,
                fee,
                InitiatedVia::Api,
            )
            .unwrap_err(),
            DomainError::UnexpectedAccountKind
        );
    }

    #[test]
    fn a_release_moves_escrow_to_the_seller() {
        let escrow = platform(LedgerAccountKind::Escrow);
        let seller = wallet();
        let tx = build_release(&escrow, &seller, ngn(dec!(4750.00)), InitiatedVia::Api)
            .unwrap()
            .post(LedgerTransactionId::generate(), now())
            .unwrap();

        assert_eq!(tx.kind(), LedgerTransactionKind::EscrowRelease);
        assert_eq!(tx.entries().len(), 2);
        assert_eq!(tx.entries()[0].direction(), EntryDirection::Debit);
        assert_eq!(tx.entries()[0].account_id(), escrow.id());
        assert_eq!(tx.entries()[1].direction(), EntryDirection::Credit);
        assert_eq!(tx.entries()[1].account_id(), seller.id());
        assert_eq!(tx.total_debits().unwrap(), tx.total_credits().unwrap());
    }

    #[test]
    fn a_release_must_come_from_escrow_and_go_to_a_user_wallet() {
        let escrow = platform(LedgerAccountKind::Escrow);
        let seller = wallet();
        let amount = ngn(dec!(10.00));

        assert_eq!(
            build_release(&wallet(), &seller, amount, InitiatedVia::Api).unwrap_err(),
            DomainError::UnexpectedAccountKind
        );
        assert_eq!(
            build_release(
                &escrow,
                &platform(LedgerAccountKind::PlatformRevenue),
                amount,
                InitiatedVia::Api,
            )
            .unwrap_err(),
            DomainError::UnexpectedAccountKind
        );
    }

    #[test]
    fn a_zero_release_is_refused() {
        let escrow = platform(LedgerAccountKind::Escrow);
        let seller = wallet();
        assert_eq!(
            build_release(
                &escrow,
                &seller,
                Money::zero(Currency::Ngn),
                InitiatedVia::Api
            )
            .unwrap_err(),
            DomainError::NonPositiveEntryAmount
        );
    }

    #[test]
    fn purchase_then_release_leaves_escrow_flat() {
        // The whole point of the escrow account: what goes in comes out.
        let (buyer, escrow, revenue, seller) = (
            wallet(),
            platform(LedgerAccountKind::Escrow),
            platform(LedgerAccountKind::PlatformRevenue),
            wallet(),
        );
        let purchase = build_purchase(
            &buyer,
            &escrow,
            &revenue,
            ngn(dec!(5000.00)),
            ngn(dec!(250.00)),
            InitiatedVia::Api,
        )
        .unwrap()
        .post(LedgerTransactionId::generate(), now())
        .unwrap();
        let release = build_release(&escrow, &seller, ngn(dec!(4750.00)), InitiatedVia::Api)
            .unwrap()
            .post(LedgerTransactionId::generate(), now())
            .unwrap();

        let net = (purchase.raw_signed_effect_on(escrow.id()).unwrap()
            + release.raw_signed_effect_on(escrow.id()).unwrap())
        .unwrap();
        assert_eq!(net, Money::zero(Currency::Ngn));
    }
}
