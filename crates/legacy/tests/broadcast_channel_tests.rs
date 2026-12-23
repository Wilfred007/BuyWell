// Integration tests for the broadcast channel service.
//
// These drive the real BroadcastChannelService against the configured Postgres
// (DATABASE_URL). They specifically exercise the NULL-name path that previously
// panicked the request handler (users.name is NULL for essentially every user,
// so the snapshotted member name is NULL and a plain Row::get::<String,_> panicked).
//
// Run with: cargo test --test broadcast_channel_tests
// Requires a reachable DATABASE_URL (see .env). Skips gracefully if unavailable.

use kudicall_backend::config::Config;
use kudicall_backend::models::broadcast_channel::{
    BroadcastDeliveryRequest, CreateBroadcastChannelRequest, RecordBroadcastRequest,
};
use kudicall_backend::services::BroadcastChannelService;
use sqlx::postgres::PgPoolOptions;
use sqlx::PgPool;
use uuid::Uuid;

async fn pool() -> Option<PgPool> {
    let _ = dotenv::dotenv();
    let url = std::env::var("DATABASE_URL").ok()?;
    PgPoolOptions::new()
        .max_connections(2)
        .connect(&url)
        .await
        .ok()
}

/// Insert a user with NO name fields set (name, first_name, last_name all NULL) —
/// the exact state of a freshly registered user, which is what triggered the crash.
async fn insert_nameless_user(db: &PgPool) -> Uuid {
    let phone = format!("+234700{}", &Uuid::new_v4().simple().to_string()[..7]);
    sqlx::query_scalar::<_, Uuid>(
        "INSERT INTO users (phone_number) VALUES ($1) RETURNING id",
    )
    .bind(&phone)
    .fetch_one(db)
    .await
    .expect("insert nameless user")
}

/// Insert a 1:1 message sent by `sender` so record_broadcast's ownership check passes.
async fn insert_dm(db: &PgPool, sender: Uuid, recipient: Uuid) -> Uuid {
    // A message needs a conversation. Create a minimal 1:1 conversation.
    let conv_id = sqlx::query_scalar::<_, Uuid>(
        r#"
        INSERT INTO conversations (participant1_id, participant2_id, conversation_type)
        VALUES ($1, $2, 'user_to_user')
        RETURNING id
        "#,
    )
    .bind(sender)
    .bind(recipient)
    .fetch_one(db)
    .await
    .expect("insert conversation");

    sqlx::query_scalar::<_, Uuid>(
        r#"
        INSERT INTO messages (conversation_id, sender_id, encrypted_message, nonce)
        VALUES ($1, $2, 'ciphertext', 'nonce')
        RETURNING id
        "#,
    )
    .bind(conv_id)
    .bind(sender)
    .fetch_one(db)
    .await
    .expect("insert message")
}

async fn cleanup(db: &PgPool, channel_id: Uuid) {
    // Deliveries -> messages(broadcast) -> members -> channel. FKs cascade on delete
    // for the broadcast children, so removing the channel row is enough for those.
    let _ = sqlx::query("DELETE FROM broadcast_channels WHERE id = $1")
        .bind(channel_id)
        .execute(db)
        .await;
}

#[tokio::test]
async fn create_and_get_channel_with_nameless_members_does_not_panic() {
    let Some(db) = pool().await else {
        eprintln!("SKIP: DATABASE_URL not reachable");
        return;
    };
    let config = Config::from_env();
    let service = BroadcastChannelService::new(db.clone(), config);

    let owner = insert_nameless_user(&db).await;
    let member1 = insert_nameless_user(&db).await;
    let member2 = insert_nameless_user(&db).await;

    // Create — this used to panic inside get_channel -> get_channel_members
    // when snapshotting/reading the NULL member name.
    let dto = service
        .create_channel(
            owner,
            CreateBroadcastChannelRequest {
                name: "Promo list".into(),
                description: Some("weekend".into()),
                image_url: None,
                store_id: None,
                member_ids: vec![member1, member2],
            },
        )
        .await
        .expect("create_channel should succeed with nameless members");

    let channel_id = Uuid::parse_str(&dto.id).unwrap();
    assert_eq!(dto.members.len(), 2, "both members recorded");
    // Nameless users resolve to an empty-string name rather than panicking.
    for m in &dto.members {
        assert_eq!(m.name, "", "nameless user should snapshot to empty name");
    }

    // Get — full read path with members + (empty) messages.
    let fetched = service
        .get_channel(channel_id, owner, true)
        .await
        .expect("get_channel should succeed");
    assert_eq!(fetched.members.len(), 2);
    assert!(fetched.messages.unwrap().is_empty());

    // List — aggregate path.
    let list = service.list_channels(owner).await.expect("list_channels");
    assert!(list.iter().any(|c| c.id == dto.id));
    let item = list.iter().find(|c| c.id == dto.id).unwrap();
    assert_eq!(item.member_count, 2);

    cleanup(&db, channel_id).await;
}

