//! [`StartChatRequest`]: broadcast a customer's first message to candidate
//! vendors for a keyword or store category, before any conversation exists.
//!
//! ## Candidate selection
//!
//! Legacy (`KeywordChatService::select_and_save_top_candidates`) runs its
//! own Typesense search plus a rating/online scoring pass. This rebuild
//! reuses [`kudicall_domain::calls::port::BulkCandidateRanker`] for the
//! keyword path instead of a second implementation of the same idea —
//! that port was built for Phase 14 call routing specifically so every
//! caller shares one eligibility source (see its own doc comment, and
//! [[kudicall-vendor-eligibility-unification]] in project memory: this
//! codebase has shipped two separate production bugs from vendor-
//! eligibility rules drifting apart across features).
//!
//! Category-based requests do **not** go through `BulkCandidateRanker`:
//! that port's `rank_for_category` takes a raw `i32` and is hard-coded to
//! return an empty pool (written before D15's UUID-keyed
//! `store_categories`/`store_category_assignments` existed — see that
//! port's own doc comment). Reusing it would silently produce zero
//! candidates for every category request. Instead,
//! [`kudicall_domain::messaging::ChatRequestRepository::find_category_targets`]
//! queries `store_category_assignments` directly — a real, working
//! candidate source, just with no relevance signal to rank by (so every
//! category-sourced target gets `Decimal::ZERO`, never a fabricated
//! score). Updating `BulkCandidateRanker::rank_for_category` itself to use
//! D15's schema is Phase-14 infra's own file, out of this task's scope —
//! flagged for the PR description.
//!
//! Either path excludes any candidate store the requester is themselves a
//! team member of (legacy's "can't request from yourself", generalized
//! from owner-only to any team affiliation — a store's own staff
//! targeting their own employer is the same conflict this rule exists to
//! prevent).

use std::sync::Arc;

use chrono::Duration;
use kudicall_common::{
    ChatRequestId, ChatRequestMessageId, ChatRequestTargetId, Clock, KeywordId, StoreCategoryId,
    UserId,
};
use kudicall_domain::calls::port::{BulkCandidateRanker, BulkRankingContext};
use kudicall_domain::commerce::StoreTeamMemberRepository;
use kudicall_domain::messaging::{
    ChatRequest, ChatRequestMessage, ChatRequestRepository, ChatRequestTarget,
};
use kudicall_domain::realtime::{RealtimeEvent, RealtimePublisher};
#[cfg(test)]
use kudicall_domain::DomainError;
use rust_decimal::Decimal;

use crate::error::UseCaseError;

/// How many candidate vendors a single request notifies, matching legacy's
/// top-10 cap.
const TARGET_POOL_CAP: u32 = 10;

/// How long a request stays open for a vendor to accept, matching legacy.
const REQUEST_TTL_MINUTES: i64 = 10;

/// Input for starting (or appending to) a chat request.
#[derive(Debug)]
pub struct StartChatRequestCommand {
    /// The customer starting the request.
    pub actor_id: UserId,
    /// The keyword to match, if keyword-based. Exactly one of this and
    /// `category_id` must be set.
    pub keyword_id: Option<KeywordId>,
    /// The store category to match, if category-based.
    pub category_id: Option<StoreCategoryId>,
    /// The first message text.
    pub message_text: String,
}

/// The result of starting a chat request.
#[derive(Debug)]
pub struct StartChatRequestOutcome {
    /// The request — freshly created, or the caller's existing active one.
    pub request: ChatRequest,
    /// Whether this call created a new request (`true`) or appended a
    /// message to an existing one (`false`).
    pub is_new: bool,
}

/// Starts (or appends to) a chat request.
pub struct StartChatRequest {
    requests: Arc<dyn ChatRequestRepository>,
    ranker: Arc<dyn BulkCandidateRanker>,
    team_members: Arc<dyn StoreTeamMemberRepository>,
    realtime: Arc<dyn RealtimePublisher>,
    clock: Arc<dyn Clock>,
}

