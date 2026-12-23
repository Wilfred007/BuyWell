//! A no-op [`LocationUpdateStore`]: discards every update, always returns
//! empty history. Wired into `server`'s HTTP-layer test helpers, which
//! exercise messaging routes other than location sharing and don't need a
//! real Redis trail — mirrors [`super::super::realtime::NoopRealtimePublisher`].

use async_trait::async_trait;
use kudicall_common::LocationSharingSessionId;
use kudicall_domain::messaging::{LocationUpdate, LocationUpdateStore};
use kudicall_domain::DomainError;

/// Discards every update. See the module doc for why this exists.
pub struct NoopLocationUpdateStore;

#[async_trait]
impl LocationUpdateStore for NoopLocationUpdateStore {
    async fn append(&self, update: &LocationUpdate, _ttl_secs: u64) -> Result<(), DomainError> {
        tracing::debug!(
            session_id = %update.session_id,
            "location update discarded: no store wired"
        );
        Ok(())
    }

    async fn history(
        &self,
        _session_id: LocationSharingSessionId,
    ) -> Result<Vec<LocationUpdate>, DomainError> {
        Ok(Vec::new())
    }

    async fn clear(&self, _session_id: LocationSharingSessionId) -> Result<(), DomainError> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kudicall_domain::messaging::GeoCoordinate;

    #[tokio::test]
    async fn it_always_succeeds_and_history_is_always_empty() {
        let store = NoopLocationUpdateStore;
        let session_id = LocationSharingSessionId::generate();
        let update = LocationUpdate::new(
            session_id,
            GeoCoordinate::parse(0.0, 0.0).unwrap(),
            None,
            None,
            None,
            chrono::Utc::now(),
        );

        assert!(store.append(&update, 60).await.is_ok());
        assert!(store.history(session_id).await.unwrap().is_empty());
        assert!(store.clear(session_id).await.is_ok());
    }
}
