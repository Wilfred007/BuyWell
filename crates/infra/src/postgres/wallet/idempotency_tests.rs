//! Tests for `PgIdempotencyStore` (P7-04).
//!
//! The five outcomes are each asserted directly, and the race that the whole
//! pattern rests on is asserted against a real database rather than reasoned
//! about: ten concurrent claims on one key must produce exactly one `Started`.

use kudicall_common::{IdempotencyKey, UserId};
use kudicall_domain::wallet::port::{
    CachedResponse, IdempotencyOutcome, IdempotencyStore, RequestFingerprint,
};
use sqlx::PgPool;

use super::PgIdempotencyStore;

const ENDPOINT: &str = "POST /v1/wallet/withdraw";

fn fingerprint(value: &str) -> RequestFingerprint {
    RequestFingerprint::new(value)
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

#[sqlx::test(migrations = "../../migrations")]
async fn an_unseen_key_starts(pool: PgPool) {
    let user = insert_user(&pool).await;
    let store = PgIdempotencyStore::new(pool);

    let outcome = store
        .begin(
            user,
            IdempotencyKey::generate(),
            ENDPOINT,
            &fingerprint("abc"),
        )
        .await
        .expect("begin");

    assert_eq!(outcome, IdempotencyOutcome::Started);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_second_attempt_while_the_first_runs_is_in_progress(pool: PgPool) {
    let user = insert_user(&pool).await;
    let store = PgIdempotencyStore::new(pool);
    let key = IdempotencyKey::generate();

    store
        .begin(user, key, ENDPOINT, &fingerprint("abc"))
        .await
        .expect("first claim");
    let second = store
        .begin(user, key, ENDPOINT, &fingerprint("abc"))
        .await
        .expect("second claim");

    // Not an error and not a replay: the first attempt may still be moving
    // money, so the only safe answer is "not you".
    assert_eq!(second, IdempotencyOutcome::InProgress);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_completed_request_replays_its_response(pool: PgPool) {
    let user = insert_user(&pool).await;
    let store = PgIdempotencyStore::new(pool);
    let key = IdempotencyKey::generate();

    store
        .begin(user, key, ENDPOINT, &fingerprint("abc"))
        .await
        .expect("claim");
    store
        .succeed(user, key, CachedResponse::new(r#"{"status":"accepted"}"#))
        .await
        .expect("succeed");

    let replay = store
        .begin(user, key, ENDPOINT, &fingerprint("abc"))
        .await
        .expect("replay");

    match replay {
        IdempotencyOutcome::Succeeded(response) => {
            let parsed: serde_json::Value =
                serde_json::from_str(response.as_str()).expect("the cached response is JSON");
            assert_eq!(parsed["status"], "accepted");
        }
        other => panic!("expected a replay, got {other:?}"),
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_failed_request_may_be_retried(pool: PgPool) {
    let user = insert_user(&pool).await;
    let store = PgIdempotencyStore::new(pool);
    let key = IdempotencyKey::generate();

    store
        .begin(user, key, ENDPOINT, &fingerprint("abc"))
        .await
        .expect("claim");
    store.fail(user, key).await.expect("fail");

    // No money moved, so the client is allowed to try again.
    assert_eq!(
        store
            .begin(user, key, ENDPOINT, &fingerprint("abc"))
            .await
            .expect("retry"),
        IdempotencyOutcome::Failed
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_key_reused_for_a_different_request_conflicts(pool: PgPool) {
    let user = insert_user(&pool).await;
    let store = PgIdempotencyStore::new(pool);
    let key = IdempotencyKey::generate();

    store
        .begin(user, key, ENDPOINT, &fingerprint("withdraw-5000"))
        .await
        .expect("claim");

    assert_eq!(
        store
            .begin(user, key, ENDPOINT, &fingerprint("withdraw-9000"))
            .await
            .expect("second request"),
        IdempotencyOutcome::Conflict
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_conflicting_fingerprint_beats_a_stored_success(pool: PgPool) {
    // Fingerprint is checked before status on purpose: replaying the first
    // request's response to a *different* second request is the exact failure
    // this mechanism exists to prevent.
    let user = insert_user(&pool).await;
    let store = PgIdempotencyStore::new(pool);
    let key = IdempotencyKey::generate();

    store
        .begin(user, key, ENDPOINT, &fingerprint("withdraw-5000"))
        .await
        .expect("claim");
    store
        .succeed(user, key, CachedResponse::new(r#"{"amount":"5000.00"}"#))
        .await
        .expect("succeed");

    assert_eq!(
        store
            .begin(user, key, ENDPOINT, &fingerprint("withdraw-9000"))
            .await
            .expect("second request"),
        IdempotencyOutcome::Conflict
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_same_key_on_a_different_endpoint_conflicts(pool: PgPool) {
    let user = insert_user(&pool).await;
    let store = PgIdempotencyStore::new(pool);
    let key = IdempotencyKey::generate();

    store
        .begin(user, key, "POST /v1/wallet/withdraw", &fingerprint("abc"))
        .await
        .expect("claim");

    assert_eq!(
        store
            .begin(user, key, "POST /v1/wallet/transfer", &fingerprint("abc"))
            .await
            .expect("second endpoint"),
        IdempotencyOutcome::Conflict
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn two_users_may_use_the_same_key(pool: PgPool) {
    // Keys are client-generated, so two clients colliding is inevitable and must
    // not make one of them wait on the other.
    let first = insert_user(&pool).await;
    let second = insert_user(&pool).await;
    let store = PgIdempotencyStore::new(pool);
    let key = IdempotencyKey::generate();

    assert_eq!(
        store
            .begin(first, key, ENDPOINT, &fingerprint("abc"))
            .await
            .expect("first user"),
        IdempotencyOutcome::Started
    );
    assert_eq!(
        store
            .begin(second, key, ENDPOINT, &fingerprint("abc"))
            .await
            .expect("second user"),
        IdempotencyOutcome::Started
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn ten_concurrent_claims_produce_exactly_one_start(pool: PgPool) {
    // The promise the whole pattern rests on. A UNIQUE constraint decides the
    // race; anything softer would let two callers both believe they may move
    // money.
    let user = insert_user(&pool).await;
    let key = IdempotencyKey::generate();

    let mut handles = Vec::new();
    for _ in 0..10 {
        let store = PgIdempotencyStore::new(pool.clone());
        handles.push(tokio::spawn(async move {
            store
                .begin(user, key, ENDPOINT, &fingerprint("abc"))
                .await
                .expect("begin")
        }));
    }

    let mut started = 0;
    let mut in_progress = 0;
    for handle in handles {
        match handle.await.expect("task joins") {
            IdempotencyOutcome::Started => started += 1,
            IdempotencyOutcome::InProgress => in_progress += 1,
            other => panic!("unexpected outcome under contention: {other:?}"),
        }
    }

    assert_eq!(started, 1, "exactly one caller may proceed");
    assert_eq!(in_progress, 9);
}

#[sqlx::test(migrations = "../../migrations")]
async fn completing_a_claim_that_is_not_in_progress_is_an_error(pool: PgPool) {
    // A caller that has lost track of its own claim must find out, not
    // overwrite a terminal row in silence.
    let user = insert_user(&pool).await;
    let store = PgIdempotencyStore::new(pool);
    let key = IdempotencyKey::generate();

    assert!(store
        .succeed(user, key, CachedResponse::new("{}"))
        .await
        .is_err());

    store
        .begin(user, key, ENDPOINT, &fingerprint("abc"))
        .await
        .expect("claim");
    store
        .succeed(user, key, CachedResponse::new("{}"))
        .await
        .expect("first completion");

    assert!(store
        .succeed(user, key, CachedResponse::new("{}"))
        .await
        .is_err());
    assert!(store.fail(user, key).await.is_err());
}
