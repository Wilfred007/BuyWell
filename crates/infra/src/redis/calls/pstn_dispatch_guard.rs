//! [`RedisPstnDispatchGuard`]: the real, Redis-backed implementation of
//! [`PstnDispatchGuard`]. Strengthens legacy `pstn_fallback_service.rs`'s
//! separate `SET NX EX` (dedup) / `INCR` (round-robin) / `GET`+`INCR`+
//! `EXPIRE` (per-SIM capacity) calls into one atomic Lua script, so a
//! duplicate claim never burns SIM capacity and a full SIM pool never burns
//! the dedup claim — see `artifacts/plans/2026-08-31-phase14-c-infra-adapters.md`
//! grounding finding 6.

use std::time::Duration;

use async_trait::async_trait;
use kudicall_common::UserId;
use kudicall_domain::calls::port::{
    ClaimAndReserveSimOutcome, OfflineCallClaimOutcome, PstnDispatchGuard,
};
use kudicall_domain::DomainError;
use redis::aio::ConnectionManager;
use redis::Script;

/// One atomic claim of the dedup key plus round-robin SIM reservation.
///
/// `KEYS[1]` — dedup key. `KEYS[2]` — round-robin cursor key.
/// `ARGV[1]` — dedup TTL (seconds). `ARGV[2]` — per-SIM reservation TTL
/// (seconds). `ARGV[3]` — per-SIM capacity. `ARGV[4]` — SIM count `N`.
/// `ARGV[5..=4+N]` — the `N` SIM identifiers, in configured order.
/// `ARGV[5+N]` — the per-SIM usage key prefix.
///
/// Returns a two-element array `{"duplicate"}`, `{"no_sim_available"}`, or
/// `{"reserved", sim_id}`. The dedup key is set only on the `"reserved"`
/// path, and only after a SIM has actually been reserved — a duplicate
/// check never touches capacity, and a full pool never burns the dedup
/// claim.
const CLAIM_AND_RESERVE_SCRIPT: &str = r"
if redis.call('EXISTS', KEYS[1]) == 1 then
  return {'duplicate'}
end

local dedup_ttl = tonumber(ARGV[1])
local reservation_ttl = tonumber(ARGV[2])
local capacity = tonumber(ARGV[3])
local sim_count = tonumber(ARGV[4])
local usage_prefix = ARGV[5 + sim_count]

local start = redis.call('INCR', KEYS[2])
for i = 0, sim_count - 1 do
  local idx = ((start + i - 1) % sim_count) + 1
  local sim_id = ARGV[4 + idx]
  local usage_key = usage_prefix .. sim_id
  local current = tonumber(redis.call('GET', usage_key) or '0')
  if current < capacity then
    local new_count = redis.call('INCR', usage_key)
    if new_count == 1 then
      redis.call('EXPIRE', usage_key, reservation_ttl)
    end
    redis.call('SET', KEYS[1], '1', 'EX', dedup_ttl)
    return {'reserved', sim_id}
  end
end

return {'no_sim_available'}
";

const CLAIM_OFFLINE_SCRIPT: &str = r"
if redis.call('EXISTS', KEYS[1]) == 1 then return {'duplicate'} end
local caller_count = tonumber(redis.call('GET', KEYS[2]) or '0')
if caller_count >= tonumber(ARGV[1]) then return {'caller_limited'} end
local target_count = tonumber(redis.call('GET', KEYS[3]) or '0')
if target_count >= tonumber(ARGV[2]) then return {'target_limited'} end
local start = redis.call('INCR', KEYS[4])
local sim_count = tonumber(ARGV[5])
local usage_prefix = ARGV[6 + sim_count]
for i = 0, sim_count - 1 do
  local idx = ((start + i - 1) % sim_count) + 1
  local sim_id = ARGV[5 + idx]
  local usage_key = usage_prefix .. sim_id
  local current = tonumber(redis.call('GET', usage_key) or '0')
  if current < tonumber(ARGV[3]) then
    local usage = redis.call('INCR', usage_key)
    if usage == 1 then redis.call('EXPIRE', usage_key, tonumber(ARGV[4])) end
    local callers = redis.call('INCR', KEYS[2])
    if callers == 1 then redis.call('EXPIRE', KEYS[2], 172800) end
    local targets = redis.call('INCR', KEYS[3])
    if targets == 1 then redis.call('EXPIRE', KEYS[3], 172800) end
    redis.call('SET', KEYS[1], '1', 'EX', tonumber(ARGV[7 + sim_count]))
    return {'reserved', sim_id}
  end
