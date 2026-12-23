//! Test doubles shared by calls use-case unit tests.

use std::collections::{HashMap, HashSet, VecDeque};
use std::num::NonZeroU32;
use std::sync::{Arc, Mutex};

#[cfg(test)]
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(test)]
use std::sync::Barrier;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use kudicall_common::{CallId, CallParticipantId, Clock, KeywordId, StoreId, UserId};
use kudicall_domain::calls::port::{
    AcceptAttemptOutcome, AddToQueueOutcome, AddToQueueRequest, BeginQueueConnectionOutcome,
    BulkCandidateRanker, BulkDispatchSignal, BulkDispatchSignalRegistry, BulkRankingContext,
    CallParticipantRepository, CallQueueRepository, CallRepository, CancelQueuedCallOutcome,
    ClaimAndReserveSimOutcome, DeclineAttemptOutcome, LeaveParticipantOutcome,
    MarkQueueConnectedOutcome, PstnDispatchGuard, QuestionnaireUpdateOutcome, QueuePosition,
    SfuProvider, StoreCallSettings, StoreCallSettingsProvider, TerminateChannelOutcome,
};
use kudicall_domain::calls::{
    recalculate_queue_positions, BulkDispatchCandidate, BulkDispatchState, Call, CallParticipant,
    CallParticipantStatus, CallQueueEntry, CallQueueStatus, CallStatus, DispatchKind,
    Questionnaire,
};
use kudicall_domain::commerce::{
    Store, StoreRepository, StoreTeamMember, StoreTeamMemberRepository,
};
use kudicall_domain::error::DomainError;
use kudicall_domain::identity::port::UserRepository;
use kudicall_domain::identity::{Profile, User};
use kudicall_domain::notification::{DeviceToken, DeviceTokenRepository, PushPayload, PushSender};
use kudicall_domain::realtime::{RealtimeEvent, RealtimePublisher};
use uuid::Uuid;

/// Mutable state recorded by calls test doubles.
#[derive(Default)]
pub struct State {
    /// Persisted calls.
    pub calls: Mutex<Vec<Call>>,
    /// Persisted live participant presences.
    pub call_participants: Mutex<Vec<CallParticipant>>,
    /// Snapshots persisted after bulk-dispatch attempts settle.
    pub bulk_dispatch_state_saves: Mutex<Vec<(CallId, BulkDispatchState)>>,
    /// Atomic bulk-call accept winners, keyed by signaling channel.
    pub bulk_accept_winners: Mutex<HashMap<String, UserId>>,
    /// Known stores.
    pub stores: Mutex<Vec<Store>>,
    /// Known store team members.
    pub team_members: Mutex<Vec<StoreTeamMember>>,
    /// Ranked bulk candidates returned by the fake.
    pub candidates: Mutex<Vec<BulkDispatchCandidate>>,
    /// Published realtime events.
    pub realtime: Mutex<Vec<(UserId, RealtimeEvent)>>,
    /// SFU room-token mint requests, as `(identity, room)` pairs.
    pub sfu_token_mints: Mutex<Vec<(String, String)>>,
    /// Device tokens and push payloads sent by the fake.
    pub pushes: Mutex<Vec<(DeviceToken, PushPayload)>>,
    /// Registered device tokens.
    pub device_tokens: Mutex<Vec<DeviceToken>>,
    /// Known users.
    pub users: Mutex<Vec<User>>,
    /// PSTN dial-out requests, as `(room, phone_number, sim)` triples.
    pub pstn_dial_outs: Mutex<Vec<(String, String, String)>>,
    /// Persisted queued calls.
    pub call_queue_entries: Mutex<Vec<CallQueueEntry>>,
    /// Recipients currently participating in a ringing or accepted call.
    pub busy_recipients: Mutex<HashSet<UserId>>,
    /// Effective call-waiting settings keyed by store.
    pub store_call_settings: Mutex<HashMap<StoreId, StoreCallSettings>>,
}

/// Dependency bundle for constructing a calls use case in tests.
pub struct Dependencies {
    /// Call persistence.
    pub calls: Arc<dyn CallRepository>,
    /// Call participant presence.
    pub call_participants: Arc<dyn CallParticipantRepository>,
    /// Store reads.
    pub stores: Arc<dyn StoreRepository>,
    /// Store-team reads.
    pub team_members: Arc<dyn StoreTeamMemberRepository>,
    /// Bulk ranking.
    pub ranker: Arc<dyn BulkCandidateRanker>,
    /// SFU operations.
    pub sfu: Arc<dyn SfuProvider>,
    /// Push delivery.
    pub push: Arc<dyn PushSender>,
    /// Device-token reads.
    pub device_tokens: Arc<dyn DeviceTokenRepository>,
    /// Realtime publication.
    pub realtime: Arc<dyn RealtimePublisher>,
    /// User reads.
    pub users: Arc<dyn UserRepository>,
    /// Deterministic time.
    pub clock: Arc<dyn Clock>,
    /// Atomic call-queue persistence.
    pub call_queue: Arc<dyn CallQueueRepository>,
    /// Store call-waiting settings.
    pub store_call_settings: Arc<dyn StoreCallSettingsProvider>,
}

/// Build a complete calls dependency bundle over shared state.
pub fn dependencies(clock: Arc<dyn Clock>) -> (Dependencies, Arc<State>) {
    let state = Arc::new(State::default());
    (
        Dependencies {
            calls: Arc::new(FakeCalls(state.clone())),
            call_participants: Arc::new(FakeCallParticipants(state.clone())),
            stores: Arc::new(FakeStores(state.clone())),
            team_members: Arc::new(FakeTeamMembers(state.clone())),
            ranker: Arc::new(FakeRanker(state.clone())),
            sfu: Arc::new(FakeSfu(state.clone())),
            push: Arc::new(FakePush(state.clone())),
            device_tokens: Arc::new(FakeDeviceTokens(state.clone())),
            realtime: Arc::new(FakeRealtime(state.clone())),
            users: Arc::new(FakeUsers(state.clone())),
            clock,
            call_queue: Arc::new(FakeCallQueueRepository(state.clone())),
            store_call_settings: Arc::new(FakeStoreCallSettingsProvider(state.clone())),
        },
        state,
    )
}

