//! [`SendLocationUpdate`]: post a new coordinate to an active
//! location-sharing session.

use std::sync::Arc;

use kudicall_common::{Clock, LocationSharingSessionId, UserId};
use kudicall_domain::messaging::{
    GeoCoordinate, LocationSharingRepository, LocationUpdate, LocationUpdateStore,
};
use kudicall_domain::realtime::{RealtimeEvent, RealtimePublisher};
use kudicall_domain::DomainError;

use crate::error::UseCaseError;

/// Default trail TTL when a session has no fixed `expires_at`: 24 hours,
/// matching legacy.
const DEFAULT_TTL_SECS: u64 = 86_400;

/// Input for posting a location update.
#[derive(Debug)]
pub struct SendLocationUpdateCommand {
    /// The session to post into.
    pub session_id: LocationSharingSessionId,
    /// The acting user — must be the session's sharer.
    pub sharer_id: UserId,
    /// Where the sharer is.
    pub latitude: f64,
    /// Where the sharer is.
    pub longitude: f64,
    /// GPS accuracy in meters, if reported.
    pub accuracy: Option<f64>,
    /// Direction of travel in degrees (0-360), if reported.
    pub heading: Option<f64>,
    /// Speed of travel in meters per second, if reported.
    pub speed: Option<f64>,
}

/// Posts a location update into an active session's trail and notifies the
/// recipient.
pub struct SendLocationUpdate {
    sessions: Arc<dyn LocationSharingRepository>,
    updates: Arc<dyn LocationUpdateStore>,
    realtime: Arc<dyn RealtimePublisher>,
    clock: Arc<dyn Clock>,
}

