use chrono::{DateTime, Duration, Utc};
use kudicall_common::{RoutingSessionId, StoreId, UserId, VendorQueueAttemptId};
use kudicall_domain::calls::port::{
    AcceptAttemptWriteOutcome, AdvanceDispatchWriteOutcome, ReviewAttemptWriteOutcome,
    RoutingSessionRepository, StartDispatchWriteOutcome,
};
use kudicall_domain::calls::{
    BulkTarget, CallIntentType, CallType, FrequencyType, LocationType, Questionnaire,
    RoutingSession, RoutingSessionStatus, TerminalReason, UrgencyLevel, VendorQueueAttempt,
    VendorQueueStatus,
};
use kudicall_domain::error::DomainError;
use rust_decimal::dec;
use sqlx::PgPool;
use uuid::Uuid;

use super::PgRoutingSessionRepository;

fn now() -> DateTime<Utc> {
    DateTime::from_timestamp(1_700_000_000, 0).expect("fixed timestamp is valid")
}

fn questionnaire() -> Questionnaire {
    Questionnaire {
        intent_type: CallIntentType::ReadyToBuy,
        request_description: "need this delivered today".to_string(),
        urgency_level: UrgencyLevel::VeryUrgent,
        is_one_time: true,
        location_type: Some(LocationType::Home),
        frequency_type: FrequencyType::Once,
        images: vec!["https://example.test/request.jpg".to_string()],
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
        VALUES ($1, $2, 'Routing test store', 'product', 'active', now(), now())
        "#,
    )
    .bind(id.as_uuid())
    .bind(owner.as_uuid())
    .execute(pool)
    .await
    .unwrap();
    id
}

async fn add_team_member(pool: &PgPool, store: StoreId, member: UserId) {
    sqlx::query(
        "INSERT INTO store_team_members (store_id, user_id, role) VALUES ($1, $2, 'member')",
    )
    .bind(store.as_uuid())
    .bind(member.as_uuid())
    .execute(pool)
    .await
    .unwrap();
}

fn attempt(store_id: StoreId, position: u32) -> VendorQueueAttempt {
    VendorQueueAttempt::new(
        VendorQueueAttemptId::generate(),
        store_id,
        position,
        Some(dec!(4.75)),
        Some(dec!(2.125)),
        Some(dec!(0.91)),
        Some(format!("Store {position}")),
        Some(format!("https://example.test/store-{position}.jpg")),
    )
}

fn preview(customer: UserId, stores: &[StoreId]) -> RoutingSession {
    RoutingSession::preview(
        RoutingSessionId::generate(),
        customer,
        Uuid::new_v4(),
        BulkTarget::Category(41),
        CallType::Audio,
        stores
            .iter()
            .enumerate()
            .map(|(position, store)| {
                attempt(
                    *store,
                    u32::try_from(position).expect("test queue position fits u32"),
                )
            })
            .collect(),
        now() + Duration::minutes(5),
        now(),
    )
}

