//! PSTN Fallback Service: when a callee is offline or not answering via WebRTC,
//! trigger a PSTN call to their phone number using the Direct Call (LiveKit + SIP) path.
//!
//! Uses Redis for idempotency: at most one PSTN attempt per callee per channel.
//! Uses Redis-backed job queue (Phase 3) for background processing with SIM selection
//! and rate limiting.

use crate::db::DbPool;
use crate::models::direct_call::CreateDirectCallRequest;
use crate::services::direct_call_service::DirectCallService;
use chrono::Utc;
use log::{info, warn};
use redis::Client as RedisClient;
use serde::{Deserialize, Serialize};
use sqlx::Row;
use std::sync::Arc;
use std::time::Duration;
use uuid::Uuid;

/// Redis list key for PSTN fallback job queue.
const PSTN_FALLBACK_QUEUE: &str = "pstn_fallback_queue";

/// TTL for Redis deduplication key (seconds). Prevents duplicate PSTN dials for the same callee/channel.
const PSTN_FALLBACK_DEDUP_TTL_SECS: u64 = 300;

/// TTL for storing room_name so caller can be notified (optional, for Phase 4).
const PSTN_FALLBACK_ROOM_TTL_SECS: u64 = 600;

/// Max concurrent PSTN fallbacks per SIM. If exceeded, job is re-enqueued.
const PSTN_FALLBACK_MAX_PER_SIM: u32 = 3;

/// TTL for per-SIM usage counter (seconds). Approximates max concurrent calls per SIM.
const PSTN_FALLBACK_SIM_USAGE_TTL: u64 = 120;

/// TTL for the "call already ended" idempotency flag (seconds). Only needs to
/// outlive the race window between a webhook event and the duration-cap timer.
const PSTN_CALL_ENDED_FLAG_TTL_SECS: u64 = 600;

/// Offline-contact-calling daily rate limits (spec §6, owner-confirmed final
/// 2026-08-24: 10/day per caller, 3/day per target number).
const OFFLINE_CALL_CALLER_DAILY_LIMIT: u32 = 10;
const OFFLINE_CALL_TARGET_DAILY_LIMIT: u32 = 3;
/// TTL for the daily rate-limit counters. Slightly more than 24h so a
/// counter opened just before UTC midnight still covers its whole calendar
/// day; it naturally expires and starts fresh the next.
const OFFLINE_CALL_RATE_LIMIT_TTL_SECS: u64 = 90_000;

/// Job payload for PSTN fallback queue.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PstnFallbackJob {
    pub channel_id: String,
    pub callee_id: String,
    pub caller_id: String,
    #[serde(default)]
    pub call_uuid: Option<String>,
    #[serde(default)]
    pub store_id: Option<String>,
    /// Preferred SIM: "sim1".."sim8". If None, round-robin selection is used.
    #[serde(default)]
    pub preferred_sim: Option<String>,
}

/// Reverse lookup for a LiveKit room: which channel/caller dialed it.
/// Written at dial time (`trigger_fallback_with_sim`), read by the LiveKit
/// webhook receiver, which only has the room name from the event payload.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RoomReverseIndex {
    pub channel_id: String,
    pub caller_id: String,
}

pub struct PstnFallbackService {
    db_pool: DbPool,
    redis: Arc<RedisClient>,
    direct_call_service: Arc<DirectCallService>,
}

impl PstnFallbackService {
    pub fn new(
        db_pool: DbPool,
        redis: Arc<RedisClient>,
        direct_call_service: Arc<DirectCallService>,
    ) -> Self {
        Self {
            db_pool,
            redis,
            direct_call_service,
        }
    }

    /// Redis key for deduplication: only one PSTN attempt per (channel_id, callee_id).
    fn dedup_key(channel_id: &str, callee_id: &str) -> String {
        format!("pstn_fallback:{}:{}", channel_id, callee_id)
    }