struct FakeCallParticipants(Arc<State>);

#[async_trait]
impl CallParticipantRepository for FakeCallParticipants {
    async fn connect(
        &self,
        id: CallParticipantId,
        channel_id: &str,
        user_id: UserId,
        now: DateTime<Utc>,
    ) -> Result<CallParticipant, DomainError> {
        let mut rows = self.0.call_participants.lock().unwrap();
        if let Some(existing) = rows
            .iter_mut()
            .find(|row| row.channel_id == channel_id && row.user_id == user_id)
        {
            existing.joined_at = now;
            existing.left_at = None;
            existing.status = CallParticipantStatus::Connected;
            return Ok(existing.clone());
        }
        let participant = CallParticipant::connected(id, channel_id.to_string(), user_id, now);
        rows.push(participant.clone());
        Ok(participant)
    }

    async fn disconnect(
        &self,
        channel_id: &str,
        user_id: UserId,
        now: DateTime<Utc>,
    ) -> Result<LeaveParticipantOutcome, DomainError> {
        let mut rows = self.0.call_participants.lock().unwrap();
        let participant = rows
            .iter_mut()
            .find(|row| {
                row.channel_id == channel_id
                    && row.user_id == user_id
                    && row.status == CallParticipantStatus::Connected
            })
            .map(|row| {
                row.status = CallParticipantStatus::Disconnected;
                row.left_at = Some(now);
                row.clone()
            });
        let connected_remaining = rows
            .iter()
            .filter(|row| {
                row.channel_id == channel_id && row.status == CallParticipantStatus::Connected
            })
            .count() as u64;
        Ok(LeaveParticipantOutcome {
            participant,
            connected_remaining,
        })
    }

    async fn list_connected(&self, channel_id: &str) -> Result<Vec<CallParticipant>, DomainError> {
        Ok(self
            .0
            .call_participants
            .lock()
            .unwrap()
            .iter()
            .filter(|row| {
                row.channel_id == channel_id && row.status == CallParticipantStatus::Connected
            })
            .cloned()
            .collect())
    }
}

/// In-memory implementation of the atomic call-queue port.
pub struct FakeCallQueueRepository(pub Arc<State>);

#[async_trait]
impl CallQueueRepository for FakeCallQueueRepository {
    async fn are_all_recipients_busy(
        &self,
        recipient_user_ids: &[UserId],
    ) -> Result<bool, DomainError> {
        if recipient_user_ids.is_empty() {
            return Ok(false);
        }
        let busy = self.0.busy_recipients.lock().unwrap();
        Ok(recipient_user_ids.iter().all(|id| busy.contains(id)))
    }

    async fn add_to_queue(
        &self,
        request: &AddToQueueRequest,
    ) -> Result<AddToQueueOutcome, DomainError> {
        let mut entries = self.0.call_queue_entries.lock().unwrap();
        let queue_size = entries
            .iter()
            .filter(|entry| {
                entry.store_id == request.store_id && entry.status == CallQueueStatus::Queued
            })
            .count() as u32;
        if queue_size >= request.max_queue_size {
            return Ok(AddToQueueOutcome::Full);
        }
        let position = NonZeroU32::new(queue_size.saturating_add(1))
            .expect("a next queue position is always non-zero");
        let entry = CallQueueEntry::new(
            Uuid::new_v4(),
            request.store_id,
            request.caller_id,
            request.request.clone(),
            position,
            request.expires_at,
            request.now,
        );
        entries.push(entry.clone());
        Ok(AddToQueueOutcome::Added { entry })
    }

    async fn get_next_queued_call(
        &self,
        store_id: StoreId,
        now: DateTime<Utc>,
    ) -> Result<Option<CallQueueEntry>, DomainError> {
        Ok(self
            .0
            .call_queue_entries
            .lock()
            .unwrap()
            .iter()
            .filter(|entry| {
                entry.store_id == store_id
                    && entry.status == CallQueueStatus::Queued
                    && entry.expires_at > now
            })
            .min_by_key(|entry| (entry.position, entry.created_at))
            .cloned())
    }

    async fn connect_queued_call(
        &self,
        queue_id: Uuid,
        callee_id: UserId,
        channel_id: &str,
        now: DateTime<Utc>,
    ) -> Result<BeginQueueConnectionOutcome, DomainError> {
        let mut entries = self.0.call_queue_entries.lock().unwrap();
        let Some(index) = entries.iter().position(|entry| entry.id == queue_id) else {
            return Ok(BeginQueueConnectionOutcome::NotFound);
        };
        if entries[index].status != CallQueueStatus::Queued {
            return Ok(BeginQueueConnectionOutcome::AlreadyResolved {
                status: entries[index].status,
            });
        }
        let store_id = entries[index].store_id;
        if entries[index].expires_at <= now {
            entries[index].status = CallQueueStatus::Expired;
            entries[index].updated_at = now;
            let entry = entries[index].clone();
            recalculate_queue_positions(&mut entries, store_id, now);
            return Ok(BeginQueueConnectionOutcome::Expired { entry });
        }
        entries[index].callee_id = Some(callee_id);
        entries[index].channel_id = Some(channel_id.to_string());
        entries[index].status = CallQueueStatus::Connecting;
        entries[index].updated_at = now;
        let entry = entries[index].clone();
        recalculate_queue_positions(&mut entries, store_id, now);
        Ok(BeginQueueConnectionOutcome::Connecting { entry })
    }

    async fn mark_queued_call_connected(
        &self,
        queue_id: Uuid,
        now: DateTime<Utc>,
    ) -> Result<MarkQueueConnectedOutcome, DomainError> {
        let mut entries = self.0.call_queue_entries.lock().unwrap();
        let Some(entry) = entries.iter_mut().find(|entry| entry.id == queue_id) else {
            return Ok(MarkQueueConnectedOutcome::NotFound);
        };
        match entry.status {
            CallQueueStatus::Connecting => {
                entry.status = CallQueueStatus::Connected;
                entry.connected_at = Some(now);
                entry.updated_at = now;
                Ok(MarkQueueConnectedOutcome::Connected {
                    entry: entry.clone(),
                })
            }
            CallQueueStatus::Connected => Ok(MarkQueueConnectedOutcome::AlreadyConnected {
                entry: entry.clone(),
            }),
            status => Ok(MarkQueueConnectedOutcome::AlreadyResolved { status }),
        }
    }