async fn create_and_start(
    repo: &PgRoutingSessionRepository,
    session: &RoutingSession,
    deadline: DateTime<Utc>,
) -> VendorQueueAttemptId {
    repo.create_preview(session).await.unwrap();
    let channel_id = format!("routing-test-{}", session.batch_id);
    let outcome = repo
        .start_dispatch(
            session.batch_id,
            session.customer_id,
            &channel_id,
            &questionnaire(),
            now(),
            deadline,
        )
        .await
        .unwrap();
    match outcome {
        StartDispatchWriteOutcome::Started { attempt, .. } => attempt.id,
        other => panic!("expected dispatch to start, got {other:?}"),
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn preview_round_trips_with_ordered_attempts_and_customer_scope(pool: PgPool) {
    let customer = seed_user(&pool).await;
    let other_customer = seed_user(&pool).await;
    let owner_a = seed_user(&pool).await;
    let owner_b = seed_user(&pool).await;
    let store_a = seed_store(&pool, owner_a).await;
    let store_b = seed_store(&pool, owner_b).await;
    let session = preview(customer, &[store_a, store_b]);
    let repo = PgRoutingSessionRepository::new(pool);

    repo.create_preview(&session).await.unwrap();

    assert_eq!(
        repo.find_by_batch_for_customer(session.batch_id, customer)
            .await
            .unwrap(),
        Some(session.clone())
    );
    assert!(repo
        .find_by_batch_for_customer(session.batch_id, other_customer)
        .await
        .unwrap()
        .is_none());
}

#[sqlx::test(migrations = "../../migrations")]
async fn preview_insert_is_atomic_when_an_attempt_conflicts(pool: PgPool) {
    let customer = seed_user(&pool).await;
    let owner = seed_user(&pool).await;
    let store = seed_store(&pool, owner).await;
    let session = preview(customer, &[store, store]);
    let session_id = session.id;
    let repo = PgRoutingSessionRepository::new(pool.clone());

    assert!(repo.create_preview(&session).await.is_err());
    let count =
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM call_routing_sessions WHERE id = $1")
            .bind(session_id.as_uuid())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(count, 0);
}

#[sqlx::test(migrations = "../../migrations")]
async fn hydration_rejects_more_than_one_active_attempt(pool: PgPool) {
    let customer = seed_user(&pool).await;
    let owner_a = seed_user(&pool).await;
    let owner_b = seed_user(&pool).await;
    let store_a = seed_store(&pool, owner_a).await;
    let store_b = seed_store(&pool, owner_b).await;
    let session = preview(customer, &[store_a, store_b]);
    let repo = PgRoutingSessionRepository::new(pool.clone());
    repo.create_preview(&session).await.unwrap();

    sqlx::query(
        r#"
        UPDATE call_routing_sessions SET channel_id = 'corrupt-channel', status = 'RINGING',
            intent_type = 'ready_to_buy', request_description = 'x', urgency_level = 'very_urgent',
            is_one_time = true, frequency_type = 'once', request_images = '{}'
        WHERE id = $1
        "#,
    )
    .bind(session.id.as_uuid())
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        r#"
        UPDATE call_vendor_queue SET status = 'RINGING', ring_started_at = $2,
            timeout_expires_at = $3 WHERE routing_session_id = $1
        "#,
    )
    .bind(session.id.as_uuid())
    .bind(now())
    .bind(now() + Duration::seconds(30))
    .execute(&pool)
    .await
    .unwrap();

    assert!(matches!(
        repo.find_by_batch_for_customer(session.batch_id, customer)
            .await,
        Err(DomainError::Storage(_))
    ));
}

#[sqlx::test(migrations = "../../migrations")]
async fn dispatch_handles_expiry_empty_queue_and_idempotency(pool: PgPool) {
    let customer = seed_user(&pool).await;
    let owner = seed_user(&pool).await;
    let store = seed_store(&pool, owner).await;
    let repo = PgRoutingSessionRepository::new(pool);

    let expiring = preview(customer, &[store]);
    repo.create_preview(&expiring).await.unwrap();
    assert_eq!(
        repo.start_dispatch(
            expiring.batch_id,
            customer,
            "expired-channel",
            &questionnaire(),
            expiring.expires_at + Duration::nanoseconds(1),
            expiring.expires_at + Duration::seconds(30),
        )
        .await
        .unwrap(),
        StartDispatchWriteOutcome::Expired
    );

    let empty = preview(customer, &[]);
    repo.create_preview(&empty).await.unwrap();
    assert!(matches!(
        repo.start_dispatch(
            empty.batch_id,
            customer,
            "empty-channel",
            &questionnaire(),
            now(),
            now() + Duration::seconds(30),
        )
        .await
        .unwrap(),
        StartDispatchWriteOutcome::NoCandidates { .. }
    ));

    let active = preview(customer, &[store]);
    create_and_start(&repo, &active, now() + Duration::seconds(30)).await;
    assert!(matches!(
        repo.start_dispatch(
            active.batch_id,
            customer,
            "ignored-second-channel",
            &questionnaire(),
            now(),
            now() + Duration::seconds(30),
        )
        .await
        .unwrap(),
        StartDispatchWriteOutcome::AlreadyActive { .. }
    ));
}

#[sqlx::test(migrations = "../../migrations")]
async fn accept_authorizes_team_member_connects_and_is_idempotent(pool: PgPool) {
    let customer = seed_user(&pool).await;
    let owner = seed_user(&pool).await;
    let member = seed_user(&pool).await;
    let stranger = seed_user(&pool).await;
    let other_owner = seed_user(&pool).await;
    let store = seed_store(&pool, owner).await;
    let other_store = seed_store(&pool, other_owner).await;
    add_team_member(&pool, store, member).await;
    let session = preview(customer, &[store, other_store]);
    let repo = PgRoutingSessionRepository::new(pool);
    let attempt_id = create_and_start(&repo, &session, now() + Duration::seconds(30)).await;

    assert_eq!(
        repo.try_accept_attempt(attempt_id, stranger, now() + Duration::seconds(1))
            .await
            .unwrap(),
        AcceptAttemptWriteOutcome::NotAuthorized
    );
    let accepted = repo
        .try_accept_attempt(attempt_id, member, now() + Duration::seconds(1))
        .await
        .unwrap();
    let AcceptAttemptWriteOutcome::Accepted { session, attempt } = accepted else {
        panic!("expected accepted outcome, got {accepted:?}");
    };
    assert_eq!(session.status, RoutingSessionStatus::Connected);
    assert_eq!(session.revision, 3);
    assert_eq!(attempt.accepted_by_user_id, Some(member));
    assert_eq!(session.attempts[1].status, VendorQueueStatus::Skipped);

    assert!(matches!(
        repo.try_accept_attempt(attempt_id, member, now() + Duration::seconds(2))
            .await
            .unwrap(),
        AcceptAttemptWriteOutcome::AlreadyAcceptedBySelf { .. }
    ));
}

#[sqlx::test(migrations = "../../migrations")]
async fn review_is_idempotent_and_preserves_the_deadline(pool: PgPool) {
    let customer = seed_user(&pool).await;
    let owner = seed_user(&pool).await;
    let store = seed_store(&pool, owner).await;
    let session = preview(customer, &[store]);
    let repo = PgRoutingSessionRepository::new(pool);
    let deadline = now() + Duration::seconds(30);
    let attempt_id = create_and_start(&repo, &session, deadline).await;

    let marked = repo
        .try_mark_reviewing(attempt_id, owner, now() + Duration::seconds(5))
        .await
        .unwrap();
    let ReviewAttemptWriteOutcome::Marked { session, attempt } = marked else {
        panic!("expected marked outcome, got {marked:?}");
    };
    assert_eq!(session.revision, 3);
    assert_eq!(attempt.timeout_expires_at, Some(deadline));

    let again = repo
        .try_mark_reviewing(attempt_id, owner, now() + Duration::seconds(10))
        .await
        .unwrap();
    let ReviewAttemptWriteOutcome::AlreadyReviewing { session, attempt } = again else {
        panic!("expected idempotent review, got {again:?}");
    };
    assert_eq!(session.revision, 3);
    assert_eq!(attempt.timeout_expires_at, Some(deadline));
}

#[sqlx::test(migrations = "../../migrations")]
async fn decline_then_timeout_advances_and_exhausts_with_mixed_reason(pool: PgPool) {
    let customer = seed_user(&pool).await;
    let owner_a = seed_user(&pool).await;
    let owner_b = seed_user(&pool).await;
    let store_a = seed_store(&pool, owner_a).await;
    let store_b = seed_store(&pool, owner_b).await;
    let session = preview(customer, &[store_a, store_b]);
    let repo = PgRoutingSessionRepository::new(pool);
    let first = create_and_start(&repo, &session, now() + Duration::seconds(30)).await;

    let advanced = repo
        .try_decline_and_advance(
            first,
            owner_a,
            Some("not available"),
            now() + Duration::seconds(1),
            now() + Duration::seconds(31),
        )
        .await
        .unwrap();
    let AdvanceDispatchWriteOutcome::Advanced {
        session,
        next_attempt,
    } = advanced
    else {
        panic!("expected advancement, got {advanced:?}");
    };
    assert_eq!(session.revision, 3);
    assert_eq!(session.current_vendor_position, 1);

    let exhausted = repo
        .try_timeout_and_advance(
            next_attempt.id,
            now() + Duration::seconds(31),
            now() + Duration::seconds(61),
        )
        .await
        .unwrap();
    let AdvanceDispatchWriteOutcome::Exhausted { session } = exhausted else {
        panic!("expected exhaustion, got {exhausted:?}");
    };
    assert_eq!(session.revision, 4);
    assert_eq!(session.terminal_reason, Some(TerminalReason::Mixed));
}

#[sqlx::test(migrations = "../../migrations")]
async fn timeout_reports_not_due_from_the_locked_state(pool: PgPool) {
    let customer = seed_user(&pool).await;
    let owner = seed_user(&pool).await;
    let store = seed_store(&pool, owner).await;
    let session = preview(customer, &[store]);
    let repo = PgRoutingSessionRepository::new(pool);
    let deadline = now() + Duration::seconds(30);
    let attempt_id = create_and_start(&repo, &session, deadline).await;

    assert_eq!(
        repo.try_timeout_and_advance(
            attempt_id,
            now() + Duration::seconds(29),
            now() + Duration::seconds(60),
        )
        .await
        .unwrap(),
        AdvanceDispatchWriteOutcome::NotDue {
            expires_at: deadline
        }
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn due_scan_is_oldest_first_and_capped(pool: PgPool) {
    let customer = seed_user(&pool).await;
    let owner_a = seed_user(&pool).await;
    let owner_b = seed_user(&pool).await;
    let store_a = seed_store(&pool, owner_a).await;
    let store_b = seed_store(&pool, owner_b).await;
    let repo = PgRoutingSessionRepository::new(pool);
    let later = preview(customer, &[store_a]);
    let earlier = preview(customer, &[store_b]);
    let later_id = create_and_start(&repo, &later, now() + Duration::seconds(20)).await;
    let earlier_id = create_and_start(&repo, &earlier, now() + Duration::seconds(10)).await;

    assert_eq!(
        repo.list_due_attempt_ids(now() + Duration::seconds(30), 1)
            .await
            .unwrap(),
        vec![earlier_id]
    );
    assert_eq!(
        repo.list_due_attempt_ids(now() + Duration::seconds(30), 10)
            .await
            .unwrap(),
        vec![earlier_id, later_id]
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn accept_and_timeout_race_has_exactly_one_winner(pool: PgPool) {
    let customer = seed_user(&pool).await;
    let owner = seed_user(&pool).await;
    let store = seed_store(&pool, owner).await;
    let session = preview(customer, &[store]);
    let deadline = now() + Duration::seconds(30);
    let setup_repo = PgRoutingSessionRepository::new(pool.clone());
    let attempt_id = create_and_start(&setup_repo, &session, deadline).await;
    let accept_repo = PgRoutingSessionRepository::new(pool.clone());
    let timeout_repo = PgRoutingSessionRepository::new(pool);

    let (accept, timeout) = tokio::join!(
        accept_repo.try_accept_attempt(attempt_id, owner, deadline),
        timeout_repo.try_timeout_and_advance(
            attempt_id,
            deadline,
            deadline + Duration::seconds(30)
        )
    );
    let accept = accept.unwrap();
    let timeout = timeout.unwrap();
    assert!(matches!(
        (&accept, &timeout),
        (
            AcceptAttemptWriteOutcome::Accepted { .. },
            AdvanceDispatchWriteOutcome::AttemptResolved {
                status: VendorQueueStatus::Accepted
            }
        ) | (
            AcceptAttemptWriteOutcome::AttemptResolved {
                status: VendorQueueStatus::Timeout
            },
            AdvanceDispatchWriteOutcome::Exhausted { .. }
        )
    ));
}

#[sqlx::test(migrations = "../../migrations")]
async fn decline_and_timeout_race_has_exactly_one_winner(pool: PgPool) {
    let customer = seed_user(&pool).await;
    let owner = seed_user(&pool).await;
    let store = seed_store(&pool, owner).await;
    let session = preview(customer, &[store]);
    let deadline = now() + Duration::seconds(30);
    let setup_repo = PgRoutingSessionRepository::new(pool.clone());
    let attempt_id = create_and_start(&setup_repo, &session, deadline).await;
    let decline_repo = PgRoutingSessionRepository::new(pool.clone());
    let timeout_repo = PgRoutingSessionRepository::new(pool);

    let (decline, timeout) = tokio::join!(
        decline_repo.try_decline_and_advance(
            attempt_id,
            owner,
            None,
            deadline,
            deadline + Duration::seconds(30)
        ),
        timeout_repo.try_timeout_and_advance(
            attempt_id,
            deadline,
            deadline + Duration::seconds(30)
        )
    );
    let decline = decline.unwrap();
    let timeout = timeout.unwrap();
    assert!(matches!(
        (&decline, &timeout),
        (
            AdvanceDispatchWriteOutcome::Exhausted { .. },
            AdvanceDispatchWriteOutcome::AttemptResolved {
                status: VendorQueueStatus::Rejected
            }
        ) | (
            AdvanceDispatchWriteOutcome::AttemptResolved {
                status: VendorQueueStatus::Timeout
            },
            AdvanceDispatchWriteOutcome::Exhausted { .. }
        )
    ));
}
