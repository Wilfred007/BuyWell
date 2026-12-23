//! [`GetLocationHistory`]: read a session's posted coordinate trail. Either
//! participant (sharer or recipient) may read it.

use std::sync::Arc;

use kudicall_common::{LocationSharingSessionId, UserId};
use kudicall_domain::messaging::{LocationSharingRepository, LocationUpdate, LocationUpdateStore};
use kudicall_domain::DomainError;

use crate::error::UseCaseError;

/// Reads a location-sharing session's coordinate history.
pub struct GetLocationHistory {
    sessions: Arc<dyn LocationSharingRepository>,
    updates: Arc<dyn LocationUpdateStore>,
}

impl GetLocationHistory {
    /// Build the use case.
    pub fn new(
        sessions: Arc<dyn LocationSharingRepository>,
        updates: Arc<dyn LocationUpdateStore>,
    ) -> Self {
        Self { sessions, updates }
    }

    /// # Errors
    /// [`DomainError::LocationSharingSessionNotFound`] if `session_id`
    /// doesn't exist or `user_id` is neither its sharer nor recipient.
    pub async fn execute(
        &self,
        session_id: LocationSharingSessionId,
        user_id: UserId,
    ) -> Result<Vec<LocationUpdate>, UseCaseError> {
        self.sessions
            .find_for_participant(session_id, user_id)
            .await?
            .ok_or(DomainError::LocationSharingSessionNotFound)?;

        Ok(self.updates.history(session_id).await?)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use chrono::{TimeZone, Utc};
    use kudicall_domain::messaging::{GeoCoordinate, LocationSharingSession};

    use super::*;
    use crate::messaging::testing::{
        FakeLocationSharingRepository, FakeLocationUpdateStore, SharedStore, Store,
    };

    fn t0() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn build(session: LocationSharingSession, updates: Vec<LocationUpdate>) -> GetLocationHistory {
        let store: SharedStore = Arc::new(Mutex::new(Store {
            location_sessions: vec![session],
            location_updates: updates,
            ..Default::default()
        }));
        GetLocationHistory::new(
            Arc::new(FakeLocationSharingRepository {
                store: store.clone(),
            }),
            Arc::new(FakeLocationUpdateStore { store }),
        )
    }

    #[tokio::test]
    async fn the_sharer_and_recipient_can_both_read_history() {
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
        let update = LocationUpdate::new(
            session_id,
            GeoCoordinate::parse(6.5, 3.3).unwrap(),
            None,
            None,
            None,
            t0(),
        );
        let uc = build(session, vec![update]);

        assert_eq!(uc.execute(session_id, sharer).await.unwrap().len(), 1);
        assert_eq!(uc.execute(session_id, recipient).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_non_participant_is_rejected() {
        let sharer = UserId::generate();
        let recipient = UserId::generate();
        let stranger = UserId::generate();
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
        let uc = build(session, vec![]);

        let err = uc.execute(session_id, stranger).await.unwrap_err();

        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::LocationSharingSessionNotFound)
        ));
    }
}
