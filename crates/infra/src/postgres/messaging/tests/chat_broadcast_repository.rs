use chrono::{DateTime, Utc};
use kudicall_common::{ConversationId, IdempotencyKey, MessageId, StoreId, UserId};
use kudicall_domain::messaging::{
    BroadcastClaim, BroadcastDelivery, BroadcastWrite, ChatBroadcastRepository, MessageBody,
};
use kudicall_domain::wallet::port::RequestFingerprint;
use kudicall_domain::DomainError;
use sqlx::PgPool;

use super::super::PgChatBroadcastRepository;

fn now() -> DateTime<Utc> {
    DateTime::from_timestamp(1_700_000_000, 0).unwrap()
}

async fn insert_user(pool: &PgPool, id: UserId, phone: &str) {
    sqlx::query("INSERT INTO users (id, phone_number) VALUES ($1, $2)")
        .bind(id.as_uuid())
        .bind(phone)
        .execute(pool)
        .await
        .unwrap();
}

async fn setup_store(pool: &PgPool) -> (StoreId, UserId) {
    let actor = UserId::generate();
    insert_user(pool, actor, "+2348011110001").await;
    let store = StoreId::generate();
    sqlx::query(
        "INSERT INTO stores (id, owner_user_id, name, store_type, status) VALUES ($1,$2,'Shop','product','active')",
    )
    .bind(store.as_uuid())
    .bind(actor.as_uuid())
    .execute(pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO store_team_members (store_id, user_id, role) VALUES ($1,$2,'owner')")
        .bind(store.as_uuid())
        .bind(actor.as_uuid())
        .execute(pool)
        .await
        .unwrap();
    (store, actor)
}

async fn conversation(
    pool: &PgPool,
    store: StoreId,
    actor: UserId,
    customer: UserId,
    phone: &str,
) -> ConversationId {
    insert_user(pool, customer, phone).await;
    let conversation = ConversationId::generate();
    sqlx::query(
        "INSERT INTO conversations (id, kind, creator_id, store_id) VALUES ($1,'direct',$2,$3)",
    )
    .bind(conversation.as_uuid())
    .bind(actor.as_uuid())
    .bind(store.as_uuid())
    .execute(pool)
    .await
    .unwrap();
    for participant in [actor, customer] {
        sqlx::query(
            "INSERT INTO conversation_participants (conversation_id, user_id) VALUES ($1,$2)",
        )
        .bind(conversation.as_uuid())
        .bind(participant.as_uuid())
        .execute(pool)
        .await
        .unwrap();
    }
    conversation
}

async fn message(pool: &PgPool, conversation: ConversationId, sender: UserId, body: &str) {
    sqlx::query("INSERT INTO messages (conversation_id, sender_id, body) VALUES ($1,$2,$3)")
        .bind(conversation.as_uuid())
        .bind(sender.as_uuid())
        .bind(body)
        .execute(pool)
        .await
        .unwrap();
}

fn write(
    store_id: StoreId,
    actor_id: UserId,
    recipient_id: UserId,
    conversation_id: ConversationId,
    key: IdempotencyKey,
    fingerprint: &str,
) -> BroadcastWrite {
    BroadcastWrite {
        actor_id,
        store_id,
        body: MessageBody::parse("Store update").unwrap(),
        idempotency_key: key,
        fingerprint: RequestFingerprint::new(fingerprint),
        deliveries: vec![BroadcastDelivery {
            recipient_id,
            conversation_id,
            message_id: MessageId::generate(),
        }],
        created_at: now(),
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn one_sided_chat_is_excluded(pool: PgPool) {
    let (store, actor) = setup_store(&pool).await;
    let customer = UserId::generate();
    let conversation = conversation(&pool, store, actor, customer, "+2348011110002").await;
    message(&pool, conversation, customer, "hello?").await;
    let repo = PgChatBroadcastRepository::new(pool.clone());

    let eligible = repo.list_eligible(store, actor, None, 50).await.unwrap();
    assert!(eligible.is_empty());
}

#[sqlx::test(migrations = "../../migrations")]
async fn two_way_chat_is_included(pool: PgPool) {
    let (store, actor) = setup_store(&pool).await;
    let customer = UserId::generate();
    let conversation = conversation(&pool, store, actor, customer, "+2348011110006").await;
    message(&pool, conversation, customer, "hello?").await;

    message(&pool, conversation, actor, "hello!").await;
    let repo = PgChatBroadcastRepository::new(pool);
    let eligible = repo.list_eligible(store, actor, None, 50).await.unwrap();
    assert_eq!(eligible.len(), 1);
    assert_eq!(eligible[0].user_id, customer);
    assert_eq!(eligible[0].conversation_id, conversation);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_departed_team_member_cannot_list_recipients(pool: PgPool) {
    let (store, actor) = setup_store(&pool).await;
    sqlx::query("DELETE FROM store_team_members WHERE store_id = $1 AND user_id = $2")
        .bind(store.as_uuid())
        .bind(actor.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    let repo = PgChatBroadcastRepository::new(pool);

    let error = repo
        .list_eligible(store, actor, None, 50)
        .await
        .unwrap_err();
    assert_eq!(error, DomainError::NotAStoreTeamMember);
}

#[sqlx::test(migrations = "../../migrations")]
async fn one_bad_recipient_rolls_back_every_broadcast_message(pool: PgPool) {
    let (store, actor) = setup_store(&pool).await;
    let good = UserId::generate();
    let bad = UserId::generate();
    let good_conversation = conversation(&pool, store, actor, good, "+2348011110003").await;
    let bad_conversation = conversation(&pool, store, actor, bad, "+2348011110004").await;
    message(&pool, good_conversation, good, "customer").await;
    message(&pool, good_conversation, actor, "store").await;
    message(&pool, bad_conversation, bad, "one-sided").await;
    let command = BroadcastWrite {
        deliveries: vec![
            BroadcastDelivery {
                recipient_id: good,
                conversation_id: good_conversation,
                message_id: MessageId::generate(),
            },
            BroadcastDelivery {
                recipient_id: bad,
                conversation_id: bad_conversation,
                message_id: MessageId::generate(),
            },
        ],
        ..write(
            store,
            actor,
            good,
            good_conversation,
            IdempotencyKey::generate(),
            "mixed",
        )
    };
    let repo = PgChatBroadcastRepository::new(pool.clone());

    assert!(matches!(
        repo.send_atomic(&command).await,
        Err(DomainError::ConversationNotFound)
    ));
    let count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM messages WHERE body = 'Store update'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(count, 0);
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_same_key_replays_and_a_different_fingerprint_conflicts(pool: PgPool) {
    let (store, actor) = setup_store(&pool).await;
    let customer = UserId::generate();
    let conversation = conversation(&pool, store, actor, customer, "+2348011110005").await;
    message(&pool, conversation, customer, "customer").await;
    message(&pool, conversation, actor, "store").await;
    let key = IdempotencyKey::generate();
    let command = write(store, actor, customer, conversation, key, "same");
    let repo = PgChatBroadcastRepository::new(pool.clone());

    assert_eq!(
        repo.send_atomic(&command).await.unwrap(),
        BroadcastClaim::Started
    );
    assert_eq!(
        repo.send_atomic(&command).await.unwrap(),
        BroadcastClaim::Replayed(command.receipt())
    );
    let conflicting = BroadcastWrite {
        fingerprint: RequestFingerprint::new("different"),
        ..command.clone()
    };
    assert_eq!(
        repo.send_atomic(&conflicting).await.unwrap(),
        BroadcastClaim::Conflict
    );
    let count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM messages WHERE body = 'Store update'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(count, 1);
}
