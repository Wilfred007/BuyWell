//! The `UseCaseError` enum: application-level failures. It wraps `DomainError`
//! and adds orchestration failures (not found, rate limited, provider down). It
//! never mentions HTTP status codes — only `api` maps errors to HTTP (§5).

use kudicall_domain::DomainError;

/// A failure from an application use case.
#[derive(Debug, thiserror::Error)]
pub enum UseCaseError {
    /// A domain invariant was violated or input was invalid.
    #[error(transparent)]
    Domain(#[from] DomainError),

    /// The referenced OTP challenge does not exist (or is not the caller's).
    /// Kept distinct from the domain OTP errors so verify can return a single
    /// uniform 401 without being an oracle for *which* cause occurred.
    #[error("otp challenge not found")]
    OtpChallengeNotFound,

    /// A delivery acknowledgement batch was empty or larger than
    /// `acknowledge_delivery::MAX_ACK_BATCH`. Distinct from a rejection, which
    /// is a [`DomainError::ReceiptRejected`].
    #[error("invalid delivery acknowledgement batch")]
    InvalidReceiptBatch,

    /// The authenticated actor's own user record does not exist. This should
    /// never happen in practice — the caller's access token was already
    /// verified, which implies the user existed when it was issued — so this
    /// signals an internal inconsistency (e.g. a deleted account with a
    /// still-valid token), not a legitimate "resource not found" the client
    /// caused. Mapped to a 500 in `api`, not a 404 — see the mapping comment
    /// there for why.
    #[error("acting user record not found")]
    UserNotFound,

    /// The presented refresh token was unknown, idle-expired, or its session was
    /// revoked or past its absolute cap. Distinct from reuse so the edge can log
    /// them differently, but both map to one uniform 401 (not an oracle).
    #[error("refresh token invalid")]
    RefreshInvalid,

    /// A consumed (rotated) refresh token was replayed — a token-theft signal.
    /// The session family has been revoked. Maps to the same uniform 401 as
    /// `RefreshInvalid`.
    #[error("refresh token reuse detected")]
    RefreshReuseDetected,

    /// Too many OTP requests for this phone; retry after the given seconds.
    #[error("rate limited")]
    RateLimited {
        /// Seconds the caller should wait before retrying.
        retry_after_secs: i64,
    },

    /// The OTP could not be delivered (SMS provider failure). The source is for
    /// logs; the client sees only a generic delivery-failed code.
    #[error("otp delivery failed")]
    ProviderUnavailable(#[source] anyhow::Error),

    /// The supplied BVN was not exactly eleven ASCII decimal digits.
    #[error("invalid BVN format")]
    InvalidBvn,

    /// The identity provider processed but could not verify the supplied BVN.
    #[error("BVN verification failed")]
    BvnVerificationFailed,

    /// The caller's contact-discovery profile does not exist yet. Should not
    /// happen in practice — `VerifyOtp` registers one on every successful
    /// login via `PhoneHashRegistrar` — so this signals that every prior
    /// login's best-effort registration failed, not a legitimate "not found"
    /// the client caused. Mapped to a 500 in `api`, not a 404, for the same
    /// reason `UserNotFound` is.
    #[error("contact discovery profile not found")]
    ContactDiscoveryProfileNotFound,

    /// `AddCircleMember`'s target `user_id` does not resolve to a real user.
    /// Distinct from `UserNotFound`/`ContactDiscoveryProfileNotFound`: those
    /// are about the *caller's own* record being missing (an internal
    /// inconsistency, 500); this is the client naming a nonexistent id in the
    /// request body — a legitimate, client-caused 404.
    #[error("target user not found: {user_id}")]
    TargetUserNotFound {
        /// The id the client supplied that did not resolve.
        user_id: kudicall_common::UserId,
    },

    /// The idempotency key was reused with a different request. Neither
    /// replaying the first response nor executing the second is right, so the
    /// caller is refused. Maps to 409.
    #[error("idempotency key reused with different parameters")]
    IdempotencyConflict,

    /// An earlier attempt with this key is still running. The caller must not
    /// proceed — it would be a second movement — and must not be given the
    /// first one's answer, which does not exist yet. Maps to 409.
    #[error("a request with this idempotency key is still in flight")]
    IdempotencyInFlight,

    /// The acting user has no email on file, and the payment provider requires
    /// one to send a receipt to. A client-fixable 422, not an internal fault:
    /// email is optional on a phone-first account, so this is a legitimate
    /// "you need to add one" rather than a missing record.
    #[error("an email address is required before funding")]
    ProfileEmailRequired,

    /// The acting user has no wallet in the requested currency. Distinct from
    /// an empty wallet: there is nothing to debit at all.
    #[error("no wallet for user {user_id} in {currency}")]
    WalletNotFound {
        /// The user whose wallet is missing.
        user_id: kudicall_common::UserId,
        /// The currency asked for.
        currency: kudicall_common::Currency,
    },

    /// The acting user is neither the caller nor a callee on this call.
    /// Mirrors `control::require_participant`'s `ForbiddenError`.
    #[error("not a participant on this call")]
    NotACallParticipant,

    /// This dispatch kind does not support questionnaire replacement.
    #[error("questionnaire replacement is unsupported for this dispatch")]
    QuestionnaireUnsupportedDispatch,

    /// Calculator sharing requires an accepted call with an identified peer.
    #[error("call is not accepted for calculator sharing")]
    CallNotAccepted,

    /// Calculator text is blank or exceeds the bounded display payload.
    #[error("invalid calculator share")]
    InvalidCalculatorShare,

    /// A leave request named a user who has no connected presence row.
    #[error("call participant is not connected")]
    CallParticipantNotConnected,

    /// The call (or this callee's row of it) is already in a terminal state
    /// the attempted transition cannot follow. Mirrors
    /// `control::mark_declined`/`mark_accepted`'s "call already {status}"
    /// responses.
    #[error("call already {status}")]
    CallAlreadyTerminal {
        /// The status that blocked the transition.
        status: kudicall_domain::calls::CallStatus,
    },

    /// Someone else won the accept race on a fan-out/bulk call. Mirrors
    /// `AcceptOutcome::LostRace`.
    #[error("call already accepted by another recipient")]
    AcceptRaceLost {
        /// Who won.
        accepted_by: kudicall_common::UserId,
    },

    /// A bulk-dispatch accept/decline/reviewing signal arrived for a
    /// candidate that is no longer the one currently being rung — the ring
    /// window moved on. Mirrors legacy's "Your ring window has already
    /// expired".
    #[error("this ring window has already expired")]
    StaleDispatchAttempt,

    /// Every configured SIM trunk is at its concurrent-call cap.
    #[error("no PSTN trunk currently available")]
    NoSimAvailable,
    /// The target number belongs to an active app user and must use a normal call.
    #[error("offline contact is already on KudiCall")]
    OfflineContactIsOnApp,
    /// This offline-contact attempt was already claimed.
    #[error("offline call attempt already claimed")]
    OfflineCallDuplicate,
    /// The caller reached ten PSTN attempts for the UTC day.
    #[error("offline caller daily limit reached")]
    OfflineCallerRateLimited,
    /// The number received three PSTN attempts for the UTC day.
    #[error("offline target daily limit reached")]
    OfflineTargetRateLimited,

    /// A user attempted to start a direct call to their own account.
    #[error("cannot call yourself")]
    CannotCallSelf,

    /// Store and bulk call targets require a confirmed questionnaire.
    #[error("a questionnaire is required for this call target")]
    CallQuestionnaireRequired,

    /// A store fanout resolved no recipient other than the caller.
    #[error("call target has no callable recipients")]
    NoCallableRecipients,

    /// A busy store has no effective call-waiting configuration.
    #[error("store call settings not found")]
    StoreCallSettingsNotFound,

    /// The store does not accept waiting calls while all recipients are busy.
    #[error("call waiting is disabled for this store")]
    CallWaitingDisabled,

    /// Call waiting is enabled, but the store's queue feature is disabled.
    #[error("call queue is disabled for this store")]
    CallQueueDisabled,

    /// The store queue already contains its configured maximum callers.
    #[error("call queue is full")]
    CallQueueFull,

    /// The referenced queue entry does not exist.
    #[error("call queue entry not found")]
    CallQueueEntryNotFound,

    /// A queue entry reached its configured deadline before connection began.
    #[error("call queue entry expired: {queue_id}")]
    CallQueueEntryExpired {
        /// Queue entry whose deadline elapsed.
        queue_id: uuid::Uuid,
    },

    /// A terminal or incompatible queue state blocked the requested transition.
    #[error("call queue entry already resolved as {status:?}")]
    CallQueueEntryAlreadyResolved {
        /// State observed by the atomic repository operation.
        status: kudicall_domain::calls::CallQueueStatus,
    },

    /// The acting caller does not own the referenced queue entry.
    #[error("not authorized for this call queue entry")]
    CallQueueEntryNotAuthorized,

    /// A personalized recommendation path named a user other than the
    /// authenticated caller.
    #[error("not authorized to read these recommendations")]
    RecommendationOwnerMismatch,
}

#[cfg(test)]
mod tests {
    use super::*;
    use kudicall_domain::DomainError;

    #[test]
    fn domain_error_converts_via_from() {
        let e: UseCaseError = DomainError::OtpExpired.into();
        assert!(matches!(e, UseCaseError::Domain(DomainError::OtpExpired)));
    }

    #[test]
    fn rate_limited_carries_retry_after() {
        let e = UseCaseError::RateLimited {
            retry_after_secs: 60,
        };
        assert!(matches!(
            e,
            UseCaseError::RateLimited {
                retry_after_secs: 60
            }
        ));
    }

    #[test]
    fn refresh_errors_have_distinct_messages() {
        assert_eq!(
            UseCaseError::RefreshInvalid.to_string(),
            "refresh token invalid"
        );
        assert_eq!(
            UseCaseError::RefreshReuseDetected.to_string(),
            "refresh token reuse detected"
        );
    }

    #[test]
    fn provider_unavailable_preserves_source() {
        let e = UseCaseError::ProviderUnavailable(anyhow::anyhow!("termii 503"));
        // the message is generic; the source carries the detail for logs
        assert_eq!(e.to_string(), "otp delivery failed");
    }

    #[test]
    fn call_already_terminal_carries_status() {
        use kudicall_domain::calls::CallStatus;
        let e = UseCaseError::CallAlreadyTerminal {
            status: CallStatus::Ended,
        };
        assert!(matches!(
            e,
            UseCaseError::CallAlreadyTerminal {
                status: CallStatus::Ended
            }
        ));
        assert_eq!(e.to_string(), "call already ended");
    }

    #[test]
    fn accept_race_lost_carries_accepted_by() {
        let accepted_by = kudicall_common::UserId::generate();
        let e = UseCaseError::AcceptRaceLost { accepted_by };
        assert!(matches!(
            e,
            UseCaseError::AcceptRaceLost {
                accepted_by: got
            } if got == accepted_by
        ));
        assert_eq!(e.to_string(), "call already accepted by another recipient");
    }
}
