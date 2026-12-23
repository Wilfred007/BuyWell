//! [`RedisLocationUpdateStore`]: the real, Redis-backed implementation of
//! [`LocationUpdateStore`]. Mirrors legacy's
//! `location_sharing_service.rs` design: a session's coordinate trail lives
//! only in Redis, in a per-session sorted set keyed by timestamp, with a
//! TTL — never in Postgres. This is a privacy choice, not a performance
//! one: location history should not outlive the session that produced it
//! by more than its configured TTL.

use async_trait::async_trait;
use kudicall_common::LocationSharingSessionId;
use kudicall_domain::messaging::{GeoCoordinate, LocationUpdate, LocationUpdateStore};
use kudicall_domain::DomainError;
use redis::aio::ConnectionManager;
use redis::AsyncCommands;
use serde::{Deserialize, Serialize};

/// The JSON shape stored as each sorted-set member.
/// `domain::messaging::LocationUpdate` carries no `serde` derive (`domain`
/// has zero I/O), so this adapter owns the wire shape and converts by hand —
/// same reasoning as `redis::realtime::wire`.
#[derive(Serialize, Deserialize)]
struct WireUpdate {
    latitude: f64,
    longitude: f64,
    accuracy: Option<f64>,
    heading: Option<f64>,
    speed: Option<f64>,
    timestamp: String,
}

fn key_for(session_id: LocationSharingSessionId) -> String {
    format!("location:session:{}:updates", session_id.as_uuid())
}

/// Redis-backed [`LocationUpdateStore`].
pub struct RedisLocationUpdateStore {
    connection: ConnectionManager,
}

impl RedisLocationUpdateStore {
    /// Connect to `redis_url`.
    ///
    /// # Errors
    /// [`DomainError::Storage`] if `redis_url` is invalid or the connection
    /// cannot be established.
    pub async fn connect(redis_url: &str) -> Result<Self, DomainError> {
        let client = redis::Client::open(redis_url)
            .map_err(|error| DomainError::Storage(format!("invalid REDIS_URL: {error}")))?;
        let connection = client.get_connection_manager().await.map_err(|error| {
            DomainError::Storage(format!(
                "could not open the location update store connection: {error}"
            ))
        })?;
        Ok(Self { connection })
    }
}

#[async_trait]
impl LocationUpdateStore for RedisLocationUpdateStore {
    async fn append(&self, update: &LocationUpdate, ttl_secs: u64) -> Result<(), DomainError> {
        let wire = WireUpdate {
            latitude: update.coordinate.latitude,
            longitude: update.coordinate.longitude,
            accuracy: update.accuracy,
            heading: update.heading,
            speed: update.speed,
            timestamp: update.timestamp.to_rfc3339(),
        };
        let payload = serde_json::to_string(&wire).map_err(|error| {
            DomainError::Storage(format!("could not encode a location update: {error}"))
        })?;
        let score = update.timestamp.timestamp_millis();

        let mut connection = self.connection.clone();
        let key = key_for(update.session_id);
        let _: () = connection
            .zadd(&key, payload, score)
            .await
            .map_err(|error| {
                DomainError::Storage(format!("could not store a location update: {error}"))
            })?;
        let _: () = connection
            .expire(&key, ttl_secs as i64)
            .await
            .map_err(|error| {
                DomainError::Storage(format!(
                    "could not set the location update trail's TTL: {error}"
                ))
            })?;
        Ok(())
    }

    async fn history(
        &self,
        session_id: LocationSharingSessionId,
    ) -> Result<Vec<LocationUpdate>, DomainError> {
        let mut connection = self.connection.clone();
        let raw: Vec<String> = connection
            .zrange(key_for(session_id), 0, -1)
            .await
            .map_err(|error| {
                DomainError::Storage(format!("could not read location update history: {error}"))
            })?;

        raw.into_iter()
            .map(|payload| {
                let wire: WireUpdate = serde_json::from_str(&payload).map_err(|error| {
                    DomainError::Storage(format!("could not decode a location update: {error}"))
                })?;
                let coordinate =
                    GeoCoordinate::parse(wire.latitude, wire.longitude).map_err(|_| {
                        DomainError::Storage(
                            "a stored location update had an invalid coordinate".to_string(),
                        )
                    })?;
                let timestamp = chrono::DateTime::parse_from_rfc3339(&wire.timestamp)
                    .map(|dt| dt.with_timezone(&chrono::Utc))
                    .map_err(|error| {
                        DomainError::Storage(format!(
                            "a stored location update had a malformed timestamp: {error}"
                        ))
                    })?;
                Ok(LocationUpdate {
                    session_id,
                    coordinate,
                    accuracy: wire.accuracy,
                    heading: wire.heading,
                    speed: wire.speed,
                    timestamp,
                })
            })
            .collect()
    }

    async fn clear(&self, session_id: LocationSharingSessionId) -> Result<(), DomainError> {
        let mut connection = self.connection.clone();
        let _: () = connection.del(key_for(session_id)).await.map_err(|error| {
            DomainError::Storage(format!(
                "could not clear the location update trail: {error}"
            ))
        })?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn redis_url() -> String {
        std::env::var("REDIS_URL").unwrap_or_else(|_| "redis://localhost:6379".to_string())
    }

    async fn store() -> RedisLocationUpdateStore {
        RedisLocationUpdateStore::connect(&redis_url())
            .await
            .expect("REDIS_URL must point at a reachable Redis (see `make redis-up`)")
    }

    fn update(session_id: LocationSharingSessionId, lat: f64, lng: f64) -> LocationUpdate {
        LocationUpdate::new(
            session_id,
            GeoCoordinate::parse(lat, lng).unwrap(),
            Some(5.0),
            None,
            None,
            chrono::Utc::now(),
        )
    }

    fn unique_session_id() -> LocationSharingSessionId {
        LocationSharingSessionId::from_uuid(Uuid::new_v4())
    }

    #[tokio::test]
    async fn an_appended_update_round_trips_through_history() {
        let store = store().await;
        let session_id = unique_session_id();
        let u = update(session_id, 6.5244, 3.3792);

        store.append(&u, 300).await.expect("redis reachable");
        let history = store.history(session_id).await.unwrap();

        assert_eq!(history.len(), 1);
        assert_eq!(history[0].coordinate.latitude, 6.5244);
        assert_eq!(history[0].accuracy, Some(5.0));
    }

    #[tokio::test]
    async fn history_is_empty_for_an_unknown_session() {
        let store = store().await;
        let session_id = unique_session_id();

        assert!(store.history(session_id).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn multiple_updates_come_back_oldest_first() {
        let store = store().await;
        let session_id = unique_session_id();

        let first = update(session_id, 1.0, 1.0);
        store.append(&first, 300).await.unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        let second = update(session_id, 2.0, 2.0);
        store.append(&second, 300).await.unwrap();

        let history = store.history(session_id).await.unwrap();
        assert_eq!(history.len(), 2);
        assert_eq!(history[0].coordinate.latitude, 1.0);
        assert_eq!(history[1].coordinate.latitude, 2.0);
    }

    #[tokio::test]
    async fn clear_deletes_the_whole_trail() {
        let store = store().await;
        let session_id = unique_session_id();
        store
            .append(&update(session_id, 1.0, 1.0), 300)
            .await
            .unwrap();

        store.clear(session_id).await.unwrap();

        assert!(store.history(session_id).await.unwrap().is_empty());
    }
}