#[tokio::test]
async fn record_broadcast_links_dms_and_reports_read_status() {
    let Some(db) = pool().await else {
        eprintln!("SKIP: DATABASE_URL not reachable");
        return;
    };
    let config = Config::from_env();
    let service = BroadcastChannelService::new(db.clone(), config);

    let owner = insert_nameless_user(&db).await;
    let member1 = insert_nameless_user(&db).await;

    let dto = service
        .create_channel(
            owner,
            CreateBroadcastChannelRequest {
                name: "Broadcast test".into(),
                description: None,
                image_url: None,
                store_id: None,
                member_ids: vec![member1],
            },
        )
        .await
        .expect("create_channel");
    let channel_id = Uuid::parse_str(&dto.id).unwrap();

    // Owner sends a real DM to the member, then registers the broadcast.
    let dm_id = insert_dm(&db, owner, member1).await;

    let msg = service
        .record_broadcast(
            channel_id,
            owner,
            RecordBroadcastRequest {
                text: "Flash sale".into(),
                deliveries: vec![BroadcastDeliveryRequest {
                    member_user_id: member1,
                    dm_message_id: dm_id,
                }],
            },
        )
        .await
        .expect("record_broadcast should succeed and not panic on member name");

    assert_eq!(msg.text, "Flash sale");
    assert_eq!(msg.delivery.len(), 1);
    assert!(!msg.read_by_all, "unread DM => not read_by_all");
    assert!(msg.delivery[0].read_at.is_none());

    // Mark the DM read; aggregate should flip to read_by_all.
    sqlx::query("UPDATE messages SET read_at = NOW() WHERE id = $1")
        .bind(dm_id)
        .execute(&db)
        .await
        .unwrap();

    let refetched = service.get_channel(channel_id, owner, true).await.unwrap();
    let messages = refetched.messages.unwrap();
    assert_eq!(messages.len(), 1);
    assert!(messages[0].read_by_all, "read DM => read_by_all true");

    cleanup(&db, channel_id).await;
}

#[tokio::test]
async fn record_broadcast_rejects_foreign_message() {
    let Some(db) = pool().await else {
        eprintln!("SKIP: DATABASE_URL not reachable");
        return;
    };
    let config = Config::from_env();
    let service = BroadcastChannelService::new(db.clone(), config);

    let owner = insert_nameless_user(&db).await;
    let member1 = insert_nameless_user(&db).await;
    let stranger = insert_nameless_user(&db).await;

    let dto = service
        .create_channel(
            owner,
            CreateBroadcastChannelRequest {
                name: "Auth test".into(),
                description: None,
                image_url: None,
                store_id: None,
                member_ids: vec![member1],
            },
        )
        .await
        .expect("create_channel");
    let channel_id = Uuid::parse_str(&dto.id).unwrap();

    // A DM sent by someone else — must be rejected.
    let foreign_dm = insert_dm(&db, stranger, member1).await;

    let result = service
        .record_broadcast(
            channel_id,
            owner,
            RecordBroadcastRequest {
                text: "steal".into(),
                deliveries: vec![BroadcastDeliveryRequest {
                    member_user_id: member1,
                    dm_message_id: foreign_dm,
                }],
            },
        )
        .await;

    assert!(
        result.is_err(),
        "recording a broadcast over a message sent by someone else must be rejected"
    );

    cleanup(&db, channel_id).await;
}

#[tokio::test]
async fn non_owner_cannot_read_channel() {
    let Some(db) = pool().await else {
        eprintln!("SKIP: DATABASE_URL not reachable");
        return;
    };
    let config = Config::from_env();
    let service = BroadcastChannelService::new(db.clone(), config);

    let owner = insert_nameless_user(&db).await;
    let member1 = insert_nameless_user(&db).await;
    let intruder = insert_nameless_user(&db).await;

    let dto = service
        .create_channel(
            owner,
            CreateBroadcastChannelRequest {
                name: "Owner scoped".into(),
                description: None,
                image_url: None,
                store_id: None,
                member_ids: vec![member1],
            },
        )
        .await
        .expect("create_channel");
    let channel_id = Uuid::parse_str(&dto.id).unwrap();

    let result = service.get_channel(channel_id, intruder, true).await;
    assert!(result.is_err(), "non-owner must not read the channel");

    // Sanity: the row really is there for the owner.
    let owner_read = service.get_channel(channel_id, owner, false).await;
    assert!(owner_read.is_ok());

    cleanup(&db, channel_id).await;
}
