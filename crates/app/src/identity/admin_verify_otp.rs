//! The `AdminVerifyOtp` use case: step 2 of admin 2FA. Verify the emailed OTP
//! against the admin's latest challenge under a row lock, consume it single-use,
//! open a rotating-refresh admin session, and issue an admin access token plus
//! the first refresh token. Mirrors the user `VerifyOtp`; the token is signed
//! after commit (no I/O in the transaction, §2.1).

use std::sync::Arc;

use kudicall_common::{Clock, RefreshTokenId, SessionId};
use kudicall_domain::identity::{
    AccessToken, Admin, AdminSession, AdminUnitOfWork, Email, OtpCode, OtpHasher, RefreshToken,
    RefreshTokenGenerator, RefreshTokenHasher, RefreshTokenRecord, TokenIssuer,
};

use crate::error::UseCaseError;
use crate::identity::policy::SessionPolicy;

/// Input: the admin's email and the emailed OTP code.
pub struct AdminVerifyOtpCommand {
    /// Raw email; validated here.
    pub email: String,
    /// Raw six-digit code; format-validated here.
    pub code: String,
}

/// Output: the admin access token, the admin, and the first refresh token.
#[derive(Debug)]
pub struct AdminVerifyOtpResult {
    /// The signed admin access token and its expiry.
    pub access_token: AccessToken,
    /// The authenticated admin.
    pub admin: Admin,
    /// Seconds until the access token expires.
    pub expires_in_secs: i64,
    /// The raw refresh token (returned once, to its owner).
    pub refresh_token: RefreshToken,
    /// Seconds until the refresh token's idle expiry.
    pub refresh_expires_in_secs: i64,
}

/// Verifies an admin OTP, opens a session, and issues the token pair.
pub struct AdminVerifyOtp {
    uow: Arc<dyn AdminUnitOfWork>,
    otp_hasher: Arc<dyn OtpHasher>,
    token_issuer: Arc<dyn TokenIssuer>,
    refresh_generator: Arc<dyn RefreshTokenGenerator>,
    refresh_hasher: Arc<dyn RefreshTokenHasher>,
    clock: Arc<dyn Clock>,
    session_policy: SessionPolicy,
}

impl AdminVerifyOtp {
    /// Wire the use case with its ports and session policy.
    pub fn new(
        uow: Arc<dyn AdminUnitOfWork>,
        otp_hasher: Arc<dyn OtpHasher>,
        token_issuer: Arc<dyn TokenIssuer>,
        refresh_generator: Arc<dyn RefreshTokenGenerator>,
        refresh_hasher: Arc<dyn RefreshTokenHasher>,
        clock: Arc<dyn Clock>,
        session_policy: SessionPolicy,
    ) -> Self {
        Self {
            uow,
            otp_hasher,
            token_issuer,
            refresh_generator,
            refresh_hasher,
            clock,
            session_policy,
        }
    }

