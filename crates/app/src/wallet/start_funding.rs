//! `StartFunding` (P7-11 / P7-07): record what a user intends to pay, then ask
//! the provider to collect it.

use std::sync::Arc;

use kudicall_common::{Clock, Money, UserId};
use kudicall_domain::identity::UserRepository;
use kudicall_domain::wallet::entity::FundingIntent;
use kudicall_domain::wallet::port::{ChargeProvider, ChargeRequest, FundingIntentRepository};

use crate::error::UseCaseError;

/// How long a payment against a reference is still expected.
///
/// Long enough for a bank transfer to clear at Nigerian speeds, short enough
/// that a reference does not stay live indefinitely.
const INTENT_VALIDITY_HOURS: i64 = 24;

/// A user's request to add money to their wallet.
pub struct StartFundingCommand {
    /// Who is funding.
    pub user_id: UserId,
    /// How much they intend to pay.
    pub amount: Money,
}

/// What the client takes to the payment provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FundingInstruction {
    /// **Our** reference. The provider is given this and echoes it back on the
    /// webhook, which is how the payment finds its way to the right user.
    pub reference: String,
    /// The amount the intent was opened for.
    pub amount: Money,
    /// The provider's hosted checkout page for this attempt.
    pub authorization_url: String,
    /// A short-lived code for the provider's in-app SDK, for a client that pays
    /// without leaving the app.
    pub access_code: String,
}

/// Open a funding intent and set up the collection behind it.
pub struct StartFunding {
    intents: Arc<dyn FundingIntentRepository>,
    users: Arc<dyn UserRepository>,
    charges: Arc<dyn ChargeProvider>,
    clock: Arc<dyn Clock>,
}

