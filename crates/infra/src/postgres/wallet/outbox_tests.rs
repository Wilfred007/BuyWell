//! Tests for `PgOutbox` (P7-05).
//!
//! The two properties that matter operationally: a message enqueued inside a
//! transaction lives or dies with it, and two workers claiming at once never
//! get the same row.

use chrono::{DateTime, TimeZone, Utc};
use kudicall_common::OutboxMessageId;
use kudicall_domain::wallet::port::{
    ClaimedOutboxMessage, Outbox, OutboxMessage, OutboxMessageKind,
};
use sqlx::PgPool;

use super::PgOutbox;

fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 8, 9, 12, 0, 0)
        .single()
        .expect("fixed test instant is unambiguous")
}

fn message() -> OutboxMessage {
    OutboxMessage::new(
        OutboxMessageId::generate(),
        OutboxMessageKind::Payout,
        r#"{"amount":"5000.0000","bank_code":"058"}"#,
        now(),
    )
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_enqueued_message_is_claimable_when_due(pool: PgPool) {
    let outbox = PgOutbox::new(pool);
    let message = message();
    outbox.enqueue(&message).await.expect("enqueue");

    let claimed = outbox.claim(10, now()).await.expect("claim");
    assert_eq!(claimed.len(), 1);
    assert_eq!(claimed[0].id, message.id());
    assert_eq!(claimed[0].kind, "payout");
    assert_eq!(claimed[0].attempts, 0);

    let payload: serde_json::Value =
        serde_json::from_str(&claimed[0].payload).expect("payload is JSON");
    assert_eq!(payload["bank_code"], "058");
}

/// The port surface `app` actually depends on: called through `&dyn Outbox`,
/// not the inherent method, to prove the trait's `claim` is real dispatch and
/// not dead code alongside it.
#[sqlx::test(migrations = "../../migrations")]
async fn the_port_claim_method_returns_a_typed_kind_and_attempts(pool: PgPool) {
    let outbox = PgOutbox::new(pool);
    let message = message();
    outbox.enqueue(&message).await.expect("enqueue");

    let as_port: &dyn Outbox = &outbox;
    let claimed: Vec<ClaimedOutboxMessage> = as_port.claim(10, now()).await.expect("claim");

    assert_eq!(claimed.len(), 1);
    assert_eq!(claimed[0].id(), message.id());
    assert_eq!(claimed[0].kind(), OutboxMessageKind::Payout);
    assert_eq!(claimed[0].attempts(), 0);
}

#[sqlx::test(migrations = "../../migrations")]
async fn kind_specific_claims_leave_the_other_worker_queue_untouched(pool: PgPool) {
    let outbox = PgOutbox::new(pool);
    let payout = message();
    let chat = OutboxMessage::new(
        OutboxMessageId::generate(),
        OutboxMessageKind::ChatTransferMessage,
        r#"{"conversation_id":"chat"}"#,
        now() - chrono::Duration::hours(1),
    );
    outbox.enqueue(&payout).await.expect("enqueue payout");
    outbox.enqueue(&chat).await.expect("enqueue chat transfer");
    let as_port: &dyn Outbox = &outbox;

    let payouts = as_port
        .claim_kind(OutboxMessageKind::Payout, 1, now())
        .await
        .expect("claim payout");
    let chats = as_port
        .claim_kind(OutboxMessageKind::ChatTransferMessage, 1, now())
        .await
        .expect("claim chat transfer");

    assert_eq!(payouts.len(), 1);
    assert_eq!(payouts[0].id(), payout.id());
    assert_eq!(chats.len(), 1);
    assert_eq!(chats[0].id(), chat.id());
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_message_enqueued_in_a_rolled_back_transaction_never_existed(pool: PgPool) {
    // This is the whole point of the outbox: the intent commits with the ledger
    // entries that justify it, or not at all. A payout instruction that
    // survives a rolled-back debit is money sent against nothing.
    let outbox = PgOutbox::new(pool.clone());
    let message = message();

    let mut tx = pool.begin().await.expect("begin");
    outbox
        .enqueue_in(&mut tx, &message)
        .await
        .expect("enqueue inside the transaction");
    tx.rollback().await.expect("rollback");

    assert!(outbox.claim(10, now()).await.expect("claim").is_empty());
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_message_enqueued_in_a_committed_transaction_survives(pool: PgPool) {
    let outbox = PgOutbox::new(pool.clone());
    let message = message();

    let mut tx = pool.begin().await.expect("begin");
    outbox.enqueue_in(&mut tx, &message).await.expect("enqueue");
    tx.commit().await.expect("commit");

    assert_eq!(outbox.claim(10, now()).await.expect("claim").len(), 1);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_message_not_yet_due_is_not_claimed(pool: PgPool) {
    let outbox = PgOutbox::new(pool);
    let message = message();
    outbox.enqueue(&message).await.expect("enqueue");
    outbox
        .mark_failed(message.id(), now() + chrono::Duration::minutes(5))
        .await
        .expect("reschedule");

    assert!(outbox.claim(10, now()).await.expect("claim").is_empty());
    assert_eq!(
        outbox
            .claim(10, now() + chrono::Duration::minutes(6))
            .await
            .expect("claim")
            .len(),
        1,
        "and it is claimable once its time comes"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_dispatched_message_is_never_claimed_again(pool: PgPool) {
    let outbox = PgOutbox::new(pool);
    let message = message();
    outbox.enqueue(&message).await.expect("enqueue");
    outbox
        .mark_dispatched(message.id(), now())
        .await
        .expect("dispatch");

    assert!(outbox
        .claim(10, now() + chrono::Duration::hours(1))
        .await
        .expect("claim")
        .is_empty());
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_dead_message_is_never_claimed_again(pool: PgPool) {
    let outbox = PgOutbox::new(pool);
    let message = message();
    outbox.enqueue(&message).await.expect("enqueue");
    outbox
        .mark_dead(message.id(), now())
        .await
        .expect("abandon");

    assert!(outbox.is_dead(message.id()).await.expect("status"));
    assert!(outbox
        .claim(10, now() + chrono::Duration::days(1))
        .await
        .expect("claim")
        .is_empty());
}

#[sqlx::test(migrations = "../../migrations")]
async fn marking_an_unknown_message_is_an_error(pool: PgPool) {
    let outbox = PgOutbox::new(pool);
    let unknown = OutboxMessageId::generate();

    assert!(outbox.mark_dispatched(unknown, now()).await.is_err());
    assert!(outbox.mark_failed(unknown, now()).await.is_err());
    assert!(outbox.mark_dead(unknown, now()).await.is_err());
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_repeat_dispatch_mark_is_tolerated(pool: PgPool) {
    // Delivery is at-least-once, so a worker that crashed after dispatching but
    // before marking will mark twice on the next pass. That is expected, not a
    // fault.
    let outbox = PgOutbox::new(pool);
    let message = message();
    outbox.enqueue(&message).await.expect("enqueue");
    outbox
        .mark_dispatched(message.id(), now())
        .await
        .expect("first mark");
    outbox
        .mark_dispatched(message.id(), now())
        .await
        .expect("second mark is not an error");
}

#[sqlx::test(migrations = "../../migrations")]
async fn concurrent_claimers_get_disjoint_sets(pool: PgPool) {
    // FOR UPDATE SKIP LOCKED is what lets several replicas drain one queue. If
    // it were a plain FOR UPDATE the second claimer would block; if it were
    // neither, both would dispatch the same payout.
    let outbox = PgOutbox::new(pool.clone());
    for _ in 0..6 {
        outbox.enqueue(&message()).await.expect("enqueue");
    }

    let mut first_tx = pool.begin().await.expect("begin");
    let first: Vec<uuid::Uuid> = sqlx::query_scalar(
        "SELECT id FROM outbox WHERE status = 'pending'::outbox_status
         ORDER BY next_attempt_at LIMIT 3 FOR UPDATE SKIP LOCKED",
    )
    .fetch_all(&mut *first_tx)
    .await
    .expect("first claimer");

    // While the first claimer holds its rows, a second claimer must skip them
    // rather than wait.
    let second = outbox.claim(10, now()).await.expect("second claimer");

    assert_eq!(first.len(), 3);
    assert_eq!(second.len(), 3);
    for claimed in &second {
        assert!(
            !first.contains(&claimed.id.as_uuid()),
            "two workers claimed the same message"
        );
    }

    first_tx.commit().await.expect("commit");
}

#[sqlx::test(migrations = "../../migrations")]
async fn claiming_respects_the_limit_and_takes_the_oldest_first(pool: PgPool) {
    let outbox = PgOutbox::new(pool);
    let due_first = message();
    outbox.enqueue(&due_first).await.expect("enqueue");
    outbox
        .mark_failed(due_first.id(), now() - chrono::Duration::hours(2))
        .await
        .expect("make it the oldest due message");

    for _ in 0..3 {
        outbox.enqueue(&message()).await.expect("enqueue");
    }

    let claimed = outbox.claim(2, now()).await.expect("claim");
    assert_eq!(claimed.len(), 2);
    assert_eq!(
        claimed[0].id,
        due_first.id(),
        "the longest-waiting message goes first"
    );
}
