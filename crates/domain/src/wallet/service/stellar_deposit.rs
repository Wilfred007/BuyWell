//! Domain service: decide what to do with a payment seen on the platform's
//! Stellar account.
//!
//! Pure: no I/O, no clock, no storage. The caller reads the payment off the
//! network, looks up the funding intent its memo names, and hands both here. The
//! answer is a [`DepositDecision`] it then acts on — which keeps every rule about
//! *whether money may be credited* in one place that can be tested without a
//! network or a database.
//!
//! # The principle
//!
//! The memo only **finds** an intent. It never says how much, or in what asset:
//! those come from the operation itself, which the network signed. A memo is
//! text a stranger typed; the amount is not.
//!
//! # Rules, in the order they are applied
//!
//! Cheap, intent-independent refusals first, so a payment that can never be
//! credited is rejected without a lookup:
//!
//! 1. the transaction failed on the network → **rejected**
//! 2. it was not sent to the platform account → **rejected**
//! 3. it is not exactly USDC from the configured issuer → **rejected**
//! 4. it is under one ledger unit once narrowed to four places → **rejected**
//!
//! Then attribution:
//!
//! 5. no memo, or a memo that is not an id → **unmatched**
//! 6. an id that names no intent → **unmatched**
//!
//! Then the intent's own state:
//!
//! 7. already fulfilled → **credit** (an extra payment from the same person)
//! 8. abandoned → **pending review**
//! 9. closed after the intent expired → **pending review**
//! 10. intent is not in USD, or asked for a different amount → **pending review**
//! 11. otherwise → **credit**, and the intent is fulfilled.
//!
//! Anything held back is **recorded**, never dropped: the money is on-chain and
//! someone will ask where it went.

use kudicall_common::{Currency, Money, UserId};
use rust_decimal::Decimal;

use crate::wallet::entity::{FundingIntent, FundingIntentStatus, StellarObservedPayment};
use crate::wallet::value_object::StellarAddress;

/// The asset code of the one asset accepted.
pub const USDC_CODE: &str = "USDC";

/// The ledger holds four decimal places; Stellar carries seven.
const LEDGER_SCALE: u32 = 4;

/// What a deployment accepts: which account receives deposits, and whose USDC.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StellarDepositPolicy {
    platform_account: StellarAddress,
    usdc_issuer: StellarAddress,
}

impl StellarDepositPolicy {
    /// Build the policy from configuration.
    pub fn new(platform_account: StellarAddress, usdc_issuer: StellarAddress) -> Self {
        Self {
            platform_account,
            usdc_issuer,
        }
    }

    /// The account deposits are sent to.
    pub fn platform_account(&self) -> &StellarAddress {
        &self.platform_account
    }

    /// The only issuer whose `USDC` is accepted.
    pub fn usdc_issuer(&self) -> &StellarAddress {
        &self.usdc_issuer
    }
}

/// Why a payment is not a deposit we accept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RejectReason {
    /// The transaction failed on the network. No funds moved.
    FailedTransaction,
    /// Addressed to some other account — not ours to credit.
    WrongDestination,
    /// Not USDC from the configured issuer: lumens, another token, or a
    /// lookalike `USDC` from a different issuer.
    UnacceptedAsset,
    /// Less than one ledger unit (0.0001) once narrowed to four places.
    BelowMinimum,
}

/// Why a payment cannot be matched to a user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnmatchedReason {
    /// The transaction had no memo.
    NoMemo,
    /// A memo, but not an id — text, hash and return memos name no intent.
    UnusableMemoType,
    /// An id memo that no funding intent was allocated.
    UnknownMemo,
}

/// Why a payment that matched an intent is held for a person to look at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReviewReason {
    /// The intent was abandoned before the payment arrived.
    AbandonedIntent,
    /// The ledger closed after the intent's expiry.
    ExpiredIntent,
    /// The intent was not in USD, so a USDC payment is not what it asked for.
    IntentCurrencyMismatch,
    /// The user asked to pay one figure and sent another.
    AmountDiffersFromIntent {
        /// What the intent asked for.
        expected: Money,
        /// What arrived, narrowed to ledger scale.
        received: Money,
    },
}

/// A deposit cleared to credit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DepositCredit {
    /// The funding intent it belongs to.
    pub funding_reference: String,
    /// Whose wallet to credit.
    pub user_id: UserId,
    /// How much to credit: what arrived, **truncated** to four places, in USD.
    pub amount: Money,
    /// What was cut off by that truncation. Under 0.0001 USD, and still sitting in
    /// the platform account on-chain; recorded so the difference is known, not
    /// discovered during reconciliation.
    pub dust: Decimal,
    /// Whether this payment completes the intent. `false` for a further payment
    /// against an intent that was already fulfilled.
    pub fulfils_intent: bool,
}

