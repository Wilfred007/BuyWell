//! The `AdminLogin` use case: step 1 of admin 2FA. Verify email+password
//! (Argon2, constant-work, lockout), and on success issue + email a
//! second-factor OTP. The response is uniform — unknown email, wrong password,
//! locked account, and success all return `Ok(())` — so it is not an oracle for
//! whether an admin exists (§2.3). The api layer (Adm-d) renders one 202 body.

use std::sync::Arc;

use kudicall_common::{Clock, OtpChallengeId};
use kudicall_domain::identity::{
    AdminOtpChallenge, AdminOtpChallengeRepository, AdminRepository, Email, EmailOtpSender,
    OtpHasher, PasswordHash, PasswordHasher,
};

use crate::error::UseCaseError;
use crate::identity::policy::AdminAuthPolicy;

/// Input: the admin's email and the candidate password.
pub struct AdminLoginCommand {
    /// Raw email string; validated here.
    pub email: String,
    /// Candidate password (arbitrary string; verified, not strength-checked).
    pub password: String,
}

/// Step 1 of admin login: password check + second-factor OTP issuance.
pub struct AdminLogin {
    admins: Arc<dyn AdminRepository>,
    hasher: Arc<dyn PasswordHasher>,
    otp_hasher: Arc<dyn OtpHasher>,
    challenges: Arc<dyn AdminOtpChallengeRepository>,
    email_sender: Arc<dyn EmailOtpSender>,
    clock: Arc<dyn Clock>,
    policy: AdminAuthPolicy,
    /// A precomputed hash of a random secret, verified against when no admin
    /// matches — constant work so the response time does not reveal existence.
    dummy_hash: PasswordHash,
}

impl AdminLogin {
    /// Wire the use case. `dummy_hash` is any real hash of a random string
    /// (the server builds it once at startup via the same hasher).
    #[allow(clippy::too_many_arguments)] // one-time DI wiring; each port is distinct
    pub fn new(
        admins: Arc<dyn AdminRepository>,
        hasher: Arc<dyn PasswordHasher>,
        otp_hasher: Arc<dyn OtpHasher>,
        challenges: Arc<dyn AdminOtpChallengeRepository>,
        email_sender: Arc<dyn EmailOtpSender>,
        clock: Arc<dyn Clock>,
        policy: AdminAuthPolicy,
        dummy_hash: PasswordHash,
    ) -> Self {
        Self {
            admins,
            hasher,
            otp_hasher,
            challenges,
            email_sender,
            clock,
            policy,
            dummy_hash,
        }
    }

