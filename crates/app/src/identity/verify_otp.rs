//! The `VerifyOtp` use case: verify a code against a challenge under a row lock,
//! consume it single-use, register-or-log-in the user, all in one transaction,
//! then issue an access token after commit.

use std::sync::Arc;

use kudicall_common::{Clock, OtpChallengeId, RefreshTokenId, SessionId, UserId};
use kudicall_domain::contacts::PhoneHashRegistrar;
use kudicall_domain::identity::{
    AccessToken, IdentityUnitOfWork, OtpCode, OtpHasher, OtpPurpose, PhoneNumber, RefreshToken,
    RefreshTokenGenerator, RefreshTokenHasher, RefreshTokenRecord, Session, TokenIssuer, User,
};

use crate::error::UseCaseError;
use crate::identity::policy::SessionPolicy;

/// Input: the phone, the code the user entered, and the challenge id.
#[derive(Debug)]
pub struct VerifyOtpCommand {
    /// Raw phone string; validated to E.164 here.
    pub phone: String,
    /// Raw six-digit code; format-validated here.
    pub code: String,
    /// The challenge being answered.
    pub challenge_id: OtpChallengeId,
}

/// Output: the access token, the (registered or existing) user, and whether the
/// user was created by this call.
#[derive(Debug)]
pub struct VerifyOtpResult {
    /// The signed access token and its expiry.
    pub access_token: AccessToken,
    /// The authenticated user.
    pub user: User,
    /// True if this verify registered a brand-new user.
    pub is_new: bool,
    /// Seconds until the access token expires.
    pub expires_in_secs: i64,
    /// The raw refresh token (returned once, to its owner).
    pub refresh_token: RefreshToken,
    /// Seconds until the refresh token's idle expiry.
    pub refresh_expires_in_secs: i64,
}

/// Verifies an OTP, registers-or-logs-in the user, opens a session, and issues
/// an access token plus the first refresh token.
pub struct VerifyOtp {
    uow: Arc<dyn IdentityUnitOfWork>,
    hasher: Arc<dyn OtpHasher>,
    token_issuer: Arc<dyn TokenIssuer>,
    refresh_generator: Arc<dyn RefreshTokenGenerator>,
    refresh_hasher: Arc<dyn RefreshTokenHasher>,
    clock: Arc<dyn Clock>,
    session_policy: SessionPolicy,
    phone_hash_registrar: Arc<dyn PhoneHashRegistrar>,
}