/// What to do with an observed payment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DepositDecision {
    /// Credit the wallet.
    Credit(DepositCredit),
    /// Matched an intent, but a person should look before money moves.
    PendingReview {
        /// The intent it matched.
        funding_reference: String,
        /// Why it is held.
        reason: ReviewReason,
    },
    /// No intent could be found for it.
    Unmatched {
        /// Why not.
        reason: UnmatchedReason,
    },
    /// Not a deposit we accept at all.
    Rejected {
        /// Why not.
        reason: RejectReason,
    },
}

impl DepositDecision {
    /// The value stored in `stellar_observed_payments.status`.
    pub const fn status(&self) -> &'static str {
        match self {
            DepositDecision::Credit(_) => "credited",
            DepositDecision::PendingReview { .. } => "pending_review",
            DepositDecision::Unmatched { .. } => "unmatched",
            DepositDecision::Rejected { .. } => "rejected",
        }
    }

    /// The value stored in `stellar_observed_payments.reason`: `None` for a
    /// credit, otherwise words an operator can act on.
    pub fn reason(&self) -> Option<String> {
        Some(match self {
            DepositDecision::Credit(_) => return None,
            DepositDecision::Rejected { reason } => match reason {
                RejectReason::FailedTransaction => "the transaction failed on the network",
                RejectReason::WrongDestination => "not sent to the platform account",
                RejectReason::UnacceptedAsset => "not USDC from the configured issuer",
                RejectReason::BelowMinimum => "below the minimum of 0.0001 USDC",
            }
            .to_string(),
            DepositDecision::Unmatched { reason } => match reason {
                UnmatchedReason::NoMemo => "no memo, so no way to tell whose it is",
                UnmatchedReason::UnusableMemoType => "the memo is not an id memo",
                UnmatchedReason::UnknownMemo => "no funding intent for this memo",
            }
            .to_string(),
            DepositDecision::PendingReview { reason, .. } => match reason {
                ReviewReason::AbandonedIntent => {
                    "the funding intent was abandoned before this arrived".to_string()
                }
                ReviewReason::ExpiredIntent => {
                    "the funding intent had expired when this arrived".to_string()
                }
                ReviewReason::IntentCurrencyMismatch => {
                    "the funding intent was not in USD".to_string()
                }
                ReviewReason::AmountDiffersFromIntent { expected, received } => {
                    format!("the intent asked for {expected} but {received} arrived")
                }
            },
        })
    }
}

/// Decide what to do with `payment`.
///
/// `intent` is the funding intent whose `stellar_memo` equals the payment's
/// [`intent_memo`](crate::wallet::value_object::StellarMemo::intent_memo), or
/// `None` if there is none. **The caller owns that lookup**; this function trusts
/// that a given intent is the one the memo names.
///
/// Expiry is judged against the payment's
/// [`ledger_closed_at`](StellarObservedPayment::ledger_closed_at), not the
/// wall clock, so a payment made in time but noticed late is not a late payment.
pub fn decide(
    policy: &StellarDepositPolicy,
    payment: &StellarObservedPayment,
    intent: Option<&FundingIntent>,
) -> DepositDecision {
    // 1–4: refusals that need no intent.
    if !payment.successful() {
        return rejected(RejectReason::FailedTransaction);
    }
    if payment.destination() != policy.platform_account() {
        return rejected(RejectReason::WrongDestination);
    }
    if !payment.asset().is(USDC_CODE, policy.usdc_issuer()) {
        return rejected(RejectReason::UnacceptedAsset);
    }

    // Truncate, never round: crediting 0.00004 more than arrived would put the
    // ledger ahead of the chain. The cut-off remainder is reported as dust.
    let narrowed = payment.amount().trunc_with_scale(LEDGER_SCALE);
    if narrowed.is_zero() {
        return rejected(RejectReason::BelowMinimum);
    }
    let dust = payment.amount() - narrowed;
    let amount = match Money::new(narrowed, Currency::Usd) {
        Ok(money) => money,
        // Unreachable: `narrowed` was just cut to the permitted scale. Held for a
        // person rather than panicking inside a money path.
        Err(_) => return rejected(RejectReason::BelowMinimum),
    };

    // 5–6: attribution.
    use crate::wallet::value_object::StellarMemo;
    match payment.memo() {
        StellarMemo::None => return unmatched(UnmatchedReason::NoMemo),
        StellarMemo::Id(_) => {}
        _ => return unmatched(UnmatchedReason::UnusableMemoType),
    }
    let Some(intent) = intent else {
        return unmatched(UnmatchedReason::UnknownMemo);
    };

    let reference = intent.reference().to_string();
    let held = |reason| DepositDecision::PendingReview {
        funding_reference: reference.clone(),
        reason,
    };

    // 7–11: the intent's own state.
    match intent.status() {
        // Someone paying again with a memo they already used. The money is
        // theirs and the memo still names them; the figure they asked for was
        // already met, so there is nothing left to compare it to.
        FundingIntentStatus::Fulfilled => DepositDecision::Credit(DepositCredit {
            funding_reference: reference.clone(),
            user_id: intent.user_id(),
            amount,
            dust,
            fulfils_intent: false,
        }),
        FundingIntentStatus::Abandoned => held(ReviewReason::AbandonedIntent),
        FundingIntentStatus::Pending => {
            if intent.is_expired(payment.ledger_closed_at()) {
                return held(ReviewReason::ExpiredIntent);
            }
            if intent.amount().currency() != Currency::Usd {
                return held(ReviewReason::IntentCurrencyMismatch);
            }
            if intent.amount() != amount {
                return held(ReviewReason::AmountDiffersFromIntent {
                    expected: intent.amount(),
                    received: amount,
                });
            }
            DepositDecision::Credit(DepositCredit {
                funding_reference: reference.clone(),
                user_id: intent.user_id(),
                amount,
                dust,
                fulfils_intent: true,
            })
        }
    }
}

