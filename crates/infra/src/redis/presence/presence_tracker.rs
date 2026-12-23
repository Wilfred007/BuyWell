//! [`RedisPresenceTracker`]: the Redis-backed [`PresenceTracker`].
//!
//! Each user has one sorted set of their connections, scored by last activity
//! in epoch milliseconds. A connection is live while its score is within
//! [`LIVENESS_TTL_MS`] of `now`, so a socket that stops refreshing goes offline
//! by itself: a crash, a suspended app or a lost network never needs a close
//! frame. An account is online while any connection is live, which is also what
//! makes this correct across replicas, because every replica writes to the same
//! set.
//!
//! Stale entries are kept for [`RETAIN_SECS`] instead of being pruned the moment
//! they expire. A socket that went silent is only noticed by the idle timeout up
//! to a minute and a half later, and when it is removed we still want its last
//! activity to report as last seen.
//!
//! Every operation is one Lua script so the count-then-write decisions
//! ("was the user already online?", "was that the last live connection?") are
//! atomic. The user id sits in a `{…}` hash tag so a user's keys share a slot.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use kudicall_common::UserId;
use kudicall_domain::error::DomainError;
use kudicall_domain::presence::{
    ConnectionId, PresenceTracker, SessionEnd, SessionStart, SessionTouch,
};
use redis::aio::ConnectionManager;
use redis::Script;

/// How long a connection stays live after its last activity. The documented
/// idle timeout is 60 seconds and the server checks every 30, so a connection
/// is detected dead at most 90 seconds after its last frame; 75 keeps an idle
/// but healthy socket (pinged every 30) well inside the window.
pub const LIVENESS_TTL_MS: i64 = 75_000;

/// How long entries, including expired ones, are kept for the last-activity
/// lookup on disconnect. Also the lifetime of an abandoned user's key.
pub const RETAIN_SECS: i64 = 3_600;

/// The minimum gap between two "persist last seen" signals for one user.
pub const PERSIST_EVERY_SECS: i64 = 30;

fn sessions_key(user_id: UserId) -> String {
    format!("presence:{{{}}}:sessions", user_id.as_uuid())
}

fn persist_key(user_id: UserId) -> String {
    format!("presence:{{{}}}:persist", user_id.as_uuid())
}

// KEYS[1] sessions, KEYS[2] persist
// ARGV: connection, now_ms, ttl_ms, retain_secs, persist_secs
// Returns {live connections before this one, 1 if the caller should persist}.
const CONNECT: &str = r#"
local now = tonumber(ARGV[2])
redis.call('ZREMRANGEBYSCORE', KEYS[1], '-inf', string.format('%d', now - tonumber(ARGV[4]) * 1000))
local live = redis.call('ZCOUNT', KEYS[1], string.format('(%d', now - tonumber(ARGV[3])), '+inf')
redis.call('ZADD', KEYS[1], now, ARGV[1])
redis.call('EXPIRE', KEYS[1], ARGV[4])
local persisted = redis.call('SET', KEYS[2], '1', 'NX', 'EX', ARGV[5])
return {live, persisted and 1 or 0}
"#;

// Same keys and ARGV. Returns 1 if the caller should persist.
const TOUCH: &str = r#"
local now = tonumber(ARGV[2])
redis.call('ZADD', KEYS[1], now, ARGV[1])
redis.call('EXPIRE', KEYS[1], ARGV[4])
local persisted = redis.call('SET', KEYS[2], '1', 'NX', 'EX', ARGV[5])
return persisted and 1 or 0
"#;

// KEYS[1] sessions. ARGV: connection, now_ms, ttl_ms
// Returns {removed connection's score as text or '', live connections left}.
const DISCONNECT: &str = r#"
local score = redis.call('ZSCORE', KEYS[1], ARGV[1])
redis.call('ZREM', KEYS[1], ARGV[1])
local live = redis.call('ZCOUNT', KEYS[1], string.format('(%d', tonumber(ARGV[2]) - tonumber(ARGV[3])), '+inf')
return {score or '', live}
"#;

fn storage(context: &str, error: redis::RedisError) -> DomainError {
    DomainError::Storage(format!("presence {context}: {error}"))
}

/// Redis-backed [`PresenceTracker`].
pub struct RedisPresenceTracker {
    connection: ConnectionManager,
}

