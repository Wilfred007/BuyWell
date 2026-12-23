//! [`StartLocationSharing`]: begin a live location-sharing session with
//! another user, optionally scoped to a conversation.

use std::sync::Arc;

use chrono::Duration;
use kudicall_common::{Clock, ConversationId, LocationSharingSessionId, UserId};
use kudicall_domain::identity::port::UserRepository;
use kudicall_domain::messaging::{
    ConversationRepository, LocationSharingRepository, LocationSharingSession,
};
use kudicall_domain::realtime::{RealtimeEvent, RealtimePublisher};
use kudicall_domain::DomainError;

use crate::error::UseCaseError;

/// Input for starting a location-sharing session.
#[derive(Debug)]
pub struct StartLocationSharingCommand {
    /// The user sharing their location.
    pub sharer_id: UserId,
    /// The user receiving it.
    pub recipient_id: UserId,
    /// The conversation to attach this session to, if any.
    pub conversation_id: Option<ConversationId>,
    /// How long the session should run before it can no longer accept
    /// updates or resume from pause. `None` means no fixed expiry.
    pub duration_minutes: Option<i64>,
}

/// Starts a location-sharing session.
pub struct StartLocationSharing {
    sessions: Arc<dyn LocationSharingRepository>,
    users: Arc<dyn UserRepository>,
    conversations: Arc<dyn ConversationRepository>,
    realtime: Arc<dyn RealtimePublisher>,
    clock: Arc<dyn Clock>,
}