    async fn cancel_queued_call(
        &self,
        queue_id: Uuid,
        caller_id: UserId,
        now: DateTime<Utc>,
    ) -> Result<CancelQueuedCallOutcome, DomainError> {
        let mut entries = self.0.call_queue_entries.lock().unwrap();
        let Some(index) = entries.iter().position(|entry| entry.id == queue_id) else {
            return Ok(CancelQueuedCallOutcome::NotFound);
        };
        if entries[index].caller_id != caller_id {
            return Ok(CancelQueuedCallOutcome::NotAuthorized);
        }
        if entries[index].status != CallQueueStatus::Queued {
            return Ok(CancelQueuedCallOutcome::AlreadyResolved {
                status: entries[index].status,
            });
        }
        let store_id = entries[index].store_id;
        entries[index].status = CallQueueStatus::Cancelled;
        entries[index].updated_at = now;
        let entry = entries[index].clone();
        recalculate_queue_positions(&mut entries, store_id, now);
        Ok(CancelQueuedCallOutcome::Cancelled { entry })
    }

    async fn get_queue_position(
        &self,
        queue_id: Uuid,
    ) -> Result<Option<QueuePosition>, DomainError> {
        let entries = self.0.call_queue_entries.lock().unwrap();
        let Some(entry) = entries
            .iter()
            .find(|entry| entry.id == queue_id && entry.status == CallQueueStatus::Queued)
        else {
            return Ok(None);
        };
        let total = entries
            .iter()
            .filter(|candidate| {
                candidate.store_id == entry.store_id && candidate.status == CallQueueStatus::Queued
            })
            .count() as u32;
        Ok(NonZeroU32::new(total).map(|total_in_queue| QueuePosition {
            position: entry.position,
            total_in_queue,
        }))
    }

    async fn cleanup_expired_entries(&self, now: DateTime<Utc>) -> Result<u64, DomainError> {
        let mut entries = self.0.call_queue_entries.lock().unwrap();
        let mut affected_stores = HashSet::new();
        let mut expired_count = 0_u64;
        for entry in entries
            .iter_mut()
            .filter(|entry| entry.status == CallQueueStatus::Queued && entry.expires_at <= now)
        {
            let _was_new_store = affected_stores.insert(entry.store_id);
            expired_count = expired_count.saturating_add(1);
            entry.status = CallQueueStatus::Expired;
            entry.updated_at = now;
        }
        for store_id in &affected_stores {
            recalculate_queue_positions(&mut entries, *store_id, now);
        }
        Ok(expired_count)
    }
}

/// In-memory implementation of store call-settings reads.
pub struct FakeStoreCallSettingsProvider(pub Arc<State>);

#[async_trait]
impl StoreCallSettingsProvider for FakeStoreCallSettingsProvider {
    async fn get_for_store(
        &self,
        store_id: StoreId,
    ) -> Result<Option<StoreCallSettings>, DomainError> {
        Ok(self
            .0
            .store_call_settings
            .lock()
            .unwrap()
            .get(&store_id)
            .copied())
    }
}

/// Ranking context used when ranking is irrelevant to the test.
pub fn empty_ranking() -> BulkRankingContext {
    BulkRankingContext {
        request_description: String::new(),
        caller_latitude: None,
        caller_longitude: None,
        requires_escrow: false,
        pool_cap: 10,
    }
}

struct FakeCalls(Arc<State>);

fn recipient_id(call: &Call) -> Option<UserId> {
    match &call.dispatch {
        DispatchKind::Direct { callee_user_id }
        | DispatchKind::StoreFanout { callee_user_id, .. } => Some(*callee_user_id),
        DispatchKind::Bulk { .. } | DispatchKind::Routed => None,
    }
}

fn targets_recipient(call: &Call, user_id: UserId) -> bool {
    match &call.dispatch {
        DispatchKind::Direct { callee_user_id }
        | DispatchKind::StoreFanout { callee_user_id, .. } => *callee_user_id == user_id,
        DispatchKind::Bulk { state, .. } => state
            .queue
            .iter()
            .any(|candidate| candidate.user_ids.contains(&user_id)),
        DispatchKind::Routed => false,
    }
}

fn is_live(status: CallStatus) -> bool {
    matches!(status, CallStatus::Ringing | CallStatus::Accepted)
}

#[async_trait]
impl CallRepository for FakeCalls {
    async fn create(&self, call: &Call) -> Result<(), DomainError> {
        self.0.calls.lock().unwrap().push(call.clone());
        Ok(())
    }

    async fn create_batch(&self, calls: &[Call]) -> Result<(), DomainError> {
        self.0.calls.lock().unwrap().extend_from_slice(calls);
        Ok(())
    }

    async fn find_by_channel_id(&self, channel_id: &str) -> Result<Vec<Call>, DomainError> {
        Ok(self
            .0
            .calls
            .lock()
            .unwrap()
            .iter()
            .filter(|call| call.channel_id == channel_id)
            .cloned()
            .collect())
    }

    async fn find_by_id(&self, id: CallId) -> Result<Option<Call>, DomainError> {
        Ok(self
            .0
            .calls
            .lock()
            .unwrap()
            .iter()
            .find(|c| c.id == id)
            .cloned())
    }

    async fn resolve_channel_id(&self, id: &str) -> Result<Option<String>, DomainError> {
        Ok(self
            .0
            .calls
            .lock()
            .unwrap()
            .iter()
            .find(|c| c.id.to_string() == id || c.channel_id == id)
            .map(|c| c.channel_id.clone()))
    }

