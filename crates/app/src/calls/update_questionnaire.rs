//! [`UpdateQuestionnaire`]: replace a live store or bulk call's questionnaire.

use std::sync::Arc;

use kudicall_common::UserId;
use kudicall_domain::calls::port::{CallRepository, QuestionnaireUpdateOutcome};
use kudicall_domain::calls::Questionnaire;
use kudicall_domain::error::DomainError;
use kudicall_domain::realtime::{RealtimeEvent, RealtimePublisher};

use crate::error::UseCaseError;

/// A request to replace a live store or bulk call's questionnaire.
pub struct UpdateQuestionnaireCommand {
    /// The signaling channel whose questionnaire is being replaced.
    pub channel_id: String,
    /// The actor requesting the update, who must be the call's caller.
    pub caller_id: UserId,
    /// The complete replacement questionnaire.
    pub questionnaire: Questionnaire,
}

/// Replaces a live store or bulk questionnaire and notifies eligible recipients.
pub struct UpdateQuestionnaire {
    calls: Arc<dyn CallRepository>,
    realtime: Arc<dyn RealtimePublisher>,
}

impl UpdateQuestionnaire {
    /// Build the use case.
    pub fn new(calls: Arc<dyn CallRepository>, realtime: Arc<dyn RealtimePublisher>) -> Self {
        Self { calls, realtime }
    }

