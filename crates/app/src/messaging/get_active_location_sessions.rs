//! [`GetActiveLocationSessions`]: list a user's currently active
//! location-sharing sessions, as either sharer or recipient.

use std::sync::Arc;

use kudicall_common::{Clock, UserId};
use kudicall_domain::messaging::{LocationSharingRepository, LocationSharingSession};

use crate::error::UseCaseError;

/// Lists a user's active location-sharing sessions.
pub struct GetActiveLocationSessions {
    sessions: Arc<dyn LocationSharingRepository>,
    clock: Arc<dyn Clock>,
}

impl GetActiveLocationSessions {
    /// Build the use case.
    pub fn new(sessions: Arc<dyn LocationSharingRepository>, clock: Arc<dyn Clock>) -> Self {
        Self { sessions, clock }
    }

    /// Every session where `user_id` is sharer or recipient, currently
    /// `Active` and not past its expiry.
    pub async fn execute(
        &self,
        user_id: UserId,
    ) -> Result<Vec<LocationSharingSession>, UseCaseError> {
        Ok(self
            .sessions
            .list_active_for_user(user_id, self.clock.now())
            .await?)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use chrono::{TimeZone, Utc};
    use kudicall_common::{LocationSharingSessionId, TestClock};
    use kudicall_domain::messaging::LocationSharingSession;

    use super::*;
    use crate::messaging::testing::{FakeLocationSharingRepository, SharedStore, Store};

    fn t0() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    #[tokio::test]
    async fn returns_sessions_where_the_user_is_sharer_or_recipient() {
        let user = UserId::generate();
        let other_a = UserId::generate();
        let other_b = UserId::generate();
        let stranger_a = UserId::generate();
        let stranger_b = UserId::generate();

        let as_sharer = LocationSharingSession::new(
            LocationSharingSessionId::generate(),
            None,
            user,
            other_a,
            None,
            t0(),
        )
        .unwrap();
        let as_recipient = LocationSharingSession::new(
            LocationSharingSessionId::generate(),
            None,
            other_b,
            user,
            None,
            t0(),
        )
        .unwrap();
        let unrelated = LocationSharingSession::new(
            LocationSharingSessionId::generate(),
            None,
            stranger_a,
            stranger_b,
            None,
            t0(),
        )
        .unwrap();

        let store: SharedStore = Arc::new(Mutex::new(Store {
            location_sessions: vec![as_sharer.clone(), as_recipient.clone(), unrelated],
            ..Default::default()
        }));
        let uc = GetActiveLocationSessions::new(
            Arc::new(FakeLocationSharingRepository { store }),
            Arc::new(TestClock::new(t0())),
        );

        let sessions = uc.execute(user).await.unwrap();
        assert_eq!(sessions.len(), 2);
        assert!(sessions.iter().any(|s| s.id == as_sharer.id));
        assert!(sessions.iter().any(|s| s.id == as_recipient.id));
    }

    #[tokio::test]
    async fn excludes_a_paused_or_ended_session() {
        let user = UserId::generate();
        let other = UserId::generate();
        let mut paused = LocationSharingSession::new(
            LocationSharingSessionId::generate(),
            None,
            user,
            other,
            None,
            t0(),
        )
        .unwrap();
        paused.pause().unwrap();
        let mut ended = LocationSharingSession::new(
            LocationSharingSessionId::generate(),
            None,
            user,
            other,
            None,
            t0(),
        )
        .unwrap();
        ended.end(t0()).unwrap();

        let store: SharedStore = Arc::new(Mutex::new(Store {
            location_sessions: vec![paused, ended],
            ..Default::default()
        }));
        let uc = GetActiveLocationSessions::new(
            Arc::new(FakeLocationSharingRepository { store }),
            Arc::new(TestClock::new(t0())),
        );

        assert!(uc.execute(user).await.unwrap().is_empty());
    }
}