end
return {'no_sim_available'}
";

/// Redis-backed [`PstnDispatchGuard`]. One atomic Lua script per
/// [`claim_and_reserve`](PstnDispatchGuard::claim_and_reserve) call — see
/// [`CLAIM_AND_RESERVE_SCRIPT`].
///
/// All Redis keys are namespaced under a caller-supplied `key_prefix`
/// (dedup, round-robin cursor, and per-SIM usage counters alike). A real
/// deployment uses one fixed prefix for the one PSTN dispatch guard the
/// whole app shares — round-robin fairness and capacity accounting are only
/// meaningful across a single shared cursor and set of usage counters.
/// Tests use a fresh random prefix per guard so concurrent test runs never
/// contend over the same round-robin cursor or usage counters.
pub struct RedisPstnDispatchGuard {
    connection: ConnectionManager,
    script: Script,
    offline_script: Script,
    sim_ids: Vec<String>,
    dedup_ttl_secs: u64,
    reservation_ttl_secs: u64,
    capacity: u32,
    cursor_key: String,
    usage_key_prefix: String,
    dedup_key_prefix: String,
}

impl RedisPstnDispatchGuard {
    /// Connect to `redis_url` and validate the guard's configuration.
    ///
    /// `sim_ids` must be non-empty; `dedup_ttl`, `reservation_ttl`, and
    /// `capacity` must be non-zero. These are constructor inputs, not
    /// environment reads — the caller (composition root) is responsible for
    /// resolving them from validated configuration. `key_prefix` namespaces
    /// every Redis key this guard touches; pass the same prefix across
    /// restarts to keep the round-robin cursor and capacity accounting
    /// consistent.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`] if `redis_url` is invalid, the connection
    /// cannot be established, or the configuration is invalid (empty SIM
    /// list, or a zero TTL/capacity).
    pub async fn connect(
        redis_url: &str,
        key_prefix: &str,
        sim_ids: Vec<String>,
        dedup_ttl: Duration,
        reservation_ttl: Duration,
        capacity: u32,
    ) -> Result<Self, DomainError> {
        if sim_ids.is_empty() {
            return Err(DomainError::Storage(
                "PstnDispatchGuard requires at least one configured SIM identifier".to_string(),
            ));
        }
        if dedup_ttl.is_zero() {
            return Err(DomainError::Storage(
                "PstnDispatchGuard dedup TTL must be non-zero".to_string(),
            ));
        }
        if reservation_ttl.is_zero() {
            return Err(DomainError::Storage(
                "PstnDispatchGuard reservation TTL must be non-zero".to_string(),
            ));
        }
        if capacity == 0 {
            return Err(DomainError::Storage(
                "PstnDispatchGuard per-SIM capacity must be non-zero".to_string(),
            ));
        }

        let client = redis::Client::open(redis_url)
            .map_err(|error| DomainError::Storage(format!("invalid REDIS_URL: {error}")))?;
        let connection = client.get_connection_manager().await.map_err(|error| {
            DomainError::Storage(format!(
                "could not open the PSTN dispatch guard connection: {error}"
            ))
        })?;

        Ok(Self {
            connection,
            script: Script::new(CLAIM_AND_RESERVE_SCRIPT),
            offline_script: Script::new(CLAIM_OFFLINE_SCRIPT),
            sim_ids,
            dedup_ttl_secs: dedup_ttl.as_secs(),
            reservation_ttl_secs: reservation_ttl.as_secs(),
            capacity,
            cursor_key: format!("{key_prefix}:sim_cursor"),
            usage_key_prefix: format!("{key_prefix}:sim_usage:"),
            dedup_key_prefix: format!("{key_prefix}:dedup:"),
        })
    }