    async fn try_accept(
        &self,
        channel_id: &str,
        callee_user_id: UserId,
        now: DateTime<Utc>,
    ) -> Result<AcceptAttemptOutcome, DomainError> {
        let mut calls = self.0.calls.lock().unwrap();
        let Some(target_index) = calls.iter().position(|call| {
            call.channel_id == channel_id && targets_recipient(call, callee_user_id)
        }) else {
            return Ok(AcceptAttemptOutcome::NotFound);
        };

        if let Some(accepted_by) = self
            .0
            .bulk_accept_winners
            .lock()
            .unwrap()
            .get(channel_id)
            .copied()
        {
            return if accepted_by == callee_user_id {
                Ok(AcceptAttemptOutcome::AlreadyAcceptedBySelf {
                    call: calls[target_index].clone(),
                })
            } else {
                Ok(AcceptAttemptOutcome::LostRace { accepted_by })
            };
        }

        if calls[target_index].status == CallStatus::Accepted {
            return Ok(AcceptAttemptOutcome::AlreadyAcceptedBySelf {
                call: calls[target_index].clone(),
            });
        }
        if let Some(accepted_by) = calls
            .iter()
            .filter(|call| call.channel_id == channel_id)
            .find(|call| call.status == CallStatus::Accepted)
            .and_then(recipient_id)
        {
            return Ok(AcceptAttemptOutcome::LostRace { accepted_by });
        }

        match calls[target_index].status {
            CallStatus::Accepted => Ok(AcceptAttemptOutcome::AlreadyAcceptedBySelf {
                call: calls[target_index].clone(),
            }),
            CallStatus::Ringing => {
                calls[target_index].accept(now)?;
                self.0
                    .bulk_accept_winners
                    .lock()
                    .unwrap()
                    .insert(channel_id.to_string(), callee_user_id);
                for (index, sibling) in calls.iter_mut().enumerate() {
                    if index != target_index
                        && sibling.channel_id == channel_id
                        && sibling.status == CallStatus::Ringing
                    {
                        sibling.miss(None, now)?;
                    }
                }
                Ok(AcceptAttemptOutcome::Won {
                    call: calls[target_index].clone(),
                })
            }
            CallStatus::Declined | CallStatus::Missed | CallStatus::Ended => {
                Ok(AcceptAttemptOutcome::Terminal {
                    call: calls[target_index].clone(),
                })
            }
        }
    }

    async fn try_decline(
        &self,
        channel_id: &str,
        callee_user_id: UserId,
        reason: Option<String>,
        other_reason: Option<String>,
        now: DateTime<Utc>,
    ) -> Result<DeclineAttemptOutcome, DomainError> {
        let mut calls = self.0.calls.lock().unwrap();
        let Some(target_index) = calls.iter().position(|call| {
            call.channel_id == channel_id && targets_recipient(call, callee_user_id)
        }) else {
            return Ok(DeclineAttemptOutcome::NotFound);
        };

        if let Some(accepted_by) = self
            .0
            .bulk_accept_winners
            .lock()
            .unwrap()
            .get(channel_id)
            .copied()
        {
            return if accepted_by == callee_user_id {
                Ok(DeclineAttemptOutcome::Accepted {
                    call: calls[target_index].clone(),
                })
            } else {
                Ok(DeclineAttemptOutcome::LostRace { accepted_by })
            };
        }

        if calls[target_index].status == CallStatus::Accepted {
            return Ok(DeclineAttemptOutcome::Accepted {
                call: calls[target_index].clone(),
            });
        }
        if let Some(accepted_by) = calls
            .iter()
            .filter(|call| call.channel_id == channel_id)
            .find(|call| call.status == CallStatus::Accepted)
            .and_then(recipient_id)
        {
            return Ok(DeclineAttemptOutcome::LostRace { accepted_by });
        }

        match calls[target_index].status {
            CallStatus::Accepted => Ok(DeclineAttemptOutcome::Accepted {
                call: calls[target_index].clone(),
            }),
            CallStatus::Ringing => {
                calls[target_index].decline(reason, other_reason, now)?;
                let all_declined = calls
                    .iter()
                    .filter(|call| call.channel_id == channel_id)
                    .all(|call| !matches!(call.status, CallStatus::Ringing | CallStatus::Accepted));
                Ok(DeclineAttemptOutcome::Declined { all_declined })
            }
            CallStatus::Declined | CallStatus::Missed | CallStatus::Ended => {
                Ok(DeclineAttemptOutcome::Terminal {
                    call: calls[target_index].clone(),
                })
            }
        }
    }

    async fn terminate_channel(
        &self,
        channel_id: &str,
        ended_by: UserId,
        now: DateTime<Utc>,
    ) -> Result<TerminateChannelOutcome, DomainError> {
        let mut calls = self.0.calls.lock().unwrap();
        if !calls.iter().any(|call| call.channel_id == channel_id) {
            return Ok(TerminateChannelOutcome::NotFound);
        }

        if !calls
            .iter()
            .filter(|call| call.channel_id == channel_id)
            .any(|call| is_live(call.status))
        {
            let terminal = calls
                .iter()
                .filter(|call| call.channel_id == channel_id)
                .find(|call| call.accepted_at.is_some())
                .or_else(|| calls.iter().find(|call| call.channel_id == channel_id))
                .expect("channel existence was checked above");
            return Ok(TerminateChannelOutcome::AlreadyTerminal {
                status: terminal.status,
                accepted_at: terminal.accepted_at,
                ended_at: terminal.ended_at,
                duration_seconds: terminal.duration_seconds,
            });
        }

        if let Some(accepted_index) = calls
            .iter()
            .position(|call| call.channel_id == channel_id && call.status == CallStatus::Accepted)
        {
            let accepted_at = calls[accepted_index].accepted_at;
            let duration_seconds = accepted_at
                .map(|accepted_at| now.signed_duration_since(accepted_at).num_seconds())
                .map(i32::try_from)
                .transpose()
                .map_err(|_| {
                    DomainError::Storage("call duration exceeds supported range".to_string())
                })?;
            for call in calls
                .iter_mut()
                .filter(|call| call.channel_id == channel_id)
            {
                match call.status {
                    CallStatus::Accepted => call.end(ended_by, duration_seconds, now)?,
                    CallStatus::Ringing => call.miss(None, now)?,
                    CallStatus::Declined | CallStatus::Missed | CallStatus::Ended => {}
                }
            }
            return Ok(TerminateChannelOutcome::Terminated {
                status: CallStatus::Ended,
                accepted_at,
                ended_at: now,
                duration_seconds,
            });
        }

        for call in calls
            .iter_mut()
            .filter(|call| call.channel_id == channel_id && call.status == CallStatus::Ringing)
        {
            call.miss(None, now)?;
        }
        Ok(TerminateChannelOutcome::Terminated {
            status: CallStatus::Missed,
            accepted_at: None,
            ended_at: now,
            duration_seconds: None,
        })
    }

