//! [`StopLocationSharing`]: end a location-sharing session the sharer
//! started.

use std::sync::Arc;

use kudicall_common::{Clock, LocationSharingSessionId, UserId};
use kudicall_domain::messaging::{
    LocationSharingRepository, LocationSharingSession, LocationUpdateStore,
};
use kudicall_domain::realtime::{RealtimeEvent, RealtimePublisher};
use kudicall_domain::DomainError;

use crate::error::UseCaseError;

/// Input for stopping a location-sharing session.
#[derive(Debug)]
pub struct StopLocationSharingCommand {
    /// The session to stop.
    pub session_id: LocationSharingSessionId,
    /// The acting user — must be the session's sharer.
    pub sharer_id: UserId,
}

/// Ends a location-sharing session.
pub struct StopLocationSharing {
    sessions: Arc<dyn LocationSharingRepository>,
    updates: Arc<dyn LocationUpdateStore>,
    realtime: Arc<dyn RealtimePublisher>,
    clock: Arc<dyn Clock>,
}

impl StopLocationSharing {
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
    /// - [`DomainError::InvalidLocationSharingTransition`] if already
    ///   `Ended`.
    pub async fn execute(
        &self,
        cmd: StopLocationSharingCommand,
    ) -> Result<LocationSharingSession, UseCaseError> {
        let mut session = self
            .sessions
            .find_for_sharer(cmd.session_id, cmd.sharer_id)
            .await?
            .ok_or(DomainError::LocationSharingSessionNotFound)?;

        session.end(self.clock.now())?;
        self.sessions.save(&session).await?;

        // Privacy: delete the coordinate trail immediately rather than
        // waiting out its TTL, matching legacy's explicit `DEL` on stop.
        if let Err(e) = self.updates.clear(session.id).await {
            tracing::warn!("failed to clear location update trail on stop: {e}");
        }

        if let Err(e) = self
            .realtime
            .publish(
                session.recipient_id,
                RealtimeEvent::LocationSharingEnded {
                    session_id: session.id,
                    sharer_id: session.sharer_id,
                },
            )
            .await
        {
            tracing::warn!("failed to publish LocationSharingEnded event: {e}");
        }

        Ok(session)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use chrono::{TimeZone, Utc};
    use kudicall_common::TestClock;
    use kudicall_domain::messaging::LocationSharingStatus;

    use super::*;
    use crate::messaging::testing::{
        FakeLocationSharingRepository, FakeLocationUpdateStore, FakeRealtimePublisher, SharedStore,
        Store,
    };

    fn t0() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn build(
        session: LocationSharingSession,
    ) -> (StopLocationSharing, SharedStore, Arc<FakeRealtimePublisher>) {
        let store: SharedStore = Arc::new(Mutex::new(Store {
            location_sessions: vec![session],
            ..Default::default()
        }));
        let realtime = Arc::new(FakeRealtimePublisher::default());
        let uc = StopLocationSharing::new(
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

    fn active_session(sharer: UserId, recipient: UserId) -> LocationSharingSession {
        LocationSharingSession::new(
            LocationSharingSessionId::generate(),
            None,
            sharer,
            recipient,
            None,
            t0(),
        )
        .unwrap()
    }

    #[tokio::test]
    async fn the_sharer_can_stop_an_active_session() {
        let sharer = UserId::generate();
        let recipient = UserId::generate();
        let session = active_session(sharer, recipient);
        let session_id = session.id;
        let (uc, store, realtime) = build(session);

        let stopped = uc
            .execute(StopLocationSharingCommand {
                session_id,
                sharer_id: sharer,
            })
            .await
            .unwrap();

        assert_eq!(stopped.status, LocationSharingStatus::Ended);
        assert_eq!(stopped.ended_at, Some(t0()));
        assert_eq!(
            store.lock().unwrap().location_sessions[0].status,
            LocationSharingStatus::Ended
        );
        assert_eq!(realtime.published.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn stopping_clears_the_update_trail() {
        let sharer = UserId::generate();
        let recipient = UserId::generate();
        let session = active_session(sharer, recipient);
        let session_id = session.id;
        let (uc, store, _realtime) = build(session);
        store.lock().unwrap().location_updates.push(
            kudicall_domain::messaging::LocationUpdate::new(
                session_id,
                kudicall_domain::messaging::GeoCoordinate::parse(0.0, 0.0).unwrap(),
                None,
                None,
                None,
                t0(),
            ),
        );

        uc.execute(StopLocationSharingCommand {
            session_id,
            sharer_id: sharer,
        })
        .await
        .unwrap();

        assert!(store.lock().unwrap().location_updates.is_empty());
    }

    #[tokio::test]
    async fn a_non_sharer_cannot_stop_it() {
        let sharer = UserId::generate();
        let recipient = UserId::generate();
        let session = active_session(sharer, recipient);
        let session_id = session.id;
        let (uc, _store, _realtime) = build(session);

        let err = uc
            .execute(StopLocationSharingCommand {
                session_id,
                sharer_id: recipient,
            })
            .await
            .unwrap_err();

        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::LocationSharingSessionNotFound)
        ));
    }

    #[tokio::test]
    async fn stopping_an_already_ended_session_is_an_error() {
        let sharer = UserId::generate();
        let recipient = UserId::generate();
        let session = active_session(sharer, recipient);
        let session_id = session.id;
        let (uc, _store, _realtime) = build(session);

        uc.execute(StopLocationSharingCommand {
            session_id,
            sharer_id: sharer,
        })
        .await
        .unwrap();

        let err = uc
            .execute(StopLocationSharingCommand {
                session_id,
                sharer_id: sharer,
            })
            .await
            .unwrap_err();

        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::InvalidLocationSharingTransition { .. })
        ));
    }
}
