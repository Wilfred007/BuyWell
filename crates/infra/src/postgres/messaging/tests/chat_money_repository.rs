use chrono::{DateTime, Utc};
use kudicall_common::{
    ConversationId, Currency, IdempotencyKey, MessageId, Money, PaymentRequestId, UserId,
};
use kudicall_domain::messaging::{
    ChatMoneyRepository, Message, MessageBody, MessageKind, RequestMoneyOutcome,
};
use kudicall_domain::wallet::entity::PaymentRequest;
use kudicall_domain::wallet::port::RequestFingerprint;
use kudicall_domain::DomainError;
use rust_decimal::dec;
use sqlx::PgPool;

use super::super::PgChatMoneyRepository;

fn at() -> DateTime<Utc> {
    DateTime::from_timestamp(1_700_000_000, 0).unwrap()
}

async fn user(pool: &PgPool, phone: &str) -> UserId {
    let id = UserId::generate();
    sqlx::query("INSERT INTO users (id, phone_number) VALUES ($1,$2)")
        .bind(id.as_uuid())
        .bind(phone)
        .execute(pool)
        .await
        .unwrap();
    id
}

async fn conversation(pool: &PgPool, requester: UserId, payer: UserId) -> ConversationId {
    let id = ConversationId::generate();
    sqlx::query("INSERT INTO conversations (id, kind, creator_id) VALUES ($1,'direct',$2)")
        .bind(id.as_uuid())
        .bind(requester.as_uuid())
        .execute(pool)
        .await
        .unwrap();
    for participant in [requester, payer] {
        sqlx::query(
            "INSERT INTO conversation_participants (conversation_id, user_id) VALUES ($1,$2)",
        )
        .bind(id.as_uuid())
        .bind(participant.as_uuid())
        .execute(pool)
        .await
        .unwrap();
    }
    id
}

fn request(requester: UserId, payer: UserId) -> PaymentRequest {
    PaymentRequest::new(
        PaymentRequestId::generate(),
        requester,
        payer,
        Money::new(dec!(1250.50), Currency::Ngn).unwrap(),
        at(),
    )
    .unwrap()
}

fn message(request: &PaymentRequest, conversation_id: ConversationId) -> Message {
    let mut message = Message::new(
        MessageId::generate(),
        conversation_id,
        request.requester_id,
        MessageBody::parse(&request.id.to_string()).unwrap(),
        at(),
    );
    message.kind = MessageKind::MoneyRequest;
    message
}

#[sqlx::test(migrations = "../../migrations")]
async fn request_message_link_and_idempotency_commit_together_without_ledger_rows(pool: PgPool) {
    let requester = user(&pool, "+2348011120001").await;
    let payer = user(&pool, "+2348011120002").await;
    let conversation = conversation(&pool, requester, payer).await;
    let request = request(requester, payer);
    let message = message(&request, conversation);
    let key = IdempotencyKey::generate();
    let fingerprint = RequestFingerprint::new("same");
    let repo = PgChatMoneyRepository::new(pool.clone());
    let ledger_transactions_before: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM ledger_transactions")
            .fetch_one(&pool)
            .await
            .unwrap();
    let ledger_entries_before: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ledger_entries")
        .fetch_one(&pool)
        .await
        .unwrap();
    let snapshots_before: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ledger_balance_snapshots")
        .fetch_one(&pool)
        .await
        .unwrap();

    let created = repo
        .create_request(&request, &message, Some("Lunch"), key, &fingerprint)
        .await
        .unwrap();
    let receipt = match created {
        RequestMoneyOutcome::Created(receipt) => receipt,
        other => panic!("expected created, got {other:?}"),
    };
    assert_eq!(receipt.request, request);
    assert_eq!(receipt.message, message);

    let replay = repo
        .create_request(&request, &message, Some("Lunch"), key, &fingerprint)
        .await
        .unwrap();
    assert_eq!(replay, RequestMoneyOutcome::Replayed(receipt));
    assert_eq!(
        repo.create_request(
            &request,
            &message,
            Some("Changed"),
            key,
            &RequestFingerprint::new("different"),
        )
        .await
        .unwrap(),
        RequestMoneyOutcome::Conflict
    );

    for table in [
        "payment_requests",
        "chat_payment_request_messages",
        "messages",
    ] {
        let count: i64 = sqlx::query_scalar(&format!("SELECT COUNT(*) FROM {table}"))
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(count, 1, "unexpected row count in {table}");
    }
    let ledger_transactions_after: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM ledger_transactions")
            .fetch_one(&pool)
            .await
            .unwrap();
    let ledger_entries_after: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ledger_entries")
        .fetch_one(&pool)
        .await
        .unwrap();
    let snapshots_after: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ledger_balance_snapshots")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(ledger_transactions_after, ledger_transactions_before);
    assert_eq!(ledger_entries_after, ledger_entries_before);
    assert_eq!(snapshots_after, snapshots_before);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_nonparticipant_payer_leaves_no_request_or_message(pool: PgPool) {
    let requester = user(&pool, "+2348011120003").await;
    let participant = user(&pool, "+2348011120004").await;
    let outsider = user(&pool, "+2348011120005").await;
    let conversation = conversation(&pool, requester, participant).await;
    let request = request(requester, outsider);
    let message = message(&request, conversation);
    let repo = PgChatMoneyRepository::new(pool.clone());

    assert_eq!(
        repo.create_request(
            &request,
            &message,
            None,
            IdempotencyKey::generate(),
            &RequestFingerprint::new("outsider"),
        )
        .await
        .unwrap_err(),
        DomainError::ConversationNotFound
    );
    let request_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM payment_requests")
        .fetch_one(&pool)
        .await
        .unwrap();
    let message_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM messages")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!((request_count, message_count), (0, 0));
}