    async fn save_bulk_dispatch_state(
        &self,
        call_id: CallId,
        state: &BulkDispatchState,
    ) -> Result<(), DomainError> {
        self.0
            .bulk_dispatch_state_saves
            .lock()
            .unwrap()
            .push((call_id, state.clone()));
        if let Some(call) = self
            .0
            .calls
            .lock()
            .unwrap()
            .iter_mut()
            .find(|c| c.id == call_id)
        {
            if let kudicall_domain::calls::DispatchKind::Bulk { state: slot, .. } =
                &mut call.dispatch
            {
                *slot = state.clone();
            }
        }
        Ok(())
    }

    async fn update_questionnaire(
        &self,
        channel_id: &str,
        caller_id: UserId,
        questionnaire: &Questionnaire,
    ) -> Result<QuestionnaireUpdateOutcome, DomainError> {
        let mut calls = self.0.calls.lock().unwrap();
        let channel_calls: Vec<_> = calls
            .iter()
            .filter(|call| call.channel_id == channel_id)
            .cloned()
            .collect();
        let outcome = QuestionnaireUpdateOutcome::from_locked_calls(&channel_calls, caller_id);
        if matches!(outcome, QuestionnaireUpdateOutcome::Updated { .. }) {
            for call in calls
                .iter_mut()
                .filter(|call| call.channel_id == channel_id)
            {
                call.questionnaire = Some(questionnaire.clone());
            }
        }
        Ok(outcome)
    }

    async fn list_history_for_user(
        &self,
        user_id: UserId,
        limit: u32,
    ) -> Result<Vec<Call>, DomainError> {
        let mut history: Vec<Call> = self
            .0
            .calls
            .lock()
            .unwrap()
            .iter()
            .filter(|call| call.caller_id == user_id || targets_recipient(call, user_id))
            .cloned()
            .collect();
        history.sort_by_key(|call| std::cmp::Reverse(call.created_at));
        history.truncate(limit as usize);
        Ok(history)
    }
}

struct FakeUsers(Arc<State>);

#[async_trait]
impl UserRepository for FakeUsers {
    async fn find_by_id(&self, id: UserId) -> Result<Option<User>, DomainError> {
        Ok(self
            .0
            .users
            .lock()
            .unwrap()
            .iter()
            .find(|u| u.id == id)
            .cloned())
    }

    async fn save_profile(&self, id: UserId, profile: &Profile) -> Result<(), DomainError> {
        let mut users = self.0.users.lock().unwrap();
        let user = users
            .iter_mut()
            .find(|u| u.id == id)
            .ok_or_else(|| DomainError::Storage("user not found".to_string()))?;
        user.profile = profile.clone();
        Ok(())
    }
}

struct FakeStores(Arc<State>);

#[async_trait]
impl StoreRepository for FakeStores {
    async fn find_by_id(&self, id: StoreId) -> Result<Option<Store>, DomainError> {
        Ok(self
            .0
            .stores
            .lock()
            .unwrap()
            .iter()
            .find(|s| s.id == id)
            .cloned())
    }

    async fn list_by_owner(&self, owner: UserId) -> Result<Vec<Store>, DomainError> {
        Ok(self
            .0
            .stores
            .lock()
            .unwrap()
            .iter()
            .filter(|store| store.owner_user_id == owner)
            .cloned()
            .collect())
    }

    async fn list_masters_by_owner(&self, owner: UserId) -> Result<Vec<Store>, DomainError> {
        Ok(self
            .list_by_owner(owner)
            .await?
            .into_iter()
            .filter(Store::is_master)
            .collect())
    }

    async fn list_clones_by_owner(&self, owner: UserId) -> Result<Vec<Store>, DomainError> {
        Ok(self
            .list_by_owner(owner)
            .await?
            .into_iter()
            .filter(Store::is_clone)
            .collect())
    }

    async fn list_clones_by_master(
        &self,
        master_store_id: StoreId,
    ) -> Result<Vec<Store>, DomainError> {
        Ok(self
            .0
            .stores
            .lock()
            .unwrap()
            .iter()
            .filter(|store| store.master_store_id == Some(master_store_id))
            .cloned()
            .collect())
    }
}

struct FakeTeamMembers(Arc<State>);

#[async_trait]
impl StoreTeamMemberRepository for FakeTeamMembers {
    async fn find(
        &self,
        store_id: StoreId,
        user_id: UserId,
    ) -> Result<Option<StoreTeamMember>, DomainError> {
        Ok(self
            .0
            .team_members
            .lock()
            .unwrap()
            .iter()
            .find(|m| m.store_id == store_id && m.user_id == user_id)
            .copied())
    }

    async fn list_by_store(&self, store_id: StoreId) -> Result<Vec<StoreTeamMember>, DomainError> {
        Ok(self
            .0
            .team_members
            .lock()
            .unwrap()
            .iter()
            .filter(|m| m.store_id == store_id)
            .copied()
            .collect())
    }
}

struct FakeRanker(Arc<State>);

#[async_trait]
impl BulkCandidateRanker for FakeRanker {
    async fn rank_for_keyword(
        &self,
        _keyword_id: KeywordId,
        _ctx: &BulkRankingContext,
    ) -> Result<Vec<BulkDispatchCandidate>, DomainError> {
        Ok(self.0.candidates.lock().unwrap().clone())
    }

    async fn rank_for_category(
        &self,
        _category_id: i32,
        _ctx: &BulkRankingContext,
    ) -> Result<Vec<BulkDispatchCandidate>, DomainError> {
        Ok(self.0.candidates.lock().unwrap().clone())
    }
}

struct FakeSfu(Arc<State>);

#[async_trait]
impl SfuProvider for FakeSfu {
    async fn mint_room_token(&self, identity: &str, room: &str) -> Result<String, DomainError> {
        self.0
            .sfu_token_mints
            .lock()
            .unwrap()
            .push((identity.to_string(), room.to_string()));
        Ok(format!("token:{identity}:{room}"))
    }

    fn server_url(&self) -> String {
        "wss://sfu.test".to_string()
    }

