//! Tests for the funding-intent repository and the webhook event store (P7-11).

use chrono::{DateTime, TimeZone, Utc};
use kudicall_common::{Currency, Money, UserId};
use kudicall_domain::wallet::entity::{FundingIntent, FundingIntentStatus};
use kudicall_domain::wallet::port::{
    FundingIntentRepository, PaymentProvider, WebhookClaim, WebhookEventStore,
};
use rust_decimal::Decimal;
use sqlx::PgPool;
use std::str::FromStr;

use super::{PgFundingIntentRepository, PgWebhookEventStore};

fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 8, 9, 12, 0, 0)
        .single()
        .expect("fixed test instant is unambiguous")
}

fn naira(amount: &str) -> Money {
    Money::new(
        Decimal::from_str(amount).expect("test amount parses"),
        Currency::Ngn,
    )
    .expect("within the scale bound")
}

async fn insert_user(pool: &PgPool) -> UserId {
    let id = UserId::generate();
    sqlx::query("INSERT INTO users (id, phone_number) VALUES ($1, $2)")
        .bind(id.as_uuid())
        .bind(format!(
            "+234{:010}",
            id.as_uuid().as_u128() % 1_000_000_000
        ))
        .execute(pool)
        .await
        .expect("insert user");
    id
}

fn intent(user_id: UserId, reference: &str) -> FundingIntent {
    FundingIntent::open(
        reference,
        user_id,
        naira("5000.0000"),
        now(),
        chrono::Duration::hours(24),
    )
    .expect("a well-formed intent")
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_intent_round_trips(pool: PgPool) {
    let user_id = insert_user(&pool).await;
    let repository = PgFundingIntentRepository::new(pool);
    let intent = intent(user_id, "kc_fund_round_trip");

    repository.create(&intent).await.expect("create");

    let found = repository
        .find_by_reference("kc_fund_round_trip")
        .await
        .expect("find")
        .expect("it was created");
    assert_eq!(found, intent);
    assert_eq!(found.status(), FundingIntentStatus::Pending);
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_unknown_reference_is_none(pool: PgPool) {
    assert!(PgFundingIntentRepository::new(pool)
        .find_by_reference("kc_never_issued")
        .await
        .expect("find")
        .is_none());
}

#[sqlx::test(migrations = "../../migrations")]
async fn only_a_pending_intent_can_be_fulfilled(pool: PgPool) {
    // Two deliveries racing to fulfil one intent must not both win. The loser
    // finds out rather than quietly overwriting the winner.
    let user_id = insert_user(&pool).await;
    let repository = PgFundingIntentRepository::new(pool);
    let mut intent = intent(user_id, "kc_fund_once");
    repository.create(&intent).await.expect("create");

    intent.fulfil(now()).expect("fulfil");
    repository.save(&intent).await.expect("first save wins");

    // A second writer arriving with its own copy finds the row already moved.
    repository
        .save(&intent)
        .await
        .expect_err("the row is no longer pending");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_duplicate_reference_is_refused(pool: PgPool) {
    let user_id = insert_user(&pool).await;
    let repository = PgFundingIntentRepository::new(pool);
    repository
        .create(&intent(user_id, "kc_fund_dup"))
        .await
        .expect("first");
    repository
        .create(&intent(user_id, "kc_fund_dup"))
        .await
        .expect_err("a reference is issued once");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_redelivered_event_loses_the_claim(pool: PgPool) {
    let store = PgWebhookEventStore::new(pool);

    let first = store
        .claim(
            PaymentProvider::Paystack,
            "kc_fund_1",
            "charge.success",
            r#"{"event":"charge.success"}"#,
            true,
            now(),
        )
        .await
        .expect("first claim");
    assert_eq!(first, WebhookClaim::Claimed);

    let second = store
        .claim(
            PaymentProvider::Paystack,
            "kc_fund_1",
            "charge.success",
            r#"{"event":"charge.success"}"#,
            true,
            now(),
        )
        .await
        .expect("redelivery");
    assert_eq!(
        second,
        WebhookClaim::AlreadySeen,
        "providers redeliver; that is routine, not a fault"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_same_reference_from_two_providers_are_two_events(pool: PgPool) {
    // Providers issue references independently; a collision between them is not
    // a duplicate.
    let store = PgWebhookEventStore::new(pool);
    for provider in [PaymentProvider::Paystack, PaymentProvider::Monnify] {
        assert_eq!(
            store
                .claim(provider, "REF-1", "event", "{}", true, now())
                .await
                .expect("claim"),
            WebhookClaim::Claimed
        );
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_event_can_be_marked_processed_or_failed(pool: PgPool) {
    let store = PgWebhookEventStore::new(pool.clone());
    store
        .claim(
            PaymentProvider::Paystack,
            "kc_fund_2",
            "charge.success",
            "{}",
            true,
            now(),
        )
        .await
        .expect("claim");

    store
        .mark_failed(PaymentProvider::Paystack, "kc_fund_2", "no funding intent")
        .await
        .expect("mark failed");
    let (status, error) = read_status(&pool, "kc_fund_2").await;
    assert_eq!(status, "failed");
    assert_eq!(error.as_deref(), Some("no funding intent"));

    store
        .mark_processed(PaymentProvider::Paystack, "kc_fund_2", now())
        .await
        .expect("mark processed");
    let (status, _) = read_status(&pool, "kc_fund_2").await;
    assert_eq!(status, "processed");
}

#[sqlx::test(migrations = "../../migrations")]
async fn marking_an_event_that_never_arrived_is_an_error(pool: PgPool) {
    let store = PgWebhookEventStore::new(pool);
    store
        .mark_processed(PaymentProvider::Paystack, "kc_never", now())
        .await
        .expect_err("there is nothing to mark");
    store
        .mark_failed(PaymentProvider::Paystack, "kc_never", "why")
        .await
        .expect_err("there is nothing to mark");
}

async fn read_status(pool: &PgPool, reference: &str) -> (String, Option<String>) {
    sqlx::query_as::<_, (String, Option<String>)>(
        "SELECT status::text, last_error FROM webhook_events WHERE reference = $1",
    )
    .bind(reference)
    .fetch_one(pool)
    .await
    .expect("read the event")
}
