use chrono::{DateTime, Utc};
use kudicall_common::{
    ConversationId, Currency, LedgerTransactionId, Money, OutboxMessageId, UserId,
};
use kudicall_domain::messaging::{
    ChatTransferDeliveryRepository, ChatTransferPayload, MessageKind, MessageRepository,
};
use kudicall_domain::wallet::port::{Outbox, OutboxMessage, OutboxMessageKind};
use rust_decimal::dec;
use sqlx::PgPool;
use uuid::Uuid;

use super::super::{PgChatTransferDeliveryRepository, PgMessageRepository};
use crate::postgres::wallet::PgOutbox;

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

async fn conversation(pool: &PgPool, sender: UserId, recipient: UserId) -> ConversationId {
    let id = ConversationId::generate();
    sqlx::query("INSERT INTO conversations (id, kind, creator_id) VALUES ($1,'direct',$2)")
        .bind(id.as_uuid())
        .bind(sender.as_uuid())
        .execute(pool)
        .await
        .unwrap();
    for participant in [sender, recipient] {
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

async fn posted_transfer(pool: &PgPool, sender: UserId) -> LedgerTransactionId {
    let id = LedgerTransactionId::generate();
    let debit = Uuid::parse_str("00000000-0000-4000-8000-000000000001").unwrap();
    let credit = Uuid::parse_str("00000000-0000-4000-8000-000000000004").unwrap();
    let mut tx = pool.begin().await.unwrap();
    sqlx::query(
        r#"
        INSERT INTO ledger_transactions
            (id, kind, status, currency, initiated_by, initiated_via,
             description, created_at, posted_at)
        VALUES ($1, 'transfer'::ledger_tx_kind, 'posted'::ledger_tx_status,
                'NGN', $2, 'api'::initiated_via, 'chat transfer', $3, $3)
        "#,
    )
    .bind(id.as_uuid())
    .bind(sender.as_uuid())
    .bind(at())
    .execute(&mut *tx)
    .await
    .unwrap();
    for (account, direction) in [(debit, "debit"), (credit, "credit")] {
        sqlx::query(
            r#"
            INSERT INTO ledger_entries
                (id, transaction_id, account_id, direction, amount, created_at)
            VALUES ($1,$2,$3,$4::entry_direction,1250.50,$5)
            "#,
        )
        .bind(Uuid::new_v4())
        .bind(id.as_uuid())
        .bind(account)
        .bind(direction)
        .bind(at())
        .execute(&mut *tx)
        .await
        .unwrap();
    }
    tx.commit().await.unwrap();
    id
}

#[sqlx::test(migrations = "../../migrations")]
async fn concurrent_redelivery_creates_one_ledger_backed_timeline_message(pool: PgPool) {
    let sender = user(&pool, "+2348011130001").await;
    let recipient = user(&pool, "+2348011130002").await;
    let conversation_id = conversation(&pool, sender, recipient).await;
    let transaction_id = posted_transfer(&pool, sender).await;
    let payload = ChatTransferPayload {
        conversation_id,
        sender_id: sender,
        recipient_id: recipient,
        transaction_id,
        amount: Money::new(dec!(1250.50), Currency::Ngn).unwrap(),
        note: Some("Lunch".to_string()),
    };
    let outbox_id = OutboxMessageId::generate();
    PgOutbox::new(pool.clone())
        .enqueue(&OutboxMessage::new(
            outbox_id,
            OutboxMessageKind::ChatTransferMessage,
            r#"{"test":true}"#,
            at(),
        ))
        .await
        .unwrap();
    let first = PgChatTransferDeliveryRepository::new(pool.clone());
    let second = PgChatTransferDeliveryRepository::new(pool.clone());

    let (left, right) = tokio::join!(
        first.deliver(outbox_id, &payload, at()),
        second.deliver(outbox_id, &payload, at())
    );
    let left = left.unwrap();
    let right = right.unwrap();

    assert_eq!(left.id, right.id);
    assert_eq!(left.kind, MessageKind::MoneySent);
    let message_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM messages")
        .fetch_one(&pool)
        .await
        .unwrap();
    let link_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM chat_transfer_messages")
        .fetch_one(&pool)
        .await
        .unwrap();
    let attempts: i32 = sqlx::query_scalar("SELECT attempts FROM outbox WHERE id = $1")
        .bind(outbox_id.as_uuid())
        .fetch_one(&pool)
        .await
        .unwrap();
    let status: String = sqlx::query_scalar("SELECT status::text FROM outbox WHERE id = $1")
        .bind(outbox_id.as_uuid())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!((message_count, link_count), (1, 1));
    assert_eq!(attempts, 1, "a replay must not increment delivery attempts");
    assert_eq!(status, "dispatched");

    let detail = PgMessageRepository::new(pool)
        .find_visible(left.id, sender)
        .await
        .unwrap()
        .unwrap();
    let sent = detail.money_sent.expect("canonical transfer projection");
    assert_eq!(sent.transaction_id, transaction_id);
    assert_eq!(sent.amount, payload.amount);
    assert_eq!(sent.note.as_deref(), Some("Lunch"));
}