    async fn dial_out_pstn(
        &self,
        room: &str,
        phone_number: &str,
        sim: &str,
    ) -> Result<String, DomainError> {
        self.0.pstn_dial_outs.lock().unwrap().push((
            room.to_string(),
            phone_number.to_string(),
            sim.to_string(),
        ));
        Ok(room.to_string())
    }

    async fn end_room(&self, _room: &str) -> Result<(), DomainError> {
        Ok(())
    }
}

struct FakePush(Arc<State>);

#[async_trait]
impl PushSender for FakePush {
    async fn send(&self, token: &DeviceToken, payload: &PushPayload) -> Result<(), DomainError> {
        self.0
            .pushes
            .lock()
            .unwrap()
            .push((token.clone(), payload.clone()));
        Ok(())
    }
}

struct FakeDeviceTokens(Arc<State>);

#[async_trait]
impl DeviceTokenRepository for FakeDeviceTokens {
    async fn register(&self, token: &DeviceToken) -> Result<DeviceToken, DomainError> {
        self.0.device_tokens.lock().unwrap().push(token.clone());
        Ok(token.clone())
    }

    async fn list_for_user(&self, user_id: UserId) -> Result<Vec<DeviceToken>, DomainError> {
        Ok(self
            .0
            .device_tokens
            .lock()
            .unwrap()
            .iter()
            .filter(|token| token.user_id == user_id)
            .cloned()
            .collect())
    }

    async fn revoke(
        &self,
        _user_id: UserId,
        _id: kudicall_common::DeviceTokenId,
    ) -> Result<(), DomainError> {
        Ok(())
    }

    async fn revoke_by_device_identifier(
        &self,
        _user_id: UserId,
        _device_identifier: &kudicall_domain::notification::DeviceIdentifier,
        _kind: Option<kudicall_domain::notification::TokenKind>,
    ) -> Result<(), DomainError> {
        Ok(())
    }
}

struct FakeRealtime(Arc<State>);

#[async_trait]
impl RealtimePublisher for FakeRealtime {
    async fn publish(&self, user_id: UserId, event: RealtimeEvent) -> Result<(), DomainError> {
        self.0.realtime.lock().unwrap().push((user_id, event));
        Ok(())
    }
}

/// Fake bulk signal registry for later calls use-case tests.
#[derive(Default)]
pub struct FakeBulkDispatchSignalRegistry {
    state: Mutex<BulkDispatchSignalRegistryState>,
    #[cfg(test)]
    signal_hook: Mutex<Option<Arc<SignalRegistryHook>>>,
}

#[derive(Default)]
struct BulkDispatchSignalRegistryState {
    registered: Vec<String>,
    signals: Vec<(String, BulkDispatchSignal)>,
    wait_results: HashMap<String, VecDeque<Option<BulkDispatchSignal>>>,
}

impl FakeBulkDispatchSignalRegistry {
    /// Queue deterministic results for successive [`BulkDispatchSignalRegistry::wait`] calls.
    pub fn queue_wait_results(
        &self,
        channel_id: &str,
        results: impl IntoIterator<Item = Option<BulkDispatchSignal>>,
    ) {
        self.state
            .lock()
            .unwrap()
            .wait_results
            .insert(channel_id.to_string(), results.into_iter().collect());
    }

    /// Return the signals accepted for currently registered channels.
    pub fn recorded_signals(&self) -> Vec<(String, BulkDispatchSignal)> {
        self.state.lock().unwrap().signals.clone()
    }
}

#[cfg(test)]
struct SignalRegistryHook {
    signal_observed_registration: Barrier,
    continue_signal: Barrier,
    unregister_started: Barrier,
    unregister_cleanup_complete: Barrier,
    signal_holds_atomic_state: AtomicBool,
}

#[cfg(test)]
impl SignalRegistryHook {
    fn new() -> Self {
        Self {
            signal_observed_registration: Barrier::new(2),
            continue_signal: Barrier::new(2),
            unregister_started: Barrier::new(2),
            unregister_cleanup_complete: Barrier::new(2),
            signal_holds_atomic_state: AtomicBool::new(false),
        }
    }
}

#[async_trait]
impl BulkDispatchSignalRegistry for FakeBulkDispatchSignalRegistry {
    async fn register(&self, channel_id: &str) -> Result<(), DomainError> {
        self.state
            .lock()
            .unwrap()
            .registered
            .push(channel_id.to_string());
        Ok(())
    }

    fn unregister(&self, channel_id: &str) -> Result<(), DomainError> {
        #[cfg(test)]
        let hook = { self.signal_hook.lock().unwrap().clone() };
        #[cfg(test)]
        if let Some(hook) = hook.as_ref() {
            hook.unregister_started.wait();
        }
        let mut state = self.state.lock().unwrap();
        state.registered.retain(|id| id != channel_id);
        state.signals.retain(|(id, _)| id != channel_id);
        state.wait_results.remove(channel_id);
        #[cfg(test)]
        if let Some(hook) = hook.as_ref() {
            hook.unregister_cleanup_complete.wait();
        }
        Ok(())
    }

    async fn signal(
        &self,
        channel_id: &str,
        signal: BulkDispatchSignal,
    ) -> Result<(), DomainError> {
        #[cfg(test)]
        let hook = { self.signal_hook.lock().unwrap().clone() };
        let mut state = self.state.lock().unwrap();
        if state.registered.iter().any(|id| id == channel_id) {
            #[cfg(test)]
            if let Some(hook) = hook {
                hook.signal_holds_atomic_state.store(true, Ordering::SeqCst);
                hook.signal_observed_registration.wait();
                hook.continue_signal.wait();
            }
            state.signals.push((channel_id.to_string(), signal));
        }
        Ok(())
    }

    async fn wait(
        &self,
        channel_id: &str,
        _timeout: std::time::Duration,
    ) -> Result<Option<BulkDispatchSignal>, DomainError> {
        let mut state = self.state.lock().unwrap();
        if let Some(results) = state.wait_results.get_mut(channel_id) {
            return Ok(results.pop_front().flatten());
        }
        let index = state.signals.iter().position(|(id, _)| id == channel_id);
        Ok(index.map(|index| state.signals.remove(index).1))
    }
}