fn rejected(reason: RejectReason) -> DepositDecision {
    DepositDecision::Rejected { reason }
}

fn unmatched(reason: UnmatchedReason) -> DepositDecision {
    DepositDecision::Unmatched { reason }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wallet::value_object::{StellarAsset, StellarMemo, StellarTxHash};
    use chrono::{DateTime, Duration, Utc};
    use rust_decimal::dec;

    const PLATFORM: &str = "GAAZI4TCR3TY5OJHCTJC2A4QSY6CJWJH5IAJTGKIN2ER7LBNVKOCCWN7";
    const SENDER: &str = "GBRPYHIL2CI3FNQ4BXLFMNDLFJUNPU2HY3ZMFSHONUCEOASW7QC7OX2H";
    const ISSUER: &str = "GA5ZSEJYB37JRC5AVCIA5MOP4RHTM335X2KGX3IHOJAPP5RE34K4KZVN";
    const HASH: &str = "3389e9f0f1a65f19736cacf544c2e825313e8447f569233bb8db39aa607c8889";

    fn addr(s: &str) -> StellarAddress {
        StellarAddress::parse(s).unwrap()
    }

    fn policy() -> StellarDepositPolicy {
        StellarDepositPolicy::new(addr(PLATFORM), addr(ISSUER))
    }

    fn opened() -> DateTime<Utc> {
        DateTime::from_timestamp(1_786_000_000, 0).unwrap()
    }

    fn usdc() -> StellarAsset {
        StellarAsset::credit("USDC", addr(ISSUER)).unwrap()
    }

    /// A payment that `decide` should credit, to be bent one way per test.
    struct Pay {
        destination: &'static str,
        asset: StellarAsset,
        amount: Decimal,
        memo: StellarMemo,
        closed_at: DateTime<Utc>,
        successful: bool,
    }

    impl Default for Pay {
        fn default() -> Self {
            Self {
                destination: PLATFORM,
                asset: usdc(),
                amount: dec!(50),
                memo: StellarMemo::Id(42),
                closed_at: opened() + Duration::hours(1),
                successful: true,
            }
        }
    }

    impl Pay {
        fn build(self) -> StellarObservedPayment {
            StellarObservedPayment::new(
                StellarTxHash::parse(HASH).unwrap(),
                0,
                "1",
                addr(SENDER),
                addr(self.destination),
                self.asset,
                self.amount,
                self.memo,
                self.closed_at,
                self.successful,
            )
            .unwrap()
        }
    }

    fn usd(amount: Decimal) -> Money {
        Money::new(amount, Currency::Usd).unwrap()
    }

    fn intent_for(amount: Money) -> FundingIntent {
        FundingIntent::open(
            "kc_ref",
            UserId::generate(),
            amount,
            opened(),
            Duration::hours(24),
        )
        .unwrap()
    }

    fn pending_intent() -> FundingIntent {
        intent_for(usd(dec!(50)))
    }

    #[test]
    fn an_exact_payment_to_a_pending_intent_is_credited_and_fulfils_it() {
        let intent = pending_intent();
        let decision = decide(&policy(), &Pay::default().build(), Some(&intent));

        let DepositDecision::Credit(credit) = decision else {
            panic!("expected a credit, got {decision:?}");
        };
        assert_eq!(credit.amount, usd(dec!(50)));
        assert_eq!(credit.user_id, intent.user_id());
        assert_eq!(credit.funding_reference, "kc_ref");
        assert_eq!(credit.dust, Decimal::ZERO);
        assert!(credit.fulfils_intent);
    }

    #[test]
    fn a_figure_the_user_did_not_ask_for_is_never_silently_credited_as_the_intents() {
        // The intent asks for 500, the chain says 50. The decision must not
        // credit either figure on its own say-so: it holds, and names both.
        let intent = intent_for(usd(dec!(500)));
        let decision = decide(&policy(), &Pay::default().build(), Some(&intent));
        assert_eq!(
            decision,
            DepositDecision::PendingReview {
                funding_reference: "kc_ref".into(),
                reason: ReviewReason::AmountDiffersFromIntent {
                    expected: usd(dec!(500)),
                    received: usd(dec!(50)),
                },
            }
        );
    }

    #[test]
    fn a_failed_transaction_is_rejected() {
        let payment = Pay {
            successful: false,
            ..Pay::default()
        }
        .build();
        assert_eq!(
            decide(&policy(), &payment, Some(&pending_intent())),
            rejected(RejectReason::FailedTransaction)
        );
    }

    #[test]
    fn a_payment_to_another_account_is_rejected() {
        let payment = Pay {
            destination: SENDER,
            ..Pay::default()
        }
        .build();
        assert_eq!(
            decide(&policy(), &payment, Some(&pending_intent())),
            rejected(RejectReason::WrongDestination)
        );
    }

    #[test]
    fn lumens_are_rejected() {
        let payment = Pay {
            asset: StellarAsset::Native,
            ..Pay::default()
        }
        .build();
        assert_eq!(
            decide(&policy(), &payment, Some(&pending_intent())),
            rejected(RejectReason::UnacceptedAsset)
        );
    }

    #[test]
    fn a_lookalike_usdc_from_another_issuer_is_rejected() {
        let fake = StellarAsset::credit("USDC", addr(SENDER)).unwrap();
        let payment = Pay {
            asset: fake,
            ..Pay::default()
        }
        .build();
        assert_eq!(
            decide(&policy(), &payment, Some(&pending_intent())),
            rejected(RejectReason::UnacceptedAsset)
        );
    }

    #[test]
    fn another_token_from_the_right_issuer_is_rejected() {
        let other = StellarAsset::credit("EURC", addr(ISSUER)).unwrap();
        let payment = Pay {
            asset: other,
            ..Pay::default()
        }
        .build();
        assert_eq!(
            decide(&policy(), &payment, Some(&pending_intent())),
            rejected(RejectReason::UnacceptedAsset)
        );
    }

    #[test]
    fn a_rejection_does_not_depend_on_the_intent() {
        let payment = Pay {
            asset: StellarAsset::Native,
            ..Pay::default()
        }
        .build();
        assert_eq!(
            decide(&policy(), &payment, None),
            rejected(RejectReason::UnacceptedAsset)
        );
    }

    #[test]
    fn dust_below_one_ledger_unit_is_rejected() {
        let payment = Pay {
            amount: dec!(0.0000999),
            ..Pay::default()
        }
        .build();
        assert_eq!(
            decide(&policy(), &payment, None),
            rejected(RejectReason::BelowMinimum)
        );
    }

    #[test]
    fn seven_places_are_truncated_never_rounded_and_the_remainder_is_reported() {
        // 50.00009 rounds *up* to 50.0001 under half-up; truncation keeps the
        // ledger from getting ahead of the chain.
        let payment = Pay {
            amount: dec!(50.0000999),
            ..Pay::default()
        }
        .build();
        let decision = decide(&policy(), &payment, Some(&intent_for(usd(dec!(50)))));

        let DepositDecision::Credit(credit) = decision else {
            panic!("expected a credit, got {decision:?}");
        };
        assert_eq!(credit.amount, usd(dec!(50.0000)));
        assert_eq!(credit.dust, dec!(0.0000999));
    }

    #[test]
    fn no_memo_cannot_be_matched() {
        let payment = Pay {
            memo: StellarMemo::None,
            ..Pay::default()
        }
        .build();
        assert_eq!(
            decide(&policy(), &payment, None),
            unmatched(UnmatchedReason::NoMemo)
        );
    }

    #[test]
    fn a_text_memo_cannot_be_matched_even_if_it_looks_like_a_number() {
        let payment = Pay {
            memo: StellarMemo::Text("42".into()),
            ..Pay::default()
        }
        .build();
        assert_eq!(
            decide(&policy(), &payment, Some(&pending_intent())),
            unmatched(UnmatchedReason::UnusableMemoType)
        );
    }

    #[test]
    fn an_id_memo_with_no_intent_is_unmatched() {
        assert_eq!(
            decide(&policy(), &Pay::default().build(), None),
            unmatched(UnmatchedReason::UnknownMemo)
        );
    }

    #[test]
    fn a_payment_after_expiry_is_held_not_credited() {
        let payment = Pay {
            closed_at: opened() + Duration::hours(25),
            ..Pay::default()
        }
        .build();
        assert_eq!(
            decide(&policy(), &payment, Some(&pending_intent())),
            DepositDecision::PendingReview {
                funding_reference: "kc_ref".into(),
                reason: ReviewReason::ExpiredIntent,
            }
        );
    }

    #[test]
    fn expiry_is_judged_at_ledger_close_so_a_late_noticed_payment_is_on_time() {
        // Closed 23 hours in; the watcher noticing it a week later changes
        // nothing, because the clock is the network's, not ours.
        let payment = Pay {
            closed_at: opened() + Duration::hours(23),
            ..Pay::default()
        }
        .build();
        assert!(matches!(
            decide(&policy(), &payment, Some(&pending_intent())),
            DepositDecision::Credit(_)
        ));
    }

    #[test]
    fn a_wrong_amount_is_held_in_both_directions() {
        for sent in [dec!(48), dec!(52)] {
            let payment = Pay {
                amount: sent,
                ..Pay::default()
            }
            .build();
            let decision = decide(&policy(), &payment, Some(&pending_intent()));
            assert!(
                matches!(
                    decision,
                    DepositDecision::PendingReview {
                        reason: ReviewReason::AmountDiffersFromIntent { .. },
                        ..
                    }
                ),
                "{sent}: {decision:?}"
            );
        }
    }

    #[test]
    fn an_intent_in_naira_is_held_because_usdc_is_not_what_it_asked_for() {
        let naira = Money::new(dec!(50), Currency::Ngn).unwrap();
        assert_eq!(
            decide(&policy(), &Pay::default().build(), Some(&intent_for(naira))),
            DepositDecision::PendingReview {
                funding_reference: "kc_ref".into(),
                reason: ReviewReason::IntentCurrencyMismatch,
            }
        );
    }

    #[test]
    fn an_abandoned_intent_holds_the_payment() {
        let mut intent = pending_intent();
        intent.abandon().expect("a pending intent can be abandoned");
        assert_eq!(
            decide(&policy(), &Pay::default().build(), Some(&intent)),
            DepositDecision::PendingReview {
                funding_reference: "kc_ref".into(),
                reason: ReviewReason::AbandonedIntent,
            }
        );
    }

    #[test]
    fn a_second_payment_against_a_fulfilled_intent_is_credited_without_refulfilling() {
        let mut intent = pending_intent();
        intent
            .fulfil(opened())
            .expect("a pending intent can be fulfilled");

        // Any amount: the intent's figure was already met.
        let payment = Pay {
            amount: dec!(7.5),
            ..Pay::default()
        }
        .build();
        let DepositDecision::Credit(credit) = decide(&policy(), &payment, Some(&intent)) else {
            panic!("expected a credit");
        };
        assert_eq!(credit.amount, usd(dec!(7.5)));
        assert!(!credit.fulfils_intent);
    }

    #[test]
    fn the_stored_status_and_reason_satisfy_the_tables_constraints() {
        // `credited` carries no reason; everything else must (see
        // `stellar_observed_payments_non_credit_has_reason`).
        let credit = decide(&policy(), &Pay::default().build(), Some(&pending_intent()));
        assert_eq!((credit.status(), credit.reason()), ("credited", None));

        let others = [
            rejected(RejectReason::UnacceptedAsset),
            unmatched(UnmatchedReason::UnknownMemo),
            DepositDecision::PendingReview {
                funding_reference: "r".into(),
                reason: ReviewReason::ExpiredIntent,
            },
        ];
        for decision in others {
            assert!(decision.reason().is_some(), "{decision:?}");
        }
        assert_eq!(rejected(RejectReason::BelowMinimum).status(), "rejected");
        assert_eq!(unmatched(UnmatchedReason::NoMemo).status(), "unmatched");
    }
}
