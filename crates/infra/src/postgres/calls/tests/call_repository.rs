use chrono::{DateTime, Utc};
use kudicall_common::{CallId, StoreId, UserId};
use kudicall_domain::calls::port::{
    AcceptAttemptOutcome, CallRepository, DeclineAttemptOutcome, QuestionnaireUpdateOutcome,
    TerminateChannelOutcome,
};
use kudicall_domain::calls::{
    BulkDispatchCandidate, BulkDispatchOutcome, BulkDispatchState, BulkTarget, Call,
    CallIntentType, CallStatus, CallType, DispatchKind, FrequencyType, LocationType, Questionnaire,
    UrgencyLevel,
};
use kudicall_domain::error::DomainError;
use rust_decimal::dec;
use sqlx::PgPool;

use crate::postgres::calls::PgCallRepository;

fn now() -> DateTime<Utc> {
    DateTime::from_timestamp(1_700_000_000, 0).expect("fixed timestamp is valid")
}

async fn seed_user(pool: &PgPool) -> UserId {
    let id = UserId::generate();
    sqlx::query!(
        "INSERT INTO users (id, phone_number) VALUES ($1, $2)",
        id.as_uuid(),
        format!("+234{:010}", id.as_uuid().as_u128() % 1_000_000_000),
    )
    .execute(pool)
    .await
    .unwrap();
    id
}

async fn seed_store(pool: &PgPool, owner: UserId) -> StoreId {
    let store_id = StoreId::generate();
    sqlx::query!(
        r#"
        INSERT INTO stores (id, owner_user_id, name, store_type, status, created_at, updated_at)
        VALUES ($1, $2, 'store', 'product', 'active', now(), now())
        "#,
        store_id.as_uuid(),
        owner.as_uuid(),
    )
    .execute(pool)
    .await
    .unwrap();
    store_id
}

fn direct_call(caller_id: UserId, callee_user_id: UserId, channel_id: &str) -> Call {
    Call::new(
        CallId::generate(),
        caller_id,
        DispatchKind::Direct { callee_user_id },
        CallType::Audio,
        channel_id.to_string(),
        now(),
    )
}

fn fanout_call(
    caller_id: UserId,
    store_id: StoreId,
    callee_user_id: UserId,
    channel_id: &str,
) -> Call {
    Call::new(
        CallId::generate(),
        caller_id,
        DispatchKind::StoreFanout {
            store_id,
            callee_user_id,
        },
        CallType::Audio,
        channel_id.to_string(),
        now(),
    )
}

fn bulk_call(caller_id: UserId, channel_id: &str) -> Call {
    Call::new(
        CallId::generate(),
        caller_id,
        DispatchKind::Bulk {
            target: BulkTarget::Category(41),
            state: BulkDispatchState {
                queue: vec![BulkDispatchCandidate {
                    store_id: StoreId::generate(),
                    user_ids: vec![UserId::generate()],
                    relevance_score: dec!(0.5),
                    outcome: None,
                    ring_started_at: None,
                    ring_ended_at: None,
                }],
                current_attempt_index: 0,
            },
        },
        CallType::Audio,
        channel_id.to_string(),
        now(),
    )
}

