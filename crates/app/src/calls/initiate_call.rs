//! [`InitiateCall`]: start a direct, store-fanout, or bulk call.

use std::collections::BTreeMap;
use std::sync::Arc;

use kudicall_common::{CallId, Clock, KeywordId, UserId};
use kudicall_domain::calls::port::{
    BulkCandidateRanker, BulkRankingContext, CallRepository, SfuProvider,
};
use kudicall_domain::calls::{
    BulkDispatchState, BulkTarget, Call, CallType, DispatchKind, Questionnaire,
};
use kudicall_domain::commerce::{StoreRepository, StoreTeamMemberRepository};
use kudicall_domain::notification::{
    select_call_targets, DeviceTokenRepository, PushPayload, PushSender,
};
use kudicall_domain::realtime::{RealtimeEvent, RealtimePublisher};

use crate::error::UseCaseError;

/// The destination of a call being initiated.
pub enum InitiateCallTarget {
    /// Ring one known user directly.
    Direct {
        /// Who to call.
        callee_user_id: UserId,
    },
    /// Ring every resolved member of a store team in parallel.
    StoreFanout {
        /// Store whose team should ring.
        store_id: kudicall_common::StoreId,
    },
    /// Persist a ranked category pool for sequential dispatch.
    BulkCategory {
        /// Catalog category to rank candidates for.
        category_id: i32,
    },
    /// Persist a ranked keyword pool for sequential dispatch.
    BulkKeyword {
        /// Catalog keyword to rank candidates for.
        keyword_id: KeywordId,
    },
}

/// A request to initiate a call.
pub struct InitiateCallCommand {
    /// Who is calling.
    pub caller_id: UserId,
    /// Where the call is going.
    pub target: InitiateCallTarget,
    /// Audio or video.
    pub call_type: CallType,
    /// Pre-call questionnaire, required for store and bulk targets.
    pub questionnaire: Option<Questionnaire>,
    /// Ranking inputs for bulk calls.
    pub ranking: BulkRankingContext,
}

/// What initiating a call produced.
#[derive(Debug)]
pub struct InitiateCallOutcome {
    /// Every call row created.
    pub calls: Vec<Call>,
    /// Channel shared by every created row.
    pub channel_id: String,
}

/// Starts a call after persisting its row or rows.
pub struct InitiateCall {
    calls: Arc<dyn CallRepository>,
    stores: Arc<dyn StoreRepository>,
    team_members: Arc<dyn StoreTeamMemberRepository>,
    ranker: Arc<dyn BulkCandidateRanker>,
    sfu: Arc<dyn SfuProvider>,
    push: Arc<dyn PushSender>,
    device_tokens: Arc<dyn DeviceTokenRepository>,
    realtime: Arc<dyn RealtimePublisher>,
    clock: Arc<dyn Clock>,
}

