//! The transaction-PIN use cases: [`SetPin`], [`VerifyPin`], [`RequestPinReset`],
//! [`VerifyPinReset`] and [`ResetPin`].
//!
//! Every decision about a PIN runs in one transaction that first locks the
//! user's row, so concurrent guesses serialise and cannot both slip under the
//! lockout threshold. A wrong guess **commits** the incremented counter before
//! the error is returned; returning early would roll the counter back and the
//! lock would never engage. The reset OTP SMS is sent after its challenge write,
//! never inside a transaction.

use std::sync::Arc;

use kudicall_common::{Clock, OtpChallengeId, UserId};
use kudicall_domain::error::DomainError;
use kudicall_domain::identity::{
    OtpChallenge, OtpChallengeRepository, OtpCode, OtpHasher, OtpPurpose, OtpSender, PinHasher,
    PinUnitOfWork, TransactionPin, UserRepository,
};

use crate::error::UseCaseError;
use crate::identity::policy::{OtpPolicy, PinPolicy};

/// Input for [`SetPin`].
#[derive(Debug)]
pub struct SetPinCommand {
    /// The authenticated user.
    pub user_id: UserId,
    /// The chosen PIN, raw; must be exactly six digits.
    pub pin: String,
}

/// Chooses a user's first PIN.
pub struct SetPin {
    uow: Arc<dyn PinUnitOfWork>,
    hasher: Arc<dyn PinHasher>,
}

impl SetPin {
    /// Wire the use case with its ports.
    pub fn new(uow: Arc<dyn PinUnitOfWork>, hasher: Arc<dyn PinHasher>) -> Self {
        Self { uow, hasher }
    }

    /// Set the PIN when none exists.
    ///
    /// Refuses to overwrite an existing PIN: the legacy endpoint let any
    /// authenticated session replace it, so a stolen session could take over the
    /// PIN. Changing a PIN goes through the OTP reset flow.
    ///
    /// # Transaction boundary
    /// One transaction: lock the user row, check no PIN exists, store the digest.
    /// No network I/O.
    ///
    /// # Errors
    /// - [`DomainError::InvalidPin`] (422) if not exactly six digits.
    /// - [`DomainError::PinAlreadySet`] (409) if a PIN exists.
    /// - [`UseCaseError::UserNotFound`] if the user does not exist.
    pub async fn execute(&self, cmd: SetPinCommand) -> Result<(), UseCaseError> {
        let pin = TransactionPin::parse_new(&cmd.pin)?;
        let mut tx = self.uow.begin().await?;
        let mut state = tx
            .load_for_update(cmd.user_id)
            .await?
            .ok_or(UseCaseError::UserNotFound)?;
        if state.is_set() {
            return Err(DomainError::PinAlreadySet.into());
        }
        state.set_hash(self.hasher.hash(&pin));
        tx.save(cmd.user_id, &state).await?;
        tx.commit().await?;
        Ok(())
    }
}

/// Input for [`VerifyPin`].
#[derive(Debug)]
pub struct VerifyPinCommand {
    /// The authenticated user.
    pub user_id: UserId,
    /// The PIN being checked, raw (4-6 digits so legacy PINs still verify).
    pub pin: String,
}

/// Checks a PIN, counting wrong guesses and locking after too many.
pub struct VerifyPin {
    uow: Arc<dyn PinUnitOfWork>,
    hasher: Arc<dyn PinHasher>,
    clock: Arc<dyn Clock>,
    policy: PinPolicy,
}

impl VerifyPin {
    /// Wire the use case with its ports and policy.
    pub fn new(
        uow: Arc<dyn PinUnitOfWork>,
        hasher: Arc<dyn PinHasher>,
        clock: Arc<dyn Clock>,
        policy: PinPolicy,
    ) -> Self {
        Self {
            uow,
            hasher,
            clock,
            policy,
        }
    }