/// Fake PSTN guard for later calls use-case tests.
pub struct FakePstnDispatchGuard {
    /// Outcome returned by the next call.
    pub outcome: ClaimAndReserveSimOutcome,
}

#[async_trait]
impl PstnDispatchGuard for FakePstnDispatchGuard {
    async fn claim_registered_call(
        &self,
        _: &str,
        _: UserId,
        _: UserId,
        _: &str,
        _: &str,
    ) -> Result<kudicall_domain::calls::port::OfflineCallClaimOutcome, DomainError> {
        use kudicall_domain::calls::port::OfflineCallClaimOutcome as O;
        Ok(match &self.outcome {
            ClaimAndReserveSimOutcome::Reserved { sim } => O::Reserved { sim: sim.clone() },
            ClaimAndReserveSimOutcome::Duplicate => O::Duplicate,
            ClaimAndReserveSimOutcome::NoSimAvailable => O::NoSimAvailable,
        })
    }

    async fn claim_and_reserve(
        &self,
        _channel_id: &str,
        _callee_user_id: UserId,
    ) -> Result<ClaimAndReserveSimOutcome, DomainError> {
        Ok(self.outcome.clone())
    }

    async fn claim_offline_call(
        &self,
        _attempt_id: &str,
        _caller_id: UserId,
        _target_phone: &str,
        _day: &str,
    ) -> Result<kudicall_domain::calls::port::OfflineCallClaimOutcome, DomainError> {
        Ok(kudicall_domain::calls::port::OfflineCallClaimOutcome::NoSimAvailable)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;
    use std::sync::Arc;
    use std::time::Duration;

    use chrono::{DateTime, TimeZone, Utc};
    use kudicall_common::{CallId, StoreId, UserId};
    use kudicall_domain::calls::port::{
        AcceptAttemptOutcome, BulkDispatchSignal, BulkDispatchSignalRegistry, CallRepository,
        DeclineAttemptOutcome, TerminateChannelOutcome,
    };
    use kudicall_domain::calls::{
        BulkDispatchCandidate, BulkDispatchState, BulkTarget, Call, CallStatus, CallType,
        DispatchKind,
    };

    use super::{FakeBulkDispatchSignalRegistry, FakeCalls, SignalRegistryHook, State};

    fn timestamp(seconds: i64) -> DateTime<Utc> {
        Utc.timestamp_opt(seconds, 0)
            .single()
            .expect("fixed timestamp must be valid")
    }

    fn fanout_call(channel_id: &str, callee_user_id: UserId) -> Call {
        Call::new(
            CallId::generate(),
            UserId::generate(),
            DispatchKind::StoreFanout {
                store_id: StoreId::generate(),
                callee_user_id,
            },
            CallType::Audio,
            channel_id.to_string(),
            timestamp(1_700_000_000),
        )
    }

    fn bulk_call(channel_id: &str, vendor_user_ids: Vec<UserId>) -> Call {
        Call::new(
            CallId::generate(),
            UserId::generate(),
            DispatchKind::Bulk {
                target: BulkTarget::Category(41),
                state: BulkDispatchState {
                    queue: vec![BulkDispatchCandidate {
                        store_id: StoreId::generate(),
                        user_ids: vendor_user_ids,
                        relevance_score: rust_decimal::Decimal::ZERO,
                        outcome: None,
                        ring_started_at: None,
                        ring_ended_at: None,
                    }],
                    current_attempt_index: 0,
                },
            },
            CallType::Audio,
            channel_id.to_string(),
            timestamp(1_700_000_000),
        )
    }

    #[tokio::test]
    async fn unregistering_then_reregistering_drops_stale_bulk_dispatch_signals() {
        let registry = FakeBulkDispatchSignalRegistry::default();
        registry.register("channel-1").await.unwrap();
        registry
            .signal("channel-1", BulkDispatchSignal::Declined)
            .await
            .unwrap();

        registry.unregister("channel-1").unwrap();
        registry.register("channel-1").await.unwrap();

        assert_eq!(
            registry
                .wait("channel-1", Duration::from_millis(1))
                .await
                .unwrap(),
            None
        );
    }

    #[tokio::test]
    async fn unregister_serializes_with_a_signal_that_has_observed_registration() {
        let registry = Arc::new(FakeBulkDispatchSignalRegistry::default());
        let hook = Arc::new(SignalRegistryHook::new());
        *registry.signal_hook.lock().unwrap() = Some(hook.clone());
        registry.register("channel-1").await.unwrap();

        let signaling_registry = registry.clone();
        let signal = std::thread::spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .block_on(async move {
                    signaling_registry
                        .signal("channel-1", BulkDispatchSignal::Declined)
                        .await
                })
        });
        hook.signal_observed_registration.wait();

        let unregistering_registry = registry.clone();
        let unregister = std::thread::spawn(move || unregistering_registry.unregister("channel-1"));
        hook.unregister_started.wait();

        if hook.signal_holds_atomic_state.load(Ordering::SeqCst) {
            hook.continue_signal.wait();
            hook.unregister_cleanup_complete.wait();
        } else {
            hook.unregister_cleanup_complete.wait();
            hook.continue_signal.wait();
        }

        signal.join().unwrap().unwrap();
        unregister.join().unwrap().unwrap();
        registry.register("channel-1").await.unwrap();