impl StartChatRequest {
    /// Build the use case.
    pub fn new(
        requests: Arc<dyn ChatRequestRepository>,
        ranker: Arc<dyn BulkCandidateRanker>,
        team_members: Arc<dyn StoreTeamMemberRepository>,
        realtime: Arc<dyn RealtimePublisher>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            requests,
            ranker,
            team_members,
            realtime,
            clock,
        }
    }

    /// # Errors
    /// - [`DomainError::ChatRequestTargetSelectorRequired`]/
    ///   [`DomainError::ChatRequestTargetSelectorConflict`] if `cmd` does
    ///   not carry exactly one of `keyword_id`/`category_id`.
    /// - `DomainError::InvalidMessageBody` if `cmd.message_text` is empty
    ///   or too long.
    pub async fn execute(
        &self,
        cmd: StartChatRequestCommand,
    ) -> Result<StartChatRequestOutcome, UseCaseError> {
        let now = self.clock.now();

        if let Some(existing) = self
            .requests
            .find_active(cmd.actor_id, cmd.keyword_id, cmd.category_id, now)
            .await?
        {
            let message = ChatRequestMessage::new(
                ChatRequestMessageId::generate(),
                existing.id,
                &cmd.message_text,
                now,
            )?;
            self.requests.add_message(&message).await?;
            return Ok(StartChatRequestOutcome {
                request: existing,
                is_new: false,
            });
        }

        let request = ChatRequest::new(
            ChatRequestId::generate(),
            cmd.actor_id,
            cmd.keyword_id,
            cmd.category_id,
            now + Duration::minutes(REQUEST_TTL_MINUTES),
            now,
        )?;

        let candidates: Vec<(kudicall_common::StoreId, Decimal)> =
            if let Some(keyword_id) = cmd.keyword_id {
                let ctx = BulkRankingContext {
                    request_description: cmd.message_text.clone(),
                    caller_latitude: None,
                    caller_longitude: None,
                    requires_escrow: false,
                    pool_cap: TARGET_POOL_CAP,
                };
                self.ranker
                    .rank_for_keyword(keyword_id, &ctx)
                    .await?
                    .into_iter()
                    .map(|c| (c.store_id, c.relevance_score))
                    .collect()
            } else {
                let category_id = cmd
                    .category_id
                    .expect("ChatRequest::new already enforced exactly one selector");
                self.requests
                    .find_category_targets(category_id, cmd.actor_id, TARGET_POOL_CAP)
                    .await?
                    .into_iter()
                    .map(|store_id| (store_id, Decimal::ZERO))
                    .collect()
            };

        let mut targets = Vec::with_capacity(candidates.len());
        for (store_id, score) in candidates {
            let is_own_store = self
                .team_members
                .find(store_id, cmd.actor_id)
                .await?
                .is_some();
            if is_own_store {
                continue;
            }
            targets.push(ChatRequestTarget::new(
                ChatRequestTargetId::generate(),
                request.id,
                store_id,
                score,
                now,
            ));
        }

        let first_message = ChatRequestMessage::new(
            ChatRequestMessageId::generate(),
            request.id,
            &cmd.message_text,
            now,
        )?;
        self.requests
            .create(&request, &targets, &first_message)
            .await?;

        // Best-effort fanout — a missed notification doesn't invalidate an
        // already-created request, same reasoning as `SendMessage`'s
        // participant fanout.
        for target in &targets {
            let members = match self.team_members.list_by_store(target.store_id).await {
                Ok(members) => members,
                Err(e) => {
                    tracing::warn!("failed to list team members for chat-request fanout: {e}");
                    continue;
                }
            };
            for member in members {
                if let Err(e) = self
                    .realtime
                    .publish(
                        member.user_id,
                        RealtimeEvent::ChatRequestReceived {
                            request_id: request.id,
                            store_id: target.store_id,
                            keyword_id: request.keyword_id,
                            message_text: cmd.message_text.clone(),
                            expires_at: request.expires_at,
                        },
                    )
                    .await
                {
                    tracing::warn!("failed to publish ChatRequestReceived event: {e}");
                }
            }
        }

        Ok(StartChatRequestOutcome {
            request,
            is_new: true,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use chrono::{TimeZone, Utc};
    use kudicall_common::{StoreId, TestClock};
    use kudicall_domain::calls::BulkDispatchCandidate;
    use kudicall_domain::commerce::{StoreTeamMember, TeamRole};
    use rust_decimal::dec;

    use super::*;
    use crate::commerce::testing::{Db as CommerceDb, InMemoryStoreTeamMemberRepository};
    use crate::messaging::testing::{
        FakeChatRequestRepository, FakeRealtimePublisher, SharedStore, Store,
    };

    fn t0() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    struct FakeRanker {
        candidates: Vec<BulkDispatchCandidate>,
    }

    #[async_trait::async_trait]
    impl BulkCandidateRanker for FakeRanker {
        async fn rank_for_keyword(
            &self,
            _keyword_id: KeywordId,
            _ctx: &BulkRankingContext,
        ) -> Result<Vec<BulkDispatchCandidate>, DomainError> {
            Ok(self.candidates.clone())
        }

        async fn rank_for_category(
            &self,
            _category_id: i32,
            _ctx: &BulkRankingContext,
        ) -> Result<Vec<BulkDispatchCandidate>, DomainError> {
            Ok(Vec::new())
        }
    }

    fn candidate(store_id: StoreId, score: Decimal) -> BulkDispatchCandidate {
        BulkDispatchCandidate {
            store_id,
            user_ids: Vec::new(),
            relevance_score: score,
            outcome: None,
            ring_started_at: None,
            ring_ended_at: None,
        }
    }

    fn build(
        candidates: Vec<BulkDispatchCandidate>,
        team_members: Vec<StoreTeamMember>,
    ) -> (StartChatRequest, SharedStore, Arc<FakeRealtimePublisher>) {
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        let commerce_db = Arc::new(Mutex::new(CommerceDb {
            team_members,
            ..Default::default()
        }));
        let realtime = Arc::new(FakeRealtimePublisher::default());
        let uc = StartChatRequest::new(
            Arc::new(FakeChatRequestRepository {
                store: store.clone(),
            }),
            Arc::new(FakeRanker { candidates }),
            Arc::new(InMemoryStoreTeamMemberRepository { db: commerce_db }),
            realtime.clone(),
            Arc::new(TestClock::new(t0())),
        );
        (uc, store, realtime)
    }

    #[tokio::test]
    async fn creates_a_new_request_and_notifies_targeted_team_members() {
        let store_id = StoreId::generate();
        let owner = UserId::generate();
        let staff = UserId::generate();
        let actor = UserId::generate();
        let (uc, store, realtime) = build(
            vec![candidate(store_id, dec!(1.5))],
            vec![
                StoreTeamMember::new(store_id, owner, TeamRole::Owner, t0()),
                StoreTeamMember::new(store_id, staff, TeamRole::Staff, t0()),
            ],
        );

        let outcome = uc
            .execute(StartChatRequestCommand {
                actor_id: actor,
                keyword_id: Some(KeywordId::generate()),
                category_id: None,
                message_text: "Do you have this in blue?".to_string(),
            })
            .await
            .unwrap();

        assert!(outcome.is_new);
        assert_eq!(store.lock().unwrap().chat_requests.len(), 1);
        assert_eq!(store.lock().unwrap().chat_request_targets.len(), 1);
        let published = realtime.published.lock().unwrap();
        assert_eq!(published.len(), 2, "both owner and staff notified");
    }

    #[tokio::test]
    async fn excludes_a_candidate_store_the_requester_is_a_team_member_of() {
        let own_store = StoreId::generate();
        let other_store = StoreId::generate();
        let actor = UserId::generate();
        let (uc, store, _realtime) = build(
            vec![
                candidate(own_store, dec!(2.0)),
                candidate(other_store, dec!(1.0)),
            ],
            vec![StoreTeamMember::new(
                own_store,
                actor,
                TeamRole::Owner,
                t0(),
            )],
        );

        uc.execute(StartChatRequestCommand {
            actor_id: actor,
            keyword_id: Some(KeywordId::generate()),
            category_id: None,
            message_text: "hello".to_string(),
        })
        .await
        .unwrap();

        let targets = &store.lock().unwrap().chat_request_targets;
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].store_id, other_store);
    }

    #[tokio::test]
    async fn a_second_post_to_the_same_keyword_appends_a_message_instead_of_creating_a_request() {
        let store_id = StoreId::generate();
        let actor = UserId::generate();
        let keyword_id = KeywordId::generate();
        let (uc, store, realtime) = build(
            vec![candidate(store_id, dec!(1.0))],
            vec![StoreTeamMember::new(
                store_id,
                UserId::generate(),
                TeamRole::Owner,
                t0(),
            )],
        );

        let first = uc
            .execute(StartChatRequestCommand {
                actor_id: actor,
                keyword_id: Some(keyword_id),
                category_id: None,
                message_text: "first".to_string(),
            })
            .await
            .unwrap();
        assert!(first.is_new);

        let second = uc
            .execute(StartChatRequestCommand {
                actor_id: actor,
                keyword_id: Some(keyword_id),
                category_id: None,
                message_text: "second".to_string(),
            })
            .await
            .unwrap();
        assert!(!second.is_new);
        assert_eq!(second.request.id, first.request.id);

        assert_eq!(store.lock().unwrap().chat_requests.len(), 1);
        assert_eq!(store.lock().unwrap().chat_request_messages.len(), 2);
        // No second notification round for an appended message.
        assert_eq!(realtime.published.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn rejects_neither_selector() {
        let (uc, _store, _realtime) = build(vec![], vec![]);
        let err = uc
            .execute(StartChatRequestCommand {
                actor_id: UserId::generate(),
                keyword_id: None,
                category_id: None,
                message_text: "hi".to_string(),
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::ChatRequestTargetSelectorRequired)
        ));
    }
}