    /// Verify the PIN. Returns `Ok(())` only for a correct PIN.
    ///
    /// # Transaction boundary
    /// One transaction: lock the user row, refuse if locked, compare, then write
    /// the counter/lock update and commit **before** returning a failure.
    ///
    /// # Errors
    /// - [`DomainError::InvalidPin`] (422) for a malformed PIN; not counted as a guess.
    /// - [`DomainError::PinNotSet`] if the user has no PIN.
    /// - [`DomainError::PinLocked`] (429) while locked, including the guess that trips the lock.
    /// - [`DomainError::PinIncorrect`] (401) for a wrong PIN.
    pub async fn execute(&self, cmd: VerifyPinCommand) -> Result<(), UseCaseError> {
        let pin = TransactionPin::parse_candidate(&cmd.pin)?;
        let now = self.clock.now();
        let mut tx = self.uow.begin().await?;
        let mut state = tx
            .load_for_update(cmd.user_id)
            .await?
            .ok_or(UseCaseError::UserNotFound)?;
        let Some(hash) = state.hash.clone() else {
            return Err(DomainError::PinNotSet.into());
        };
        if let Some(until) = state.locked_until.filter(|_| state.is_locked(now)) {
            return Err(DomainError::PinLocked { until }.into());
        }

        if self.hasher.verify(&pin, &hash) {
            if state.failed_attempts != 0 || state.locked_until.is_some() {
                state.register_success();
                tx.save(cmd.user_id, &state).await?;
                tx.commit().await?;
            }
            return Ok(());
        }

        state.register_failure(
            now,
            self.policy.lockout_threshold,
            self.policy.lockout_cooldown,
        );
        tx.save(cmd.user_id, &state).await?;
        tx.commit().await?;
        match state.locked_until.filter(|_| state.is_locked(now)) {
            Some(until) => Err(DomainError::PinLocked { until }.into()),
            None => Err(DomainError::PinIncorrect.into()),
        }
    }
}

/// Input for [`RequestPinReset`].
#[derive(Debug)]
pub struct RequestPinResetCommand {
    /// The authenticated user; the code goes to their own phone, never one the
    /// caller names.
    pub user_id: UserId,
}

/// Output of [`RequestPinReset`].
#[derive(Debug)]
pub struct RequestPinResetResult {
    /// Quote this back on verify.
    pub challenge_id: OtpChallengeId,
    /// Seconds until the code expires.
    pub expires_in_secs: i64,
}

/// Sends a one-time code to the user's own phone to authorise a PIN change.
pub struct RequestPinReset {
    users: Arc<dyn UserRepository>,
    uow: Arc<dyn PinUnitOfWork>,
    challenges: Arc<dyn OtpChallengeRepository>,
    sender: Arc<dyn OtpSender>,
    hasher: Arc<dyn OtpHasher>,
    clock: Arc<dyn Clock>,
    policy: OtpPolicy,
}

impl RequestPinReset {
    /// Wire the use case with its ports and OTP policy.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        users: Arc<dyn UserRepository>,
        uow: Arc<dyn PinUnitOfWork>,
        challenges: Arc<dyn OtpChallengeRepository>,
        sender: Arc<dyn OtpSender>,
        hasher: Arc<dyn OtpHasher>,
        clock: Arc<dyn Clock>,
        policy: OtpPolicy,
    ) -> Self {
        Self {
            users,
            uow,
            challenges,
            sender,
            hasher,
            clock,
            policy,
        }
    }

    /// Issue a `PinReset` challenge and send the code.
    ///
    /// # Transaction boundary
    /// The PIN-set check is a short read transaction that is closed before the
    /// challenge insert; the SMS send happens after the write, outside any
    /// transaction.
    ///
    /// # Errors
    /// - [`UseCaseError::UserNotFound`] if the user does not exist.
    /// - [`DomainError::PinNotSet`] if there is nothing to reset (saves an SMS).
    /// - [`UseCaseError::RateLimited`] (429) on the resend cooldown or hourly cap.
    /// - [`UseCaseError::ProviderUnavailable`] (502) if the send fails.
    pub async fn execute(
        &self,
        cmd: RequestPinResetCommand,
    ) -> Result<RequestPinResetResult, UseCaseError> {
        let user = self
            .users
            .find_by_id(cmd.user_id)
            .await?
            .ok_or(UseCaseError::UserNotFound)?;
        let now = self.clock.now();

        let mut tx = self.uow.begin().await?;
        let state = tx
            .load_for_update(cmd.user_id)
            .await?
            .ok_or(UseCaseError::UserNotFound)?;
        drop(tx);
        if !state.is_set() {
            return Err(DomainError::PinNotSet.into());
        }

        if self
            .challenges
            .count_recent_for_phone(&user.phone, now - self.policy.resend_cooldown)
            .await?
            >= 1
        {
            return Err(UseCaseError::RateLimited {
                retry_after_secs: self.policy.resend_cooldown.num_seconds(),
            });
        }
        if self
            .challenges
            .count_recent_for_phone(&user.phone, now - chrono::Duration::hours(1))
            .await?
            >= self.policy.resend_cap_per_hour
        {
            return Err(UseCaseError::RateLimited {
                retry_after_secs: 3600,
            });
        }

        let code = self.hasher.generate();
        let challenge = OtpChallenge::new(
            OtpChallengeId::generate(),
            user.phone.clone(),
            self.hasher.hash(&code),
            OtpPurpose::PinReset,
            now,
            self.policy.code_ttl,
            self.policy.max_attempts,
        );
        let challenge_id = challenge.id;
        let expires_at = challenge.expires_at;
        self.challenges.insert(&challenge).await?;

        self.sender
            .send(&user.phone, &code)
            .await
            .map_err(|e| UseCaseError::ProviderUnavailable(anyhow::anyhow!(e)))?;

        Ok(RequestPinResetResult {
            challenge_id,
            expires_in_secs: (expires_at - now).num_seconds().max(0),
        })
    }
}