impl StartLocationSharing {
    /// Build the use case.
    pub fn new(
        sessions: Arc<dyn LocationSharingRepository>,
        users: Arc<dyn UserRepository>,
        conversations: Arc<dyn ConversationRepository>,
        realtime: Arc<dyn RealtimePublisher>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            sessions,
            users,
            conversations,
            realtime,
            clock,
        }
    }

    /// # Errors
    /// - [`DomainError::CannotShareLocationWithSelf`] if sharer and
    ///   recipient are the same user.
    /// - `DomainError::AddressNotFound`-style: actually
    ///   [`DomainError::ConversationNotFound`] if `cmd.recipient_id` does not
    ///   exist, or if a `conversation_id` is given and `cmd.sharer_id` is not
    ///   one of its participants.
    pub async fn execute(
        &self,
        cmd: StartLocationSharingCommand,
    ) -> Result<LocationSharingSession, UseCaseError> {
        let recipient_exists = self.users.find_by_id(cmd.recipient_id).await?.is_some();
        if !recipient_exists {
            return Err(DomainError::ConversationNotFound.into());
        }

        if let Some(conversation_id) = cmd.conversation_id {
            let is_participant = self
                .conversations
                .is_participant(conversation_id, cmd.sharer_id)
                .await?;
            if !is_participant {
                return Err(DomainError::ConversationNotFound.into());
            }
        }

        let now = self.clock.now();
        let expires_at = cmd
            .duration_minutes
            .map(|minutes| now + Duration::minutes(minutes));

        let session = LocationSharingSession::new(
            LocationSharingSessionId::generate(),
            cmd.conversation_id,
            cmd.sharer_id,
            cmd.recipient_id,
            expires_at,
            now,
        )?;
        self.sessions.create(&session).await?;

        // Best-effort: a missed realtime notification doesn't invalidate an
        // already-created session — the recipient's next `GetActiveLocationSessions`
        // poll recovers it, same reasoning as `SendMessage`'s fanout.
        if let Err(e) = self
            .realtime
            .publish(
                cmd.recipient_id,
                RealtimeEvent::LocationSharingStarted {
                    session_id: session.id,
                    sharer_id: session.sharer_id,
                    conversation_id: session.conversation_id,
                    expires_at: session.expires_at,
                },
            )
            .await
        {
            tracing::warn!("failed to publish LocationSharingStarted event: {e}");
        }

        Ok(session)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use chrono::{TimeZone, Utc};
    use kudicall_common::TestClock;
    use kudicall_domain::identity::{PhoneNumber, User};
    use kudicall_domain::messaging::ConversationParticipant as Participant;

    use super::*;
    use crate::messaging::testing::{
        FakeConversationRepository, FakeLocationSharingRepository, FakeRealtimePublisher,
        FakeUserRepository, SharedStore, Store,
    };

    fn t0() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn build(
        recipient_id: UserId,
        conversation_participants: Vec<(ConversationId, UserId)>,
    ) -> (
        StartLocationSharing,
        SharedStore,
        Arc<FakeRealtimePublisher>,
    ) {
        let store: SharedStore = Arc::new(Mutex::new(Store {
            users: vec![User::register(
                recipient_id,
                PhoneNumber::parse("+2348012345678").unwrap(),
                t0(),
            )],
            participants: conversation_participants
                .into_iter()
                .map(|(conversation_id, user_id)| Participant::new(conversation_id, user_id, t0()))
                .collect(),
            ..Default::default()
        }));
        let realtime = Arc::new(FakeRealtimePublisher::default());
        let uc = StartLocationSharing::new(
            Arc::new(FakeLocationSharingRepository {
                store: store.clone(),
            }),
            Arc::new(FakeUserRepository {
                store: store.clone(),
            }),
            Arc::new(FakeConversationRepository {
                store: store.clone(),
            }),
            realtime.clone(),
            Arc::new(TestClock::new(t0())),
        );
        (uc, store, realtime)
    }

    #[tokio::test]
    async fn starts_an_active_session_with_no_conversation() {
        let sharer = UserId::generate();
        let recipient = UserId::generate();
        let (uc, store, realtime) = build(recipient, vec![]);

        let session = uc
            .execute(StartLocationSharingCommand {
                sharer_id: sharer,
                recipient_id: recipient,
                conversation_id: None,
                duration_minutes: None,
            })
            .await
            .unwrap();

        assert_eq!(session.sharer_id, sharer);
        assert_eq!(session.recipient_id, recipient);
        assert!(session.expires_at.is_none());
        assert_eq!(store.lock().unwrap().location_sessions.len(), 1);
        assert_eq!(realtime.published.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn computes_expiry_from_duration_minutes() {
        let sharer = UserId::generate();
        let recipient = UserId::generate();
        let (uc, _store, _realtime) = build(recipient, vec![]);

        let session = uc
            .execute(StartLocationSharingCommand {
                sharer_id: sharer,
                recipient_id: recipient,
                conversation_id: None,
                duration_minutes: Some(30),
            })
            .await
            .unwrap();

        assert_eq!(session.expires_at, Some(t0() + Duration::minutes(30)));
    }

    #[tokio::test]
    async fn rejects_sharing_with_self() {
        let user = UserId::generate();
        let (uc, _store, _realtime) = build(user, vec![]);

        let err = uc
            .execute(StartLocationSharingCommand {
                sharer_id: user,
                recipient_id: user,
                conversation_id: None,
                duration_minutes: None,
            })
            .await
            .unwrap_err();

        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::CannotShareLocationWithSelf)
        ));
    }

    #[tokio::test]
    async fn rejects_an_unknown_recipient() {
        let sharer = UserId::generate();
        let unknown_recipient = UserId::generate();
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        let uc = StartLocationSharing::new(
            Arc::new(FakeLocationSharingRepository {
                store: store.clone(),
            }),
            Arc::new(FakeUserRepository {
                store: store.clone(),
            }),
            Arc::new(FakeConversationRepository { store }),
            Arc::new(FakeRealtimePublisher::default()),
            Arc::new(TestClock::new(t0())),
        );

        let err = uc
            .execute(StartLocationSharingCommand {
                sharer_id: sharer,
                recipient_id: unknown_recipient,
                conversation_id: None,
                duration_minutes: None,
            })
            .await
            .unwrap_err();

        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::ConversationNotFound)
        ));
    }

    #[tokio::test]
    async fn rejects_a_conversation_the_sharer_does_not_participate_in() {
        let sharer = UserId::generate();
        let recipient = UserId::generate();
        let conversation_id = ConversationId::generate();
        // Conversation exists with a participant, but not the sharer.
        let (uc, _store, _realtime) = build(recipient, vec![(conversation_id, recipient)]);

        let err = uc
            .execute(StartLocationSharingCommand {
                sharer_id: sharer,
                recipient_id: recipient,
                conversation_id: Some(conversation_id),
                duration_minutes: None,
            })
            .await
            .unwrap_err();

        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::ConversationNotFound)
        ));
    }

    #[tokio::test]
    async fn accepts_a_conversation_the_sharer_participates_in() {
        let sharer = UserId::generate();
        let recipient = UserId::generate();
        let conversation_id = ConversationId::generate();
        let (uc, _store, _realtime) = build(
            recipient,
            vec![(conversation_id, sharer), (conversation_id, recipient)],
        );

        let session = uc
            .execute(StartLocationSharingCommand {
                sharer_id: sharer,
                recipient_id: recipient,
                conversation_id: Some(conversation_id),
                duration_minutes: None,
            })
            .await
            .unwrap();

        assert_eq!(session.conversation_id, Some(conversation_id));
    }
}