impl SendLocationUpdate {
    /// Build the use case.
    pub fn new(
        sessions: Arc<dyn LocationSharingRepository>,
        updates: Arc<dyn LocationUpdateStore>,
        realtime: Arc<dyn RealtimePublisher>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            sessions,
            updates,
            realtime,
            clock,
        }
    }

    /// # Errors
    /// - [`DomainError::LocationSharingSessionNotFound`] if `cmd.session_id`
    ///   doesn't exist or `cmd.sharer_id` isn't its sharer.
    /// - [`DomainError::InvalidCoordinate`] if the latitude/longitude are
    ///   out of range.
    /// - [`DomainError::LocationSharingSessionExpired`] if past the
    ///   session's `expires_at`.
    /// - [`DomainError::LocationSharingSessionNotActive`] if the session is
    ///   `Paused` or `Ended`.
    pub async fn execute(
        &self,
        cmd: SendLocationUpdateCommand,
    ) -> Result<LocationUpdate, UseCaseError> {
        let session = self
            .sessions
            .find_for_sharer(cmd.session_id, cmd.sharer_id)
            .await?
            .ok_or(DomainError::LocationSharingSessionNotFound)?;

        let now = self.clock.now();
        if session.is_expired(now) {
            return Err(DomainError::LocationSharingSessionExpired.into());
        }
        if !session.accepts_updates(now) {
            return Err(DomainError::LocationSharingSessionNotActive.into());
        }

        let coordinate = GeoCoordinate::parse(cmd.latitude, cmd.longitude)?;
        let update = LocationUpdate::new(
            session.id,
            coordinate,
            cmd.accuracy,
            cmd.heading,
            cmd.speed,
            now,
        );

        let ttl_secs = session
            .expires_at
            .map(|expiry| (expiry - now).num_seconds().max(0) as u64)
            .unwrap_or(DEFAULT_TTL_SECS);
        self.updates.append(&update, ttl_secs).await?;

        if let Err(e) = self
            .realtime
            .publish(
                session.recipient_id,
                RealtimeEvent::LocationUpdateReceived {
                    session_id: session.id,
                    sharer_id: session.sharer_id,
                    coordinate,
                    accuracy: cmd.accuracy,
                    heading: cmd.heading,
                    speed: cmd.speed,
                    timestamp: update.timestamp,
                },
            )
            .await
        {
            tracing::warn!("failed to publish LocationUpdateReceived event: {e}");
        }

        Ok(update)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use chrono::{TimeZone, Utc};
    use kudicall_common::TestClock;
    use kudicall_domain::messaging::LocationSharingSession;

    use super::*;
    use crate::messaging::testing::{
        FakeLocationSharingRepository, FakeLocationUpdateStore, FakeRealtimePublisher, SharedStore,
        Store,
    };

    fn t0() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn command(
        session_id: LocationSharingSessionId,
        sharer_id: UserId,
    ) -> SendLocationUpdateCommand {
        SendLocationUpdateCommand {
            session_id,
            sharer_id,
            latitude: 6.5244,
            longitude: 3.3792,
            accuracy: Some(10.0),
            heading: None,
            speed: None,
        }
    }

    fn build(
        session: LocationSharingSession,
    ) -> (SendLocationUpdate, SharedStore, Arc<FakeRealtimePublisher>) {
        let store: SharedStore = Arc::new(Mutex::new(Store {
            location_sessions: vec![session],
            ..Default::default()
        }));
        let realtime = Arc::new(FakeRealtimePublisher::default());
        let uc = SendLocationUpdate::new(
            Arc::new(FakeLocationSharingRepository {
                store: store.clone(),
            }),
            Arc::new(FakeLocationUpdateStore {
                store: store.clone(),
            }),
            realtime.clone(),
            Arc::new(TestClock::new(t0())),
        );
        (uc, store, realtime)
    }

    #[tokio::test]
    async fn the_sharer_can_post_an_update_to_an_active_session() {
        let sharer = UserId::generate();
        let recipient = UserId::generate();
        let session = LocationSharingSession::new(
            LocationSharingSessionId::generate(),
            None,
            sharer,
            recipient,
            None,
            t0(),
        )
        .unwrap();
        let session_id = session.id;
        let (uc, store, realtime) = build(session);

        let update = uc.execute(command(session_id, sharer)).await.unwrap();

        assert_eq!(update.coordinate.latitude, 6.5244);
        assert_eq!(store.lock().unwrap().location_updates.len(), 1);
        assert_eq!(realtime.published.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn rejects_an_out_of_range_coordinate() {
        let sharer = UserId::generate();
        let recipient = UserId::generate();
        let session = LocationSharingSession::new(
            LocationSharingSessionId::generate(),
            None,
            sharer,
            recipient,
            None,
            t0(),
        )
        .unwrap();
        let session_id = session.id;
        let (uc, _store, _realtime) = build(session);

        let mut cmd = command(session_id, sharer);
        cmd.latitude = 999.0;
        let err = uc.execute(cmd).await.unwrap_err();

        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::InvalidCoordinate)
        ));
    }

    #[tokio::test]
    async fn rejects_an_update_to_a_paused_session() {
        let sharer = UserId::generate();
        let recipient = UserId::generate();
        let mut session = LocationSharingSession::new(
            LocationSharingSessionId::generate(),
            None,
            sharer,
            recipient,
            None,
            t0(),
        )
        .unwrap();
        session.pause().unwrap();
        let session_id = session.id;
        let (uc, _store, _realtime) = build(session);

        let err = uc.execute(command(session_id, sharer)).await.unwrap_err();

        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::LocationSharingSessionNotActive)
        ));
    }

    #[tokio::test]
    async fn rejects_an_update_past_expiry() {
        let sharer = UserId::generate();
        let recipient = UserId::generate();
        let expiry = t0();
        let session = LocationSharingSession::new(
            LocationSharingSessionId::generate(),
            None,
            sharer,
            recipient,
            Some(expiry),
            expiry,
        )
        .unwrap();
        let session_id = session.id;
        let store: SharedStore = Arc::new(Mutex::new(Store {
            location_sessions: vec![session],
            ..Default::default()
        }));
        let later = expiry + chrono::Duration::seconds(1);
        let uc = SendLocationUpdate::new(
            Arc::new(FakeLocationSharingRepository {
                store: store.clone(),
            }),
            Arc::new(FakeLocationUpdateStore { store }),
            Arc::new(FakeRealtimePublisher::default()),
            Arc::new(TestClock::new(later)),
        );

        let err = uc.execute(command(session_id, sharer)).await.unwrap_err();

        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::LocationSharingSessionExpired)
        ));
    }

    #[tokio::test]
    async fn a_non_sharer_cannot_post_an_update() {
        let sharer = UserId::generate();
        let recipient = UserId::generate();
        let session = LocationSharingSession::new(
            LocationSharingSessionId::generate(),
            None,
            sharer,
            recipient,
            None,
            t0(),
        )
        .unwrap();
        let session_id = session.id;
        let (uc, _store, _realtime) = build(session);

        let err = uc
            .execute(command(session_id, recipient))
            .await
            .unwrap_err();

        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::LocationSharingSessionNotFound)
        ));
    }
}