/// Input for [`VerifyPinReset`].
#[derive(Debug)]
pub struct VerifyPinResetCommand {
    /// The authenticated user.
    pub user_id: UserId,
    /// The challenge being answered.
    pub challenge_id: OtpChallengeId,
    /// The six-digit code from the SMS.
    pub code: String,
}

/// Checks the reset code and opens a short window in which the PIN may be changed.
pub struct VerifyPinReset {
    users: Arc<dyn UserRepository>,
    uow: Arc<dyn PinUnitOfWork>,
    hasher: Arc<dyn OtpHasher>,
    clock: Arc<dyn Clock>,
    policy: PinPolicy,
}

impl VerifyPinReset {
    /// Wire the use case with its ports and policy.
    pub fn new(
        users: Arc<dyn UserRepository>,
        uow: Arc<dyn PinUnitOfWork>,
        hasher: Arc<dyn OtpHasher>,
        clock: Arc<dyn Clock>,
        policy: PinPolicy,
    ) -> Self {
        Self {
            users,
            uow,
            hasher,
            clock,
            policy,
        }
    }

    /// Verify the code; on success consume it and authorise one PIN change.
    ///
    /// The challenge must be a `PinReset` challenge issued to this user's phone.
    /// Anything else is reported as not-found so the response does not reveal
    /// that a challenge exists.
    ///
    /// # Transaction boundary
    /// One transaction: lock the challenge row, check it, record the failed
    /// attempt or consume it, and open the reset window on the user's PIN state.
    ///
    /// # Errors
    /// - [`DomainError::InvalidOtpFormat`] (422) for a malformed code.
    /// - [`UseCaseError::OtpChallengeNotFound`] (401) for an unknown, wrong-purpose
    ///   or other-user's challenge.
    /// - [`DomainError::OtpExpired`] / `OtpConsumed` / `OtpMismatch` (401),
    ///   [`DomainError::OtpMaxAttempts`] (429).
    pub async fn execute(&self, cmd: VerifyPinResetCommand) -> Result<(), UseCaseError> {
        let code = OtpCode::parse(&cmd.code)?;
        let now = self.clock.now();
        let user = self
            .users
            .find_by_id(cmd.user_id)
            .await?
            .ok_or(UseCaseError::UserNotFound)?;

        let mut tx = self.uow.begin().await?;
        let mut challenge = tx
            .find_challenge_for_update(cmd.challenge_id)
            .await?
            .filter(|c| c.purpose == OtpPurpose::PinReset && c.phone == user.phone)
            .ok_or(UseCaseError::OtpChallengeNotFound)?;
        challenge.check_verifiable(now)?;

        if !self.hasher.verify(&code, &challenge.code_hash) {
            challenge.record_failed_attempt();
            tx.save_challenge(&challenge).await?;
            tx.commit().await?;
            return Err(DomainError::OtpMismatch.into());
        }

        challenge.consume(now);
        tx.save_challenge(&challenge).await?;
        let mut state = tx
            .load_for_update(cmd.user_id)
            .await?
            .ok_or(UseCaseError::UserNotFound)?;
        state.authorize_reset(now, self.policy.reset_window);
        tx.save(cmd.user_id, &state).await?;
        tx.commit().await?;
        Ok(())
    }
}

/// Input for [`ResetPin`].
#[derive(Debug)]
pub struct ResetPinCommand {
    /// The authenticated user.
    pub user_id: UserId,
    /// The new PIN, raw; exactly six digits.
    pub pin: String,
}

