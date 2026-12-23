//! [`RedisPresenceWatchers`]: the Redis-backed [`PresenceWatchers`].
//!
//! Two sets per user keep the index readable in both directions:
//! `presence:{u}:watchers` (viewers watching `u`) and `presence:{u}:watching`
//! (users `u` is watching). Both expire after [`WATCH_TTL_SECS`] of no new
//! lookup, so interest nobody renews disappears on its own. A watch writes to
//! two different users' keys, so the pair is written by one script.

use async_trait::async_trait;
use kudicall_common::UserId;
use kudicall_domain::error::DomainError;
use kudicall_domain::presence::PresenceWatchers;
use redis::aio::ConnectionManager;
use redis::Script;
use uuid::Uuid;

/// How long a watch lives without being renewed by another lookup. A client
/// re-issues its lookups after every reconnect, so a day is generous.
pub const WATCH_TTL_SECS: i64 = 86_400;

fn watchers_key(target: UserId) -> String {
    format!("presence:{{{}}}:watchers", target.as_uuid())
}

fn watching_key(viewer: UserId) -> String {
    format!("presence:{{{}}}:watching", viewer.as_uuid())
}

// KEYS[1] = target's watchers set, KEYS[2] = viewer's watching set
// ARGV: viewer id, target id, ttl secs
const WATCH: &str = r#"
redis.call('SADD', KEYS[1], ARGV[1])
redis.call('EXPIRE', KEYS[1], ARGV[3])
redis.call('SADD', KEYS[2], ARGV[2])
redis.call('EXPIRE', KEYS[2], ARGV[3])
return 1
"#;

fn storage(context: &str, error: redis::RedisError) -> DomainError {
    DomainError::Storage(format!("presence watchers {context}: {error}"))
}

fn parse_ids(raw: Vec<String>) -> Result<Vec<UserId>, DomainError> {
    raw.into_iter()
        .map(|id| {
            id.parse::<Uuid>()
                .map(UserId::from_uuid)
                .map_err(|_| DomainError::Storage(format!("presence watcher id invalid: {id}")))
        })
        .collect()
}

/// Redis-backed [`PresenceWatchers`].
pub struct RedisPresenceWatchers {
    connection: ConnectionManager,
}

impl RedisPresenceWatchers {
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
                "could not open the presence watchers connection: {error}"
            ))
        })?;
        Ok(Self { connection })
    }
}

#[async_trait]
impl PresenceWatchers for RedisPresenceWatchers {
    async fn watch(&self, viewer: UserId, target: UserId) -> Result<(), DomainError> {
        let mut conn = self.connection.clone();
        let _: i64 = Script::new(WATCH)
            .key(watchers_key(target))
            .key(watching_key(viewer))
            .arg(viewer.as_uuid().to_string())
            .arg(target.as_uuid().to_string())
            .arg(WATCH_TTL_SECS)
            .invoke_async(&mut conn)
            .await
            .map_err(|e| storage("watch", e))?;
        Ok(())
    }

    async fn watchers_of(&self, target: UserId) -> Result<Vec<UserId>, DomainError> {
        let mut conn = self.connection.clone();
        let raw: Vec<String> = redis::cmd("SMEMBERS")
            .arg(watchers_key(target))
            .query_async(&mut conn)
            .await
            .map_err(|e| storage("watchers_of", e))?;
        parse_ids(raw)
    }

    async fn watching(&self, viewer: UserId) -> Result<Vec<UserId>, DomainError> {
        let mut conn = self.connection.clone();
        let raw: Vec<String> = redis::cmd("SMEMBERS")
            .arg(watching_key(viewer))
            .query_async(&mut conn)
            .await
            .map_err(|e| storage("watching", e))?;
        parse_ids(raw)
    }

    async fn clear_viewer(&self, viewer: UserId) -> Result<(), DomainError> {
        let targets = self.watching(viewer).await?;
        let mut conn = self.connection.clone();
        let mut pipe = redis::pipe();
        pipe.atomic();
        for target in targets {
            pipe.cmd("SREM")
                .arg(watchers_key(target))
                .arg(viewer.as_uuid().to_string())
                .ignore();
        }
        pipe.cmd("DEL").arg(watching_key(viewer)).ignore();
        let _: () = pipe
            .query_async(&mut conn)
            .await
            .map_err(|e| storage("clear_viewer", e))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn redis_url() -> String {
        std::env::var("REDIS_URL").unwrap_or_else(|_| "redis://localhost:6379".to_string())
    }

    async fn watchers() -> RedisPresenceWatchers {
        RedisPresenceWatchers::connect(&redis_url())
            .await
            .expect("REDIS_URL must point at a reachable Redis (see `make redis-up`)")
    }

    fn sorted(mut ids: Vec<UserId>) -> Vec<UserId> {
        ids.sort_by_key(|u| u.as_uuid());
        ids
    }

    #[tokio::test]
    async fn a_watch_is_visible_from_both_sides_and_is_idempotent() {
        let w = watchers().await;
        let (viewer, target) = (UserId::generate(), UserId::generate());
        w.watch(viewer, target).await.unwrap();
        w.watch(viewer, target).await.unwrap();
        assert_eq!(w.watchers_of(target).await.unwrap(), vec![viewer]);
        assert_eq!(w.watching(viewer).await.unwrap(), vec![target]);
        // nothing leaks to the wrong direction
        assert!(w.watchers_of(viewer).await.unwrap().is_empty());
        assert!(w.watching(target).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn several_viewers_and_targets_are_all_listed() {
        let w = watchers().await;
        let (target, other_target) = (UserId::generate(), UserId::generate());
        let (a, b) = (UserId::generate(), UserId::generate());
        w.watch(a, target).await.unwrap();
        w.watch(b, target).await.unwrap();
        w.watch(a, other_target).await.unwrap();
        assert_eq!(
            sorted(w.watchers_of(target).await.unwrap()),
            sorted(vec![a, b])
        );
        assert_eq!(
            sorted(w.watching(a).await.unwrap()),
            sorted(vec![target, other_target])
        );
    }

    #[tokio::test]
    async fn clearing_a_viewer_removes_only_their_watches() {
        let w = watchers().await;
        let (target, other_target) = (UserId::generate(), UserId::generate());
        let (leaving, staying) = (UserId::generate(), UserId::generate());
        w.watch(leaving, target).await.unwrap();
        w.watch(leaving, other_target).await.unwrap();
        w.watch(staying, target).await.unwrap();

        w.clear_viewer(leaving).await.unwrap();

        assert!(w.watching(leaving).await.unwrap().is_empty());
        assert_eq!(w.watchers_of(target).await.unwrap(), vec![staying]);
        assert!(w.watchers_of(other_target).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn clearing_a_viewer_with_no_watches_is_a_no_op() {
        let w = watchers().await;
        w.clear_viewer(UserId::generate()).await.unwrap();
    }

    #[tokio::test]
    async fn a_watch_expires_on_its_own() {
        let w = watchers().await;
        let (viewer, target) = (UserId::generate(), UserId::generate());
        w.watch(viewer, target).await.unwrap();
        let mut conn = w.connection.clone();
        let ttl: i64 = redis::cmd("TTL")
            .arg(watchers_key(target))
            .query_async(&mut conn)
            .await
            .unwrap();
        assert!(ttl > 0 && ttl <= WATCH_TTL_SECS);
    }
}