    /// Verify credentials and, on success, issue + email a second-factor OTP.
    ///
    /// # Errors
    /// - [`UseCaseError::Domain`] with `InvalidEmail` (422) — a malformed email
    ///   is the client's own input, not an existence oracle.
    /// - [`UseCaseError::ProviderUnavailable`] (502) if the email send fails.
    ///
    /// All credential outcomes (unknown email, wrong password, locked, success)
    /// return `Ok(())`.
    pub async fn execute(&self, cmd: AdminLoginCommand) -> Result<(), UseCaseError> {
        let email = Email::parse(&cmd.email)?;
        let now = self.clock.now();

        let admin = self.admins.find_by_email(&email).await?;

        // Constant-work password check on every path.
        let mut admin = match admin {
            Some(a) if a.is_locked(now) => {
                // Locked: still verify against the real hash for timing, then
                // respond uniformly without touching state.
                let _ignored = self.hasher.verify(&cmd.password, &a.password_hash);
                return Ok(());
            }
            Some(a) => {
                if self.hasher.verify(&cmd.password, &a.password_hash) {
                    a // verified
                } else {
                    let mut a = a;
                    a.register_failed_attempt(
                        now,
                        self.policy.lockout_threshold,
                        self.policy.lockout_cooldown,
                    );
                    self.admins.save_auth_state(&a).await?;
                    return Ok(());
                }
            }
            None => {
                // No such admin: dummy verify for constant work, then uniform Ok.
                let _ignored = self.hasher.verify(&cmd.password, &self.dummy_hash);
                return Ok(());
            }
        };

        // Verified: clear lockout state, then issue + email the second factor.
        admin.reset_lockout();
        self.admins.save_auth_state(&admin).await?;

        let code = self.otp_hasher.generate();
        let hash = self.otp_hasher.hash(&code);
        let challenge = AdminOtpChallenge::new(
            OtpChallengeId::generate(),
            admin.id,
            hash,
            now,
            self.policy.code_ttl,
            self.policy.otp_max_attempts,
        );
        self.challenges.insert(&challenge).await?;

        self.email_sender
            .send(&admin.email, &code)
            .await
            .map_err(|e| UseCaseError::ProviderUnavailable(anyhow::anyhow!(e)))?;

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::testing::*;
    use chrono::{TimeZone, Utc};
    use kudicall_common::{AdminId, TestClock};
    use kudicall_domain::identity::{
        Admin, AdminRole, Email, OtpCode, PasswordHash, PlaintextPassword,
    };
    use std::sync::{Arc, Mutex};

    fn t0() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    // Fake hasher stores "hash:<pw>"; this is the stored hash for a password.
    fn stored_hash(pw: &str) -> PasswordHash {
        FakePasswordHasher.hash(&PlaintextPassword::parse(pw).unwrap())
    }

    fn seed_admin(store: &SharedStore, email: &str, pw: &str) -> AdminId {
        let id = AdminId::generate();
        store.lock().unwrap().admins.push(Admin::register(
            id,
            Email::parse(email).unwrap(),
            stored_hash(pw),
            AdminRole::SuperAdmin,
            t0(),
        ));
        id
    }

    fn build(store: SharedStore, clock: Arc<TestClock>, fail_email: bool) -> AdminLogin {
        AdminLogin::new(
            Arc::new(InMemoryAdminRepo {
                store: store.clone(),
            }),
            Arc::new(FakePasswordHasher),
            Arc::new(FakeOtpHasher {
                next_code: OtpCode::parse("246802").unwrap(),
            }),
            Arc::new(InMemoryAdminOtpChallengeRepo {
                store: store.clone(),
            }),
            Arc::new(FakeEmailOtpSender {
                store,
                fail: fail_email,
            }),
            clock,
            AdminAuthPolicy::default(),
            PasswordHash::new("hash:__dummy__".to_string()),
        )
    }

    fn cmd(email: &str, pw: &str) -> AdminLoginCommand {
        AdminLoginCommand {
            email: email.into(),
            password: pw.into(),
        }
    }

    #[tokio::test]
    async fn success_issues_and_emails_an_otp() {
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        seed_admin(&store, "admin@kudicall.com", "correcthorse1");
        let uc = build(store.clone(), Arc::new(TestClock::new(t0())), false);

        uc.execute(cmd("admin@kudicall.com", "correcthorse1"))
            .await
            .unwrap();

        let s = store.lock().unwrap();
        assert_eq!(s.admin_challenges.len(), 1);
        assert_eq!(
            s.emails_sent,
            vec![("admin@kudicall.com".to_string(), "246802".to_string())]
        );
    }

    #[tokio::test]
    async fn wrong_password_is_uniform_ok_and_records_a_failed_attempt() {
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        let id = seed_admin(&store, "admin@kudicall.com", "correcthorse1");
        let uc = build(store.clone(), Arc::new(TestClock::new(t0())), false);

        uc.execute(cmd("admin@kudicall.com", "wrongpassword"))
            .await
            .unwrap(); // Ok, not Err

        let s = store.lock().unwrap();
        assert!(s.admin_challenges.is_empty(), "no OTP on wrong password");
        assert!(s.emails_sent.is_empty());
        let a = s.admins.iter().find(|a| a.id == id).unwrap();
        assert_eq!(a.failed_attempts, 1);
    }

    #[tokio::test]
    async fn unknown_email_is_uniform_ok_with_no_side_effects() {
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        let uc = build(store.clone(), Arc::new(TestClock::new(t0())), false);

        uc.execute(cmd("nobody@kudicall.com", "whatever12345"))
            .await
            .unwrap(); // Ok

        let s = store.lock().unwrap();
        assert!(s.admin_challenges.is_empty());
        assert!(s.emails_sent.is_empty());
        assert!(s.admins.is_empty());
    }

    #[tokio::test]
    async fn locks_out_after_threshold_then_stays_uniform() {
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        let id = seed_admin(&store, "admin@kudicall.com", "correcthorse1");
        let uc = build(store.clone(), Arc::new(TestClock::new(t0())), false);

        for _ in 0..5 {
            uc.execute(cmd("admin@kudicall.com", "wrongpassword"))
                .await
                .unwrap();
        }
        // 5th failure locks. Even the correct password now returns Ok without
        // issuing an OTP (locked path).
        uc.execute(cmd("admin@kudicall.com", "correcthorse1"))
            .await
            .unwrap();

        let s = store.lock().unwrap();
        assert!(
            s.admin_challenges.is_empty(),
            "locked: no OTP even with correct password"
        );
        let a = s.admins.iter().find(|a| a.id == id).unwrap();
        assert!(a.locked_until.is_some());
    }

    #[tokio::test]
    async fn bad_email_format_is_a_domain_error() {
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        let uc = build(store, Arc::new(TestClock::new(t0())), false);
        let err = uc
            .execute(cmd("not-an-email", "whatever12345"))
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(kudicall_domain::DomainError::InvalidEmail)
        ));
    }

    #[tokio::test]
    async fn email_send_failure_is_provider_unavailable() {
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        seed_admin(&store, "admin@kudicall.com", "correcthorse1");
        let uc = build(store.clone(), Arc::new(TestClock::new(t0())), true);

        let err = uc
            .execute(cmd("admin@kudicall.com", "correcthorse1"))
            .await
            .unwrap_err();
        assert!(matches!(err, UseCaseError::ProviderUnavailable(_)));
        // the challenge was still stored (it simply expires unused)
        assert_eq!(store.lock().unwrap().admin_challenges.len(), 1);
    }
}