    /// Replace the persisted questionnaire and notify recipients still eligible.
    ///
    /// # Transaction boundary
    ///
    /// The repository locks all channel rows and validates the actor, dispatch,
    /// and live state before replacing every questionnaire and deriving recipients.
    /// Realtime publications follow the commit and are best-effort because
    /// recipients can recover the questionnaire from subsequent full-state reads.
    ///
    /// # Errors
    ///
    /// Missing channels return [`DomainError::CallNotFound`]; non-callers return
    /// [`UseCaseError::NotACallParticipant`]; unsupported dispatch and terminal
    /// channels return structured errors without changing persisted questionnaires.
    pub async fn execute(&self, cmd: UpdateQuestionnaireCommand) -> Result<(), UseCaseError> {
        let current_user_ids = match self
            .calls
            .update_questionnaire(&cmd.channel_id, cmd.caller_id, &cmd.questionnaire)
            .await?
        {
            QuestionnaireUpdateOutcome::Updated { recipient_user_ids } => recipient_user_ids,
            QuestionnaireUpdateOutcome::NotFound => return Err(DomainError::CallNotFound.into()),
            QuestionnaireUpdateOutcome::NotCaller => return Err(UseCaseError::NotACallParticipant),
            QuestionnaireUpdateOutcome::UnsupportedDispatch => {
                return Err(UseCaseError::QuestionnaireUnsupportedDispatch)
            }
            QuestionnaireUpdateOutcome::Terminal { status } => {
                return Err(UseCaseError::CallAlreadyTerminal { status })
            }
        };
        for user_id in current_user_ids {
            if let Err(error) = self
                .realtime
                .publish(
                    user_id,
                    RealtimeEvent::QuestionnaireUpdated {
                        channel_id: cmd.channel_id.clone(),
                    },
                )
                .await
            {
                tracing::warn!(
                    %error,
                    %user_id,
                    channel_id = %cmd.channel_id,
                    "failed to publish questionnaire update"
                );
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use chrono::{TimeZone, Utc};
    use kudicall_common::{CallId, Clock, StoreId, TestClock, UserId};
    use kudicall_domain::calls::{
        BulkDispatchCandidate, BulkDispatchState, BulkTarget, Call, CallIntentType, CallType,
        DispatchKind, FrequencyType, LocationType, Questionnaire, UrgencyLevel,
    };
    use kudicall_domain::realtime::RealtimeEvent;

    use super::{UpdateQuestionnaire, UpdateQuestionnaireCommand};
    use crate::calls::testing::dependencies;

    fn clock() -> Arc<TestClock> {
        Arc::new(TestClock::new(
            Utc.timestamp_opt(1_700_000_000, 0).single().unwrap(),
        ))
    }

    fn questionnaire(description: &str) -> Questionnaire {
        Questionnaire {
            intent_type: CallIntentType::ReadyToBuy,
            request_description: description.to_string(),
            urgency_level: UrgencyLevel::VeryUrgent,
            is_one_time: true,
            location_type: Some(LocationType::Home),
            frequency_type: FrequencyType::Once,
            images: vec!["https://example.test/image.jpg".to_string()],
        }
    }

    fn bulk_call(caller_id: UserId, candidate_user_ids: Vec<UserId>) -> Call {
        Call::new(
            CallId::generate(),
            caller_id,
            DispatchKind::Bulk {
                target: BulkTarget::Category(41),
                state: BulkDispatchState {
                    queue: vec![BulkDispatchCandidate {
                        store_id: StoreId::generate(),
                        user_ids: candidate_user_ids,
                        relevance_score: rust_decimal::Decimal::ZERO,
                        outcome: None,
                        ring_started_at: Some(clock().now()),
                        ring_ended_at: None,
                    }],
                    current_attempt_index: 0,
                },
            },
            CallType::Audio,
            "channel-1".to_string(),
            clock().now(),
        )
    }

    fn direct_call(caller_id: UserId) -> Call {
        Call::new(
            CallId::generate(),
            caller_id,
            DispatchKind::Direct {
                callee_user_id: UserId::generate(),
            },
            CallType::Audio,
            "channel-1".to_string(),
            clock().now(),
        )
    }

    #[tokio::test]
    async fn updating_a_bulk_calls_questionnaire_persists_it() {
        let caller_id = UserId::generate();
        let call = bulk_call(caller_id, vec![UserId::generate()]);
        let replacement = questionnaire("replacement request");
        let (deps, state) = dependencies(clock());
        deps.calls.create(&call).await.unwrap();
        let use_case = UpdateQuestionnaire::new(deps.calls, deps.realtime);

        use_case
            .execute(UpdateQuestionnaireCommand {
                channel_id: call.channel_id,
                caller_id,
                questionnaire: replacement.clone(),
            })
            .await
            .unwrap();

        assert_eq!(
            state.calls.lock().unwrap()[0].questionnaire,
            Some(replacement)
        );
    }

    #[tokio::test]
    async fn only_the_caller_may_update_the_questionnaire() {
        let call = bulk_call(UserId::generate(), vec![UserId::generate()]);
        let (deps, state) = dependencies(clock());
        deps.calls.create(&call).await.unwrap();
        let use_case = UpdateQuestionnaire::new(deps.calls, deps.realtime);

        let error = use_case
            .execute(UpdateQuestionnaireCommand {
                channel_id: call.channel_id,
                caller_id: UserId::generate(),
                questionnaire: questionnaire("unauthorized replacement"),
            })
            .await
            .unwrap_err();

        assert!(matches!(
            error,
            crate::error::UseCaseError::NotACallParticipant
        ));
        assert_eq!(state.calls.lock().unwrap()[0].questionnaire, None);
    }

    #[tokio::test]
    async fn updating_a_direct_calls_questionnaire_is_refused() {
        let caller_id = UserId::generate();
        let call = direct_call(caller_id);
        let (deps, state) = dependencies(clock());
        deps.calls.create(&call).await.unwrap();
        let use_case = UpdateQuestionnaire::new(deps.calls, deps.realtime);

        let error = use_case
            .execute(UpdateQuestionnaireCommand {
                channel_id: call.channel_id,
                caller_id,
                questionnaire: questionnaire("unsupported direct replacement"),
            })
            .await
            .unwrap_err();

        assert!(matches!(
            error,
            crate::error::UseCaseError::QuestionnaireUnsupportedDispatch
        ));
        assert_eq!(state.calls.lock().unwrap()[0].questionnaire, None);
    }

    #[tokio::test]
    async fn forwards_the_update_to_the_currently_rung_candidates() {
        let caller_id = UserId::generate();
        let first_candidate_user_id = UserId::generate();
        let second_candidate_user_id = UserId::generate();
        let call = bulk_call(
            caller_id,
            vec![first_candidate_user_id, second_candidate_user_id],
        );
        let channel_id = call.channel_id.clone();
        let (deps, state) = dependencies(clock());
        deps.calls.create(&call).await.unwrap();
        let use_case = UpdateQuestionnaire::new(deps.calls, deps.realtime);

        use_case
            .execute(UpdateQuestionnaireCommand {
                channel_id: channel_id.clone(),
                caller_id,
                questionnaire: questionnaire("forwarded replacement"),
            })
            .await
            .unwrap();

        let events = state.realtime.lock().unwrap();
        assert_eq!(events.len(), 2);
        for user_id in [first_candidate_user_id, second_candidate_user_id] {
            assert!(events.contains(&(
                user_id,
                RealtimeEvent::QuestionnaireUpdated {
                    channel_id: channel_id.clone()
                }
            )));
        }
    }
    #[tokio::test]
    async fn terminal_channels_do_not_write_or_publish() {
        let caller_id = UserId::generate();
        let mut call = bulk_call(caller_id, vec![UserId::generate()]);
        call.miss(None, clock().now()).unwrap();
        let (deps, state) = dependencies(clock());
        deps.calls.create(&call).await.unwrap();
        let uc = UpdateQuestionnaire::new(deps.calls, deps.realtime);
        let error = uc
            .execute(UpdateQuestionnaireCommand {
                channel_id: call.channel_id,
                caller_id,
                questionnaire: questionnaire("too late"),
            })
            .await
            .unwrap_err();
        assert!(matches!(
            error,
            crate::error::UseCaseError::CallAlreadyTerminal { .. }
        ));
        assert_eq!(state.calls.lock().unwrap()[0].questionnaire, None);
        assert!(state.realtime.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn unstarted_bulk_candidate_gets_no_update() {
        let caller_id = UserId::generate();
        let mut call = bulk_call(caller_id, vec![UserId::generate()]);
        if let DispatchKind::Bulk { state, .. } = &mut call.dispatch {
            state.queue[0].ring_started_at = None;
        }
        let (deps, state) = dependencies(clock());
        deps.calls.create(&call).await.unwrap();
        UpdateQuestionnaire::new(deps.calls, deps.realtime)
            .execute(UpdateQuestionnaireCommand {
                channel_id: call.channel_id,
                caller_id,
                questionnaire: questionnaire("before dispatch"),
            })
            .await
            .unwrap();
        assert!(state.realtime.lock().unwrap().is_empty());
        assert!(state.calls.lock().unwrap()[0].questionnaire.is_some());
    }

    #[tokio::test]
    async fn accepted_bulk_notifies_actual_winner_after_cursor_advanced() {
        let caller_id = UserId::generate();
        let winner = UserId::generate();
        let dismissed = UserId::generate();
        let future = UserId::generate();
        let mut bulk = bulk_call(caller_id, vec![winner, dismissed]);
        let store_id = if let DispatchKind::Bulk { state, .. } = &mut bulk.dispatch {
            let store_id = state.queue[0].store_id;
            let mut next = state.queue[0].clone();
            next.store_id = StoreId::generate();
            next.user_ids = vec![future];
            next.ring_started_at = None;
            state.queue.push(next);
            state.record_outcome(
                kudicall_domain::calls::BulkDispatchOutcome::Accepted,
                clock().now(),
            );
            store_id
        } else {
            panic!("bulk fixture");
        };
        bulk.accept(clock().now()).unwrap();
        let mut accepted = Call::new(
            CallId::generate(),
            caller_id,
            DispatchKind::StoreFanout {
                store_id,
                callee_user_id: winner,
            },
            CallType::Audio,
            bulk.channel_id.clone(),
            clock().now(),
        );
        accepted.accept(clock().now()).unwrap();
        let mut lost = Call::new(
            CallId::generate(),
            caller_id,
            DispatchKind::StoreFanout {
                store_id,
                callee_user_id: dismissed,
            },
            CallType::Audio,
            bulk.channel_id.clone(),
            clock().now(),
        );
        lost.miss(None, clock().now()).unwrap();
        let channel_id = bulk.channel_id.clone();
        let (deps, state) = dependencies(clock());
        deps.calls
            .create_batch(&[bulk, accepted, lost])
            .await
            .unwrap();
        UpdateQuestionnaire::new(deps.calls, deps.realtime)
            .execute(UpdateQuestionnaireCommand {
                channel_id: channel_id.clone(),
                caller_id,
                questionnaire: questionnaire("accepted replacement"),
            })
            .await
            .unwrap();
        assert_eq!(
            *state.realtime.lock().unwrap(),
            vec![(winner, RealtimeEvent::QuestionnaireUpdated { channel_id })]
        );
        assert!(state
            .calls
            .lock()
            .unwrap()
            .iter()
            .all(|call| call.questionnaire.is_some()));
    }

    #[tokio::test]
    async fn store_fanout_notifies_only_ringing_rows() {
        let caller_id = UserId::generate();
        let active = UserId::generate();
        let declined = UserId::generate();
        let store_id = StoreId::generate();
        let ringing = Call::new(
            CallId::generate(),
            caller_id,
            DispatchKind::StoreFanout {
                store_id,
                callee_user_id: active,
            },
            CallType::Audio,
            "channel-1".to_string(),
            clock().now(),
        );
        let mut lost = Call::new(
            CallId::generate(),
            caller_id,
            DispatchKind::StoreFanout {
                store_id,
                callee_user_id: declined,
            },
            CallType::Audio,
            ringing.channel_id.clone(),
            clock().now(),
        );
        lost.decline(None, None, clock().now()).unwrap();
        let channel_id = ringing.channel_id.clone();
        let (deps, state) = dependencies(clock());
        deps.calls.create_batch(&[ringing, lost]).await.unwrap();
        UpdateQuestionnaire::new(deps.calls, deps.realtime)
            .execute(UpdateQuestionnaireCommand {
                channel_id: channel_id.clone(),
                caller_id,
                questionnaire: questionnaire("store replacement"),
            })
            .await
            .unwrap();
        assert_eq!(
            *state.realtime.lock().unwrap(),
            vec![(active, RealtimeEvent::QuestionnaireUpdated { channel_id })]
        );
    }
}