impl VerifyOtp {
    /// Wire the use case with its ports and session policy.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        uow: Arc<dyn IdentityUnitOfWork>,
        hasher: Arc<dyn OtpHasher>,
        token_issuer: Arc<dyn TokenIssuer>,
        refresh_generator: Arc<dyn RefreshTokenGenerator>,
        refresh_hasher: Arc<dyn RefreshTokenHasher>,
        clock: Arc<dyn Clock>,
        session_policy: SessionPolicy,
        phone_hash_registrar: Arc<dyn PhoneHashRegistrar>,
    ) -> Self {
        Self {
            uow,
            hasher,
            token_issuer,
            refresh_generator,
            refresh_hasher,
            clock,
            session_policy,
            phone_hash_registrar,
        }
    }

    /// Verify the code and complete sign-in.
    ///
    /// # Transaction boundary
    /// One transaction covers: lock the challenge row (`FOR UPDATE`), the
    /// verifiability + hash checks, the failed-attempt increment or the
    /// consume, and the user find-or-create. The lock plus the consumed check
    /// guarantee single-use under concurrency. After commit, two things
    /// happen outside the auth transaction: the access token is issued (pure
    /// signing) and the phone hash is registered for contact discovery (a
    /// separate write, deliberately non-fatal — see the call site below).
    ///
    /// # Errors
    /// - [`UseCaseError::Domain`] with `InvalidPhoneNumber`/`InvalidOtpFormat`
    ///   (422), `OtpExpired`/`OtpConsumed`/`OtpMismatch` (401), `OtpMaxAttempts`
    ///   (429).
    /// - [`UseCaseError::OtpChallengeNotFound`] (401) if the id is unknown.
    pub async fn execute(&self, cmd: VerifyOtpCommand) -> Result<VerifyOtpResult, UseCaseError> {
        // Validate inputs before opening a transaction.
        let phone = PhoneNumber::parse(&cmd.phone)?;
        let code = OtpCode::parse(&cmd.code)?;
        let now = self.clock.now();

        let mut tx = self.uow.begin().await?;

        let mut challenge = tx
            .find_challenge_for_update(cmd.challenge_id)
            .await?
            .ok_or(UseCaseError::OtpChallengeNotFound)?;

        // A challenge issued for another purpose (e.g. a PIN reset) must never
        // sign anyone in; report it as unknown so nothing is revealed.
        if challenge.purpose != OtpPurpose::UserAuth {
            return Err(UseCaseError::OtpChallengeNotFound);
        }

        // Not consumed, not expired, attempts remaining. Maps to 401/429.
        challenge.check_verifiable(now)?;

        if !self.hasher.verify(&code, &challenge.code_hash) {
            challenge.record_failed_attempt();
            tx.save_challenge(&challenge).await?;
            tx.commit().await?;
            return Err(UseCaseError::Domain(
                kudicall_domain::DomainError::OtpMismatch,
            ));
        }

        // Correct code: consume single-use, then register-or-log-in.
        challenge.consume(now);

        let (user, is_new) = match tx.find_user_by_phone(&phone).await? {
            Some(user) => (user, false),
            None => {
                let user = User::register(UserId::generate(), phone.clone(), now);
                tx.create_user(&user).await?;
                (user, true)
            }
        };

        // Open a session (a refresh-token family) and mint its first refresh
        // token, both inside the same transaction (§2.1: no I/O here — signing is
        // after commit).
        let session = Session::open(
            SessionId::generate(),
            user.id,
            now,
            self.session_policy.absolute_ttl,
            None, // user-agent: captured by a later slice
            None, // ip: captured by a later slice
        );
        let raw_refresh = self.refresh_generator.generate();
        let refresh_hash = self.refresh_hasher.hash(&raw_refresh);
        let refresh_record = RefreshTokenRecord::issue(
            RefreshTokenId::generate(),
            session.id,
            refresh_hash,
            now,
            self.session_policy.refresh_ttl,
        );
        let refresh_expires_at = refresh_record.expires_at;
        tx.create_session(&session).await?;
        tx.insert_refresh_token(&refresh_record).await?;

        tx.save_challenge(&challenge).await?;
        tx.commit().await?;

        // Best-effort: contact discoverability is not on the login critical
        // path. A user must still be able to sign in even if this write
        // fails; a missed registration self-heals on the next successful
        // login (this call runs on every verify, not only first
        // registration — `register` is an upsert).
        if let Err(e) = self.phone_hash_registrar.register(user.id, &phone).await {
            tracing::warn!("failed to register phone hash for discovery: {e}");
        }

        // After commit: pure signing, no I/O inside the transaction.
        let access_token = self.token_issuer.issue_access(&user)?;
        let expires_in_secs = access_token.expires_in_secs(now);

        Ok(VerifyOtpResult {
            access_token,
            user,
            is_new,
            expires_in_secs,
            refresh_token: raw_refresh,
            refresh_expires_in_secs: (refresh_expires_at - now).num_seconds().max(0),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::testing::*;
    use chrono::{Duration, TimeZone, Utc};
    use kudicall_common::{OtpChallengeId, TestClock};
    use kudicall_domain::identity::{OtpChallenge, OtpCode, OtpHasher, OtpPurpose, PhoneNumber};
    use std::sync::{Arc, Mutex};

    fn t0() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    const PHONE: &str = "+2348012345678";
    const CODE: &str = "424242";

    /// Seed a challenge for CODE into the store; return (store, challenge_id).
    fn seed(ttl_secs: i64, max_attempts: i32) -> (SharedStore, OtpChallengeId) {
        let hasher = FakeOtpHasher {
            next_code: OtpCode::parse(CODE).unwrap(),
        };
        let id = OtpChallengeId::generate();
        let ch = OtpChallenge::new(
            id,
            PhoneNumber::parse(PHONE).unwrap(),
            hasher.hash(&OtpCode::parse(CODE).unwrap()),
            OtpPurpose::UserAuth,
            t0(),
            Duration::seconds(ttl_secs),
            max_attempts,
        );
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        store.lock().unwrap().challenges.push(ch);
        (store, id)
    }

    fn build(store: SharedStore, clock: Arc<TestClock>) -> VerifyOtp {
        build_with_registrar(
            store,
            clock,
            Arc::new(FakePhoneHashRegistrar {
                calls: Arc::new(Mutex::new(Vec::new())),
                fail: false,
            }),
        )
    }

    fn build_with_registrar(
        store: SharedStore,
        clock: Arc<TestClock>,
        registrar: Arc<dyn kudicall_domain::contacts::PhoneHashRegistrar>,
    ) -> VerifyOtp {
        VerifyOtp::new(
            Arc::new(InMemoryIdentityUnitOfWork { store }),
            Arc::new(FakeOtpHasher {
                next_code: OtpCode::parse(CODE).unwrap(),
            }),
            Arc::new(FakeTokenIssuer {
                expires_at: t0() + Duration::hours(192),
            }),
            Arc::new(FakeRefreshTokenGenerator::new()),
            Arc::new(FakeRefreshTokenHasher),
            clock,
            SessionPolicy::default(),
            registrar,
        )
    }

    fn cmd(id: OtpChallengeId, code: &str) -> VerifyOtpCommand {
        VerifyOtpCommand {
            phone: PHONE.into(),
            code: code.into(),
            challenge_id: id,
        }
    }

    #[tokio::test]
    async fn happy_path_new_user_registers() {
        let (store, id) = seed(300, 5);
        let clock = Arc::new(TestClock::new(t0()));
        let out = build(store.clone(), clock)
            .execute(cmd(id, CODE))
            .await
            .unwrap();
        assert!(out.is_new);
        assert_eq!(out.user.phone.as_str(), PHONE);
        assert!(out.user.phone_verified);
        assert_eq!(out.access_token.token, format!("token-for-{}", out.user.id));
        // a session was opened and a refresh token issued
        assert_eq!(out.refresh_token.expose(), "refresh-0");
        assert!(out.refresh_expires_in_secs > 0);
        // the challenge is consumed, a user exists, a session + refresh persisted
        let s = store.lock().unwrap();
        assert!(s.challenges[0].is_consumed());
        assert_eq!(s.users.len(), 1);
        assert_eq!(s.sessions.len(), 1);
        assert_eq!(s.sessions[0].user_id, out.user.id);
        assert_eq!(s.refresh_tokens.len(), 1);
    }

    /// Regression: a PIN-reset code must never sign anyone in. Without the
    /// purpose guard, a valid `PinReset` challenge verified here as a login.
    #[tokio::test]
    async fn a_pin_reset_challenge_cannot_log_in() {
        let (store, id) = seed(300, 5);
        store.lock().unwrap().challenges[0].purpose = OtpPurpose::PinReset;
        let clock = Arc::new(TestClock::new(t0()));
        let err = build(store.clone(), clock)
            .execute(cmd(id, CODE))
            .await
            .unwrap_err();
        assert!(matches!(err, UseCaseError::OtpChallengeNotFound));
        let s = store.lock().unwrap();
        assert!(!s.challenges[0].is_consumed());
        assert!(s.users.is_empty());
        assert!(s.sessions.is_empty());
    }

    #[tokio::test]
    async fn happy_path_existing_user_logs_in() {
        let (store, id) = seed(300, 5);
        // pre-existing user with the same phone
        let existing = kudicall_domain::identity::User::register(
            kudicall_common::UserId::generate(),
            PhoneNumber::parse(PHONE).unwrap(),
            t0() - Duration::days(10),
        );
        store.lock().unwrap().users.push(existing.clone());
        let clock = Arc::new(TestClock::new(t0()));
        let out = build(store.clone(), clock)
            .execute(cmd(id, CODE))
            .await
            .unwrap();
        assert!(!out.is_new);
        assert_eq!(out.user.id, existing.id);
        assert_eq!(store.lock().unwrap().users.len(), 1); // no duplicate
    }

    #[tokio::test]
    async fn wrong_code_increments_and_returns_mismatch() {
        let (store, id) = seed(300, 5);
        let clock = Arc::new(TestClock::new(t0()));
        let err = build(store.clone(), clock)
            .execute(cmd(id, "000000"))
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(kudicall_domain::DomainError::OtpMismatch)
        ));
        assert_eq!(store.lock().unwrap().challenges[0].attempts, 1);
        assert!(!store.lock().unwrap().challenges[0].is_consumed());
    }

    #[tokio::test]
    async fn expired_challenge_is_rejected() {
        let (store, id) = seed(300, 5);
        let clock = Arc::new(TestClock::new(t0() + Duration::seconds(301)));
        let err = build(store, clock)
            .execute(cmd(id, CODE))
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(kudicall_domain::DomainError::OtpExpired)
        ));
    }

    #[tokio::test]
    async fn consumed_challenge_is_single_use() {
        let (store, id) = seed(300, 5);
        let clock = Arc::new(TestClock::new(t0()));
        let uc = build(store.clone(), clock);
        uc.execute(cmd(id, CODE)).await.unwrap(); // first verify consumes
        let err = uc.execute(cmd(id, CODE)).await.unwrap_err(); // re-verify
        assert!(matches!(
            err,
            UseCaseError::Domain(kudicall_domain::DomainError::OtpConsumed)
        ));
    }

    #[tokio::test]
    async fn max_attempts_locks_the_challenge() {
        let (store, id) = seed(300, 2);
        let clock = Arc::new(TestClock::new(t0()));
        let uc = build(store, clock);
        uc.execute(cmd(id, "000000")).await.unwrap_err(); // attempt 1
        uc.execute(cmd(id, "000000")).await.unwrap_err(); // attempt 2 -> now at max
        let err = uc.execute(cmd(id, CODE)).await.unwrap_err(); // even the right code
        assert!(matches!(
            err,
            UseCaseError::Domain(kudicall_domain::DomainError::OtpMaxAttempts)
        ));
    }

    #[tokio::test]
    async fn unknown_challenge_is_not_found() {
        let (store, _id) = seed(300, 5);
        let clock = Arc::new(TestClock::new(t0()));
        let err = build(store, clock)
            .execute(cmd(OtpChallengeId::generate(), CODE))
            .await
            .unwrap_err();
        assert!(matches!(err, UseCaseError::OtpChallengeNotFound));
    }

    // Q-13 anchor (app-level): the legacy default tokens must NOT verify against
    // a challenge whose real code differs. Only the generated code is accepted.
    #[tokio::test]
    async fn legacy_default_tokens_are_all_rejected() {
        const DEFAULTS: &[&str] = &[
            "123456", "000000", "111111", "222222", "333333", "444444", "555555", "666666",
            "777777", "888888", "999999",
        ];
        for bad in DEFAULTS {
            let (store, id) = seed(300, 100); // high cap so each attempt tests the code
            let clock = Arc::new(TestClock::new(t0()));
            let err = build(store, clock).execute(cmd(id, bad)).await.unwrap_err();
            assert!(
                matches!(
                    err,
                    UseCaseError::Domain(kudicall_domain::DomainError::OtpMismatch)
                ),
                "default token {bad} must be rejected, got {err:?}"
            );
        }
    }

    #[tokio::test]
    async fn registers_the_phone_hash_on_successful_verification() {
        let (store, id) = seed(300, 5);
        let clock = Arc::new(TestClock::new(t0()));
        let calls = Arc::new(Mutex::new(Vec::new()));
        let registrar = Arc::new(FakePhoneHashRegistrar {
            calls: calls.clone(),
            fail: false,
        });
        let out = build_with_registrar(store, clock, registrar)
            .execute(cmd(id, CODE))
            .await
            .unwrap();
        assert_eq!(calls.lock().unwrap().as_slice(), [out.user.id]);
    }

    #[tokio::test]
    async fn a_registrar_failure_does_not_fail_the_login() {
        let (store, id) = seed(300, 5);
        let clock = Arc::new(TestClock::new(t0()));
        let registrar = Arc::new(FakePhoneHashRegistrar {
            calls: Arc::new(Mutex::new(Vec::new())),
            fail: true,
        });
        let out = build_with_registrar(store, clock, registrar)
            .execute(cmd(id, CODE))
            .await;
        assert!(out.is_ok(), "a registrar failure must not fail the login");
    }
}