impl InitiateCall {
    /// Build the call-initiation orchestrator.
    // The use case coordinates nine independent ports; grouping them would
    // only move the same construction burden into an unhelpful bag-of-ports.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        calls: Arc<dyn CallRepository>,
        stores: Arc<dyn StoreRepository>,
        team_members: Arc<dyn StoreTeamMemberRepository>,
        ranker: Arc<dyn BulkCandidateRanker>,
        sfu: Arc<dyn SfuProvider>,
        push: Arc<dyn PushSender>,
        device_tokens: Arc<dyn DeviceTokenRepository>,
        realtime: Arc<dyn RealtimePublisher>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            calls,
            stores,
            team_members,
            ranker,
            sfu,
            push,
            device_tokens,
            realtime,
            clock,
        }
    }

    /// Persist the initiated call before delivering best-effort ring signals.
    ///
    /// # Transaction boundary
    ///
    /// Persistence completes before realtime, SFU, or push delivery. Those
    /// best-effort operations never run inside a database transaction.
    pub async fn execute(
        &self,
        cmd: InitiateCallCommand,
    ) -> Result<InitiateCallOutcome, UseCaseError> {
        let resolved_store_recipients = match &cmd.target {
            InitiateCallTarget::StoreFanout { store_id } => Some(
                self.resolve_store_recipients(*store_id, cmd.caller_id)
                    .await?,
            ),
            InitiateCallTarget::Direct { .. }
            | InitiateCallTarget::BulkCategory { .. }
            | InitiateCallTarget::BulkKeyword { .. } => None,
        };
        self.execute_resolved(cmd, resolved_store_recipients).await
    }

    /// Resolve a store owner and team to the unique users eligible to ring.
    pub(crate) async fn resolve_store_recipients(
        &self,
        store_id: kudicall_common::StoreId,
        caller_id: UserId,
    ) -> Result<Vec<UserId>, UseCaseError> {
        let store = self
            .stores
            .find_by_id(store_id)
            .await?
            .ok_or(kudicall_domain::error::DomainError::StoreNotFound)?;
        let mut recipients = vec![store.owner_user_id];
        for member in self.team_members.list_by_store(store_id).await? {
            if !recipients.contains(&member.user_id) {
                recipients.push(member.user_id);
            }
        }
        recipients.retain(|recipient| *recipient != caller_id);
        if recipients.is_empty() {
            return Err(UseCaseError::NoCallableRecipients);
        }
        Ok(recipients)
    }

    /// Initiate a store fanout from recipients resolved by the workflow gate.
    pub(crate) async fn execute_with_store_recipients(
        &self,
        cmd: InitiateCallCommand,
        recipient_user_ids: Vec<UserId>,
    ) -> Result<InitiateCallOutcome, UseCaseError> {
        if !matches!(cmd.target, InitiateCallTarget::StoreFanout { .. }) {
            return Err(kudicall_domain::error::DomainError::Storage(
                "resolved store recipients supplied for a non-store call".to_string(),
            )
            .into());
        }
        if recipient_user_ids.is_empty() {
            return Err(UseCaseError::NoCallableRecipients);
        }
        self.execute_resolved(cmd, Some(recipient_user_ids)).await
    }

    async fn execute_resolved(
        &self,
        cmd: InitiateCallCommand,
        resolved_store_recipients: Option<Vec<UserId>>,
    ) -> Result<InitiateCallOutcome, UseCaseError> {
        let now = self.clock.now();
        let channel_id = uuid::Uuid::new_v4().to_string();
        let (calls, is_fanout) = match cmd.target {
            InitiateCallTarget::Direct { callee_user_id } => {
                if callee_user_id == cmd.caller_id {
                    return Err(UseCaseError::CannotCallSelf);
                }
                (
                    vec![Call::new(
                        CallId::generate(),
                        cmd.caller_id,
                        DispatchKind::Direct { callee_user_id },
                        cmd.call_type,
                        channel_id.clone(),
                        now,
                    )],
                    false,
                )
            }
            InitiateCallTarget::StoreFanout { store_id } => {
                let questionnaire = cmd
                    .questionnaire
                    .clone()
                    .ok_or(UseCaseError::CallQuestionnaireRequired)?;
                let recipients = resolved_store_recipients.ok_or_else(|| {
                    kudicall_domain::error::DomainError::Storage(
                        "store recipients were not resolved before initiation".to_string(),
                    )
                })?;
                let calls = recipients
                    .into_iter()
                    .map(|callee_user_id| {
                        let mut call = Call::new(
                            CallId::generate(),
                            cmd.caller_id,
                            DispatchKind::StoreFanout {
                                store_id,
                                callee_user_id,
                            },
                            cmd.call_type,
                            channel_id.clone(),
                            now,
                        );
                        call.questionnaire = Some(questionnaire.clone());
                        call
                    })
                    .collect();
                (calls, true)
            }
            InitiateCallTarget::BulkCategory { category_id } => {
                let questionnaire = cmd
                    .questionnaire
                    .clone()
                    .ok_or(UseCaseError::CallQuestionnaireRequired)?;
                let candidates = self
                    .ranker
                    .rank_for_category(category_id, &cmd.ranking)
                    .await?;
                let mut call = Call::new(
                    CallId::generate(),
                    cmd.caller_id,
                    DispatchKind::Bulk {
                        target: BulkTarget::Category(category_id),
                        state: BulkDispatchState {
                            queue: candidates,
                            current_attempt_index: 0,
                        },
                    },
                    cmd.call_type,
                    channel_id.clone(),
                    now,
                );
                call.questionnaire = Some(questionnaire);
                (vec![call], false)
            }
            InitiateCallTarget::BulkKeyword { keyword_id } => {
                let questionnaire = cmd
                    .questionnaire
                    .clone()
                    .ok_or(UseCaseError::CallQuestionnaireRequired)?;
                let candidates = self
                    .ranker
                    .rank_for_keyword(keyword_id, &cmd.ranking)
                    .await?;
                let mut call = Call::new(
                    CallId::generate(),
                    cmd.caller_id,
                    DispatchKind::Bulk {
                        target: BulkTarget::Keyword(keyword_id),
                        state: BulkDispatchState {
                            queue: candidates,
                            current_attempt_index: 0,
                        },
                    },
                    cmd.call_type,
                    channel_id.clone(),
                    now,
                );
                call.questionnaire = Some(questionnaire);
                (vec![call], false)
            }
        };
        if is_fanout {
            self.calls.create_batch(&calls).await?;
        } else {
            let call = calls.first().ok_or(UseCaseError::NoCallableRecipients)?;
            self.calls.create(call).await?;
        }
        for call in &calls {
            let callee_user_id = match call.dispatch {
                DispatchKind::Direct { callee_user_id }
                | DispatchKind::StoreFanout { callee_user_id, .. } => callee_user_id,
                DispatchKind::Bulk { .. } | DispatchKind::Routed => continue,
            };
            self.ring_one(call, callee_user_id).await;
        }
        Ok(InitiateCallOutcome { calls, channel_id })
    }

    async fn ring_one(&self, call: &Call, callee_user_id: UserId) {
        if let Err(error) = self
            .realtime
            .publish(
                callee_user_id,
                RealtimeEvent::IncomingCall {
                    call_id: call.id,
                    channel_id: call.channel_id.clone(),
                    caller_id: call.caller_id,
                    call_type: call.call_type,
                },
            )
            .await
        {
            tracing::warn!(%error, "failed to publish incoming-call event");
        }

        let tokens = match self.device_tokens.list_for_user(callee_user_id).await {
            // An iOS device with a VoIP token is rung through that token only.
            Ok(tokens) => select_call_targets(tokens),
            Err(error) => {
                tracing::warn!(%error, "failed to list call recipient device tokens");
                return;
            }
        };
        let mut data = BTreeMap::new();
        data.insert("channel_id".to_string(), call.channel_id.clone());
        data.insert("caller_id".to_string(), call.caller_id.to_string());
        data.insert("call_type".to_string(), call.call_type.as_str().to_string());
        match self
            .sfu
            .mint_room_token(&callee_user_id.to_string(), &call.channel_id)
            .await
        {
            Ok(token) => {
                data.insert("livekit_token".to_string(), token);
            }
            Err(error) => {
                tracing::warn!(%error, "failed to mint incoming-call room token");
            }
        }
        let payload = PushPayload {
            title: "Incoming call".to_string(),
            body: "You have an incoming call".to_string(),
            data,
        };
        for token in tokens {
            if let Err(error) = self.push.send(&token, &payload).await {
                tracing::warn!(%error, "failed to send incoming-call push");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use chrono::{TimeZone, Utc, Weekday};
    use kudicall_common::{DeviceTokenId, KeywordId, StoreId, TestClock, UserId};
    use kudicall_domain::calls::{
        BulkDispatchCandidate, BulkTarget, CallIntentType, CallStatus, CallType, DispatchKind,
        FrequencyType, LocationType, Questionnaire, UrgencyLevel,
    };
    use kudicall_domain::commerce::{
        DayHours, Store, StoreHours, StoreTeamMember, StoreType, TeamRole,
    };
    use kudicall_domain::notification::{
        DeviceIdentifier, DeviceToken, Platform, PushToken, TokenKind,
    };
    use kudicall_domain::realtime::RealtimeEvent;

    use super::{InitiateCall, InitiateCallCommand, InitiateCallTarget};
    use crate::calls::testing::{dependencies, empty_ranking};

    fn clock() -> Arc<TestClock> {
        Arc::new(TestClock::new(Utc.timestamp_opt(1_700_000_000, 0).unwrap()))
    }

    fn questionnaire() -> Questionnaire {
        Questionnaire {
            intent_type: CallIntentType::ReadyToBuy,
            request_description: "Need a reliable repair vendor today".to_string(),
            urgency_level: UrgencyLevel::VeryUrgent,
            is_one_time: true,
            location_type: Some(LocationType::Home),
            frequency_type: FrequencyType::Once,
            images: vec!["https://cdn.example/request.jpg".to_string()],
        }
    }

    fn store(store_id: StoreId, owner_user_id: UserId) -> Store {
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
            store_id,
            owner_user_id,
            "Fixers".to_string(),
            None,
            StoreType::Service,
            StoreHours::new(days).unwrap(),
            Utc.timestamp_opt(1_700_000_000, 0).unwrap(),
        )
    }

    fn candidate(store_id: StoreId, user_id: UserId, score: i64) -> BulkDispatchCandidate {
        BulkDispatchCandidate {
            store_id,
            user_ids: vec![user_id],
            relevance_score: rust_decimal::Decimal::new(score, 2),
            outcome: None,
            ring_started_at: None,
            ring_ended_at: None,
        }
    }

    #[tokio::test]
    async fn an_ios_device_with_a_voip_token_is_rung_only_through_the_voip_token() {
        let caller_id = UserId::generate();
        let callee_user_id = UserId::generate();
        let (deps, state) = dependencies(clock());
        let now = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let regular = DeviceToken::new(
            DeviceTokenId::generate(),
            callee_user_id,
            Platform::Ios,
            PushToken::parse("apns-regular-token").unwrap(),
            DeviceIdentifier::parse("callee-iphone").unwrap(),
            now,
        );
        let voip = DeviceToken::new(
            DeviceTokenId::generate(),
            callee_user_id,
            Platform::Ios,
            PushToken::parse("pushkit-voip-token").unwrap(),
            DeviceIdentifier::parse("callee-iphone").unwrap(),
            now,
        )
        .with_kind(TokenKind::Voip);
        state.device_tokens.lock().unwrap().push(regular);
        state.device_tokens.lock().unwrap().push(voip.clone());
        let use_case = InitiateCall::new(
            deps.calls,
            deps.stores,
            deps.team_members,
            deps.ranker,
            deps.sfu,
            deps.push,
            deps.device_tokens,
            deps.realtime,
            deps.clock,
        );

        use_case
            .execute(InitiateCallCommand {
                caller_id,
                target: InitiateCallTarget::Direct { callee_user_id },
                call_type: CallType::Audio,
                questionnaire: None,
                ranking: empty_ranking(),
            })
            .await
            .unwrap();

        let pushes = state.pushes.lock().unwrap();
        assert_eq!(pushes.len(), 1, "one ring per device, not one per token");
        assert_eq!(pushes[0].0, voip);
    }

    #[tokio::test]
    async fn a_direct_call_creates_one_ringing_call_and_publishes_incoming_call() {
        let caller_id = UserId::generate();
        let callee_user_id = UserId::generate();
        let (deps, state) = dependencies(clock());
        let device_token = DeviceToken::new(
            DeviceTokenId::generate(),
            callee_user_id,
            Platform::Ios,
            PushToken::parse("ios-provider-token").unwrap(),
            DeviceIdentifier::parse("callee-iphone").unwrap(),
            Utc.timestamp_opt(1_700_000_000, 0).unwrap(),
        );
        state
            .device_tokens
            .lock()
            .unwrap()
            .push(device_token.clone());
        let use_case = InitiateCall::new(
            deps.calls,
            deps.stores,
            deps.team_members,
            deps.ranker,
            deps.sfu,
            deps.push,
            deps.device_tokens,
            deps.realtime,
            deps.clock,
        );

        let outcome = use_case
            .execute(InitiateCallCommand {
                caller_id,
                target: InitiateCallTarget::Direct { callee_user_id },
                call_type: CallType::Audio,
                questionnaire: None,
                ranking: empty_ranking(),
            })
            .await
            .unwrap();

        assert_eq!(outcome.calls.len(), 1);
        assert_eq!(outcome.calls[0].status, CallStatus::Ringing);
        assert_eq!(state.calls.lock().unwrap().len(), 1);
        let pushes = state.pushes.lock().unwrap();
        assert_eq!(pushes.len(), 1);
        assert_eq!(pushes[0].0, device_token);
        drop(pushes);
        assert_eq!(
            state.realtime.lock().unwrap().as_slice(),
            [(
                callee_user_id,
                RealtimeEvent::IncomingCall {
                    call_id: outcome.calls[0].id,
                    channel_id: outcome.channel_id,
                    caller_id,
                    call_type: CallType::Audio,
                },
            )]
        );
    }

    #[tokio::test]
    async fn calling_yourself_directly_is_refused() {
        let caller_id = UserId::generate();
        let (deps, state) = dependencies(clock());
        let use_case = InitiateCall::new(
            deps.calls,
            deps.stores,
            deps.team_members,
            deps.ranker,
            deps.sfu,
            deps.push,
            deps.device_tokens,
            deps.realtime,
            deps.clock,
        );

        let error = use_case
            .execute(InitiateCallCommand {
                caller_id,
                target: InitiateCallTarget::Direct {
                    callee_user_id: caller_id,
                },
                call_type: CallType::Audio,
                questionnaire: None,
                ranking: empty_ranking(),
            })
            .await
            .unwrap_err();

        assert!(matches!(error, crate::error::UseCaseError::CannotCallSelf));
        assert!(state.calls.lock().unwrap().is_empty());
        assert!(state.realtime.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_store_fanout_call_creates_one_row_per_team_member_sharing_a_channel_id() {
        let caller_id = UserId::generate();
        let owner_id = UserId::generate();
        let member_id = UserId::generate();
        let store_id = StoreId::generate();
        let (deps, state) = dependencies(clock());
        state.stores.lock().unwrap().push(store(store_id, owner_id));
        state
            .team_members
            .lock()
            .unwrap()
            .push(StoreTeamMember::new(
                store_id,
                member_id,
                TeamRole::Manager,
                Utc.timestamp_opt(1_700_000_000, 0).unwrap(),
            ));
        let use_case = InitiateCall::new(
            deps.calls,
            deps.stores,
            deps.team_members,
            deps.ranker,
            deps.sfu,
            deps.push,
            deps.device_tokens,
            deps.realtime,
            deps.clock,
        );

        let outcome = use_case
            .execute(InitiateCallCommand {
                caller_id,
                target: InitiateCallTarget::StoreFanout { store_id },
                call_type: CallType::Video,
                questionnaire: Some(questionnaire()),
                ranking: empty_ranking(),
            })
            .await
            .unwrap();

        assert_eq!(outcome.calls.len(), 2);
        assert!(outcome
            .calls
            .iter()
            .all(|call| call.channel_id == outcome.channel_id));
        let mut recipients: Vec<UserId> = outcome
            .calls
            .iter()
            .map(|call| match call.dispatch {
                DispatchKind::StoreFanout { callee_user_id, .. } => callee_user_id,
                _ => panic!("expected store fanout"),
            })
            .collect();
        recipients.sort();
        let mut expected = vec![owner_id, member_id];
        expected.sort();
        assert_eq!(recipients, expected);
        assert_eq!(state.realtime.lock().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn a_store_fanout_call_excludes_the_caller_even_if_they_are_a_team_member() {
        let caller_id = UserId::generate();
        let member_id = UserId::generate();
        let store_id = StoreId::generate();
        let (deps, state) = dependencies(clock());
        state
            .stores
            .lock()
            .unwrap()
            .push(store(store_id, caller_id));
        state
            .team_members
            .lock()
            .unwrap()
            .push(StoreTeamMember::new(
                store_id,
                member_id,
                TeamRole::Manager,
                Utc.timestamp_opt(1_700_000_000, 0).unwrap(),
            ));
        let use_case = InitiateCall::new(
            deps.calls,
            deps.stores,
            deps.team_members,
            deps.ranker,
            deps.sfu,
            deps.push,
            deps.device_tokens,
            deps.realtime,
            deps.clock,
        );

        let outcome = use_case
            .execute(InitiateCallCommand {
                caller_id,
                target: InitiateCallTarget::StoreFanout { store_id },
                call_type: CallType::Audio,
                questionnaire: Some(questionnaire()),
                ranking: empty_ranking(),
            })
            .await
            .unwrap();

        assert_eq!(outcome.calls.len(), 1);
        assert!(matches!(
            outcome.calls[0].dispatch,
            DispatchKind::StoreFanout { callee_user_id, .. } if callee_user_id == member_id
        ));
    }

    #[tokio::test]
    async fn a_bulk_category_call_creates_one_call_with_the_ranked_queue_embedded() {
        let caller_id = UserId::generate();
        let first = candidate(StoreId::generate(), UserId::generate(), 95);
        let second = candidate(StoreId::generate(), UserId::generate(), 72);
        let expected_queue = vec![first.clone(), second.clone()];
        let expected_questionnaire = questionnaire();
        let (deps, state) = dependencies(clock());
        *state.candidates.lock().unwrap() = expected_queue.clone();
        let use_case = InitiateCall::new(
            deps.calls,
            deps.stores,
            deps.team_members,
            deps.ranker,
            deps.sfu,
            deps.push,
            deps.device_tokens,
            deps.realtime,
            deps.clock,
        );

        let outcome = use_case
            .execute(InitiateCallCommand {
                caller_id,
                target: InitiateCallTarget::BulkCategory { category_id: 41 },
                call_type: CallType::Audio,
                questionnaire: Some(expected_questionnaire.clone()),
                ranking: empty_ranking(),
            })
            .await
            .unwrap();

        assert_eq!(outcome.calls.len(), 1);
        assert_eq!(state.calls.lock().unwrap().len(), 1);
        assert_eq!(outcome.calls[0].questionnaire, Some(expected_questionnaire));
        assert!(matches!(
            &outcome.calls[0].dispatch,
            DispatchKind::Bulk {
                target: BulkTarget::Category(41),
                state,
            } if state.queue == expected_queue && state.current_attempt_index == 0
        ));
    }

    #[tokio::test]
    async fn a_bulk_keyword_call_creates_one_call_with_the_ranked_queue_embedded() {
        let caller_id = UserId::generate();
        let keyword_id = KeywordId::generate();
        let expected_queue = vec![candidate(StoreId::generate(), UserId::generate(), 88)];
        let expected_questionnaire = questionnaire();
        let (deps, state) = dependencies(clock());
        *state.candidates.lock().unwrap() = expected_queue.clone();
        let use_case = InitiateCall::new(
            deps.calls,
            deps.stores,
            deps.team_members,
            deps.ranker,
            deps.sfu,
            deps.push,
            deps.device_tokens,
            deps.realtime,
            deps.clock,
        );

        let outcome = use_case
            .execute(InitiateCallCommand {
                caller_id,
                target: InitiateCallTarget::BulkKeyword { keyword_id },
                call_type: CallType::Video,
                questionnaire: Some(expected_questionnaire.clone()),
                ranking: empty_ranking(),
            })
            .await
            .unwrap();

        assert_eq!(outcome.calls.len(), 1);
        assert_eq!(outcome.calls[0].questionnaire, Some(expected_questionnaire));
        assert!(matches!(
            &outcome.calls[0].dispatch,
            DispatchKind::Bulk {
                target: BulkTarget::Keyword(actual_keyword_id),
                state,
            } if *actual_keyword_id == keyword_id
                && state.queue == expected_queue
                && state.current_attempt_index == 0
        ));
    }

    #[tokio::test]
    async fn a_bulk_call_does_not_publish_incoming_call_directly() {
        let caller_id = UserId::generate();
        let (deps, state) = dependencies(clock());
        state.candidates.lock().unwrap().push(candidate(
            StoreId::generate(),
            UserId::generate(),
            90,
        ));
        let use_case = InitiateCall::new(
            deps.calls,
            deps.stores,
            deps.team_members,
            deps.ranker,
            deps.sfu,
            deps.push,
            deps.device_tokens,
            deps.realtime,
            deps.clock,
        );

        use_case
            .execute(InitiateCallCommand {
                caller_id,
                target: InitiateCallTarget::BulkCategory { category_id: 41 },
                call_type: CallType::Audio,
                questionnaire: Some(questionnaire()),
                ranking: empty_ranking(),
            })
            .await
            .unwrap();

        assert!(state.realtime.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn every_row_shares_the_questionnaire() {
        let caller_id = UserId::generate();
        let store_id = StoreId::generate();
        let expected_questionnaire = questionnaire();
        let (deps, state) = dependencies(clock());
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
                UserId::generate(),
                TeamRole::Manager,
                Utc.timestamp_opt(1_700_000_000, 0).unwrap(),
            ));
        let use_case = InitiateCall::new(
            deps.calls,
            deps.stores,
            deps.team_members,
            deps.ranker,
            deps.sfu,
            deps.push,
            deps.device_tokens,
            deps.realtime,
            deps.clock,
        );

        let outcome = use_case
            .execute(InitiateCallCommand {
                caller_id,
                target: InitiateCallTarget::StoreFanout { store_id },
                call_type: CallType::Audio,
                questionnaire: Some(expected_questionnaire.clone()),
                ranking: empty_ranking(),
            })
            .await
            .unwrap();

        assert_eq!(outcome.calls.len(), 2);
        assert!(outcome
            .calls
            .iter()
            .all(|call| call.questionnaire.as_ref() == Some(&expected_questionnaire)));
    }
}