    /// Redis key for storing room_name when fallback is triggered (so caller can join).
    fn room_key(channel_id: &str, callee_id: &str) -> String {
        format!("pstn_fallback_room:{}:{}", channel_id, callee_id)
    }

    /// Redis key for storing caller_id -> room_name mapping (for Phase 4: notify caller).
    fn caller_room_key(channel_id: &str, caller_id: &str) -> String {
        format!("pstn_fallback_caller_room:{}:{}", channel_id, caller_id)
    }

    /// Redis key for round-robin SIM index.
    fn sim_index_key() -> &'static str {
        "pstn_fallback_sim_index"
    }

    /// Redis key for per-SIM concurrent usage (rate limiting).
    fn sim_usage_key(sim_key: &str) -> String {
        format!("pstn_fallback_sim_usage:{}", sim_key)
    }

    /// Today's date in UTC, `YYYY-MM-DD` — the daily rate-limit counters
    /// reset on this boundary.
    fn today() -> String {
        Utc::now().format("%Y-%m-%d").to_string()
    }

    /// Redis key: today's offline-call count for one caller.
    fn offline_call_caller_count_key(caller_id: &str) -> String {
        format!("offline_call_count:{}:{}", caller_id, Self::today())
    }

    /// Redis key: today's offline-call count against one target number.
    fn offline_call_target_count_key(phone_number: &str) -> String {
        format!("offline_call_count:target:{}:{}", phone_number, Self::today())
    }

    /// Redis key mapping a LiveKit room name back to the channel/caller that
    /// dialed it. The LiveKit webhook only knows the room name from the event
    /// payload, not which channel/caller triggered the dial — this is the
    /// missing reverse lookup (see `get_room_reverse_index`).
    fn room_reverse_key(room_name: &str) -> String {
        format!("pstn_room_reverse:{}", room_name)
    }

    /// Redis key for the idempotent "this room's call has already been ended"
    /// flag, so a webhook event racing the duration-cap timer only tears the
    /// call down once.
    fn call_ended_key(room_name: &str) -> String {
        format!("pstn_call_ended:{}", room_name)
    }

    /// Enqueue a PSTN fallback job. Returns Ok(()) on success.
    pub fn enqueue(
        &self,
        job: PstnFallbackJob,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let json = serde_json::to_string(&job).map_err(|e| e.to_string())?;
        let mut conn = self
            .redis
            .get_connection()
            .map_err(|e| format!("Redis connection: {}", e))?;
        redis::cmd("RPUSH")
            .arg(PSTN_FALLBACK_QUEUE)
            .arg(&json)
            .query::<()>(&mut conn)
            .map_err(|e| format!("Redis RPUSH: {}", e).into())
    }

    /// Pick SIM via round-robin (sim1..sim8). Returns sim_key.
    ///
    /// `pub` (not just an internal helper): the offline-contact-calling dial
    /// path dials through `DirectCallService` directly, bypassing this
    /// service's own `create_outbound_call` wrapper — but it must still pick
    /// from the *same* round-robin counter and usage limits, or the two
    /// dial paths race two independent SIM allocators against one set of 8
    /// physical SIMs.
    pub fn pick_sim(&self) -> Result<String, Box<dyn std::error::Error + Send + Sync>> {
        let mut conn = self
            .redis
            .get_connection()
            .map_err(|e| format!("Redis connection: {}", e))?;
        let idx: u64 = redis::cmd("INCR")
            .arg(Self::sim_index_key())
            .query(&mut conn)
            .unwrap_or(0);
        let sim_num = ((idx % 8) as u32) + 1;
        let sim_key = format!("sim{}", sim_num);
        Ok(sim_key)
    }

    /// Check if we can dial on this SIM (rate limit) and increment usage.
    /// Returns true if we can proceed, false if at limit (caller should re-enqueue).
    ///
    /// `pub` for the same reason as `pick_sim` above: shared counter, shared limit.
    pub fn check_and_inc_sim_usage(
        &self,
        sim_key: &str,
    ) -> Result<bool, Box<dyn std::error::Error + Send + Sync>> {
        let key = Self::sim_usage_key(sim_key);
        let mut conn = self
            .redis
            .get_connection()
            .map_err(|e| format!("Redis connection: {}", e))?;
        let current: Option<u32> = redis::cmd("GET").arg(&key).query(&mut conn).ok();
        if let Some(c) = current {
            if c >= PSTN_FALLBACK_MAX_PER_SIM {
                return Ok(false);
            }
        }
        let count: u32 = redis::cmd("INCR").arg(&key).query(&mut conn).unwrap_or(0);
        if count == 1 {
            let _: Result<(), _> = redis::cmd("EXPIRE")
                .arg(&key)
                .arg(PSTN_FALLBACK_SIM_USAGE_TTL)
                .query(&mut conn);
        }
        Ok(count <= PSTN_FALLBACK_MAX_PER_SIM)
    }

    /// Fetch callee phone_number from users table. callee_id must be a valid UUID.
    async fn get_callee_phone_number(&self, callee_id: &str) -> Option<String> {
        let callee_uuid = match Uuid::parse_str(callee_id) {
            Ok(u) => u,
            Err(_) => {
                warn!(
                    "PSTN fallback: callee_id is not a valid UUID: {}",
                    callee_id
                );
                return None;
            }
        };

        let row = sqlx::query(
            r#"
            SELECT phone_number FROM users
            WHERE id = $1 AND phone_number IS NOT NULL AND phone_number != ''
            "#,
        )
        .bind(callee_uuid)
        .fetch_optional(&self.db_pool)
        .await;

        match row {
            Ok(Some(r)) => r.try_get("phone_number").ok(),
            Ok(None) => {
                warn!("PSTN fallback: no phone_number for user {}", callee_id);
                None
            }
            Err(e) => {
                warn!(
                    "PSTN fallback: DB error fetching phone for {}: {}",
                    callee_id, e
                );
                None
            }
        }
    }

    /// Process a single job from the queue. Called by the background worker.
    pub async fn process_job(
        &self,
        job: PstnFallbackJob,
    ) -> Result<Option<String>, Box<dyn std::error::Error + Send + Sync>> {
        let preferred_sim = match &job.preferred_sim {
            Some(s) if !s.is_empty() => job.preferred_sim.clone(),
            _ => self.pick_sim().ok(),
        };
        let sim_key = preferred_sim.as_deref().unwrap_or("sim1");
        if !self.check_and_inc_sim_usage(sim_key)? {
            warn!(
                "PSTN fallback rate limited for {}: re-enqueueing job",
                sim_key
            );
            self.enqueue(job)?;
            return Ok(None);
        }
        self.trigger_fallback_with_sim(
            &job.channel_id,
            &job.callee_id,
            &job.caller_id,
            preferred_sim.as_deref(),
        )
        .await
    }

    /// Try to trigger PSTN fallback for one callee. Idempotent: skips if already attempted for this channel/callee.
    /// Returns Ok(Some(room_name)) if fallback was triggered, Ok(None) if skipped (duplicate or no phone).
    pub async fn trigger_fallback(
        &self,
        channel_id: &str,
        callee_id: &str,
        caller_id: &str,
    ) -> Result<Option<String>, Box<dyn std::error::Error + Send + Sync>> {
        self.trigger_fallback_with_sim(channel_id, callee_id, caller_id, None)
            .await
    }

    /// Internal: trigger fallback with explicit preferred_sim (for worker + SIM selection).
    async fn trigger_fallback_with_sim(
        &self,
        channel_id: &str,
        callee_id: &str,
        caller_id: &str,
        preferred_sim: Option<&str>,
    ) -> Result<Option<String>, Box<dyn std::error::Error + Send + Sync>> {
        let dedup_key = Self::dedup_key(channel_id, callee_id);
        let mut conn = self
            .redis
            .get_connection()
            .map_err(|e| format!("Redis connection: {}", e))?;

        // SET key 1 NX EX TTL -> OK if key was set, nil if key already existed
        let set_result: Result<String, _> = redis::cmd("SET")
            .arg(&dedup_key)
            .arg("1")
            .arg("NX")
            .arg("EX")
            .arg(PSTN_FALLBACK_DEDUP_TTL_SECS)
            .query(&mut conn);

        let already_attempted = match set_result {
            Ok(_) => false,
            Err(_) => true,
        };

        if already_attempted {
            info!(
                "PSTN fallback skipped (duplicate): channel={}, callee={}",
                channel_id, callee_id
            );
            return Ok(None);
        }

        let phone_number = match self.get_callee_phone_number(callee_id).await {
            Some(p) => p,
            None => {
                info!(
                    "PSTN fallback skipped (no phone): channel={}, callee={}",
                    channel_id, callee_id
                );
                return Ok(None);
            }
        };

        let request = CreateDirectCallRequest {
            client_id: caller_id.to_string(),
            client_name: None,
            target_number: Some(phone_number.clone()),
            preferred_sim: preferred_sim.map(String::from),
        };

        let response = match self.direct_call_service.create_outbound_call(request).await {
            Ok(r) => r,
            Err(e) => {
                warn!(
                    "PSTN fallback create_outbound_call failed: channel={}, callee={}, err={}",
                    channel_id, callee_id, e
                );
                return Err(e.to_string().into());
            }
        };

        let room_name = response.room_name.clone();

        // Store room_name in Redis so caller can be notified (Phase 4: send token to caller)
        let room_key = Self::room_key(channel_id, callee_id);
        let _: Result<(), _> = redis::cmd("SETEX")
            .arg(&room_key)
            .arg(PSTN_FALLBACK_ROOM_TTL_SECS)
            .arg(&room_name)
            .query(&mut conn);

        // Store caller_id -> room_name mapping for caller notification (Phase 4)
        let caller_room_key = Self::caller_room_key(channel_id, caller_id);
        let _: Result<(), _> = redis::cmd("SETEX")
            .arg(&caller_room_key)
            .arg(PSTN_FALLBACK_ROOM_TTL_SECS)
            .arg(&room_name)
            .query(&mut conn);

        // Reverse index (room_name -> {channel_id, caller_id}) so the LiveKit
        // webhook, which only knows the room name from the event payload, can
        // find who to notify. Without this, `caller_room_key` above is
        // write-only dead code — nothing else can look a caller up by room.
        if let Err(e) = self.write_room_reverse_index(&room_name, channel_id, caller_id) {
            warn!(
                "PSTN fallback: failed to write room reverse index: channel={}, room={}, err={}",
                channel_id, room_name, e
            );
        }

        info!(
            "PSTN fallback triggered: channel={}, callee={}, caller={}, room={}",
            channel_id, callee_id, caller_id, room_name
        );

        Ok(Some(room_name))
    }

    /// Start the background worker that consumes jobs from the queue.
    pub fn start_worker(self: Arc<Self>) {
        actix_rt::spawn(async move {
            info!("PSTN fallback worker started");
            loop {
                let json_opt: Option<String> = {
                    let redis = self.redis.clone();
                    tokio::task::spawn_blocking(move || {
                        let mut conn = redis.get_connection().ok()?;
                        redis::cmd("LPOP")
                            .arg(PSTN_FALLBACK_QUEUE)
                            .query(&mut conn)
                            .ok()
                    })
                    .await
                    .ok()
                    .flatten()
                };

                if let Some(json) = json_opt {
                    match serde_json::from_str::<PstnFallbackJob>(&json) {
                        Ok(job) => {
                            if let Err(e) = self.process_job(job).await {
                                warn!("PSTN fallback process_job error: {}", e);
                            }
                        }
                        Err(e) => {
                            warn!(
                                "PSTN fallback job deserialize error: {} - payload: {}",
                                e, json
                            );
                        }
                    }
                } else {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
            }
        });
    }

    /// Get the PSTN fallback room name for a channel/callee (if fallback was triggered).
    pub fn get_fallback_room(
        &self,
        channel_id: &str,
        callee_id: &str,
    ) -> Result<Option<String>, Box<dyn std::error::Error + Send + Sync>> {
        let key = Self::room_key(channel_id, callee_id);
        let mut conn = self
            .redis
            .get_connection()
            .map_err(|e| format!("Redis connection: {}", e))?;
        let room: Option<String> = redis::cmd("GET").arg(&key).query(&mut conn).ok();
        Ok(room)
    }

    /// Get PSTN fallback room_name for a caller (Phase 4: for caller notification).
    /// Returns the room_name if PSTN fallback was triggered for this channel/caller.
    pub fn get_pstn_room_for_caller(
        &self,
        channel_id: &str,
        caller_id: &str,
    ) -> Result<Option<String>, Box<dyn std::error::Error + Send + Sync>> {
        let key = Self::caller_room_key(channel_id, caller_id);
        let mut conn = self
            .redis
            .get_connection()
            .map_err(|e| format!("Redis connection: {}", e))?;
        let room: Option<String> = redis::cmd("GET").arg(&key).query(&mut conn).ok();
        Ok(room)
    }

    /// Write the room -> {channel_id, caller_id} reverse index so the LiveKit
    /// webhook (which only knows the room name) can find who to notify.
    ///
    /// `pub`: the offline-contact-calling dial path writes this directly
    /// (it doesn't go through `trigger_fallback_with_sim`, which writes it
    /// for the vendor-unreachable path).
    pub fn write_room_reverse_index(
        &self,
        room_name: &str,
        channel_id: &str,
        caller_id: &str,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let key = Self::room_reverse_key(room_name);
        let value = serde_json::to_string(&RoomReverseIndex {
            channel_id: channel_id.to_string(),
            caller_id: caller_id.to_string(),
        })?;
        let mut conn = self
            .redis
            .get_connection()
            .map_err(|e| format!("Redis connection: {}", e))?;
        redis::cmd("SETEX")
            .arg(&key)
            .arg(PSTN_FALLBACK_ROOM_TTL_SECS)
            .arg(&value)
            .query::<()>(&mut conn)
            .map_err(|e| format!("Redis SETEX: {}", e))?;
        Ok(())
    }

    /// Read back the channel/caller that dialed `room_name`, if any.
    pub fn get_room_reverse_index(
        &self,
        room_name: &str,
    ) -> Result<Option<RoomReverseIndex>, Box<dyn std::error::Error + Send + Sync>> {
        let key = Self::room_reverse_key(room_name);
        let mut conn = self
            .redis
            .get_connection()
            .map_err(|e| format!("Redis connection: {}", e))?;
        let raw: Option<String> = redis::cmd("GET").arg(&key).query(&mut conn).ok().flatten();
        Ok(match raw {
            Some(json) => Some(serde_json::from_str(&json)?),
            None => None,
        })
    }

    /// Atomically claim "this room's call has ended" exactly once. Returns
    /// `true` the first time it's called for a given room (caller should
    /// proceed with teardown/notify), `false` on every subsequent call
    /// (someone else already handled it).
    pub fn try_mark_call_ended(
        &self,
        room_name: &str,
    ) -> Result<bool, Box<dyn std::error::Error + Send + Sync>> {
        let key = Self::call_ended_key(room_name);
        let mut conn = self
            .redis
            .get_connection()
            .map_err(|e| format!("Redis connection: {}", e))?;
        // SET key 1 NX EX ttl -> OK if newly set, nil if the key already existed.
        let set_result: Result<String, _> = redis::cmd("SET")
            .arg(&key)
            .arg("1")
            .arg("NX")
            .arg("EX")
            .arg(PSTN_CALL_ENDED_FLAG_TTL_SECS)
            .query(&mut conn);
        Ok(set_result.is_ok())
    }

    /// Increment today's per-caller offline-call counter; `Ok(true)` if the
    /// caller is still under the daily cap (spec §6), `Ok(false)` if this
    /// call would exceed it. Increments regardless — an attempt counts.
    pub fn check_and_inc_offline_call_caller_limit(
        &self,
        caller_id: &str,
    ) -> Result<bool, Box<dyn std::error::Error + Send + Sync>> {
        self.check_and_inc_daily_counter(
            &Self::offline_call_caller_count_key(caller_id),
            OFFLINE_CALL_CALLER_DAILY_LIMIT,
        )
    }

    /// Same as above, keyed by the target phone number instead of the caller.
    pub fn check_and_inc_offline_call_target_limit(
        &self,
        phone_number: &str,
    ) -> Result<bool, Box<dyn std::error::Error + Send + Sync>> {
        self.check_and_inc_daily_counter(
            &Self::offline_call_target_count_key(phone_number),
            OFFLINE_CALL_TARGET_DAILY_LIMIT,
        )
    }

    fn check_and_inc_daily_counter(
        &self,
        key: &str,
        limit: u32,
    ) -> Result<bool, Box<dyn std::error::Error + Send + Sync>> {
        let mut conn = self
            .redis
            .get_connection()
            .map_err(|e| format!("Redis connection: {}", e))?;
        let count: u32 = redis::cmd("INCR").arg(key).query(&mut conn).unwrap_or(0);
        if count == 1 {
            let _: Result<(), _> = redis::cmd("EXPIRE")
                .arg(key)
                .arg(OFFLINE_CALL_RATE_LIMIT_TTL_SECS)
                .query(&mut conn);
        }
        Ok(count <= limit)
    }

    /// Write channel_id -> room_name using the same key convention as the
    /// vendor-fallback path's `room_key` (read back via the already-`pub`
    /// `get_fallback_room`), so `id_type: "phone_number"` calls can be
    /// looked up by channel_id too — needed by `/v1/calls/{id}/end` to tear
    /// down the LiveKit room on a caller-initiated hangup (spec §7).
    pub fn write_channel_room_mapping(
        &self,
        channel_id: &str,
        callee_id: &str,
        room_name: &str,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let key = Self::room_key(channel_id, callee_id);
        let mut conn = self
            .redis
            .get_connection()
            .map_err(|e| format!("Redis connection: {}", e))?;
        redis::cmd("SETEX")
            .arg(&key)
            .arg(PSTN_FALLBACK_ROOM_TTL_SECS)
            .arg(room_name)
            .query::<()>(&mut conn)
            .map_err(|e| format!("Redis SETEX: {}", e))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{DirectCallConfig, SimNumbers};
    use crate::services::direct_call_service::DirectCallService;

    async fn test_service() -> PstnFallbackService {
        let db_url = std::env::var("DATABASE_URL").expect("DATABASE_URL must be set");
        let redis_url = std::env::var("REDIS_URL").expect("REDIS_URL must be set");
        let pool = sqlx::PgPool::connect(&db_url)
            .await
            .expect("connect to test database");
        let redis = Arc::new(RedisClient::open(redis_url).expect("open redis client"));
        let direct_call_service = Arc::new(DirectCallService::new(Arc::new(DirectCallConfig {
            livekit_url: "https://example.invalid".to_string(),
            livekit_api_key: "test_key".to_string(),
            livekit_api_secret: "test_secret".to_string(),
            sim_numbers: SimNumbers::default(),
            bulk_dispatch_pool_cap: 7,
            bulk_dispatch_vendor_timeout_secs: 25,
            offline_call_max_secs: 120,
        })));
        PstnFallbackService::new(pool, redis, direct_call_service)
    }

    #[tokio::test]
    async fn room_reverse_index_round_trips_channel_and_caller() {
        let service = test_service().await;
        let room_name = format!("test_room_{}", Uuid::new_v4());

        let before = service
            .get_room_reverse_index(&room_name)
            .expect("redis reachable");
        assert!(before.is_none());

        service
            .write_room_reverse_index(&room_name, "channel-abc", "caller-123")
            .expect("write reverse index");

        let after = service
            .get_room_reverse_index(&room_name)
            .expect("redis reachable");
        assert_eq!(
            after,
            Some(RoomReverseIndex {
                channel_id: "channel-abc".to_string(),
                caller_id: "caller-123".to_string(),
            })
        );
    }

    #[tokio::test]
    async fn try_mark_call_ended_is_true_once_then_false() {
        let service = test_service().await;
        let room_name = format!("test_room_{}", Uuid::new_v4());

        let first = service
            .try_mark_call_ended(&room_name)
            .expect("redis reachable");
        assert!(first, "first caller should win the race and get true");

        let second = service
            .try_mark_call_ended(&room_name)
            .expect("redis reachable");
        assert!(!second, "second caller must not also proceed with teardown");
    }

    #[tokio::test]
    async fn caller_limit_allows_up_to_ten_then_rejects_the_eleventh() {
        let service = test_service().await;
        let caller_id = format!("caller-{}", Uuid::new_v4());

        for n in 1..=10 {
            let allowed = service
                .check_and_inc_offline_call_caller_limit(&caller_id)
                .expect("redis reachable");
            assert!(allowed, "call {n} of 10 should be allowed");
        }

        let eleventh = service
            .check_and_inc_offline_call_caller_limit(&caller_id)
            .expect("redis reachable");
        assert!(!eleventh, "the 11th call today must be rejected");
    }

    #[tokio::test]
    async fn target_limit_allows_up_to_three_then_rejects_the_fourth() {
        let service = test_service().await;
        let phone = format!("+234TEST{}", Uuid::new_v4().simple());

        for n in 1..=3 {
            let allowed = service
                .check_and_inc_offline_call_target_limit(&phone)
                .expect("redis reachable");
            assert!(allowed, "call {n} of 3 should be allowed");
        }

        let fourth = service
            .check_and_inc_offline_call_target_limit(&phone)
            .expect("redis reachable");
        assert!(!fourth, "the 4th call to this number today must be rejected");
    }

    #[tokio::test]
    async fn caller_and_target_limits_are_independent_counters() {
        let service = test_service().await;
        let caller_id = format!("caller-{}", Uuid::new_v4());
        let phone = format!("+234TEST{}", Uuid::new_v4().simple());

        service
            .check_and_inc_offline_call_caller_limit(&caller_id)
            .expect("redis reachable");

        // The target counter for a totally different number must be
        // untouched by the caller counter above.
        let target_first_call = service
            .check_and_inc_offline_call_target_limit(&phone)
            .expect("redis reachable");
        assert!(target_first_call, "unrelated target's first call today");
    }

    #[tokio::test]
    async fn channel_room_mapping_round_trips_via_get_fallback_room() {
        let service = test_service().await;
        let channel_id = format!("channel-{}", Uuid::new_v4());
        let callee_id = "+2348012345678";

        let before = service
            .get_fallback_room(&channel_id, callee_id)
            .expect("redis reachable");
        assert!(before.is_none());

        service
            .write_channel_room_mapping(&channel_id, callee_id, "direct_call_xyz")
            .expect("write channel room mapping");

        let after = service
            .get_fallback_room(&channel_id, callee_id)
            .expect("redis reachable");
        assert_eq!(after, Some("direct_call_xyz".to_string()));
    }
}
