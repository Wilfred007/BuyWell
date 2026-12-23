//! The `RequestOtp` use case: validate the phone, enforce resend limits,
//! generate + hash a code, store the challenge, then (after the write) send the
//! code. The SMS send is **outside** any transaction (§2.1); a send failure
//! leaves an unconsumed challenge that simply expires.

use std::sync::Arc;

use kudicall_common::{Clock, OtpChallengeId};
use kudicall_domain::identity::{
    OtpChallenge, OtpChallengeRepository, OtpHasher, OtpPurpose, OtpSender, PhoneNumber,
};

use crate::error::UseCaseError;
use crate::identity::policy::OtpPolicy;

/// Input: the phone number to send a code to.
pub struct RequestOtpCommand {
    /// Raw phone string from the request; validated to E.164 here.
    pub phone: String,
}

/// Output: the challenge id to quote on verify, and the code's lifetime.
#[derive(Debug)]
pub struct RequestOtpResult {
    /// Identifier the client sends back to `verify-otp`.
    pub challenge_id: OtpChallengeId,
    /// Seconds until the code expires.
    pub expires_in_secs: i64,
}

/// Issues and sends a one-time code.
pub struct RequestOtp {
    repo: Arc<dyn OtpChallengeRepository>,
    sender: Arc<dyn OtpSender>,
    hasher: Arc<dyn OtpHasher>,
    clock: Arc<dyn Clock>,
    policy: OtpPolicy,
}

impl RequestOtp {
    /// Wire the use case with its ports and policy.
    pub fn new(
        repo: Arc<dyn OtpChallengeRepository>,
        sender: Arc<dyn OtpSender>,
        hasher: Arc<dyn OtpHasher>,
        clock: Arc<dyn Clock>,
        policy: OtpPolicy,
    ) -> Self {
        Self {
            repo,
            sender,
            hasher,
            clock,
            policy,
        }
    }

