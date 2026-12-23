//! [`DispatchNext`]: best-effort notification after the repository has
//! already committed a queue transition. Deduplicates the store's
//! owner/team recipients and excludes the customer if they happen to
//! belong to the store being rung. Does not decide which attempt is next
//! — that is repository/domain state, already settled by the time this
//! runs. Mirrors store-team ring resolution and notifications at
//! `crates/legacy/src/services/call/sequential_routing_service.rs:164-324`.

use std::sync::Arc;

use kudicall_common::{StoreId, UserId};
use kudicall_domain::calls::port::{RoutingEvent, RoutingEventPublisher};
use kudicall_domain::calls::{
    RoutingSession, TerminalReason, VendorQueueAttempt, VendorQueueStatus,
};
use kudicall_domain::commerce::{StoreRepository, StoreTeamMemberRepository};

pub(super) struct DispatchNext {
    stores: Arc<dyn StoreRepository>,
    team_members: Arc<dyn StoreTeamMemberRepository>,
    events: Arc<dyn RoutingEventPublisher>,
}

impl DispatchNext {
    /// Build the helper.
    pub(super) fn new(
        stores: Arc<dyn StoreRepository>,
        team_members: Arc<dyn StoreTeamMemberRepository>,
        events: Arc<dyn RoutingEventPublisher>,
    ) -> Self {
        Self {
            stores,
            team_members,
            events,
        }
    }

    /// After the repository has committed `attempt` as `Ringing`, publish
    /// caller progress, then ring the store owner and team members
    /// best-effort. Publishes the customer's progress event first, then
    /// each unique store recipient.
    pub(super) async fn notify_ringing(
        &self,
        session: &RoutingSession,
        attempt: &VendorQueueAttempt,
    ) {
        let channel_id = session.channel_id.clone().unwrap_or_default();

        self.publish(
            session.customer_id,
            RoutingEvent::CandidateUpdated {
                batch_id: session.batch_id,
                channel_id: channel_id.clone(),
                attempt_id: attempt.id,
                store_id: attempt.store_id,
                position: attempt.position,
                status: attempt.status,
                ring_started_at: attempt.ring_started_at,
                ring_expires_at: attempt.timeout_expires_at,
                revision: session.revision,
            },
        )
        .await;

        let Some(questionnaire) = session.questionnaire.clone() else {
            tracing::warn!(
                session_id = %session.id,
                "notify_ringing called on a session with no confirmed questionnaire"
            );
            return;
        };

        for recipient in self
            .store_recipients(attempt.store_id, session.customer_id)
            .await
        {
            self.publish(
                recipient,
                RoutingEvent::IncomingRoutedCall {
                    batch_id: session.batch_id,
                    channel_id: channel_id.clone(),
                    attempt_id: attempt.id,
                    store_id: attempt.store_id,
                    caller_id: session.customer_id,
                    call_type: session.call_type,
                    questionnaire: questionnaire.clone(),
                },
            )
            .await;
        }
    }

    /// Publish deterministic terminal failure to the customer, best-effort.
    pub(super) async fn notify_exhausted(&self, session: &RoutingSession) {
        let Some(channel_id) = session.channel_id.clone() else {
            tracing::warn!(
                session_id = %session.id,
                "notify_exhausted called on a session with no channel_id"
            );
            return;
        };
        let tried_count = session
            .attempts
            .iter()
            .filter(|attempt| {
                !matches!(
                    attempt.status,
                    VendorQueueStatus::Pending | VendorQueueStatus::Skipped
                )
            })
            .count() as u32;
        let reason = session.terminal_reason.unwrap_or_else(|| {
            tracing::warn!(
                session_id = %session.id,
                "notify_exhausted called on a session with no terminal_reason"
            );
            TerminalReason::NoVendorsAvailable
        });

        self.publish(
            session.customer_id,
            RoutingEvent::DispatchFailed {
                batch_id: session.batch_id,
                channel_id,
                reason,
                tried_count,
                revision: session.revision,
            },
        )
        .await;
    }

