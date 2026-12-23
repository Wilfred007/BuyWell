//! `StartStellarFunding`: record what a user intends to deposit in USDC, and tell
//! them where to send it.

use std::sync::Arc;

use chrono::{DateTime, Utc};
use kudicall_common::{Clock, Currency, Money, UserId};
use kudicall_domain::error::DomainError;
use kudicall_domain::identity::UserRepository;
use kudicall_domain::wallet::entity::FundingIntent;
use kudicall_domain::wallet::port::{MemoClaim, StellarFundingIntents};
use kudicall_domain::wallet::service::stellar_deposit::{StellarDepositPolicy, USDC_CODE};
use kudicall_domain::wallet::value_object::StellarAddress;

use crate::error::UseCaseError;

/// How long a deposit against an intent is still expected. Same as Paystack's:
/// a payment after it is held for review, not refused.
const INTENT_VALIDITY_HOURS: i64 = 24;

/// How many memos to try before giving up.
///
/// Memos are drawn from a space of 2^63, so a collision is astronomically
/// unlikely and one retry is already absurdly generous. The bound exists so a
/// broken [`StellarMemoSource`] — one that returns the same number forever —
/// fails loudly instead of spinning.
const MAX_MEMO_ATTEMPTS: usize = 5;

/// A source of candidate memos.
///
/// A trait so tests can force a collision. In production it is
/// [`RandomMemoSource`].
pub trait StellarMemoSource: Send + Sync {
    /// A candidate memo, in `1..=i64::MAX`.
    fn next(&self) -> i64;
}

/// Random memos, from a v4 UUID's 122 random bits.
///
/// Random rather than sequential so one user's memo does not reveal how many
/// deposits exist or let someone guess a neighbour's. That is a nicety, not a
/// security boundary: a memo only **finds** an intent, and a payment sent
/// against someone else's memo credits *them*.
pub struct RandomMemoSource;

impl StellarMemoSource for RandomMemoSource {
    fn next(&self) -> i64 {
        // Drop the sign bit, then map 0 to 1: the column requires > 0.
        let bits = (uuid::Uuid::new_v4().as_u128() as u64) & (i64::MAX as u64);
        (bits as i64).max(1)
    }
}

/// A user's request to deposit USDC.
pub struct StartStellarFundingCommand {
    /// Who is depositing.
    pub user_id: UserId,
    /// How much they intend to send, in USD.
    pub amount: Money,
}

/// What the client shows the payer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StellarFundingInstruction {
    /// **Our** reference for this deposit.
    pub reference: String,
    /// The memo to attach. Without it the payment cannot be matched to anyone.
    pub memo: i64,
    /// The amount the intent was opened for.
    pub amount: Money,
    /// Where to send it.
    pub platform_account: StellarAddress,
    /// The asset code to send: `USDC`.
    pub asset_code: String,
    /// The issuer of the `USDC` to send. Sending another issuer's token credits
    /// nothing.
    pub asset_issuer: StellarAddress,
    /// After this a payment is held for review rather than credited.
    pub expires_at: DateTime<Utc>,
}

/// Open a funding intent against a fresh memo.
pub struct StartStellarFunding {
    intents: Arc<dyn StellarFundingIntents>,
    users: Arc<dyn UserRepository>,
    policy: StellarDepositPolicy,
    memos: Arc<dyn StellarMemoSource>,
    clock: Arc<dyn Clock>,
}