impl StartFunding {
    /// Build the use case.
    pub fn new(
        intents: Arc<dyn FundingIntentRepository>,
        users: Arc<dyn UserRepository>,
        charges: Arc<dyn ChargeProvider>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            intents,
            users,
            charges,
            clock,
        }
    }

    /// Record the intent, initiate the charge, and hand back what the user needs
    /// in order to pay.
    ///
    /// # Why this exists at all
    ///
    /// A provider webhook is signed but unattributed: it names a reference, not
    /// one of our users. Writing down who asked for what **before** any money
    /// exists is what lets the webhook credit the right person for the right
    /// figure, instead of trusting a payload to say.
    ///
    /// # Transaction boundary
    ///
    /// None, and the provider call is deliberately **not** wrapped in one. The
    /// order is: read the user, write the intent, then call the provider. Each
    /// step's failure mode was chosen rather than inherited —
    ///
    /// - **Provider call fails after the intent is written:** a reference nobody
    ///   will ever pay against, which expires in
    #[doc = concat!(" ", stringify!(INTENT_VALIDITY_HOURS), " hours and costs nothing.")]
    /// - **Intent write fails after a provider call would have succeeded:** a
    ///   live checkout page whose payment no funding intent can attribute. That
    ///   is real money we cannot credit to anyone, so the write goes first.
    ///
    /// Reversing the two to "save" a wasted intent trades a harmless orphan row
    /// for an unattributable payment.
    ///
    /// # Errors
    ///
    /// - [`UseCaseError::UserNotFound`] if the acting user's record is missing.
    /// - [`UseCaseError::ProfileEmailRequired`] if they have no email on file —
    ///   the provider requires one to send a receipt to.
    /// - [`DomainError::NonPositiveEntryAmount`] if the amount is zero or
    ///   negative.
    /// - [`DomainError::Storage`] on a persistence or provider failure.
    ///
    /// [`DomainError::NonPositiveEntryAmount`]: kudicall_domain::error::DomainError::NonPositiveEntryAmount
    /// [`DomainError::Storage`]: kudicall_domain::error::DomainError::Storage
    pub async fn execute(
        &self,
        command: StartFundingCommand,
    ) -> Result<FundingInstruction, UseCaseError> {
        // Before anything is written: the provider will not open a charge
        // without an email, so finding out now avoids an intent that could
        // never have been paid.
        let user = self
            .users
            .find_by_id(command.user_id)
            .await?
            .ok_or(UseCaseError::UserNotFound)?;
        let email = user
            .profile
            .email
            .clone()
            .ok_or(UseCaseError::ProfileEmailRequired)?;

        let now = self.clock.now();
        // Prefixed and random: recognisable in a provider dashboard, and not
        // guessable by someone who has seen another one.
        let reference = format!("kc_{}", uuid::Uuid::new_v4().simple());

        let intent = FundingIntent::open(
            reference.clone(),
            command.user_id,
            command.amount,
            now,
            chrono::Duration::hours(INTENT_VALIDITY_HOURS),
        )?;

        self.intents.create(&intent).await?;

        let authorization = self
            .charges
            .initiate(&ChargeRequest {
                reference: reference.clone(),
                amount: command.amount,
                email,
            })
            .await?;

        Ok(FundingInstruction {
            reference,
            amount: command.amount,
            authorization_url: authorization.authorization_url().to_string(),
            access_code: authorization.access_code().to_string(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::testing::{FakeUserRepository, SharedStore, Store};
    use crate::wallet::testing::{FakeChargeProvider, FakeFundingIntentRepository, SharedIntents};
    use kudicall_common::{Currency, TestClock};
    use kudicall_domain::error::DomainError;
    use kudicall_domain::identity::{Email, PhoneNumber, Profile, User, UserRole, UserStatus};
    use rust_decimal::dec;
    use std::sync::Mutex;

    fn naira(amount: rust_decimal::Decimal) -> Money {
        Money::new(amount, Currency::Ngn).expect("within the scale bound")
    }

    fn now() -> chrono::DateTime<chrono::Utc> {
        chrono::DateTime::from_timestamp(1_786_000_000, 0).expect("a valid instant")
    }

    fn user_with(email: Option<&str>) -> User {
        User {
            id: UserId::generate(),
            phone: PhoneNumber::parse("+2348012345678").expect("a valid test number"),
            phone_verified: true,
            status: UserStatus::Active,
            role: UserRole::Buyer,
            created_at: now(),
            updated_at: now(),
            profile: Profile {
                email: email.map(|e| Email::parse(e).expect("a valid test email")),
                ..Profile::default()
            },
        }
    }

    struct Fixture {
        intents: SharedIntents,
        charges: Arc<FakeChargeProvider>,
        use_case: StartFunding,
        user_id: UserId,
    }

    fn fixture_with(user: Option<User>, charges: Arc<FakeChargeProvider>) -> Fixture {
        let user_id = user.as_ref().map(|u| u.id).unwrap_or_else(UserId::generate);
        let store: SharedStore = Arc::new(Mutex::new(Store {
            users: user.into_iter().collect(),
            ..Store::default()
        }));
        let intents: SharedIntents = Arc::new(Mutex::new(Vec::new()));
        let use_case = StartFunding::new(
            Arc::new(FakeFundingIntentRepository::new(Arc::clone(&intents))),
            Arc::new(FakeUserRepository {
                store: Arc::clone(&store),
            }),
            Arc::clone(&charges) as Arc<dyn ChargeProvider>,
            Arc::new(TestClock::new(now())),
        );
        Fixture {
            intents,
            charges,
            use_case,
            user_id,
        }
    }

    fn fixture() -> Fixture {
        fixture_with(
            Some(user_with(Some("ada@example.com"))),
            Arc::new(FakeChargeProvider::accepting()),
        )
    }

    #[tokio::test]
    async fn starting_funding_records_who_asked_for_what() {
        let f = fixture();

        let instruction = f
            .use_case
            .execute(StartFundingCommand {
                user_id: f.user_id,
                amount: naira(dec!(5000)),
            })
            .await
            .expect("the intent is recorded");

        let stored = f.intents.lock().expect("not poisoned");
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].reference(), instruction.reference);
        assert_eq!(stored[0].user_id(), f.user_id);
        assert_eq!(stored[0].amount(), naira(dec!(5000)));
    }

    #[tokio::test]
    async fn the_provider_is_asked_to_collect_against_our_reference() {
        // The join between the two halves of funding: this string is what the
        // webhook will name, and the only thing that maps it back to a user.
        let f = fixture();

        let instruction = f
            .use_case
            .execute(StartFundingCommand {
                user_id: f.user_id,
                amount: naira(dec!(5000)),
            })
            .await
            .expect("the charge is initiated");

        let requests = f.charges.requests.lock().expect("not poisoned");
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].reference, instruction.reference);
        assert_eq!(requests[0].amount, naira(dec!(5000)));
        assert_eq!(requests[0].email.as_str(), "ada@example.com");
    }

    #[tokio::test]
    async fn the_caller_gets_both_ways_to_pay() {
        let f = fixture();

        let instruction = f
            .use_case
            .execute(StartFundingCommand {
                user_id: f.user_id,
                amount: naira(dec!(5000)),
            })
            .await
            .expect("the charge is initiated");

        assert_eq!(
            instruction.authorization_url,
            "https://checkout.example/pay"
        );
        assert_eq!(instruction.access_code, "acc_test");
    }

    #[tokio::test]
    async fn every_reference_is_distinct() {
        // Two users funding at once must not collide, and one user's reference
        // must not be guessable from another's.
        let f = fixture();
        for _ in 0..2 {
            f.use_case
                .execute(StartFundingCommand {
                    user_id: f.user_id,
                    amount: naira(dec!(100)),
                })
                .await
                .expect("recorded");
        }

        let stored = f.intents.lock().expect("not poisoned");
        assert_ne!(stored[0].reference(), stored[1].reference());
    }

    #[tokio::test]
    async fn a_zero_amount_is_refused() {
        let f = fixture();
        let refused = f
            .use_case
            .execute(StartFundingCommand {
                user_id: f.user_id,
                amount: Money::zero(Currency::Ngn),
            })
            .await;

        assert!(matches!(
            refused,
            Err(UseCaseError::Domain(DomainError::NonPositiveEntryAmount))
        ));
        assert_eq!(
            f.charges.requests.lock().expect("not poisoned").len(),
            0,
            "nothing reaches the provider"
        );
    }

    #[tokio::test]
    async fn a_user_with_no_email_is_refused_before_anything_is_written() {
        // The provider will not open a charge without one, so an intent written
        // first would be a reference that could never have been paid.
        let f = fixture_with(
            Some(user_with(None)),
            Arc::new(FakeChargeProvider::accepting()),
        );

        let refused = f
            .use_case
            .execute(StartFundingCommand {
                user_id: f.user_id,
                amount: naira(dec!(5000)),
            })
            .await;

        assert!(matches!(refused, Err(UseCaseError::ProfileEmailRequired)));
        assert_eq!(f.intents.lock().expect("not poisoned").len(), 0);
        assert_eq!(f.charges.requests.lock().expect("not poisoned").len(), 0);
    }

    #[tokio::test]
    async fn an_unknown_user_is_refused() {
        let f = fixture_with(None, Arc::new(FakeChargeProvider::accepting()));

        let refused = f
            .use_case
            .execute(StartFundingCommand {
                user_id: f.user_id,
                amount: naira(dec!(5000)),
            })
            .await;

        assert!(matches!(refused, Err(UseCaseError::UserNotFound)));
        assert_eq!(f.intents.lock().expect("not poisoned").len(), 0);
    }

    #[tokio::test]
    async fn a_provider_failure_leaves_the_intent_behind_and_reports_the_error() {
        // The deliberate asymmetry: an unpaid intent expires harmlessly, so it
        // is written first. The reverse order would risk a live checkout page
        // whose payment nothing can attribute.
        let f = fixture_with(
            Some(user_with(Some("ada@example.com"))),
            Arc::new(FakeChargeProvider::refusing()),
        );

        let failed = f
            .use_case
            .execute(StartFundingCommand {
                user_id: f.user_id,
                amount: naira(dec!(5000)),
            })
            .await;

        assert!(failed.is_err(), "the caller is told, not given a reference");
        assert_eq!(
            f.intents.lock().expect("not poisoned").len(),
            1,
            "the intent survives; it simply expires unpaid"
        );
    }
}