    async fn store_recipients(&self, store_id: StoreId, exclude: UserId) -> Vec<UserId> {
        let mut recipients = Vec::new();
        match self.stores.find_by_id(store_id).await {
            Ok(Some(store)) => recipients.push(store.owner_user_id),
            Ok(None) => {}
            Err(error) => {
                tracing::warn!(%error, %store_id, "failed to look up store owner for dispatch notification");
            }
        }
        match self.team_members.list_by_store(store_id).await {
            Ok(members) => {
                for member in members {
                    if !recipients.contains(&member.user_id) {
                        recipients.push(member.user_id);
                    }
                }
            }
            Err(error) => {
                tracing::warn!(%error, %store_id, "failed to look up store team for dispatch notification");
            }
        }
        recipients.retain(|user_id| *user_id != exclude);
        recipients
    }

    async fn publish(&self, user_id: UserId, event: RoutingEvent) {
        if let Err(error) = self.events.publish(user_id, event).await {
            tracing::warn!(%error, %user_id, "failed to publish routing event");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use chrono::Weekday;
    use chrono::{TimeZone, Utc};
    use kudicall_common::RoutingSessionId;
    use kudicall_common::{Clock, StoreId, TestClock, UserId, VendorQueueAttemptId};
    use kudicall_domain::calls::port::RoutingEvent;
    use kudicall_domain::calls::value_object::{
        BulkTarget, CallIntentType, FrequencyType, Questionnaire, UrgencyLevel,
    };
    use kudicall_domain::calls::{CallType, RoutingSession, VendorQueueAttempt};
    use kudicall_domain::commerce::{
        DayHours, Store, StoreHours, StoreTeamMember, StoreType, TeamRole,
    };
    use kudicall_domain::error::DomainError;

    use super::DispatchNext;
    use crate::routing::testing::dependencies;

    fn clock() -> Arc<TestClock> {
        Arc::new(TestClock::new(
            Utc.timestamp_opt(1_700_000_000, 0).single().unwrap(),
        ))
    }

    fn questionnaire() -> Questionnaire {
        Questionnaire {
            intent_type: CallIntentType::ReadyToBuy,
            request_description: "a fixed test request".to_string(),
            urgency_level: UrgencyLevel::VeryUrgent,
            is_one_time: true,
            location_type: None,
            frequency_type: FrequencyType::Once,
            images: Vec::new(),
        }
    }

    fn active_session(
        customer_id: UserId,
        store_id: StoreId,
    ) -> (RoutingSession, VendorQueueAttempt) {
        let attempt_id = VendorQueueAttemptId::generate();
        let attempt =
            VendorQueueAttempt::new(attempt_id, store_id, 0, None, None, None, None, None);
        let mut session = RoutingSession::preview(
            RoutingSessionId::generate(),
            customer_id,
            uuid::Uuid::new_v4(),
            BulkTarget::Category(41),
            CallType::Audio,
            vec![attempt],
            clock().now() + chrono::Duration::minutes(5),
            clock().now(),
        );
        session
            .activate("channel-1".to_string(), questionnaire(), clock().now())
            .unwrap();
        session.attempts[0]
            .start_ringing(clock().now(), clock().now() + chrono::Duration::seconds(25))
            .unwrap();
        let attempt = session.attempts[0].clone();
        (session, attempt)
    }

    fn store(id: StoreId, owner_user_id: UserId) -> Store {
        let days = [
            Weekday::Mon,
            Weekday::Tue,
            Weekday::Wed,
            Weekday::Thu,
            Weekday::Fri,
            Weekday::Sat,
            Weekday::Sun,
        ]
        .into_iter()
        .map(|day_of_week| DayHours {
            day_of_week,
            open_time: None,
            close_time: None,
        })
        .collect();
        Store::new(
            id,
            owner_user_id,
            "Test Store".to_string(),
            None,
            StoreType::Service,
            StoreHours::new(days).unwrap(),
            clock().now(),
        )
    }

    #[tokio::test]
    async fn notify_ringing_addresses_the_customer_progress_then_each_unique_store_recipient() {
        let customer_id = UserId::generate();
        let store_id = StoreId::generate();
        let owner_id = UserId::generate();
        let team_member_id = UserId::generate();
        let (session, attempt) = active_session(customer_id, store_id);
        let (deps, state) = dependencies(clock());
        state.stores.lock().unwrap().push(store(store_id, owner_id));
        state
            .team_members
            .lock()
            .unwrap()
            .push(StoreTeamMember::new(
                store_id,
                team_member_id,
                TeamRole::Staff,
                clock().now(),
            ));
        // The owner is also a team-member row, as legacy always seeds — must
        // still be addressed exactly once.
        state
            .team_members
            .lock()
            .unwrap()
            .push(StoreTeamMember::new(
                store_id,
                owner_id,
                TeamRole::Owner,
                clock().now(),
            ));
        let dispatch_next = DispatchNext::new(deps.stores, deps.team_members, deps.events);

        dispatch_next.notify_ringing(&session, &attempt).await;

        let events = state.routing_events.lock().unwrap();
        assert_eq!(events.len(), 3);
        assert_eq!(events[0].0, customer_id);
        assert!(matches!(events[0].1, RoutingEvent::CandidateUpdated { .. }));
        let store_recipients: Vec<UserId> = events[1..]
            .iter()
            .map(|(user_id, event)| {
                assert!(matches!(event, RoutingEvent::IncomingRoutedCall { .. }));
                *user_id
            })
            .collect();
        assert_eq!(store_recipients.len(), 2);
        assert!(store_recipients.contains(&owner_id));
        assert!(store_recipients.contains(&team_member_id));
    }

    #[tokio::test]
    async fn notify_ringing_excludes_the_customer_from_the_callee_set() {
        let store_id = StoreId::generate();
        let customer_id = UserId::generate();
        let (session, attempt) = active_session(customer_id, store_id);
        let (deps, state) = dependencies(clock());
        // The customer happens to also be a team member of the store being
        // rung (e.g. calling in about their own shop) — must not be paged.
        state
            .stores
            .lock()
            .unwrap()
            .push(store(store_id, UserId::generate()));
        state
            .team_members
            .lock()
            .unwrap()
            .push(StoreTeamMember::new(
                store_id,
                customer_id,
                TeamRole::Staff,
                clock().now(),
            ));
        let dispatch_next = DispatchNext::new(deps.stores, deps.team_members, deps.events);

        dispatch_next.notify_ringing(&session, &attempt).await;

        let events = state.routing_events.lock().unwrap();
        assert!(events
            .iter()
            .filter(|(_, event)| matches!(event, RoutingEvent::IncomingRoutedCall { .. }))
            .all(|(user_id, _)| *user_id != customer_id));
    }

    struct FailingEventPublisher;

    #[async_trait::async_trait]
    impl kudicall_domain::calls::port::RoutingEventPublisher for FailingEventPublisher {
        async fn publish(&self, _user_id: UserId, _event: RoutingEvent) -> Result<(), DomainError> {
            Err(DomainError::Storage(
                "simulated transport failure".to_string(),
            ))
        }
    }

    #[tokio::test]
    async fn a_publish_failure_is_logged_and_does_not_fail_dispatch() {
        let customer_id = UserId::generate();
        let store_id = StoreId::generate();
        let (session, attempt) = active_session(customer_id, store_id);
        let (deps, state) = dependencies(clock());
        state
            .stores
            .lock()
            .unwrap()
            .push(store(store_id, UserId::generate()));
        let dispatch_next = DispatchNext::new(
            deps.stores,
            deps.team_members,
            Arc::new(FailingEventPublisher),
        );

        // Must complete without panicking even though every publish fails.
        dispatch_next.notify_ringing(&session, &attempt).await;
        dispatch_next.notify_exhausted(&session).await;

        assert!(state.routing_events.lock().unwrap().is_empty());
    }
}