fn questionnaire() -> Questionnaire {
    Questionnaire {
        intent_type: CallIntentType::ReadyToBuy,
        request_description: "need this delivered today".to_string(),
        urgency_level: UrgencyLevel::VeryUrgent,
        is_one_time: true,
        location_type: Some(LocationType::Home),
        frequency_type: FrequencyType::Once,
        images: vec!["https://example.test/a.jpg".to_string()],
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn direct_call_round_trips_through_create_and_find(pool: PgPool) {
    let caller = seed_user(&pool).await;
    let callee = seed_user(&pool).await;
    let call = direct_call(caller, callee, "channel-direct-1");
    let repo = PgCallRepository::new(pool);

    repo.create(&call).await.unwrap();

    let found = repo.find_by_id(call.id).await.unwrap().unwrap();
    assert_eq!(found, call);

    let by_channel = repo.find_by_channel_id(&call.channel_id).await.unwrap();
    assert_eq!(by_channel, vec![call]);

    assert!(repo.find_by_id(CallId::generate()).await.unwrap().is_none());
}

#[sqlx::test(migrations = "../../migrations")]
async fn create_batch_inserts_every_fanout_row_atomically(pool: PgPool) {
    let caller = seed_user(&pool).await;
    let owner = seed_user(&pool).await;
    let store = seed_store(&pool, owner).await;
    let member_a = seed_user(&pool).await;
    let member_b = seed_user(&pool).await;
    let call_sessions = vec![
        fanout_call(caller, store, member_a, "channel-fanout-1"),
        fanout_call(caller, store, member_b, "channel-fanout-1"),
    ];
    let repo = PgCallRepository::new(pool);

    repo.create_batch(&call_sessions).await.unwrap();

    let mut found = repo.find_by_channel_id("channel-fanout-1").await.unwrap();
    found.sort_by_key(|call| call.id);
    let mut expected = call_sessions;
    expected.sort_by_key(|call| call.id);
    assert_eq!(found, expected);
}

#[sqlx::test(migrations = "../../migrations")]
async fn create_batch_of_empty_slice_is_a_no_op(pool: PgPool) {
    let repo = PgCallRepository::new(pool);
    repo.create_batch(&[]).await.unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn create_batch_is_all_or_nothing_on_failure(pool: PgPool) {
    let caller = seed_user(&pool).await;
    let owner = seed_user(&pool).await;
    let store = seed_store(&pool, owner).await;
    let member_a = seed_user(&pool).await;
    let mut second = fanout_call(caller, store, member_a, "channel-fanout-fail");
    let first = fanout_call(caller, store, member_a, "channel-fanout-fail");
    second.id = first.id; // duplicate primary key forces the second insert to fail
    let call_sessions = vec![first.clone(), second];
    let repo = PgCallRepository::new(pool);

    assert!(repo.create_batch(&call_sessions).await.is_err());

    let found = repo
        .find_by_channel_id("channel-fanout-fail")
        .await
        .unwrap();
    assert!(
        found.is_empty(),
        "a failed batch must leave no partial rows"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn resolve_channel_id_accepts_either_a_call_id_or_a_channel_id(pool: PgPool) {
    let caller = seed_user(&pool).await;
    let callee = seed_user(&pool).await;
    let call = direct_call(caller, callee, "channel-resolve-1");
    let repo = PgCallRepository::new(pool);
    repo.create(&call).await.unwrap();

    assert_eq!(
        repo.resolve_channel_id(&call.id.as_uuid().to_string())
            .await
            .unwrap(),
        Some("channel-resolve-1".to_string())
    );
    assert_eq!(
        repo.resolve_channel_id("channel-resolve-1").await.unwrap(),
        Some("channel-resolve-1".to_string())
    );
    assert_eq!(
        repo.resolve_channel_id("channel-does-not-exist")
            .await
            .unwrap(),
        None
    );
    assert_eq!(
        repo.resolve_channel_id(&CallId::generate().as_uuid().to_string())
            .await
            .unwrap(),
        None
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn try_accept_is_not_found_for_a_stranger_to_the_channel(pool: PgPool) {
    let caller = seed_user(&pool).await;
    let callee = seed_user(&pool).await;
    let stranger = seed_user(&pool).await;
    let call = direct_call(caller, callee, "channel-accept-stranger");
    let repo = PgCallRepository::new(pool);
    repo.create(&call).await.unwrap();

    let outcome = repo
        .try_accept("channel-accept-stranger", stranger, now())
        .await
        .unwrap();
    assert_eq!(outcome, AcceptAttemptOutcome::NotFound);
}

#[sqlx::test(migrations = "../../migrations")]
async fn try_accept_on_a_fanout_channel_wins_for_one_and_dismisses_the_rest(pool: PgPool) {
    let caller = seed_user(&pool).await;
    let owner = seed_user(&pool).await;
    let store = seed_store(&pool, owner).await;
    let member_a = seed_user(&pool).await;
    let member_b = seed_user(&pool).await;
    let member_c = seed_user(&pool).await;
    let call_sessions = vec![
        fanout_call(caller, store, member_a, "channel-accept-race"),
        fanout_call(caller, store, member_b, "channel-accept-race"),
        fanout_call(caller, store, member_c, "channel-accept-race"),
    ];
    let repo = PgCallRepository::new(pool);
    repo.create_batch(&call_sessions).await.unwrap();

    let winner_outcome = repo
        .try_accept("channel-accept-race", member_a, now())
        .await
        .unwrap();
    let AcceptAttemptOutcome::Won { call: won } = winner_outcome else {
        panic!("expected Won, got {winner_outcome:?}");
    };
    assert_eq!(won.status, CallStatus::Accepted);
    assert_eq!(won.accepted_at, Some(now()));

    let idempotent = repo
        .try_accept("channel-accept-race", member_a, now())
        .await
        .unwrap();
    assert!(matches!(
        idempotent,
        AcceptAttemptOutcome::AlreadyAcceptedBySelf { .. }
    ));

    // The winner's accept and its sibling-dismissal commit atomically in one
    // transaction, so a caller arriving after that commit always finds its
    // own row already `Missed` — this reports `Terminal`, not `LostRace`.
    // `LostRace` exists for the (unreachable, by this same atomicity)
    // defensive case where a sibling shows `Accepted` while this row is
    // still `Ringing`; see `try_accept`'s doc comment.
    let loser_outcome = repo
        .try_accept("channel-accept-race", member_b, now())
        .await
        .unwrap();
    assert!(matches!(
        loser_outcome,
        AcceptAttemptOutcome::Terminal { ref call } if call.status == CallStatus::Missed
    ));

    let siblings = repo
        .find_by_channel_id("channel-accept-race")
        .await
        .unwrap();
    let member_c_row = siblings
        .iter()
        .find(|call| call.dispatch_callee() == Some(member_c))
        .unwrap();
    assert_eq!(member_c_row.status, CallStatus::Missed);
}

#[sqlx::test(migrations = "../../migrations")]
async fn try_decline_on_a_direct_call_reports_all_declined(pool: PgPool) {
    let caller = seed_user(&pool).await;
    let callee = seed_user(&pool).await;
    let call = direct_call(caller, callee, "channel-decline-direct");
    let repo = PgCallRepository::new(pool);
    repo.create(&call).await.unwrap();

    let outcome = repo
        .try_decline(
            "channel-decline-direct",
            callee,
            Some("busy".to_string()),
            None,
            now(),
        )
        .await
        .unwrap();
    assert_eq!(
        outcome,
        DeclineAttemptOutcome::Declined { all_declined: true }
    );

    let after_terminal = repo
        .try_decline("channel-decline-direct", callee, None, None, now())
        .await
        .unwrap();
    assert!(matches!(
        after_terminal,
        DeclineAttemptOutcome::Terminal { .. }
    ));
}

#[sqlx::test(migrations = "../../migrations")]
async fn try_decline_on_a_fanout_channel_is_not_all_declined_until_the_last_one(pool: PgPool) {
    let caller = seed_user(&pool).await;
    let owner = seed_user(&pool).await;
    let store = seed_store(&pool, owner).await;
    let member_a = seed_user(&pool).await;
    let member_b = seed_user(&pool).await;
    let call_sessions = vec![
        fanout_call(caller, store, member_a, "channel-decline-fanout"),
        fanout_call(caller, store, member_b, "channel-decline-fanout"),
    ];
    let repo = PgCallRepository::new(pool);
    repo.create_batch(&call_sessions).await.unwrap();

    let first = repo
        .try_decline("channel-decline-fanout", member_a, None, None, now())
        .await
        .unwrap();
    assert_eq!(
        first,
        DeclineAttemptOutcome::Declined {
            all_declined: false
        }
    );

    let second = repo
        .try_decline("channel-decline-fanout", member_b, None, None, now())
        .await
        .unwrap();
    assert_eq!(
        second,
        DeclineAttemptOutcome::Declined { all_declined: true }
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn try_decline_after_a_sibling_accepted_loses_the_race(pool: PgPool) {
    let caller = seed_user(&pool).await;
    let owner = seed_user(&pool).await;
    let store = seed_store(&pool, owner).await;
    let member_a = seed_user(&pool).await;
    let member_b = seed_user(&pool).await;
    let call_sessions = vec![
        fanout_call(caller, store, member_a, "channel-decline-race"),
        fanout_call(caller, store, member_b, "channel-decline-race"),
    ];
    let repo = PgCallRepository::new(pool);
    repo.create_batch(&call_sessions).await.unwrap();
    repo.try_accept("channel-decline-race", member_a, now())
        .await
        .unwrap();

    let outcome = repo
        .try_decline("channel-decline-race", member_b, None, None, now())
        .await
        .unwrap();
    assert!(matches!(outcome, DeclineAttemptOutcome::Terminal { .. }));
}

#[sqlx::test(migrations = "../../migrations")]
async fn terminate_channel_while_still_ringing_misses_the_call(pool: PgPool) {
    let caller = seed_user(&pool).await;
    let callee = seed_user(&pool).await;
    let call = direct_call(caller, callee, "channel-terminate-ringing");
    let repo = PgCallRepository::new(pool);
    repo.create(&call).await.unwrap();

    let outcome = repo
        .terminate_channel("channel-terminate-ringing", caller, now())
        .await
        .unwrap();
    assert_eq!(
        outcome,
        TerminateChannelOutcome::Terminated {
            status: CallStatus::Missed,
            accepted_at: None,
            ended_at: now(),
            duration_seconds: None,
        }
    );

    let again = repo
        .terminate_channel("channel-terminate-ringing", caller, now())
        .await
        .unwrap();
    assert!(matches!(
        again,
        TerminateChannelOutcome::AlreadyTerminal {
            status: CallStatus::Missed,
            ..
        }
    ));
}

#[sqlx::test(migrations = "../../migrations")]
async fn terminate_channel_after_accept_derives_duration(pool: PgPool) {
    let caller = seed_user(&pool).await;
    let callee = seed_user(&pool).await;
    let call = direct_call(caller, callee, "channel-terminate-accepted");
    let repo = PgCallRepository::new(pool);
    repo.create(&call).await.unwrap();
    repo.try_accept("channel-terminate-accepted", callee, now())
        .await
        .unwrap();

    let ended_at = now() + chrono::Duration::seconds(42);
    let outcome = repo
        .terminate_channel("channel-terminate-accepted", callee, ended_at)
        .await
        .unwrap();
    assert_eq!(
        outcome,
        TerminateChannelOutcome::Terminated {
            status: CallStatus::Ended,
            accepted_at: Some(now()),
            ended_at,
            duration_seconds: Some(42),
        }
    );

    let stored = repo.find_by_id(call.id).await.unwrap().unwrap();
    assert_eq!(stored.status, CallStatus::Ended);
    assert_eq!(stored.duration_seconds, Some(42));
}

#[sqlx::test(migrations = "../../migrations")]
async fn terminate_channel_on_an_unknown_channel_is_not_found(pool: PgPool) {
    let repo = PgCallRepository::new(pool);
    let caller = UserId::generate();
    let outcome = repo
        .terminate_channel("channel-does-not-exist", caller, now())
        .await
        .unwrap();
    assert_eq!(outcome, TerminateChannelOutcome::NotFound);
}

#[sqlx::test(migrations = "../../migrations")]
async fn save_bulk_dispatch_state_round_trips_without_losing_the_ranking_decimal(pool: PgPool) {
    let caller = seed_user(&pool).await;
    let call = bulk_call(caller, "channel-bulk-1");
    let repo = PgCallRepository::new(pool);
    repo.create(&call).await.unwrap();

    let mut state = match &call.dispatch {
        DispatchKind::Bulk { state, .. } => state.clone(),
        _ => unreachable!(),
    };
    state.mark_current_ringing(now());
    state.record_outcome(BulkDispatchOutcome::Declined, now());

    repo.save_bulk_dispatch_state(call.id, &state)
        .await
        .unwrap();

    let found = repo.find_by_id(call.id).await.unwrap().unwrap();
    match found.dispatch {
        DispatchKind::Bulk { state: stored, .. } => {
            assert_eq!(stored.current_attempt_index, 1);
            assert_eq!(
                stored.queue[0].relevance_score,
                dec!(0.5),
                "the ranking decimal must survive the round trip exactly"
            );
        }
        other => panic!("expected Bulk dispatch, got {other:?}"),
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn save_bulk_dispatch_state_on_a_missing_call_is_not_found(pool: PgPool) {
    let repo = PgCallRepository::new(pool);
    let state = BulkDispatchState {
        queue: Vec::new(),
        current_attempt_index: 0,
    };
    let result = repo
        .save_bulk_dispatch_state(CallId::generate(), &state)
        .await;
    assert!(matches!(result, Err(DomainError::CallNotFound)));
}

#[sqlx::test(migrations = "../../migrations")]
async fn save_questionnaire_updates_every_fanout_sibling(pool: PgPool) {
    let caller = seed_user(&pool).await;
    let owner = seed_user(&pool).await;
    let store = seed_store(&pool, owner).await;
    let member_a = seed_user(&pool).await;
    let member_b = seed_user(&pool).await;
    let call_sessions = vec![
        fanout_call(caller, store, member_a, "channel-questionnaire"),
        fanout_call(caller, store, member_b, "channel-questionnaire"),
    ];
    let repo = PgCallRepository::new(pool);
    repo.create_batch(&call_sessions).await.unwrap();

    let form = questionnaire();
    repo.update_questionnaire("channel-questionnaire", caller, &form)
        .await
        .unwrap();

    let siblings = repo
        .find_by_channel_id("channel-questionnaire")
        .await
        .unwrap();
    assert_eq!(siblings.len(), 2);
    for sibling in siblings {
        assert_eq!(sibling.questionnaire, Some(form.clone()));
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn save_questionnaire_on_an_unknown_channel_is_not_found(pool: PgPool) {
    let repo = PgCallRepository::new(pool);
    let result = repo
        .update_questionnaire(
            "channel-does-not-exist",
            UserId::generate(),
            &questionnaire(),
        )
        .await;
    assert!(matches!(
        result,
        Ok(kudicall_domain::calls::port::QuestionnaireUpdateOutcome::NotFound)
    ));
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_direct_call_carrying_a_questionnaire_is_a_storage_error(pool: PgPool) {
    // The table's own CHECK constraints validate the dispatch columns'
    // internal shape and the questionnaire columns' internal shape
    // independently — neither knows that a `Direct` call must carry no
    // questionnaire at all, so this row passes every constraint in the
    // migration but must still be rejected by `hydrate_call`'s
    // cross-column rule on read.
    let caller = seed_user(&pool).await;
    let callee = seed_user(&pool).await;
    let call = direct_call(caller, callee, "channel-corrupt-1");
    let repo = PgCallRepository::new(pool.clone());
    repo.create(&call).await.unwrap();

    sqlx::query!(
        r#"
        UPDATE call_sessions SET
            intent_type = 'ready_to_buy', request_description = 'x', urgency_level = 'not_urgent',
            is_one_time = true, frequency_type = 'once', request_images = '{}'
        WHERE id = $1
        "#,
        call.id.as_uuid(),
    )
    .execute(&pool)
    .await
    .unwrap();

    let result = repo.find_by_id(call.id).await;
    assert!(matches!(result, Err(DomainError::Storage(_))));
}

#[sqlx::test(migrations = "../../migrations")]
async fn list_history_for_user_is_participant_scoped_ordered_and_bounded(pool: PgPool) {
    let user = seed_user(&pool).await;
    let other = seed_user(&pool).await;
    let stranger = seed_user(&pool).await;
    let repo = PgCallRepository::new(pool.clone());

    let as_caller = direct_call(user, other, "channel-history-1");
    let as_callee = direct_call(other, user, "channel-history-2");
    let not_a_participant = direct_call(other, stranger, "channel-history-3");

    // `create` alone does not let us control `created_at` through the port,
    // so seed then backdate with raw SQL to make ordering assertions
    // deterministic.
    for (call, offset) in [(&as_caller, 0), (&as_callee, 1), (&not_a_participant, 2)] {
        repo.create(call).await.unwrap();
        sqlx::query!(
            "UPDATE call_sessions SET created_at = $2 WHERE id = $1",
            call.id.as_uuid(),
            now() + chrono::Duration::seconds(offset),
        )
        .execute(&pool)
        .await
        .unwrap();
    }

    let history = repo.list_history_for_user(user, 10).await.unwrap();
    assert_eq!(history.len(), 2, "the stranger's call must not appear");
    assert_eq!(history[0].id, as_callee.id, "newest first");
    assert_eq!(history[1].id, as_caller.id);

    let bounded = repo.list_history_for_user(user, 1).await.unwrap();
    assert_eq!(bounded.len(), 1);
    assert_eq!(bounded[0].id, as_callee.id);
}

#[sqlx::test(migrations = "../../migrations")]
async fn questionnaire_guards_actor_and_dispatch_without_writes(pool: PgPool) {
    let caller = seed_user(&pool).await;
    let callee = seed_user(&pool).await;
    let repo = PgCallRepository::new(pool);
    repo.create(&direct_call(caller, callee, "direct-form"))
        .await
        .unwrap();
    assert_eq!(
        repo.update_questionnaire("direct-form", callee, &questionnaire())
            .await
            .unwrap(),
        QuestionnaireUpdateOutcome::NotCaller
    );
    assert_eq!(
        repo.update_questionnaire("direct-form", caller, &questionnaire())
            .await
            .unwrap(),
        QuestionnaireUpdateOutcome::UnsupportedDispatch
    );
    assert_eq!(
        repo.find_by_channel_id("direct-form").await.unwrap()[0].questionnaire,
        None
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn questionnaire_state_validation_waits_for_channel_lock(pool: PgPool) {
    let caller = seed_user(&pool).await;
    let callee = seed_user(&pool).await;
    let store = seed_store(&pool, caller).await;
    let repo = PgCallRepository::new(pool.clone());
    repo.create(&fanout_call(caller, store, callee, "locked-form"))
        .await
        .unwrap();
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM call_sessions WHERE channel_id = $1 ORDER BY id FOR UPDATE")
        .bind("locked-form")
        .fetch_all(&mut *tx)
        .await
        .unwrap();
    let updater = tokio::spawn(async move {
        repo.update_questionnaire("locked-form", caller, &questionnaire())
            .await
    });
    sqlx::query("UPDATE call_sessions SET status = 'missed', ended_at = $2 WHERE channel_id = $1")
        .bind("locked-form")
        .bind(now())
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(
        updater.await.unwrap().unwrap(),
        QuestionnaireUpdateOutcome::Terminal {
            status: CallStatus::Missed
        }
    );
    let calls = PgCallRepository::new(pool)
        .find_by_channel_id("locked-form")
        .await
        .unwrap();
    assert_eq!(calls[0].questionnaire, None);
}

#[sqlx::test(migrations = "../../migrations")]
async fn accepted_store_questionnaire_returns_only_winner(pool: PgPool) {
    let caller = seed_user(&pool).await;
    let winner = seed_user(&pool).await;
    let loser = seed_user(&pool).await;
    let store = seed_store(&pool, caller).await;
    let repo = PgCallRepository::new(pool);
    repo.create_batch(&[
        fanout_call(caller, store, winner, "accepted-form"),
        fanout_call(caller, store, loser, "accepted-form"),
    ])
    .await
    .unwrap();
    repo.try_accept("accepted-form", winner, now())
        .await
        .unwrap();
    assert_eq!(
        repo.update_questionnaire("accepted-form", caller, &questionnaire())
            .await
            .unwrap(),
        QuestionnaireUpdateOutcome::Updated {
            recipient_user_ids: vec![winner]
        }
    );
    assert!(repo
        .find_by_channel_id("accepted-form")
        .await
        .unwrap()
        .iter()
        .all(|call| call.questionnaire == Some(questionnaire())));
}
