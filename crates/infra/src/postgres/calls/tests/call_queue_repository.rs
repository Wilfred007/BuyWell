use chrono::{DateTime, Duration, Utc};
use kudicall_common::{StoreId, UserId};
use kudicall_domain::calls::port::{
    AddToQueueOutcome, AddToQueueRequest, BeginQueueConnectionOutcome, CallQueueRepository,
    CancelQueuedCallOutcome, MarkQueueConnectedOutcome, StoreCallSettingsProvider,
};
use kudicall_domain::calls::{
    CallIntentType, CallQueueRequest, CallQueueStatus, FrequencyType, LocationType, UrgencyLevel,
};
use sqlx::PgPool;
use uuid::Uuid;

use super::PgCallQueueRepository;
use crate::postgres::calls::PgStoreCallSettingsProvider;

fn now() -> DateTime<Utc> {
    DateTime::from_timestamp(1_700_000_000, 0).expect("fixed timestamp is valid")
}

fn queue_request() -> CallQueueRequest {
    CallQueueRequest {
        intent_type: CallIntentType::ReadyToBuy,
        request_description: "need this delivered today".to_string(),
        urgency_level: UrgencyLevel::VeryUrgent,
        is_one_time: true,
        location_type: Some(LocationType::Home),
        frequency_type: FrequencyType::Once,
    }
}

async fn seed_user(pool: &PgPool) -> UserId {
    let id = UserId::generate();
    sqlx::query("INSERT INTO users (id, phone_number) VALUES ($1, $2)")
        .bind(id.as_uuid())
        .bind(format!(
            "+234{:010}",
            id.as_uuid().as_u128() % 10_000_000_000
        ))
        .execute(pool)
        .await
        .unwrap();
    id
}

async fn seed_store(pool: &PgPool, owner: UserId) -> StoreId {
    let id = StoreId::generate();
    sqlx::query(
        r#"
        INSERT INTO stores (id, owner_user_id, name, store_type, status, created_at, updated_at)
        VALUES ($1, $2, 'Queue test store', 'product', 'active', now(), now())
        "#,
    )
    .bind(id.as_uuid())
    .bind(owner.as_uuid())
    .execute(pool)
    .await
    .unwrap();
    id
}

async fn seed_call_settings(
    pool: &PgPool,
    owner: UserId,
    call_waiting_enabled: bool,
    queue_enabled: bool,
    max_queue_size: i32,
    queue_timeout_seconds: i32,
) {
    sqlx::query(
        r#"
        INSERT INTO store_call_settings (
            id, user_id, call_waiting_enabled, queue_enabled, max_queue_size, queue_timeout_seconds
        ) VALUES ($1, $2, $3, $4, $5, $6)
        "#,
    )
    .bind(Uuid::new_v4())
    .bind(owner.as_uuid())
    .bind(call_waiting_enabled)
    .bind(queue_enabled)
    .bind(max_queue_size)
    .bind(queue_timeout_seconds)
    .execute(pool)
    .await
    .unwrap();
}

async fn seed_ringing_call(pool: &PgPool, caller: UserId, callee: UserId, channel_id: &str) {
    sqlx::query(
        r#"
        INSERT INTO call_sessions (
            id, caller_id, dispatch_kind, callee_user_id, call_type, channel_id, status, created_at
        ) VALUES ($1, $2, 'direct', $3, 'audio', $4, 'ringing', now())
        "#,
    )
    .bind(Uuid::new_v4())
    .bind(caller.as_uuid())
    .bind(callee.as_uuid())
    .bind(channel_id)
    .execute(pool)
    .await
    .unwrap();
}