    fn dedup_key(&self, channel_id: &str, callee_user_id: UserId) -> String {
        format!(
            "{}{channel_id}:{}",
            self.dedup_key_prefix,
            callee_user_id.as_uuid()
        )
    }
}

impl RedisPstnDispatchGuard {
    async fn claim_limited(
        &self,
        dedup: String,
        dedup_ttl: u64,
        caller_id: UserId,
        target_phone: &str,
        day: &str,
    ) -> Result<OfflineCallClaimOutcome, DomainError> {
        let mut connection = self.connection.clone();
        // Preserve existing keys so switching PSTN flows cannot reset daily budgets.
        let caller = format!(
            "{}offline:caller:{}:{day}",
            self.dedup_key_prefix,
            caller_id.as_uuid()
        );
        let target = format!(
            "{}offline:target:{target_phone}:{day}",
            self.dedup_key_prefix
        );
        let mut invocation = self.offline_script.key(dedup);
        invocation
            .key(caller)
            .key(target)
            .key(&self.cursor_key)
            .arg(10_u32)
            .arg(3_u32)
            .arg(self.capacity)
            .arg(self.reservation_ttl_secs)
            .arg(self.sim_ids.len());
        for sim in &self.sim_ids {
            invocation.arg(sim);
        }
        invocation.arg(&self.usage_key_prefix).arg(dedup_ttl);
        let result: Vec<String> =
            invocation
                .invoke_async(&mut connection)
                .await
                .map_err(|error| {
                    DomainError::Storage(format!("offline-call guard script failed: {error}"))
                })?;
        match result.first().map(String::as_str) {
            Some("reserved") => Ok(OfflineCallClaimOutcome::Reserved {
                sim: result.get(1).cloned().ok_or_else(|| {
                    DomainError::Storage("offline-call guard omitted reserved SIM".to_string())
                })?,
            }),
            Some("duplicate") => Ok(OfflineCallClaimOutcome::Duplicate),
            Some("caller_limited") => Ok(OfflineCallClaimOutcome::CallerRateLimited),
            Some("target_limited") => Ok(OfflineCallClaimOutcome::TargetRateLimited),
            Some("no_sim_available") => Ok(OfflineCallClaimOutcome::NoSimAvailable),
            other => Err(DomainError::Storage(format!(
                "offline-call guard returned {other:?}"
            ))),
        }
    }
}

#[async_trait]
impl PstnDispatchGuard for RedisPstnDispatchGuard {
    async fn claim_and_reserve(
        &self,
        channel_id: &str,
        callee_user_id: UserId,
    ) -> Result<ClaimAndReserveSimOutcome, DomainError> {
        let mut connection = self.connection.clone();

        let mut invocation = self.script.key(self.dedup_key(channel_id, callee_user_id));
        invocation
            .key(&self.cursor_key)
            .arg(self.dedup_ttl_secs)
            .arg(self.reservation_ttl_secs)
            .arg(self.capacity)
            .arg(self.sim_ids.len());
        for sim_id in &self.sim_ids {
            invocation.arg(sim_id);
        }
        invocation.arg(&self.usage_key_prefix);

        let result: Vec<String> =
            invocation
                .invoke_async(&mut connection)
                .await
                .map_err(|error| {
                    DomainError::Storage(format!("PSTN dispatch guard script failed: {error}"))
                })?;

        match result.first().map(String::as_str) {
            Some("duplicate") => Ok(ClaimAndReserveSimOutcome::Duplicate),
            Some("no_sim_available") => Ok(ClaimAndReserveSimOutcome::NoSimAvailable),
            Some("reserved") => {
                let sim = result.get(1).cloned().ok_or_else(|| {
                    DomainError::Storage(
                        "PSTN dispatch guard script returned `reserved` without a SIM id"
                            .to_string(),
                    )
                })?;
                Ok(ClaimAndReserveSimOutcome::Reserved { sim })
            }
            other => Err(DomainError::Storage(format!(
                "PSTN dispatch guard script returned an unrecognized outcome: {other:?}"
            ))),
        }
    }