impl StartStellarFunding {
    /// Build the use case.
    pub fn new(
        intents: Arc<dyn StellarFundingIntents>,
        users: Arc<dyn UserRepository>,
        policy: StellarDepositPolicy,
        memos: Arc<dyn StellarMemoSource>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            intents,
            users,
            policy,
            memos,
            clock,
        }
    }

    /// Record the intent and return where and how to pay.
    ///
    /// # No provider call
    ///
    /// Unlike Paystack there is nothing to initiate: no checkout, no access code.
    /// The intent is the whole of the setup, so the Paystack ordering problem — an
    /// intent with no provider transaction versus the reverse — does not exist
    /// here. A deposit with no intent is simply an unmatched payment.
    ///
    /// # Errors
    ///
    /// - [`DomainError::CurrencyMismatch`] if `amount` is not in USD. USDC is
    ///   credited as dollars; a naira figure would be an intent no payment could
    ///   ever satisfy.
    /// - [`DomainError::NonPositiveEntryAmount`] if it is zero or negative.
    /// - [`UseCaseError::UserNotFound`] if the user does not exist.
    /// - [`DomainError::Storage`] on a persistence failure, or if no unique memo
    ///   could be allocated.
    pub async fn execute(
        &self,
        command: StartStellarFundingCommand,
    ) -> Result<StellarFundingInstruction, UseCaseError> {
        if command.amount.currency() != Currency::Usd {
            return Err(DomainError::CurrencyMismatch {
                left: Currency::Usd,
                right: command.amount.currency(),
            }
            .into());
        }

        self.users
            .find_by_id(command.user_id)
            .await?
            .ok_or(UseCaseError::UserNotFound)?;

        let now = self.clock.now();
        let validity = chrono::Duration::hours(INTENT_VALIDITY_HOURS);
        let reference = format!("kc_{}", uuid::Uuid::new_v4().simple());

        // The same intent is offered under successive memos: nothing was written
        // on a collision, so nothing needs undoing.
        let intent = FundingIntent::open(
            reference.clone(),
            command.user_id,
            command.amount,
            now,
            validity,
        )?;

        for _ in 0..MAX_MEMO_ATTEMPTS {
            let memo = self.memos.next();
            if self.intents.create(&intent, memo).await? == MemoClaim::Created {
                return Ok(StellarFundingInstruction {
                    reference,
                    memo,
                    amount: command.amount,
                    platform_account: self.policy.platform_account().clone(),
                    asset_code: USDC_CODE.to_string(),
                    asset_issuer: self.policy.usdc_issuer().clone(),
                    expires_at: intent.expires_at(),
                });
            }
        }

        Err(DomainError::Storage("could not allocate a unique stellar memo".to_string()).into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::testing::{FakeUserRepository, SharedStore, Store};
    use crate::wallet::testing::{FakeStellarFundingIntents, SharedIntents, SharedMemos};
    use kudicall_common::TestClock;
    use kudicall_domain::identity::{PhoneNumber, Profile, User, UserRole, UserStatus};
    use rust_decimal::dec;
    use std::collections::HashMap;
    use std::sync::Mutex;

    const PLATFORM: &str = "GAAZI4TCR3TY5OJHCTJC2A4QSY6CJWJH5IAJTGKIN2ER7LBNVKOCCWN7";
    const ISSUER: &str = "GA5ZSEJYB37JRC5AVCIA5MOP4RHTM335X2KGX3IHOJAPP5RE34K4KZVN";

    fn now() -> DateTime<Utc> {
        DateTime::from_timestamp(1_786_000_000, 0).expect("a valid instant")
    }

    fn usd(amount: rust_decimal::Decimal) -> Money {
        Money::new(amount, Currency::Usd).expect("within the scale bound")
    }

    fn user() -> User {
        User {
            id: UserId::generate(),
            phone: PhoneNumber::parse("+2348012345678").expect("a valid test number"),
            phone_verified: true,
            status: UserStatus::Active,
            role: UserRole::Buyer,
            created_at: now(),
            updated_at: now(),
            profile: Profile::default(),
        }
    }

    /// Hands out a fixed script of memos, then repeats the last.
    struct ScriptedMemos(Mutex<Vec<i64>>);

    impl StellarMemoSource for ScriptedMemos {
        fn next(&self) -> i64 {
            let mut script = self.0.lock().expect("not poisoned");
            if script.len() > 1 {
                script.remove(0)
            } else {
                script[0]
            }
        }
    }

    struct Fixture {
        use_case: StartStellarFunding,
        intents: SharedIntents,
        memos: SharedMemos,
        user_id: UserId,
    }

    fn fixture(script: Vec<i64>, with_user: bool) -> Fixture {
        let user = user();
        let user_id = user.id;
        let store: SharedStore = Arc::new(Mutex::new(Store {
            users: if with_user { vec![user] } else { vec![] },
            ..Store::default()
        }));
        let intents: SharedIntents = Arc::new(Mutex::new(Vec::new()));
        let memos: SharedMemos = Arc::new(Mutex::new(HashMap::new()));

        let use_case = StartStellarFunding::new(
            Arc::new(FakeStellarFundingIntents::new(
                Arc::clone(&intents),
                Arc::clone(&memos),
            )),
            Arc::new(FakeUserRepository { store }),
            StellarDepositPolicy::new(
                StellarAddress::parse(PLATFORM).unwrap(),
                StellarAddress::parse(ISSUER).unwrap(),
            ),
            Arc::new(ScriptedMemos(Mutex::new(script))),
            Arc::new(TestClock::new(now())),
        );

        Fixture {
            use_case,
            intents,
            memos,
            user_id,
        }
    }

    #[tokio::test]
    async fn the_payer_is_told_where_what_and_with_which_memo() {
        let f = fixture(vec![4242], true);
        let instruction = f
            .use_case
            .execute(StartStellarFundingCommand {
                user_id: f.user_id,
                amount: usd(dec!(50)),
            })
            .await
            .expect("started");

        assert_eq!(instruction.memo, 4242);
        assert_eq!(instruction.amount, usd(dec!(50)));
        assert_eq!(instruction.platform_account.as_str(), PLATFORM);
        assert_eq!(instruction.asset_code, "USDC");
        assert_eq!(instruction.asset_issuer.as_str(), ISSUER);
        assert!(instruction.reference.starts_with("kc_"));
        assert_eq!(instruction.expires_at, now() + chrono::Duration::hours(24));
    }

    #[tokio::test]
    async fn the_intent_is_written_before_anyone_can_pay_against_it() {
        let f = fixture(vec![4242], true);
        let instruction = f
            .use_case
            .execute(StartStellarFundingCommand {
                user_id: f.user_id,
                amount: usd(dec!(50)),
            })
            .await
            .expect("started");

        let intents = f.intents.lock().expect("not poisoned");
        assert_eq!(intents.len(), 1);
        assert_eq!(intents[0].reference(), instruction.reference);
        assert_eq!(intents[0].user_id(), f.user_id);
        assert_eq!(intents[0].amount(), usd(dec!(50)));
        assert_eq!(
            f.memos.lock().expect("not poisoned").get(&4242),
            Some(&instruction.reference)
        );
    }

    #[tokio::test]
    async fn a_taken_memo_is_retried_with_another_and_leaves_one_intent() {
        let f = fixture(vec![7, 8], true);
        // Someone already holds memo 7.
        f.memos
            .lock()
            .expect("not poisoned")
            .insert(7, "kc_other".to_string());

        let instruction = f
            .use_case
            .execute(StartStellarFundingCommand {
                user_id: f.user_id,
                amount: usd(dec!(10)),
            })
            .await
            .expect("started");

        assert_eq!(instruction.memo, 8);
        assert_eq!(f.intents.lock().expect("not poisoned").len(), 1);
    }

    #[tokio::test]
    async fn a_memo_source_that_never_stops_colliding_fails_instead_of_spinning() {
        let f = fixture(vec![7], true);
        f.memos
            .lock()
            .expect("not poisoned")
            .insert(7, "kc_other".to_string());

        let error = f
            .use_case
            .execute(StartStellarFundingCommand {
                user_id: f.user_id,
                amount: usd(dec!(10)),
            })
            .await
            .expect_err("no memo could be allocated");

        assert!(matches!(
            error,
            UseCaseError::Domain(DomainError::Storage(_))
        ));
        assert!(f.intents.lock().expect("not poisoned").is_empty());
    }

    #[tokio::test]
    async fn a_naira_amount_is_refused_before_anything_is_written() {
        let f = fixture(vec![1], true);
        let error = f
            .use_case
            .execute(StartStellarFundingCommand {
                user_id: f.user_id,
                amount: Money::new(dec!(5000), Currency::Ngn).unwrap(),
            })
            .await
            .expect_err("USDC is credited in dollars");

        assert!(matches!(
            error,
            UseCaseError::Domain(DomainError::CurrencyMismatch { .. })
        ));
        assert!(f.intents.lock().expect("not poisoned").is_empty());
    }

    #[tokio::test]
    async fn zero_is_refused() {
        let f = fixture(vec![1], true);
        let error = f
            .use_case
            .execute(StartStellarFundingCommand {
                user_id: f.user_id,
                amount: usd(dec!(0)),
            })
            .await
            .expect_err("funding nothing is not funding");

        assert!(matches!(
            error,
            UseCaseError::Domain(DomainError::NonPositiveEntryAmount)
        ));
    }

    #[tokio::test]
    async fn an_unknown_user_gets_no_intent() {
        let f = fixture(vec![1], false);
        let error = f
            .use_case
            .execute(StartStellarFundingCommand {
                user_id: UserId::generate(),
                amount: usd(dec!(10)),
            })
            .await
            .expect_err("no such user");

        assert!(matches!(error, UseCaseError::UserNotFound));
        assert!(f.intents.lock().expect("not poisoned").is_empty());
    }

    #[test]
    fn random_memos_always_fit_the_column() {
        let source = RandomMemoSource;
        for _ in 0..10_000 {
            let memo = source.next();
            assert!(memo >= 1, "{memo}");
        }
    }
}