fn add_request(
    store_id: StoreId,
    caller_id: UserId,
    max_queue_size: u32,
    timeout: Duration,
    now: DateTime<Utc>,
) -> AddToQueueRequest {
    AddToQueueRequest {
        store_id,
        caller_id,
        request: queue_request(),
        max_queue_size,
        expires_at: now + timeout,
        now,
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn empty_recipient_set_is_not_busy(pool: PgPool) {
    let repository = PgCallQueueRepository::new(pool);

    assert!(!repository.are_all_recipients_busy(&[]).await.unwrap());
}

#[sqlx::test(migrations = "../../migrations")]
async fn recipients_are_busy_only_when_every_one_has_an_active_call(pool: PgPool) {
    let caller = seed_user(&pool).await;
    let recipient_a = seed_user(&pool).await;
    let recipient_b = seed_user(&pool).await;
    seed_ringing_call(&pool, caller, recipient_a, "chan-a").await;
    let repository = PgCallQueueRepository::new(pool.clone());

    assert!(
        !repository
            .are_all_recipients_busy(&[recipient_a, recipient_b])
            .await
            .unwrap(),
        "recipient_b has no active call"
    );

    seed_ringing_call(&pool, caller, recipient_b, "chan-b").await;
    assert!(repository
        .are_all_recipients_busy(&[recipient_a, recipient_b])
        .await
        .unwrap());
}

#[sqlx::test(migrations = "../../migrations")]
async fn add_to_queue_assigns_contiguous_positions_and_enforces_capacity(pool: PgPool) {
    let owner = seed_user(&pool).await;
    let store = seed_store(&pool, owner).await;
    let caller_one = seed_user(&pool).await;
    let caller_two = seed_user(&pool).await;
    let repository = PgCallQueueRepository::new(pool);
    let t0 = now();

    let outcome_one = repository
        .add_to_queue(&add_request(
            store,
            caller_one,
            1,
            Duration::seconds(60),
            t0,
        ))
        .await
        .unwrap();
    let AddToQueueOutcome::Added { entry } = outcome_one else {
        panic!("first caller should be added");
    };
    assert_eq!(entry.position.get(), 1);
    assert_eq!(entry.status, CallQueueStatus::Queued);

    let outcome_two = repository
        .add_to_queue(&add_request(
            store,
            caller_two,
            1,
            Duration::seconds(60),
            t0,
        ))
        .await
        .unwrap();
    assert_eq!(outcome_two, AddToQueueOutcome::Full);
}

#[sqlx::test(migrations = "../../migrations")]
async fn concurrent_enqueues_at_capacity_admit_exactly_one_caller(pool: PgPool) {
    let owner = seed_user(&pool).await;
    let store = seed_store(&pool, owner).await;
    let caller_one = seed_user(&pool).await;
    let caller_two = seed_user(&pool).await;
    let repo_one = PgCallQueueRepository::new(pool.clone());
    let repo_two = PgCallQueueRepository::new(pool);
    let t0 = now();
    let request_one = add_request(store, caller_one, 1, Duration::seconds(60), t0);
    let request_two = add_request(store, caller_two, 1, Duration::seconds(60), t0);

    let (outcome_one, outcome_two) = tokio::join!(
        repo_one.add_to_queue(&request_one),
        repo_two.add_to_queue(&request_two),
    );
    let outcome_one = outcome_one.unwrap();
    let outcome_two = outcome_two.unwrap();

    let added_count = [&outcome_one, &outcome_two]
        .iter()
        .filter(|outcome| matches!(outcome, AddToQueueOutcome::Added { .. }))
        .count();
    let full_count = [&outcome_one, &outcome_two]
        .iter()
        .filter(|outcome| matches!(outcome, AddToQueueOutcome::Full))
        .count();
    assert_eq!(added_count, 1, "store lock must admit exactly one caller");
    assert_eq!(full_count, 1);
}

#[sqlx::test(migrations = "../../migrations")]
async fn enqueue_expires_due_entries_and_reindexes_before_admitting_a_new_caller(pool: PgPool) {
    let owner = seed_user(&pool).await;
    let store = seed_store(&pool, owner).await;
    let caller_one = seed_user(&pool).await;
    let caller_two = seed_user(&pool).await;
    let caller_three = seed_user(&pool).await;
    let repository = PgCallQueueRepository::new(pool.clone());
    let t0 = now();

    // caller_one expires almost immediately; caller_two outlives it.
    let AddToQueueOutcome::Added { entry: entry_one } = repository
        .add_to_queue(&add_request(
            store,
            caller_one,
            10,
            Duration::seconds(1),
            t0,
        ))
        .await
        .unwrap()
    else {
        panic!("caller_one should be added");
    };
    let AddToQueueOutcome::Added { entry: entry_two } = repository
        .add_to_queue(&add_request(
            store,
            caller_two,
            10,
            Duration::seconds(600),
            t0,
        ))
        .await
        .unwrap()
    else {
        panic!("caller_two should be added");
    };
    assert_eq!(entry_one.position.get(), 1);
    assert_eq!(entry_two.position.get(), 2);

    // Past caller_one's deadline: enqueueing caller_three must first expire
    // caller_one and reindex, so caller_two moves to position 1 and
    // caller_three lands at 2, not 3.
    let past_deadline = t0 + Duration::seconds(5);
    let AddToQueueOutcome::Added { entry: entry_three } = repository
        .add_to_queue(&add_request(
            store,
            caller_three,
            10,
            Duration::seconds(600),
            past_deadline,
        ))
        .await
        .unwrap()
    else {
        panic!("caller_three should be added");
    };
    assert_eq!(entry_three.position.get(), 2);

    let position_two = repository
        .get_queue_position(entry_two.id)
        .await
        .unwrap()
        .expect("caller_two is still queued");
    assert_eq!(position_two.position.get(), 1);
    assert_eq!(position_two.total_in_queue.get(), 2);
    assert!(repository
        .get_queue_position(entry_one.id)
        .await
        .unwrap()
        .is_none());
}

#[sqlx::test(migrations = "../../migrations")]
async fn cancel_verifies_ownership_and_reindexes_the_store(pool: PgPool) {
    let owner = seed_user(&pool).await;
    let store = seed_store(&pool, owner).await;
    let callers: Vec<UserId> = {
        let mut ids = Vec::new();
        for _ in 0..3 {
            ids.push(seed_user(&pool).await);
        }
        ids
    };
    let repository = PgCallQueueRepository::new(pool.clone());
    let t0 = now();
    let mut entries = Vec::new();
    for caller in &callers {
        let AddToQueueOutcome::Added { entry } = repository
            .add_to_queue(&add_request(store, *caller, 10, Duration::seconds(600), t0))
            .await
            .unwrap()
        else {
            panic!("every caller should be added within capacity");
        };
        entries.push(entry);
    }

    // Cancelling as a different caller must not leak or mutate the entry.
    let wrong_caller = seed_user(&pool).await;
    let outcome = repository
        .cancel_queued_call(entries[1].id, wrong_caller, t0)
        .await
        .unwrap();
    assert_eq!(outcome, CancelQueuedCallOutcome::NotAuthorized);

    let outcome = repository
        .cancel_queued_call(entries[1].id, callers[1], t0)
        .await
        .unwrap();
    let CancelQueuedCallOutcome::Cancelled { entry } = outcome else {
        panic!("the owning caller should be able to cancel");
    };
    assert_eq!(entry.status, CallQueueStatus::Cancelled);

    let remaining_first = repository
        .get_queue_position(entries[0].id)
        .await
        .unwrap()
        .expect("first caller is still queued");
    assert_eq!(remaining_first.position.get(), 1);
    let remaining_third = repository
        .get_queue_position(entries[2].id)
        .await
        .unwrap()
        .expect("third caller is still queued");
    assert_eq!(remaining_third.position.get(), 2);
    assert_eq!(remaining_third.total_in_queue.get(), 2);

    // A second cancel of the same entry is a resolved, not a repeat, action.
    let outcome = repository
        .cancel_queued_call(entries[1].id, callers[1], t0)
        .await
        .unwrap();
    assert_eq!(
        outcome,
        CancelQueuedCallOutcome::AlreadyResolved {
            status: CallQueueStatus::Cancelled,
        }
    );

    let outcome = repository
        .cancel_queued_call(Uuid::new_v4(), callers[1], t0)
        .await
        .unwrap();
    assert_eq!(outcome, CancelQueuedCallOutcome::NotFound);
}

#[sqlx::test(migrations = "../../migrations")]
async fn connect_and_complete_use_guarded_updates(pool: PgPool) {
    let owner = seed_user(&pool).await;
    let store = seed_store(&pool, owner).await;
    let caller = seed_user(&pool).await;
    let callee = seed_user(&pool).await;
    let repository = PgCallQueueRepository::new(pool);
    let t0 = now();
    let AddToQueueOutcome::Added { entry } = repository
        .add_to_queue(&add_request(store, caller, 10, Duration::seconds(600), t0))
        .await
        .unwrap()
    else {
        panic!("caller should be added");
    };

    let next = repository
        .get_next_queued_call(store, t0)
        .await
        .unwrap()
        .expect("one entry is queued");
    assert_eq!(next.id, entry.id);

    let outcome = repository
        .connect_queued_call(entry.id, callee, "channel-1", t0)
        .await
        .unwrap();
    let BeginQueueConnectionOutcome::Connecting { entry: connecting } = outcome else {
        panic!("an unexpired queued entry should begin connecting");
    };
    assert_eq!(connecting.status, CallQueueStatus::Connecting);
    assert_eq!(connecting.callee_id, Some(callee));

    let outcome = repository
        .mark_queued_call_connected(entry.id, t0)
        .await
        .unwrap();
    let MarkQueueConnectedOutcome::Connected { entry: connected } = outcome else {
        panic!("a connecting entry should complete");
    };
    assert_eq!(connected.status, CallQueueStatus::Connected);
    assert_eq!(connected.connected_at, Some(t0));

    // Idempotent re-completion reports the same connected entry.
    let outcome = repository
        .mark_queued_call_connected(entry.id, t0)
        .await
        .unwrap();
    let MarkQueueConnectedOutcome::AlreadyConnected { entry: repeated } = outcome else {
        panic!("completing an already-connected entry should be idempotent");
    };
    assert_eq!(repeated.id, entry.id);

    let outcome = repository
        .connect_queued_call(entry.id, callee, "channel-2", t0)
        .await
        .unwrap();
    assert_eq!(
        outcome,
        BeginQueueConnectionOutcome::AlreadyResolved {
            status: CallQueueStatus::Connected,
        }
    );

    let outcome = repository
        .mark_queued_call_connected(Uuid::new_v4(), t0)
        .await
        .unwrap();
    assert_eq!(outcome, MarkQueueConnectedOutcome::NotFound);
}

#[sqlx::test(migrations = "../../migrations")]
async fn connect_marks_an_overdue_entry_expired_instead_of_connecting_it(pool: PgPool) {
    let owner = seed_user(&pool).await;
    let store = seed_store(&pool, owner).await;
    let caller = seed_user(&pool).await;
    let callee = seed_user(&pool).await;
    let repository = PgCallQueueRepository::new(pool);
    let t0 = now();
    let AddToQueueOutcome::Added { entry } = repository
        .add_to_queue(&add_request(store, caller, 10, Duration::seconds(30), t0))
        .await
        .unwrap()
    else {
        panic!("caller should be added");
    };

    let after_deadline = t0 + Duration::seconds(31);
    let outcome = repository
        .connect_queued_call(entry.id, callee, "channel-1", after_deadline)
        .await
        .unwrap();
    let BeginQueueConnectionOutcome::Expired { entry: expired } = outcome else {
        panic!("connecting past the deadline should expire the entry");
    };
    assert_eq!(expired.status, CallQueueStatus::Expired);
}

#[sqlx::test(migrations = "../../migrations")]
async fn concurrent_connection_attempts_admit_exactly_one_winner(pool: PgPool) {
    let owner = seed_user(&pool).await;
    let store = seed_store(&pool, owner).await;
    let caller = seed_user(&pool).await;
    let callee_one = seed_user(&pool).await;
    let callee_two = seed_user(&pool).await;
    let repo_setup = PgCallQueueRepository::new(pool.clone());
    let t0 = now();
    let AddToQueueOutcome::Added { entry } = repo_setup
        .add_to_queue(&add_request(store, caller, 10, Duration::seconds(600), t0))
        .await
        .unwrap()
    else {
        panic!("caller should be added");
    };

    let repo_one = PgCallQueueRepository::new(pool.clone());
    let repo_two = PgCallQueueRepository::new(pool);
    let (outcome_one, outcome_two) = tokio::join!(
        repo_one.connect_queued_call(entry.id, callee_one, "channel-a", t0),
        repo_two.connect_queued_call(entry.id, callee_two, "channel-b", t0),
    );
    let outcomes = [outcome_one.unwrap(), outcome_two.unwrap()];
    let connecting_count = outcomes
        .iter()
        .filter(|outcome| matches!(outcome, BeginQueueConnectionOutcome::Connecting { .. }))
        .count();
    let resolved_count = outcomes
        .iter()
        .filter(|outcome| {
            matches!(
                outcome,
                BeginQueueConnectionOutcome::AlreadyResolved {
                    status: CallQueueStatus::Connecting
                }
            )
        })
        .count();
    assert_eq!(connecting_count, 1, "exactly one racer should win");
    assert_eq!(resolved_count, 1);
}

#[sqlx::test(migrations = "../../migrations")]
async fn cleanup_expires_due_rows_reindexes_and_is_idempotent(pool: PgPool) {
    let owner = seed_user(&pool).await;
    let store = seed_store(&pool, owner).await;
    let caller_one = seed_user(&pool).await;
    let caller_two = seed_user(&pool).await;
    let caller_three = seed_user(&pool).await;
    let repository = PgCallQueueRepository::new(pool.clone());
    let t0 = now();
    let AddToQueueOutcome::Added { entry: entry_one } = repository
        .add_to_queue(&add_request(
            store,
            caller_one,
            10,
            Duration::seconds(1),
            t0,
        ))
        .await
        .unwrap()
    else {
        panic!("caller_one should be added");
    };
    let AddToQueueOutcome::Added { entry: entry_two } = repository
        .add_to_queue(&add_request(
            store,
            caller_two,
            10,
            Duration::seconds(1),
            t0,
        ))
        .await
        .unwrap()
    else {
        panic!("caller_two should be added");
    };
    let AddToQueueOutcome::Added { entry: entry_three } = repository
        .add_to_queue(&add_request(
            store,
            caller_three,
            10,
            Duration::seconds(600),
            t0,
        ))
        .await
        .unwrap()
    else {
        panic!("caller_three should be added");
    };
    assert_eq!(entry_three.position.get(), 3);

    let past_deadline = t0 + Duration::seconds(5);
    let expired = repository
        .cleanup_expired_entries(past_deadline)
        .await
        .unwrap();
    assert_eq!(expired, 2);

    let remaining = repository
        .get_queue_position(entry_three.id)
        .await
        .unwrap()
        .expect("caller_three is still queued");
    assert_eq!(remaining.position.get(), 1);
    assert_eq!(remaining.total_in_queue.get(), 1);
    assert!(repository
        .get_queue_position(entry_one.id)
        .await
        .unwrap()
        .is_none());
    assert!(repository
        .get_queue_position(entry_two.id)
        .await
        .unwrap()
        .is_none());

    // Re-running finds nothing left due: idempotent, not a double count.
    let expired_again = repository
        .cleanup_expired_entries(past_deadline)
        .await
        .unwrap();
    assert_eq!(expired_again, 0);
}

#[sqlx::test(migrations = "../../migrations")]
async fn concurrent_cleanup_workers_do_not_corrupt_positions(pool: PgPool) {
    let owner = seed_user(&pool).await;
    let store = seed_store(&pool, owner).await;
    let caller_one = seed_user(&pool).await;
    let caller_two = seed_user(&pool).await;
    let repository = PgCallQueueRepository::new(pool.clone());
    let t0 = now();
    repository
        .add_to_queue(&add_request(
            store,
            caller_one,
            10,
            Duration::seconds(1),
            t0,
        ))
        .await
        .unwrap();
    let AddToQueueOutcome::Added { entry: survivor } = repository
        .add_to_queue(&add_request(
            store,
            caller_two,
            10,
            Duration::seconds(600),
            t0,
        ))
        .await
        .unwrap()
    else {
        panic!("caller_two should be added");
    };

    let past_deadline = t0 + Duration::seconds(5);
    let worker_one = PgCallQueueRepository::new(pool.clone());
    let worker_two = PgCallQueueRepository::new(pool);
    let (result_one, result_two) = tokio::join!(
        worker_one.cleanup_expired_entries(past_deadline),
        worker_two.cleanup_expired_entries(past_deadline),
    );
    let total = result_one.unwrap() + result_two.unwrap();
    assert_eq!(
        total, 1,
        "the single due entry must be expired exactly once"
    );

    let position = repository
        .get_queue_position(survivor.id)
        .await
        .unwrap()
        .expect("the surviving caller is still queued");
    assert_eq!(position.position.get(), 1);
    assert_eq!(position.total_in_queue.get(), 1);
}

#[sqlx::test(migrations = "../../migrations")]
async fn store_settings_resolve_through_owner_and_missing_settings_are_none(pool: PgPool) {
    let owner_with_settings = seed_user(&pool).await;
    let owner_without_settings = seed_user(&pool).await;
    let store_a = seed_store(&pool, owner_with_settings).await;
    let store_b = seed_store(&pool, owner_with_settings).await;
    let store_c = seed_store(&pool, owner_without_settings).await;
    seed_call_settings(&pool, owner_with_settings, true, true, 5, 90).await;
    let provider = PgStoreCallSettingsProvider::new(pool);

    let settings_a = provider
        .get_for_store(store_a)
        .await
        .unwrap()
        .expect("store_a's owner has settings");
    assert!(settings_a.call_waiting_enabled);
    assert!(settings_a.queue_enabled);
    assert_eq!(settings_a.max_queue_size, 5);
    assert_eq!(settings_a.queue_timeout_seconds, 90);

    // Settings are keyed by owner, not by store: a second store for the same
    // owner resolves to the same settings row.
    let settings_b = provider
        .get_for_store(store_b)
        .await
        .unwrap()
        .expect("store_b shares its owner's settings");
    assert_eq!(settings_b, settings_a);

    assert!(provider.get_for_store(store_c).await.unwrap().is_none());
    assert!(provider
        .get_for_store(StoreId::generate())
        .await
        .unwrap()
        .is_none());
}