    /// Validate, rate-limit, store a challenge, and send the code.
    ///
    /// # Transaction boundary
    /// The challenge insert is its own atomic write; the SMS send happens
    /// afterwards, never inside a transaction (§2.1).
    ///
    /// # Errors
    /// - [`UseCaseError::Domain`] with `InvalidPhoneNumber` (422) on a bad phone.
    /// - [`UseCaseError::RateLimited`] (429) if the cooldown or hourly cap is hit.
    /// - [`UseCaseError::ProviderUnavailable`] (502) if the send fails.
    pub async fn execute(&self, cmd: RequestOtpCommand) -> Result<RequestOtpResult, UseCaseError> {
        let phone = PhoneNumber::parse(&cmd.phone)?;
        let now = self.clock.now();

        // Resend cooldown: any send within the cooldown window blocks.
        let cooldown_since = now - self.policy.resend_cooldown;
        if self
            .repo
            .count_recent_for_phone(&phone, cooldown_since)
            .await?
            >= 1
        {
            return Err(UseCaseError::RateLimited {
                retry_after_secs: self.policy.resend_cooldown.num_seconds(),
            });
        }
        // Hourly cap.
        let hour_since = now - chrono::Duration::hours(1);
        if self.repo.count_recent_for_phone(&phone, hour_since).await?
            >= self.policy.resend_cap_per_hour
        {
            return Err(UseCaseError::RateLimited {
                retry_after_secs: 3600,
            });
        }

        let code = self.hasher.generate();
        let hash = self.hasher.hash(&code);
        let challenge = OtpChallenge::new(
            OtpChallengeId::generate(),
            phone.clone(),
            hash,
            OtpPurpose::UserAuth,
            now,
            self.policy.code_ttl,
            self.policy.max_attempts,
        );
        let challenge_id = challenge.id;
        let expires_at = challenge.expires_at;

        self.repo.insert(&challenge).await?;

        // After the write, never inside a transaction (§2.1).
        self.sender
            .send(&phone, &code)
            .await
            .map_err(|e| UseCaseError::ProviderUnavailable(anyhow::anyhow!(e)))?;

        Ok(RequestOtpResult {
            challenge_id,
            expires_in_secs: (expires_at - now).num_seconds().max(0),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::testing::*;
    use chrono::{Duration, TimeZone, Utc};
    use kudicall_common::TestClock;
    use kudicall_domain::identity::OtpCode;
    use std::sync::{Arc, Mutex};

    fn t0() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn build(store: SharedStore, clock: Arc<TestClock>, fail_send: bool) -> RequestOtp {
        RequestOtp::new(
            Arc::new(InMemoryOtpChallengeRepo {
                store: store.clone(),
            }),
            Arc::new(FakeOtpSender {
                store,
                fail: fail_send,
            }),
            Arc::new(FakeOtpHasher {
                next_code: OtpCode::parse("135790").unwrap(),
            }),
            clock,
            OtpPolicy::default(),
        )
    }

    #[tokio::test]
    async fn creates_a_challenge_and_sends_the_code() {
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        let clock = Arc::new(TestClock::new(t0()));
        let uc = build(store.clone(), clock, false);

        let out = uc
            .execute(RequestOtpCommand {
                phone: "+2348012345678".into(),
            })
            .await
            .unwrap();
        assert_eq!(out.expires_in_secs, 300);

        let s = store.lock().unwrap();
        assert_eq!(s.challenges.len(), 1);
        assert_eq!(s.challenges[0].id, out.challenge_id);
        // the code was sent, and the stored hash is of that code (fake hasher)
        assert_eq!(
            s.sent,
            vec![("+2348012345678".to_string(), "135790".to_string())]
        );
    }

    #[tokio::test]
    async fn invalid_phone_is_a_domain_error() {
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        let clock = Arc::new(TestClock::new(t0()));
        let uc = build(store, clock, false);
        let err = uc
            .execute(RequestOtpCommand {
                phone: "not-a-phone".into(),
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(kudicall_domain::DomainError::InvalidPhoneNumber)
        ));
    }

    #[tokio::test]
    async fn send_failure_is_provider_unavailable() {
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        let clock = Arc::new(TestClock::new(t0()));
        let uc = build(store.clone(), clock, true);
        let err = uc
            .execute(RequestOtpCommand {
                phone: "+2348012345678".into(),
            })
            .await
            .unwrap_err();
        assert!(matches!(err, UseCaseError::ProviderUnavailable(_)));
        // the challenge was still stored (it simply expires unused)
        assert_eq!(store.lock().unwrap().challenges.len(), 1);
    }

    #[tokio::test]
    async fn cooldown_blocks_a_second_send_within_60s() {
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        let clock = Arc::new(TestClock::new(t0()));
        let uc = build(store.clone(), clock.clone(), false);
        uc.execute(RequestOtpCommand {
            phone: "+2348012345678".into(),
        })
        .await
        .unwrap();
        clock.advance(Duration::seconds(30)); // still inside the 60s cooldown
        let err = uc
            .execute(RequestOtpCommand {
                phone: "+2348012345678".into(),
            })
            .await
            .unwrap_err();
        assert!(matches!(err, UseCaseError::RateLimited { .. }));
    }

    #[tokio::test]
    async fn hourly_cap_blocks_the_sixth_send() {
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        let clock = Arc::new(TestClock::new(t0()));
        let uc = build(store.clone(), clock.clone(), false);
        // five sends spaced past the cooldown but within the hour
        for i in 0..5 {
            clock.set(t0() + Duration::seconds(70 * i));
            uc.execute(RequestOtpCommand {
                phone: "+2348012345678".into(),
            })
            .await
            .unwrap();
        }
        clock.set(t0() + Duration::seconds(70 * 5));
        let err = uc
            .execute(RequestOtpCommand {
                phone: "+2348012345678".into(),
            })
            .await
            .unwrap_err();
        assert!(matches!(err, UseCaseError::RateLimited { .. }));
    }
}