    async fn claim_registered_call(
        &self,
        channel_id: &str,
        callee_id: UserId,
        caller_id: UserId,
        target_phone: &str,
        day: &str,
    ) -> Result<OfflineCallClaimOutcome, DomainError> {
        self.claim_limited(
            self.dedup_key(channel_id, callee_id),
            self.dedup_ttl_secs,
            caller_id,
            target_phone,
            day,
        )
        .await
    }

    async fn claim_offline_call(
        &self,
        attempt_id: &str,
        caller_id: UserId,
        target_phone: &str,
        day: &str,
    ) -> Result<OfflineCallClaimOutcome, DomainError> {
        self.claim_limited(
            format!("{}offline:{attempt_id}", self.dedup_key_prefix),
            86_400,
            caller_id,
            target_phone,
            day,
        )
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn redis_url() -> String {
        std::env::var("REDIS_URL").unwrap_or_else(|_| "redis://localhost:6379".to_string())
    }

    /// A test that cannot reach its dependency must fail, never skip
    /// (CLAUDE.md §10) — `connect` itself is the failure point if no Redis
    /// is reachable, so there is nothing to special-case. Each guard gets a
    /// fresh random `key_prefix` so concurrently-running tests never share
    /// a round-robin cursor or usage counters.
    async fn guard(sim_ids: Vec<&str>, capacity: u32) -> RedisPstnDispatchGuard {
        let key_prefix = format!("test:{}", Uuid::new_v4());
        RedisPstnDispatchGuard::connect(
            &redis_url(),
            &key_prefix,
            sim_ids.into_iter().map(String::from).collect(),
            Duration::from_secs(300),
            Duration::from_secs(120),
            capacity,
        )
        .await
        .expect("REDIS_URL must point at a reachable Redis (see `make redis-up`)")
    }

    fn unique_channel() -> String {
        format!("channel-{}", Uuid::new_v4())
    }

    #[tokio::test]
    async fn a_fresh_claim_reserves_a_sim() {
        let guard = guard(vec!["sim1", "sim2"], 3).await;
        let outcome = guard
            .claim_and_reserve(&unique_channel(), UserId::generate())
            .await
            .expect("redis reachable");
        assert!(outcome.reserved_sim().is_some());
    }

    #[tokio::test]
    async fn a_repeated_claim_for_the_same_channel_and_callee_is_a_duplicate() {
        let guard = guard(vec!["sim1", "sim2"], 3).await;
        let channel_id = unique_channel();
        let callee = UserId::generate();

        let first = guard
            .claim_and_reserve(&channel_id, callee)
            .await
            .expect("redis reachable");
        assert!(first.reserved_sim().is_some());

        let second = guard
            .claim_and_reserve(&channel_id, callee)
            .await
            .expect("redis reachable");
        assert_eq!(second, ClaimAndReserveSimOutcome::Duplicate);
    }

    #[tokio::test]
    async fn a_duplicate_claim_does_not_consume_sim_capacity() {
        // Capacity 1, a single SIM: the first claim fills it. A duplicate
        // claim for the *same* channel/callee must not additionally count
        // against that capacity — a fresh channel/callee must still be able
        // to claim once the duplicate is skipped, up to the real capacity.
        let guard = guard(vec!["sim1"], 1).await;
        let channel_id = unique_channel();
        let callee = UserId::generate();

        let first = guard
            .claim_and_reserve(&channel_id, callee)
            .await
            .expect("redis reachable");
        assert!(first.reserved_sim().is_some());

        // Repeated duplicate claims must keep returning Duplicate, not
        // silently re-incrementing usage on a key that is already at
        // capacity for a different reason.
        for _ in 0..3 {
            let outcome = guard
                .claim_and_reserve(&channel_id, callee)
                .await
                .expect("redis reachable");
            assert_eq!(outcome, ClaimAndReserveSimOutcome::Duplicate);
        }
    }

    #[tokio::test]
    async fn round_robin_distributes_across_configured_sims() {
        let guard = guard(vec!["sim1", "sim2", "sim3"], 1).await;

        let mut sims_seen = std::collections::HashSet::new();
        for _ in 0..3 {
            let outcome = guard
                .claim_and_reserve(&unique_channel(), UserId::generate())
                .await
                .expect("redis reachable");
            if let Some(sim) = outcome.reserved_sim() {
                sims_seen.insert(sim.to_string());
            }
        }

        assert_eq!(
            sims_seen.len(),
            3,
            "three independent claims with capacity 1 per SIM should spread across all three SIMs, saw {sims_seen:?}"
        );
    }

    #[tokio::test]
    async fn no_sim_available_when_every_sim_is_at_capacity_and_does_not_burn_the_dedup_claim() {
        let guard = guard(vec!["sim1"], 1).await;

        // Exhaust the single SIM's capacity with an unrelated claim.
        let exhausting_outcome = guard
            .claim_and_reserve(&unique_channel(), UserId::generate())
            .await
            .expect("redis reachable");
        assert!(exhausting_outcome.reserved_sim().is_some());

        // A fresh channel/callee now finds no SIM available.
        let channel_id = unique_channel();
        let callee = UserId::generate();
        let first = guard
            .claim_and_reserve(&channel_id, callee)
            .await
            .expect("redis reachable");
        assert_eq!(first, ClaimAndReserveSimOutcome::NoSimAvailable);

        // Because NoSimAvailable must not burn the dedup claim, immediately
        // retrying the *same* channel/callee must try again (still
        // NoSimAvailable here, since capacity has not been released), not
        // return Duplicate.
        let retry = guard
            .claim_and_reserve(&channel_id, callee)
            .await
            .expect("redis reachable");
        assert_eq!(retry, ClaimAndReserveSimOutcome::NoSimAvailable);
    }

    #[tokio::test]
    async fn capacity_greater_than_one_allows_concurrent_reservations_on_one_sim() {
        let guard = guard(vec!["sim1"], 2).await;

        let first = guard
            .claim_and_reserve(&unique_channel(), UserId::generate())
            .await
            .expect("redis reachable");
        let second = guard
            .claim_and_reserve(&unique_channel(), UserId::generate())
            .await
            .expect("redis reachable");
        let third = guard
            .claim_and_reserve(&unique_channel(), UserId::generate())
            .await
            .expect("redis reachable");

        assert_eq!(first.reserved_sim(), Some("sim1"));
        assert_eq!(second.reserved_sim(), Some("sim1"));
        assert_eq!(third, ClaimAndReserveSimOutcome::NoSimAvailable);
    }

    #[tokio::test]
    #[should_panic(expected = "at least one configured SIM identifier")]
    async fn construction_rejects_an_empty_sim_list() {
        RedisPstnDispatchGuard::connect(
            &redis_url(),
            "test",
            Vec::new(),
            Duration::from_secs(300),
            Duration::from_secs(120),
            3,
        )
        .await
        .expect("this must fail before touching Redis");
    }

    #[tokio::test]
    #[should_panic(expected = "capacity must be non-zero")]
    async fn construction_rejects_a_zero_capacity() {
        RedisPstnDispatchGuard::connect(
            &redis_url(),
            "test",
            vec!["sim1".to_string()],
            Duration::from_secs(300),
            Duration::from_secs(120),
            0,
        )
        .await
        .expect("this must fail before touching Redis");
    }
    #[tokio::test]
    async fn registered_fallback_shares_target_budget_with_offline_calls() {
        let guard = guard(vec!["sim1"], 20).await;
        let caller = UserId::generate();
        for _ in 0..3 {
            assert!(matches!(
                guard
                    .claim_offline_call(&unique_channel(), caller, "+2348012345678", "2026-09-27")
                    .await
                    .unwrap(),
                OfflineCallClaimOutcome::Reserved { .. }
            ));
        }
        assert_eq!(
            guard
                .claim_registered_call(
                    &unique_channel(),
                    UserId::generate(),
                    UserId::generate(),
                    "+2348012345678",
                    "2026-09-27"
                )
                .await
                .unwrap(),
            OfflineCallClaimOutcome::TargetRateLimited
        );
    }

    #[tokio::test]
    async fn registered_duplicates_are_atomic_and_do_not_spend_daily_budget() {
        let guard = std::sync::Arc::new(guard(vec!["sim1"], 20).await);
        let channel = unique_channel();
        let caller = UserId::generate();
        let callee = UserId::generate();
        let mut tasks = tokio::task::JoinSet::new();
        for _ in 0..8 {
            let guard = guard.clone();
            let channel = channel.clone();
            tasks.spawn(async move {
                guard
                    .claim_registered_call(&channel, callee, caller, "+2348012345678", "2026-09-27")
                    .await
                    .unwrap()
            });
        }
        let mut reserved = 0;
        while let Some(result) = tasks.join_next().await {
            match result.unwrap() {
                OfflineCallClaimOutcome::Reserved { .. } => reserved += 1,
                OfflineCallClaimOutcome::Duplicate => {}
                other => panic!("unexpected {other:?}"),
            }
        }
        assert_eq!(reserved, 1);
        for _ in 0..2 {
            assert!(matches!(
                guard
                    .claim_registered_call(
                        &unique_channel(),
                        callee,
                        caller,
                        "+2348012345678",
                        "2026-09-27"
                    )
                    .await
                    .unwrap(),
                OfflineCallClaimOutcome::Reserved { .. }
            ));
        }
        assert_eq!(
            guard
                .claim_registered_call(
                    &unique_channel(),
                    callee,
                    caller,
                    "+2348012345678",
                    "2026-09-27"
                )
                .await
                .unwrap(),
            OfflineCallClaimOutcome::TargetRateLimited
        );
    }

    #[tokio::test]
    async fn registered_caller_budget_and_capacity_failures_are_enforced() {
        let guard = guard(vec!["sim1"], 10).await;
        let caller = UserId::generate();
        for n in 0..10 {
            assert!(matches!(
                guard
                    .claim_registered_call(
                        &unique_channel(),
                        UserId::generate(),
                        caller,
                        &format!("+23480123456{n:02}"),
                        "2026-09-27"
                    )
                    .await
                    .unwrap(),
                OfflineCallClaimOutcome::Reserved { .. }
            ));
        }
        assert_eq!(
            guard
                .claim_registered_call(
                    &unique_channel(),
                    UserId::generate(),
                    caller,
                    "+2348099999999",
                    "2026-09-27"
                )
                .await
                .unwrap(),
            OfflineCallClaimOutcome::CallerRateLimited
        );
        let channel = unique_channel();
        let callee = UserId::generate();
        for _ in 0..2 {
            assert_eq!(
                guard
                    .claim_registered_call(
                        &channel,
                        callee,
                        UserId::generate(),
                        "+2348099999999",
                        "2026-09-27"
                    )
                    .await
                    .unwrap(),
                OfflineCallClaimOutcome::NoSimAvailable
            );
        }
    }
}