impl RedisPresenceTracker {
    /// Connect to `redis_url`.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`] if the URL is invalid or Redis is unreachable.
    pub async fn connect(redis_url: &str) -> Result<Self, DomainError> {
        let client = redis::Client::open(redis_url)
            .map_err(|error| DomainError::Storage(format!("invalid REDIS_URL: {error}")))?;
        let connection = client.get_connection_manager().await.map_err(|error| {
            DomainError::Storage(format!(
                "could not open the presence tracker connection: {error}"
            ))
        })?;
        Ok(Self { connection })
    }
}

#[async_trait]
impl PresenceTracker for RedisPresenceTracker {
    async fn connect(
        &self,
        user_id: UserId,
        connection: ConnectionId,
        now: DateTime<Utc>,
    ) -> Result<SessionStart, DomainError> {
        let mut conn = self.connection.clone();
        let (live_before, persisted): (i64, i64) = Script::new(CONNECT)
            .key(sessions_key(user_id))
            .key(persist_key(user_id))
            .arg(connection.to_string())
            .arg(now.timestamp_millis())
            .arg(LIVENESS_TTL_MS)
            .arg(RETAIN_SECS)
            .arg(PERSIST_EVERY_SECS)
            .invoke_async(&mut conn)
            .await
            .map_err(|e| storage("connect", e))?;
        Ok(SessionStart {
            became_online: live_before == 0,
            persist_last_seen: persisted == 1,
        })
    }

    async fn touch(
        &self,
        user_id: UserId,
        connection: ConnectionId,
        now: DateTime<Utc>,
    ) -> Result<SessionTouch, DomainError> {
        let mut conn = self.connection.clone();
        let persisted: i64 = Script::new(TOUCH)
            .key(sessions_key(user_id))
            .key(persist_key(user_id))
            .arg(connection.to_string())
            .arg(now.timestamp_millis())
            .arg(LIVENESS_TTL_MS)
            .arg(RETAIN_SECS)
            .arg(PERSIST_EVERY_SECS)
            .invoke_async(&mut conn)
            .await
            .map_err(|e| storage("touch", e))?;
        Ok(SessionTouch {
            persist_last_seen: persisted == 1,
        })
    }

    async fn disconnect(
        &self,
        user_id: UserId,
        connection: ConnectionId,
        now: DateTime<Utc>,
    ) -> Result<SessionEnd, DomainError> {
        let mut conn = self.connection.clone();
        let (score, live_left): (String, i64) = Script::new(DISCONNECT)
            .key(sessions_key(user_id))
            .arg(connection.to_string())
            .arg(now.timestamp_millis())
            .arg(LIVENESS_TTL_MS)
            .invoke_async(&mut conn)
            .await
            .map_err(|e| storage("disconnect", e))?;
        if score.is_empty() {
            // Not a connection we know: nothing changed, nothing to announce.
            return Ok(SessionEnd {
                became_offline: false,
                last_activity: None,
            });
        }
        let millis: f64 = score.parse().map_err(|_| {
            DomainError::Storage(format!("presence score is not a number: {score}"))
        })?;
        Ok(SessionEnd {
            became_offline: live_left == 0,
            last_activity: DateTime::from_timestamp_millis(millis as i64),
        })
    }

    async fn is_online(&self, user_id: UserId, now: DateTime<Utc>) -> Result<bool, DomainError> {
        let mut conn = self.connection.clone();
        let live: i64 = redis::cmd("ZCOUNT")
            .arg(sessions_key(user_id))
            .arg(format!("({}", now.timestamp_millis() - LIVENESS_TTL_MS))
            .arg("+inf")
            .query_async(&mut conn)
            .await
            .map_err(|e| storage("is_online", e))?;
        Ok(live > 0)
    }
}

#[cfg(test)]
mod tests {
    use chrono::{Duration, TimeZone};
    use uuid::Uuid;

    use super::*;

    fn redis_url() -> String {
        std::env::var("REDIS_URL").unwrap_or_else(|_| "redis://localhost:6379".to_string())
    }

    async fn tracker() -> RedisPresenceTracker {
        RedisPresenceTracker::connect(&redis_url())
            .await
            .expect("REDIS_URL must point at a reachable Redis (see `make redis-up`)")
    }

    fn t0() -> DateTime<Utc> {
        Utc.timestamp_opt(1_800_000_000, 0).unwrap()
    }

    fn at(secs: i64) -> DateTime<Utc> {
        t0() + Duration::seconds(secs)
    }