/// Replaces the PIN after a verified reset code.
pub struct ResetPin {
    uow: Arc<dyn PinUnitOfWork>,
    hasher: Arc<dyn PinHasher>,
    clock: Arc<dyn Clock>,
}

impl ResetPin {
    /// Wire the use case with its ports.
    pub fn new(
        uow: Arc<dyn PinUnitOfWork>,
        hasher: Arc<dyn PinHasher>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self { uow, hasher, clock }
    }

    /// Store the new PIN, consuming the reset window and clearing any lockout.
    ///
    /// # Transaction boundary
    /// One transaction: lock the user row, check the reset window is open, store
    /// the digest. No network I/O.
    ///
    /// # Errors
    /// - [`DomainError::InvalidPin`] (422) if not exactly six digits.
    /// - [`DomainError::PinResetNotAuthorized`] (403) without a verified, unexpired reset code.
    pub async fn execute(&self, cmd: ResetPinCommand) -> Result<(), UseCaseError> {
        let pin = TransactionPin::parse_new(&cmd.pin)?;
        let now = self.clock.now();
        let mut tx = self.uow.begin().await?;
        let mut state = tx
            .load_for_update(cmd.user_id)
            .await?
            .ok_or(UseCaseError::UserNotFound)?;
        if !state.is_reset_authorized(now) {
            return Err(DomainError::PinResetNotAuthorized.into());
        }
        state.set_hash(self.hasher.hash(&pin));
        tx.save(cmd.user_id, &state).await?;
        tx.commit().await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::testing::*;
    use chrono::{Duration, TimeZone, Utc};
    use kudicall_common::TestClock;
    use kudicall_domain::identity::{PhoneNumber, User};
    use std::sync::Mutex;

    fn t0() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    struct World {
        store: SharedStore,
        clock: Arc<TestClock>,
        user: UserId,
    }

    fn world() -> World {
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        let user = User::register(
            UserId::generate(),
            PhoneNumber::parse("+2348012345678").unwrap(),
            t0(),
        );
        let id = user.id;
        store.lock().unwrap().users.push(user);
        World {
            store,
            clock: Arc::new(TestClock::new(t0())),
            user: id,
        }
    }

    fn uow(w: &World) -> Arc<dyn PinUnitOfWork> {
        Arc::new(InMemoryPinUnitOfWork {
            store: w.store.clone(),
        })
    }

    fn set_pin(w: &World) -> SetPin {
        SetPin::new(uow(w), Arc::new(FakePinHasher))
    }

    fn verify_pin(w: &World) -> VerifyPin {
        VerifyPin::new(
            uow(w),
            Arc::new(FakePinHasher),
            w.clock.clone(),
            PinPolicy::default(),
        )
    }

    fn reset_pin(w: &World) -> ResetPin {
        ResetPin::new(uow(w), Arc::new(FakePinHasher), w.clock.clone())
    }

    fn request_reset(w: &World) -> RequestPinReset {
        RequestPinReset::new(
            Arc::new(FakeUserRepository {
                store: w.store.clone(),
            }),
            uow(w),
            Arc::new(InMemoryOtpChallengeRepo {
                store: w.store.clone(),
            }),
            Arc::new(FakeOtpSender {
                store: w.store.clone(),
                fail: false,
            }),
            Arc::new(FakeOtpHasher {
                next_code: OtpCode::parse("135790").unwrap(),
            }),
            w.clock.clone(),
            OtpPolicy::default(),
        )
    }

    fn verify_reset(w: &World) -> VerifyPinReset {
        VerifyPinReset::new(
            Arc::new(FakeUserRepository {
                store: w.store.clone(),
            }),
            uow(w),
            Arc::new(FakeOtpHasher {
                next_code: OtpCode::parse("135790").unwrap(),
            }),
            w.clock.clone(),
            PinPolicy::default(),
        )
    }

    async fn with_pin(w: &World, pin: &str) {
        set_pin(w)
            .execute(SetPinCommand {
                user_id: w.user,
                pin: pin.to_string(),
            })
            .await
            .unwrap();
    }

    async fn guess(w: &World, pin: &str) -> Result<(), UseCaseError> {
        verify_pin(w)
            .execute(VerifyPinCommand {
                user_id: w.user,
                pin: pin.to_string(),
            })
            .await
    }

    fn domain(e: UseCaseError) -> DomainError {
        match e {
            UseCaseError::Domain(d) => d,
            other => panic!("expected a domain error, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn set_then_verify_round_trips() {
        let w = world();
        with_pin(&w, "123456").await;
        assert!(guess(&w, "123456").await.is_ok());
        assert_eq!(
            domain(guess(&w, "654321").await.unwrap_err()),
            DomainError::PinIncorrect
        );
    }

    #[tokio::test]
    async fn set_requires_six_digits_and_refuses_to_overwrite() {
        let w = world();
        let short = set_pin(&w)
            .execute(SetPinCommand {
                user_id: w.user,
                pin: "1234".into(),
            })
            .await
            .unwrap_err();
        assert_eq!(domain(short), DomainError::InvalidPin);

        with_pin(&w, "123456").await;
        let again = set_pin(&w)
            .execute(SetPinCommand {
                user_id: w.user,
                pin: "999999".into(),
            })
            .await
            .unwrap_err();
        assert_eq!(domain(again), DomainError::PinAlreadySet);
        // the original PIN still works: the overwrite really was refused
        assert!(guess(&w, "123456").await.is_ok());
    }

    #[tokio::test]
    async fn a_legacy_four_digit_pin_still_verifies() {
        let w = world();
        w.store.lock().unwrap().pin_states.push((
            w.user,
            kudicall_domain::identity::PinState {
                hash: Some(FakePinHasher.hash(&TransactionPin::parse_candidate("4321").unwrap())),
                ..Default::default()
            },
        ));
        assert!(guess(&w, "4321").await.is_ok());
    }

    #[tokio::test]
    async fn verify_without_a_pin_says_not_set() {
        let w = world();
        assert_eq!(
            domain(guess(&w, "123456").await.unwrap_err()),
            DomainError::PinNotSet
        );
    }

    #[tokio::test]
    async fn five_wrong_guesses_lock_and_even_the_right_pin_is_refused() {
        let w = world();
        with_pin(&w, "123456").await;
        for _ in 0..4 {
            assert_eq!(
                domain(guess(&w, "000000").await.unwrap_err()),
                DomainError::PinIncorrect
            );
        }
        // the fifth wrong guess trips the lock and says so
        assert!(matches!(
            domain(guess(&w, "000000").await.unwrap_err()),
            DomainError::PinLocked { .. }
        ));
        // regression: the counter must survive the failed attempt (commit before
        // the error), otherwise the lock never engages
        assert!(matches!(
            domain(guess(&w, "123456").await.unwrap_err()),
            DomainError::PinLocked { .. }
        ));
        w.clock.advance(Duration::minutes(15));
        assert!(guess(&w, "123456").await.is_ok());
    }

    #[tokio::test]
    async fn a_correct_pin_resets_the_wrong_guess_counter() {
        let w = world();
        with_pin(&w, "123456").await;
        for _ in 0..4 {
            let _ = guess(&w, "000000").await;
        }
        assert!(guess(&w, "123456").await.is_ok());
        for _ in 0..4 {
            assert_eq!(
                domain(guess(&w, "000000").await.unwrap_err()),
                DomainError::PinIncorrect
            );
        }
    }

    #[tokio::test]
    async fn a_malformed_candidate_is_not_counted_as_a_guess() {
        let w = world();
        with_pin(&w, "123456").await;
        for _ in 0..10 {
            assert_eq!(
                domain(guess(&w, "12ab").await.unwrap_err()),
                DomainError::InvalidPin
            );
        }
        assert!(guess(&w, "123456").await.is_ok());
    }

    async fn request_and_verify_reset(w: &World, code: &str) -> Result<(), UseCaseError> {
        let issued = request_reset(w)
            .execute(RequestPinResetCommand { user_id: w.user })
            .await
            .unwrap();
        verify_reset(w)
            .execute(VerifyPinResetCommand {
                user_id: w.user,
                challenge_id: issued.challenge_id,
                code: code.to_string(),
            })
            .await
    }

    #[tokio::test]
    async fn reset_needs_a_verified_code_first() {
        let w = world();
        with_pin(&w, "123456").await;
        let err = reset_pin(&w)
            .execute(ResetPinCommand {
                user_id: w.user,
                pin: "222222".into(),
            })
            .await
            .unwrap_err();
        assert_eq!(domain(err), DomainError::PinResetNotAuthorized);
    }

    #[tokio::test]
    async fn the_full_reset_flow_replaces_the_pin_and_clears_the_lock() {
        let w = world();
        with_pin(&w, "123456").await;
        for _ in 0..5 {
            let _ = guess(&w, "000000").await;
        }
        w.clock.advance(Duration::minutes(2)); // past the resend cooldown, still locked
        request_and_verify_reset(&w, "135790").await.unwrap();
        // SMS went to the user's own phone
        assert_eq!(w.store.lock().unwrap().sent[0].0, "+2348012345678");
        reset_pin(&w)
            .execute(ResetPinCommand {
                user_id: w.user,
                pin: "222222".into(),
            })
            .await
            .unwrap();
        assert!(guess(&w, "222222").await.is_ok());
        assert_eq!(
            domain(guess(&w, "123456").await.unwrap_err()),
            DomainError::PinIncorrect
        );
    }

    #[tokio::test]
    async fn one_verified_code_buys_exactly_one_pin_change() {
        let w = world();
        with_pin(&w, "123456").await;
        request_and_verify_reset(&w, "135790").await.unwrap();
        let cmd = || ResetPinCommand {
            user_id: w.user,
            pin: "222222".into(),
        };
        reset_pin(&w).execute(cmd()).await.unwrap();
        assert_eq!(
            domain(reset_pin(&w).execute(cmd()).await.unwrap_err()),
            DomainError::PinResetNotAuthorized
        );
    }

    #[tokio::test]
    async fn the_reset_window_expires() {
        let w = world();
        with_pin(&w, "123456").await;
        request_and_verify_reset(&w, "135790").await.unwrap();
        w.clock.advance(Duration::minutes(6));
        let err = reset_pin(&w)
            .execute(ResetPinCommand {
                user_id: w.user,
                pin: "222222".into(),
            })
            .await
            .unwrap_err();
        assert_eq!(domain(err), DomainError::PinResetNotAuthorized);
    }

    #[tokio::test]
    async fn a_wrong_reset_code_is_a_mismatch_and_opens_no_window() {
        let w = world();
        with_pin(&w, "123456").await;
        let err = request_and_verify_reset(&w, "000000").await.unwrap_err();
        assert_eq!(domain(err), DomainError::OtpMismatch);
        let err = reset_pin(&w)
            .execute(ResetPinCommand {
                user_id: w.user,
                pin: "222222".into(),
            })
            .await
            .unwrap_err();
        assert_eq!(domain(err), DomainError::PinResetNotAuthorized);
    }

    #[tokio::test]
    async fn a_login_challenge_cannot_authorise_a_pin_reset() {
        let w = world();
        with_pin(&w, "123456").await;
        let login_challenge = OtpChallenge::new(
            OtpChallengeId::generate(),
            PhoneNumber::parse("+2348012345678").unwrap(),
            FakeOtpHasher {
                next_code: OtpCode::parse("135790").unwrap(),
            }
            .hash(&OtpCode::parse("135790").unwrap()),
            OtpPurpose::UserAuth,
            t0(),
            Duration::minutes(5),
            5,
        );
        let id = login_challenge.id;
        w.store.lock().unwrap().challenges.push(login_challenge);
        let err = verify_reset(&w)
            .execute(VerifyPinResetCommand {
                user_id: w.user,
                challenge_id: id,
                code: "135790".into(),
            })
            .await
            .unwrap_err();
        assert!(matches!(err, UseCaseError::OtpChallengeNotFound));
    }

    #[tokio::test]
    async fn another_users_reset_challenge_is_not_accepted() {
        let w = world();
        with_pin(&w, "123456").await;
        let issued = request_reset(&w)
            .execute(RequestPinResetCommand { user_id: w.user })
            .await
            .unwrap();
        let other = User::register(
            UserId::generate(),
            PhoneNumber::parse("+2348099999999").unwrap(),
            t0(),
        );
        let other_id = other.id;
        w.store.lock().unwrap().users.push(other);
        let err = verify_reset(&w)
            .execute(VerifyPinResetCommand {
                user_id: other_id,
                challenge_id: issued.challenge_id,
                code: "135790".into(),
            })
            .await
            .unwrap_err();
        assert!(matches!(err, UseCaseError::OtpChallengeNotFound));
    }

    #[tokio::test]
    async fn requesting_a_reset_with_no_pin_sends_nothing() {
        let w = world();
        let err = request_reset(&w)
            .execute(RequestPinResetCommand { user_id: w.user })
            .await
            .unwrap_err();
        assert_eq!(domain(err), DomainError::PinNotSet);
        assert!(w.store.lock().unwrap().sent.is_empty());
    }
}
