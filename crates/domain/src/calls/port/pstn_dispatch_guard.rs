//! The [`PstnDispatchGuard`] port: PSTN fallback's dedup and SIM-selection
//! state. Round-robin/dedup/rate-limit *policy* lives in `app`
//! (`TriggerPstnFallback`) per the spec §3.4; this port is the minimal
//! stateful primitive that policy needs, mirroring `pstn_fallback_service.
//! rs`'s Redis `SET NX EX` dedup and per-SIM usage counter.

use kudicall_common::UserId;

use crate::error::DomainError;

/// Result of atomically claiming a PSTN fallback dispatch and reserving a
/// SIM trunk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClaimAndReserveSimOutcome {
    /// The dedup claim succeeded and a SIM trunk was reserved for the call.
    Reserved {
        /// The chosen SIM trunk identifier.
        sim: String,
    },
    /// The `(channel_id, callee_user_id)` pair was already claimed inside the
    /// dedup window.
    Duplicate,
    /// No SIM trunk had capacity, so the attempt remains retryable.
    NoSimAvailable,
}

/// Result of atomically rate-limiting and reserving a PSTN call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OfflineCallClaimOutcome {
    /// Both daily limits passed and this SIM was reserved.
    Reserved {
        /// Chosen configured SIM identifier.
        sim: String,
    },
    /// The caller already used this attempt id.
    Duplicate,
    /// The caller reached the configured daily maximum.
    CallerRateLimited,
    /// The target reached the configured daily maximum.
    TargetRateLimited,
    /// No configured SIM currently has capacity.
    NoSimAvailable,
}

impl ClaimAndReserveSimOutcome {
    /// The reserved SIM, when the attempt succeeded.
    pub fn reserved_sim(&self) -> Option<&str> {
        match self {
            Self::Reserved { sim } => Some(sim.as_str()),
            Self::Duplicate | Self::NoSimAvailable => None,
        }
    }
}

/// Dedup and SIM-selection state for PSTN fallback.
#[async_trait::async_trait]
pub trait PstnDispatchGuard: Send + Sync {
    /// Atomically claim the right to dial `callee_user_id` for `channel_id`
    /// and reserve a SIM trunk in one step. This keeps duplicate detection
    /// and capacity failure aligned with legacy PSTN fallback semantics:
    /// duplicates must not consume a SIM, and a full SIM pool must not burn
    /// the five-minute dedup claim.
    async fn claim_and_reserve(
        &self,
        channel_id: &str,
        callee_user_id: UserId,
    ) -> Result<ClaimAndReserveSimOutcome, DomainError>;

    /// Claim a registered callee fallback with shared caller/phone daily limits.
    /// Uses the channel/callee dedup window and shared SIM capacity atomically.
    async fn claim_registered_call(
        &self,
        channel_id: &str,
        callee_id: UserId,
        caller_id: UserId,
        target_phone: &str,
        day: &str,
    ) -> Result<OfflineCallClaimOutcome, DomainError>;

    /// Atomically enforce both daily abuse limits and reserve shared SIM
    /// capacity for an offline-contact attempt.
    async fn claim_offline_call(
        &self,
        attempt_id: &str,
        caller_id: UserId,
        target_phone: &str,
        day: &str,
    ) -> Result<OfflineCallClaimOutcome, DomainError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claim_and_reserve_outcome_only_exposes_a_sim_for_successful_reservations() {
        assert_eq!(
            ClaimAndReserveSimOutcome::Reserved {
                sim: "sim-1".to_string(),
            }
            .reserved_sim(),
            Some("sim-1")
        );
        assert_eq!(ClaimAndReserveSimOutcome::Duplicate.reserved_sim(), None);
        assert_eq!(
            ClaimAndReserveSimOutcome::NoSimAvailable.reserved_sim(),
            None
        );
    }
}