    /// Verify the second factor and complete admin sign-in.
    ///
    /// # Transaction boundary
    /// One transaction covers: lock the latest challenge (`FOR UPDATE`), the
    /// verifiability + hash checks, the failed-attempt increment or the consume,
    /// the session open, and the first refresh-token insert. The admin token is
    /// issued **after** commit (pure signing, §2.1).
    ///
    /// # Errors
    /// - [`UseCaseError::Domain`] `InvalidEmail`/`InvalidOtpFormat` (422),
    ///   `OtpExpired`/`OtpConsumed`/`OtpMismatch` (401), `OtpMaxAttempts` (429).
    /// - [`UseCaseError::OtpChallengeNotFound`] (401) if the admin or an active
    ///   challenge is unknown (uniform — not an existence oracle).
    pub async fn execute(
        &self,
        cmd: AdminVerifyOtpCommand,
    ) -> Result<AdminVerifyOtpResult, UseCaseError> {
        let email = Email::parse(&cmd.email)?;
        let code = OtpCode::parse(&cmd.code)?;
        let now = self.clock.now();

        let mut tx = self.uow.begin().await?;

        let admin = tx
            .find_admin_by_email(&email)
            .await?
            .ok_or(UseCaseError::OtpChallengeNotFound)?;

        let mut challenge = tx
            .find_latest_admin_challenge_for_update(admin.id)
            .await?
            .ok_or(UseCaseError::OtpChallengeNotFound)?;

        challenge.can_verify(now)?;

        if !self.otp_hasher.verify(&code, &challenge.code_hash) {
            challenge.register_failed_attempt();
            tx.save_admin_challenge(&challenge).await?;
            tx.commit().await?;
            return Err(UseCaseError::Domain(
                kudicall_domain::DomainError::OtpMismatch,
            ));
        }

        challenge.consume(now);
        tx.save_admin_challenge(&challenge).await?;

        let session = AdminSession::open(
            SessionId::generate(),
            admin.id,
            now,
            self.session_policy.absolute_ttl,
            None,
            None,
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
        tx.create_admin_session(&session).await?;
        tx.insert_admin_refresh_token(&refresh_record).await?;
        tx.commit().await?;

        // After commit: pure signing, no I/O inside the transaction.
        let access_token = self.token_issuer.issue_admin_access(&admin)?;
        let expires_in_secs = access_token.expires_in_secs(now);

        Ok(AdminVerifyOtpResult {
            access_token,
            admin,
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
    use kudicall_common::{AdminId, OtpChallengeId, TestClock};
    use kudicall_domain::identity::{
        Admin, AdminOtpChallenge, AdminRole, Email, OtpCode, OtpHasher, PasswordHash,
    };
    use std::sync::{Arc, Mutex};

    const EMAIL: &str = "admin@kudicall.com";
    const CODE: &str = "424242";

    fn t0() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    /// Seed an admin + a challenge for CODE; return the store.
    fn seed(ttl_secs: i64, max_attempts: i32) -> SharedStore {
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        let admin_id = AdminId::generate();
        let hasher = FakeOtpHasher {
            next_code: OtpCode::parse(CODE).unwrap(),
        };
        {
            let mut s = store.lock().unwrap();
            s.admins.push(Admin::register(
                admin_id,
                Email::parse(EMAIL).unwrap(),
                PasswordHash::new("hash:x".to_string()),
                AdminRole::SuperAdmin,
                t0(),
            ));
            s.admin_challenges.push(AdminOtpChallenge::new(
                OtpChallengeId::generate(),
                admin_id,
                hasher.hash(&OtpCode::parse(CODE).unwrap()),
                t0(),
                Duration::seconds(ttl_secs),
                max_attempts,
            ));
        }
        store
    }

    fn build(store: SharedStore, clock: Arc<TestClock>) -> AdminVerifyOtp {
        AdminVerifyOtp::new(
            Arc::new(InMemoryAdminUnitOfWork { store }),
            Arc::new(FakeOtpHasher {
                next_code: OtpCode::parse(CODE).unwrap(),
            }),
            Arc::new(FakeTokenIssuer {
                expires_at: t0() + Duration::minutes(15),
            }),
            Arc::new(FakeRefreshTokenGenerator::new()),
            Arc::new(FakeRefreshTokenHasher),
            clock,
            SessionPolicy::default(),
        )
    }

    fn cmd(code: &str) -> AdminVerifyOtpCommand {
        AdminVerifyOtpCommand {
            email: EMAIL.into(),
            code: code.into(),
        }
    }

    #[tokio::test]
    async fn correct_code_opens_a_session_and_issues_tokens() {
        let store = seed(600, 5);
        let uc = build(store.clone(), Arc::new(TestClock::new(t0())));

        let out = uc.execute(cmd(CODE)).await.unwrap();
        assert!(out.access_token.token.contains("admin-token-for-"));
        assert_eq!(out.refresh_token.expose(), "refresh-0");

        let s = store.lock().unwrap();
        assert_eq!(s.admin_sessions.len(), 1);
        assert_eq!(s.admin_refresh_tokens.len(), 1);
        assert!(
            s.admin_challenges[0].consumed_at.is_some(),
            "challenge consumed"
        );
    }

    #[tokio::test]
    async fn wrong_code_is_mismatch_and_records_an_attempt() {
        let store = seed(600, 5);
        let uc = build(store.clone(), Arc::new(TestClock::new(t0())));

        let err = uc.execute(cmd("999999")).await.unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(kudicall_domain::DomainError::OtpMismatch)
        ));
        let s = store.lock().unwrap();
        assert!(s.admin_sessions.is_empty());
        assert_eq!(s.admin_challenges[0].attempts, 1);
    }

    #[tokio::test]
    async fn expired_challenge_is_rejected() {
        let store = seed(60, 5);
        let clock = Arc::new(TestClock::new(t0() + Duration::seconds(61)));
        let uc = build(store, clock);
        let err = uc.execute(cmd(CODE)).await.unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(kudicall_domain::DomainError::OtpExpired)
        ));
    }

    #[tokio::test]
    async fn unknown_admin_is_uniform_not_found() {
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        let uc = build(store, Arc::new(TestClock::new(t0())));
        let err = uc.execute(cmd(CODE)).await.unwrap_err();
        assert!(matches!(err, UseCaseError::OtpChallengeNotFound));
    }
}
