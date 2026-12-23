//! [`ResumeLocationSharing`]: resume a paused location-sharing session. No
//! realtime notification, mirroring [`super::pause_location_sharing`].

use std::sync::Arc;

use kudicall_common::{Clock, LocationSharingSessionId, UserId};
use kudicall_domain::messaging::{LocationSharingRepository, LocationSharingSession};
use kudicall_domain::DomainError;

use crate::error::UseCaseError;

/// Input for resuming a location-sharing session.
#[derive(Debug)]
pub struct ResumeLocationSharingCommand {
    /// The session to resume.
    pub session_id: LocationSharingSessionId,
    /// The acting user — must be the session's sharer.
    pub sharer_id: UserId,
}

/// Resumes a paused location-sharing session.
pub struct ResumeLocationSharing {
    sessions: Arc<dyn LocationSharingRepository>,
    clock: Arc<dyn Clock>,
}

impl ResumeLocationSharing {
    /// Build the use case.
    pub fn new(sessions: Arc<dyn LocationSharingRepository>, clock: Arc<dyn Clock>) -> Self {
        Self { sessions, clock }
    }

    /// # Errors
    /// - [`DomainError::LocationSharingSessionNotFound`] if `cmd.session_id`
    ///   doesn't exist or `cmd.sharer_id` isn't its sharer.
    /// - [`DomainError::InvalidLocationSharingTransition`] if not currently
    ///   `Paused`.
    /// - [`DomainError::LocationSharingSessionExpired`] if past
    ///   `expires_at`.
    pub async fn execute(
        &self,
        cmd: ResumeLocationSharingCommand,
    ) -> Result<LocationSharingSession, UseCaseError> {
        let mut session = self
            .sessions
            .find_for_sharer(cmd.session_id, cmd.sharer_id)
            .await?
            .ok_or(DomainError::LocationSharingSessionNotFound)?;

        session.resume(self.clock.now())?;
        self.sessions.save(&session).await?;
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
    use crate::messaging::testing::{FakeLocationSharingRepository, SharedStore, Store};

    fn t0() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn paused_session(sharer: UserId, recipient: UserId) -> LocationSharingSession {
        let mut s = LocationSharingSession::new(
            LocationSharingSessionId::generate(),
            None,
            sharer,
            recipient,
            None,
            t0(),
        )
        .unwrap();
        s.pause().unwrap();
        s
    }

    #[tokio::test]
    async fn the_sharer_can_resume_a_paused_session() {
        let sharer = UserId::generate();
        let recipient = UserId::generate();
        let session = paused_session(sharer, recipient);
        let session_id = session.id;
        let store: SharedStore = Arc::new(Mutex::new(Store {
            location_sessions: vec![session],
            ..Default::default()
        }));
        let uc = ResumeLocationSharing::new(
            Arc::new(FakeLocationSharingRepository {
                store: store.clone(),
            }),
            Arc::new(TestClock::new(t0())),
        );

        let resumed = uc
            .execute(ResumeLocationSharingCommand {
                session_id,
                sharer_id: sharer,
            })
            .await
            .unwrap();

        assert_eq!(resumed.status, LocationSharingStatus::Active);
    }

    #[tokio::test]
    async fn resuming_past_expiry_is_an_error() {
        let sharer = UserId::generate();
        let recipient = UserId::generate();
        let mut session = LocationSharingSession::new(
            LocationSharingSessionId::generate(),
            None,
            sharer,
            recipient,
            Some(t0()),
            t0(),
        )
        .unwrap();
        session.pause().unwrap();
        let session_id = session.id;
        let store: SharedStore = Arc::new(Mutex::new(Store {
            location_sessions: vec![session],
            ..Default::default()
        }));
        let later = t0() + chrono::Duration::seconds(1);
        let uc = ResumeLocationSharing::new(
            Arc::new(FakeLocationSharingRepository { store }),
            Arc::new(TestClock::new(later)),
        );

        let err = uc
            .execute(ResumeLocationSharingCommand {
                session_id,
                sharer_id: sharer,
            })
            .await
            .unwrap_err();

        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::LocationSharingSessionExpired)
        ));
    }
}