        assert_eq!(
            registry
                .wait("channel-1", Duration::from_millis(1))
                .await
                .unwrap(),
            None
        );
    }

    #[tokio::test]
    async fn accepting_one_fanout_recipient_misses_siblings_and_makes_them_lose_the_race() {
        let winner = UserId::generate();
        let loser = UserId::generate();
        let calls = FakeCalls(Arc::new(State::default()));
        calls
            .create_batch(&[
                fanout_call("channel-1", winner),
                fanout_call("channel-1", loser),
            ])
            .await
            .unwrap();

        let won = calls
            .try_accept("channel-1", winner, timestamp(1_700_000_010))
            .await
            .unwrap();
        let lost = calls
            .try_accept("channel-1", loser, timestamp(1_700_000_011))
            .await
            .unwrap();

        assert!(matches!(
            won,
            AcceptAttemptOutcome::Won { ref call }
                if call.status == CallStatus::Accepted
                    && call.accepted_at == Some(timestamp(1_700_000_010))
        ));
        assert_eq!(
            lost,
            AcceptAttemptOutcome::LostRace {
                accepted_by: winner
            }
        );
        assert!(matches!(
            calls.find_by_channel_id("channel-1").await.unwrap().as_slice(),
            [first, second]
                if first.status == CallStatus::Accepted && second.status == CallStatus::Missed
        ));
    }

    #[tokio::test]
    async fn accepting_one_bulk_candidate_makes_another_candidate_lose_the_race() {
        let winner = UserId::generate();
        let loser = UserId::generate();
        let calls = FakeCalls(Arc::new(State::default()));
        calls
            .create(&bulk_call("channel-1", vec![winner, loser]))
            .await
            .unwrap();

        let won = calls
            .try_accept("channel-1", winner, timestamp(1_700_000_010))
            .await
            .unwrap();
        let lost = calls
            .try_accept("channel-1", loser, timestamp(1_700_000_011))
            .await
            .unwrap();

        assert!(matches!(won, AcceptAttemptOutcome::Won { .. }));
        assert_eq!(
            lost,
            AcceptAttemptOutcome::LostRace {
                accepted_by: winner
            }
        );
    }

    #[tokio::test]
    async fn declining_the_final_ringing_fanout_recipient_reports_all_declined() {
        let first = UserId::generate();
        let second = UserId::generate();
        let calls = FakeCalls(Arc::new(State::default()));
        calls
            .create_batch(&[
                fanout_call("channel-1", first),
                fanout_call("channel-1", second),
            ])
            .await
            .unwrap();

        let first_outcome = calls
            .try_decline(
                "channel-1",
                first,
                Some("busy".to_string()),
                None,
                timestamp(1_700_000_010),
            )
            .await
            .unwrap();
        let final_outcome = calls
            .try_decline(
                "channel-1",
                second,
                None,
                Some("travelling".to_string()),
                timestamp(1_700_000_011),
            )
            .await
            .unwrap();

        assert_eq!(
            first_outcome,
            DeclineAttemptOutcome::Declined {
                all_declined: false
            }
        );
        assert_eq!(
            final_outcome,
            DeclineAttemptOutcome::Declined { all_declined: true }
        );
    }

    #[tokio::test]
    async fn controls_classify_terminal_rows_and_missing_recipients_honestly() {
        let callee = UserId::generate();
        let calls = FakeCalls(Arc::new(State::default()));
        calls
            .create(&fanout_call("channel-1", callee))
            .await
            .unwrap();
        calls
            .try_decline("channel-1", callee, None, None, timestamp(1_700_000_010))
            .await
            .unwrap();

        let terminal = calls
            .try_accept("channel-1", callee, timestamp(1_700_000_011))
            .await
            .unwrap();
        let missing = calls
            .try_decline(
                "channel-1",
                UserId::generate(),
                None,
                None,
                timestamp(1_700_000_011),
            )
            .await
            .unwrap();

        assert!(matches!(
            terminal,
            AcceptAttemptOutcome::Terminal { ref call } if call.status == CallStatus::Declined
        ));
        assert_eq!(missing, DeclineAttemptOutcome::NotFound);
    }

    #[tokio::test]
    async fn terminating_a_ringing_channel_marks_it_missed() {
        let callee = UserId::generate();
        let ended_by = UserId::generate();
        let calls = FakeCalls(Arc::new(State::default()));
        calls
            .create(&fanout_call("channel-1", callee))
            .await
            .unwrap();

        let outcome = calls
            .terminate_channel("channel-1", ended_by, timestamp(1_700_000_030))
            .await
            .unwrap();

        assert_eq!(
            outcome,
            TerminateChannelOutcome::Terminated {
                status: CallStatus::Missed,
                accepted_at: None,
                ended_at: timestamp(1_700_000_030),
                duration_seconds: None,
            }
        );
        assert_eq!(
            calls.find_by_channel_id("channel-1").await.unwrap()[0].status,
            CallStatus::Missed
        );
    }

    #[tokio::test]
    async fn terminating_an_accepted_channel_ends_it_with_its_duration() {
        let callee = UserId::generate();
        let ended_by = UserId::generate();
        let calls = FakeCalls(Arc::new(State::default()));
        calls
            .create(&fanout_call("channel-1", callee))
            .await
            .unwrap();
        calls
            .try_accept("channel-1", callee, timestamp(1_700_000_010))
            .await
            .unwrap();

        let outcome = calls
            .terminate_channel("channel-1", ended_by, timestamp(1_700_000_040))
            .await
            .unwrap();

        assert_eq!(
            outcome,
            TerminateChannelOutcome::Terminated {
                status: CallStatus::Ended,
                accepted_at: Some(timestamp(1_700_000_010)),
                ended_at: timestamp(1_700_000_040),
                duration_seconds: Some(30),
            }
        );
        let stored = calls.find_by_channel_id("channel-1").await.unwrap();
        assert_eq!(stored[0].status, CallStatus::Ended);
        assert_eq!(stored[0].ended_by, Some(ended_by));
    }

    #[tokio::test]
    async fn terminating_a_terminal_or_missing_channel_is_idempotent() {
        let callee = UserId::generate();
        let ended_by = UserId::generate();
        let calls = FakeCalls(Arc::new(State::default()));
        calls
            .create(&fanout_call("channel-1", callee))
            .await
            .unwrap();
        calls
            .try_accept("channel-1", callee, timestamp(1_700_000_010))
            .await
            .unwrap();
        calls
            .terminate_channel("channel-1", ended_by, timestamp(1_700_000_040))
            .await
            .unwrap();

        let terminal = calls
            .terminate_channel("channel-1", ended_by, timestamp(1_700_000_050))
            .await
            .unwrap();
        let missing = calls
            .terminate_channel("missing", ended_by, timestamp(1_700_000_050))
            .await
            .unwrap();

        assert_eq!(
            terminal,
            TerminateChannelOutcome::AlreadyTerminal {
                status: CallStatus::Ended,
                accepted_at: Some(timestamp(1_700_000_010)),
                ended_at: Some(timestamp(1_700_000_040)),
                duration_seconds: Some(30),
            }
        );
        assert_eq!(missing, TerminateChannelOutcome::NotFound);
    }
}
