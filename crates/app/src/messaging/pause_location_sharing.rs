//! [`PauseLocationSharing`]: temporarily suspend an active location-sharing
//! session. No realtime notification — mirrors legacy, which does not
//! notify the recipient on pause (only on start/update/end).

use std::sync::Arc;

use kudicall_common::{LocationSharingSessionId, UserId};
use kudicall_domain::messaging::{LocationSharingRepository, LocationSharingSession};
use kudicall_domain::DomainError;

use crate::error::UseCaseError;

/// Input for pausing a location-sharing session.
#[derive(Debug)]
pub struct PauseLocationSharingCommand {
    /// The session to pause.
    pub session_id: LocationSharingSessionId,
    /// The acting user — must be the session's sharer.
    pub sharer_id: UserId,
}

/// Pauses an active location-sharing session.
pub struct PauseLocationSharing {
    sessions: Arc<dyn LocationSharingRepository>,
}

impl PauseLocationSharing {
    /// Build the use case.
    pub fn new(sessions: Arc<dyn LocationSharingRepository>) -> Self {
        Self { sessions }
    }

    /// # Errors
    /// - [`DomainError::LocationSharingSessionNotFound`] if `cmd.session_id`
    ///   doesn't exist or `cmd.sharer_id` isn't its sharer.
    /// - [`DomainError::InvalidLocationSharingTransition`] if not currently
    ///   `Active`.
    pub async fn execute(
        &self,
        cmd: PauseLocationSharingCommand,
    ) -> Result<LocationSharingSession, UseCaseError> {
        let mut session = self
            .sessions
            .find_for_sharer(cmd.session_id, cmd.sharer_id)
            .await?
            .ok_or(DomainError::LocationSharingSessionNotFound)?;

        session.pause()?;
        self.sessions.save(&session).await?;
        Ok(session)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use chrono::{TimeZone, Utc};
    use kudicall_domain::messaging::LocationSharingStatus;

    use super::*;
    use crate::messaging::testing::{FakeLocationSharingRepository, SharedStore, Store};

    fn t0() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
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
    async fn the_sharer_can_pause_an_active_session() {
        let sharer = UserId::generate();
        let recipient = UserId::generate();
        let session = active_session(sharer, recipient);
        let session_id = session.id;
        let store: SharedStore = Arc::new(Mutex::new(Store {
            location_sessions: vec![session],
            ..Default::default()
        }));
        let uc = PauseLocationSharing::new(Arc::new(FakeLocationSharingRepository {
            store: store.clone(),
        }));

        let paused = uc
            .execute(PauseLocationSharingCommand {
                session_id,
                sharer_id: sharer,
            })
            .await
            .unwrap();

        assert_eq!(paused.status, LocationSharingStatus::Paused);
    }

    #[tokio::test]
    async fn a_non_sharer_cannot_pause_it() {
        let sharer = UserId::generate();
        let recipient = UserId::generate();
        let session = active_session(sharer, recipient);
        let session_id = session.id;
        let store: SharedStore = Arc::new(Mutex::new(Store {
            location_sessions: vec![session],
            ..Default::default()
        }));
        let uc = PauseLocationSharing::new(Arc::new(FakeLocationSharingRepository { store }));

        let err = uc
            .execute(PauseLocationSharingCommand {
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
}