    #[tokio::test]
    async fn the_first_connection_comes_online_and_a_second_does_not() {
        let t = tracker().await;
        let user = UserId::generate();
        assert!(!t.is_online(user, at(0)).await.unwrap());

        let first = t.connect(user, Uuid::new_v4(), at(0)).await.unwrap();
        assert!(first.became_online);
        assert!(first.persist_last_seen);
        let second = t.connect(user, Uuid::new_v4(), at(1)).await.unwrap();
        assert!(!second.became_online);
        // the persist signal is throttled per user
        assert!(!second.persist_last_seen);
        assert!(t.is_online(user, at(1)).await.unwrap());
    }

    #[tokio::test]
    async fn touching_is_throttled_but_keeps_the_connection_alive() {
        let t = tracker().await;
        let (user, conn) = (UserId::generate(), Uuid::new_v4());
        t.connect(user, conn, at(0)).await.unwrap();
        assert!(!t.touch(user, conn, at(30)).await.unwrap().persist_last_seen);

        // a touch at +60s keeps it live past the original window
        t.touch(user, conn, at(60)).await.unwrap();
        assert!(t.is_online(user, at(120)).await.unwrap());
        assert!(!t.is_online(user, at(60 + 75)).await.unwrap());
    }

    #[tokio::test]
    async fn a_connection_that_stops_refreshing_goes_offline_without_a_close() {
        let t = tracker().await;
        let user = UserId::generate();
        t.connect(user, Uuid::new_v4(), at(0)).await.unwrap();
        assert!(t.is_online(user, at(74)).await.unwrap());
        assert!(!t.is_online(user, at(75)).await.unwrap());
    }

    #[tokio::test]
    async fn one_device_leaving_keeps_the_user_online_and_the_last_one_takes_them_offline() {
        let t = tracker().await;
        let (user, phone, tablet) = (UserId::generate(), Uuid::new_v4(), Uuid::new_v4());
        t.connect(user, phone, at(0)).await.unwrap();
        t.connect(user, tablet, at(5)).await.unwrap();

        let first = t.disconnect(user, phone, at(10)).await.unwrap();
        assert!(!first.became_offline);
        assert_eq!(first.last_activity, Some(at(0)));
        assert!(t.is_online(user, at(10)).await.unwrap());

        let last = t.disconnect(user, tablet, at(20)).await.unwrap();
        assert!(last.became_offline);
        assert_eq!(last.last_activity, Some(at(5)));
        assert!(!t.is_online(user, at(20)).await.unwrap());
    }

    #[tokio::test]
    async fn a_timed_out_connection_still_reports_its_last_activity_when_removed() {
        let t = tracker().await;
        let (user, conn) = (UserId::generate(), Uuid::new_v4());
        t.connect(user, conn, at(0)).await.unwrap();
        t.touch(user, conn, at(20)).await.unwrap();
        // the idle timeout only notices at +100s, after the liveness window
        let end = t.disconnect(user, conn, at(100)).await.unwrap();
        assert!(end.became_offline);
        assert_eq!(end.last_activity, Some(at(20)));
    }

    #[tokio::test]
    async fn removing_an_unknown_connection_changes_nothing() {
        let t = tracker().await;
        let user = UserId::generate();
        let end = t.disconnect(user, Uuid::new_v4(), at(0)).await.unwrap();
        assert!(!end.became_offline);
        assert_eq!(end.last_activity, None);
        // and removing the same connection twice is safe
        let conn = Uuid::new_v4();
        t.connect(user, conn, at(0)).await.unwrap();
        assert!(
            t.disconnect(user, conn, at(1))
                .await
                .unwrap()
                .became_offline
        );
        assert!(
            !t.disconnect(user, conn, at(2))
                .await
                .unwrap()
                .became_offline
        );
    }

    #[tokio::test]
    async fn users_are_isolated_from_each_other() {
        let t = tracker().await;
        let (a, b) = (UserId::generate(), UserId::generate());
        t.connect(a, Uuid::new_v4(), at(0)).await.unwrap();
        assert!(t.is_online(a, at(1)).await.unwrap());
        assert!(!t.is_online(b, at(1)).await.unwrap());
    }

    #[tokio::test]
    async fn coming_back_after_expiry_counts_as_coming_online_again() {
        let t = tracker().await;
        let user = UserId::generate();
        t.connect(user, Uuid::new_v4(), at(0)).await.unwrap();
        // the old connection silently died; a new one arrives after the window
        let again = t.connect(user, Uuid::new_v4(), at(200)).await.unwrap();
        assert!(again.became_online);
    }
}
