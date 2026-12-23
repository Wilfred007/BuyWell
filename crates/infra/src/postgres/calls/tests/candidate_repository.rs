use chrono::{DateTime, Utc};
use kudicall_common::{KeywordId, StoreId, UserId};
use kudicall_domain::calls::port::{
    BulkCandidateRanker, BulkRankingContext, RoutingCandidateSource,
};
use kudicall_domain::calls::BulkTarget;
use rust_decimal::Decimal;
use sqlx::PgPool;
use uuid::Uuid;

use super::super::PgCandidateRepository;

async fn seed_user(pool: &PgPool, user_id: UserId, callable: bool) {
    sqlx::query!(
        "INSERT INTO users (id, phone_number) VALUES ($1, $2)",
        user_id.as_uuid(),
        // The full uuid (not just a prefix) keeps this unique even for the
        // small, hand-picked uuids ordering tests use to control sort order
        // (e.g. `Uuid::from_u128(1)`), which share a common zero-prefix.
        format!("+234{}", user_id.as_uuid().simple()),
    )
    .execute(pool)
    .await
    .unwrap();

    if callable {
        sqlx::query!(
            r#"
            INSERT INTO device_tokens
                (id, user_id, platform, token, device_identifier)
            VALUES ($1, $2, 'android', $3, $4)
            "#,
            Uuid::new_v4(),
            user_id.as_uuid(),
            format!("push-{user_id}"),
            format!("device-{user_id}"),
        )
        .execute(pool)
        .await
        .unwrap();
    }
}

async fn seed_keyword(pool: &PgPool, name: &str) -> KeywordId {
    seed_keyword_with_status(pool, name, true).await
}

async fn seed_keyword_with_status(pool: &PgPool, name: &str, is_active: bool) -> KeywordId {
    let keyword_id = KeywordId::generate();
    sqlx::query!(
        "INSERT INTO keywords (id, name, is_active) VALUES ($1, $2, $3)",
        keyword_id.as_uuid(),
        name,
        is_active,
    )
    .execute(pool)
    .await
    .unwrap();
    keyword_id
}

async fn seed_store(
    pool: &PgPool,
    owner_id: UserId,
    name: &str,
    status: &str,
    created_at: DateTime<Utc>,
) -> StoreId {
    let store_id = StoreId::generate();
    sqlx::query!(
        r#"
        INSERT INTO stores
            (id, owner_user_id, name, store_type, status, created_at, updated_at)
        VALUES ($1, $2, $3, 'product', $4, $5, $5)
        "#,
        store_id.as_uuid(),
        owner_id.as_uuid(),
        name,
        status,
        created_at,
    )
    .execute(pool)
    .await
    .unwrap();
    store_id
}

async fn seed_product(pool: &PgPool, store_id: StoreId, name: &str, is_active: bool) {
    sqlx::query!(
        r#"
        INSERT INTO products (id, store_id, name, price_amount, is_active)
        VALUES ($1, $2, $3, 100.0000, $4)
        "#,
        Uuid::new_v4(),
        store_id.as_uuid(),
        name,
        is_active,
    )
    .execute(pool)
    .await
    .unwrap();
}

async fn seed_team_member(pool: &PgPool, store_id: StoreId, user_id: UserId) {
    sqlx::query!(
        "INSERT INTO store_team_members (store_id, user_id, role) VALUES ($1, $2, 'member')",
        store_id.as_uuid(),
        user_id.as_uuid(),
    )
    .execute(pool)
    .await
    .unwrap();
}

fn ranking_ctx(
    pool_cap: u32,
    requires_escrow: bool,
    request_description: &str,
) -> BulkRankingContext {
    BulkRankingContext {
        request_description: request_description.to_string(),
        caller_latitude: None,
        caller_longitude: None,
        requires_escrow,
        pool_cap,
    }
}

fn days_ago(days: i64) -> DateTime<Utc> {
    Utc::now() - chrono::Duration::days(days)
}

// ---------------------------------------------------------------------------
// RoutingCandidateSource::preview (B2)
// ---------------------------------------------------------------------------

#[sqlx::test(migrations = "../../migrations")]
async fn keyword_preview_uses_active_product_text_and_schema_backed_snapshot(pool: PgPool) {
    let owner_id = UserId::generate();
    seed_user(&pool, owner_id, true).await;
    let keyword_id = seed_keyword(&pool, "plumbing").await;
    let store_id = seed_store(&pool, owner_id, "Fix It", "active", Utc::now()).await;
    seed_product(&pool, store_id, "Emergency plumbing", true).await;
    let repository = PgCandidateRepository::new(pool);

    let candidates = repository
        .preview(BulkTarget::Keyword(keyword_id), 10)
        .await
        .unwrap();

    assert_eq!(candidates.len(), 1);
    let candidate = &candidates[0];
    assert_eq!(candidate.store_id, store_id);
    assert_eq!(candidate.snapshot_name.as_deref(), Some("Fix It"));
    assert_eq!(candidate.snapshot_image_url, None);
    assert_eq!(candidate.rating_score, None);
    assert_eq!(candidate.distance_km, None);
    assert_eq!(candidate.response_rate, None);
}

#[sqlx::test(migrations = "../../migrations")]
async fn preview_excludes_inactive_stores(pool: PgPool) {
    let owner_id = UserId::generate();
    seed_user(&pool, owner_id, true).await;
    let keyword_id = seed_keyword(&pool, "plumbing").await;
    let inactive_store = seed_store(&pool, owner_id, "Closed Shop", "inactive", Utc::now()).await;
    seed_product(&pool, inactive_store, "Plumbing repair", true).await;
    let repository = PgCandidateRepository::new(pool);

    let candidates = repository
        .preview(BulkTarget::Keyword(keyword_id), 10)
        .await
        .unwrap();

    assert!(candidates.is_empty());
}

#[sqlx::test(migrations = "../../migrations")]
async fn preview_excludes_store_with_no_callable_recipient(pool: PgPool) {
    let owner_id = UserId::generate();
    seed_user(&pool, owner_id, false).await;
    let keyword_id = seed_keyword(&pool, "plumbing").await;
    let store_id = seed_store(&pool, owner_id, "Fix It", "active", Utc::now()).await;
    seed_product(&pool, store_id, "Plumbing repair", true).await;
    let repository = PgCandidateRepository::new(pool);

    let candidates = repository
        .preview(BulkTarget::Keyword(keyword_id), 10)
        .await
        .unwrap();

    assert!(candidates.is_empty());
}

#[sqlx::test(migrations = "../../migrations")]
async fn preview_caps_results_at_limit_and_orders_deterministically(pool: PgPool) {
    let keyword_id = seed_keyword(&pool, "plumbing").await;

    let mut expected_ids = Vec::new();
    for (label, age_days) in [("First", 3), ("Second", 2), ("Third", 1)] {
        let owner_id = UserId::generate();
        seed_user(&pool, owner_id, true).await;
        let store_id = seed_store(&pool, owner_id, label, "active", days_ago(age_days)).await;
        seed_product(&pool, store_id, "Plumbing repair", true).await;
        expected_ids.push(store_id);
    }
    let repository = PgCandidateRepository::new(pool);

    let candidates = repository
        .preview(BulkTarget::Keyword(keyword_id), 2)
        .await
        .unwrap();

    assert_eq!(candidates.len(), 2);
    assert_eq!(candidates[0].store_id, expected_ids[0]);
    assert_eq!(candidates[1].store_id, expected_ids[1]);
}

#[sqlx::test(migrations = "../../migrations")]
async fn preview_returns_empty_for_unknown_or_inactive_keyword(pool: PgPool) {
    let owner_id = UserId::generate();
    seed_user(&pool, owner_id, true).await;
    let inactive_keyword = seed_keyword_with_status(&pool, "plumbing", false).await;
    let store_id = seed_store(&pool, owner_id, "Fix It", "active", Utc::now()).await;
    seed_product(&pool, store_id, "Plumbing repair", true).await;
    let repository = PgCandidateRepository::new(pool);

    let unknown = repository
        .preview(BulkTarget::Keyword(KeywordId::generate()), 10)
        .await
        .unwrap();
    assert!(unknown.is_empty());

    let inactive = repository
        .preview(BulkTarget::Keyword(inactive_keyword), 10)
        .await
        .unwrap();
    assert!(inactive.is_empty());
}

#[sqlx::test(migrations = "../../migrations")]
async fn preview_returns_empty_for_category_target(pool: PgPool) {
    let repository = PgCandidateRepository::new(pool);

    let candidates = repository
        .preview(BulkTarget::Category(41), 10)
        .await
        .unwrap();

    assert!(candidates.is_empty());
}

// ---------------------------------------------------------------------------
// BulkCandidateRanker::rank_for_keyword / rank_for_category (B1)
// ---------------------------------------------------------------------------

#[sqlx::test(migrations = "../../migrations")]
async fn rank_for_keyword_scores_by_keyword_and_description_matches_and_dedupes_team(pool: PgPool) {
    let owner_id = UserId::from_uuid(Uuid::from_u128(100));
    let team_high = UserId::from_uuid(Uuid::from_u128(2));
    let team_low = UserId::from_uuid(Uuid::from_u128(1));
    seed_user(&pool, owner_id, true).await;
    seed_user(&pool, team_high, false).await;
    seed_user(&pool, team_low, false).await;

    let keyword_id = seed_keyword(&pool, "plumbing").await;
    let store_id = seed_store(&pool, owner_id, "Fix It", "active", Utc::now()).await;
    seed_team_member(&pool, store_id, team_high).await;
    seed_team_member(&pool, store_id, team_low).await;
    // A store_team_members row that happens to repeat the owner must not
    // produce a duplicate recipient.
    seed_team_member(&pool, store_id, owner_id).await;

    seed_product(&pool, store_id, "Emergency plumbing repair", true).await;
    seed_product(&pool, store_id, "Plumbing installation", true).await;
    seed_product(&pool, store_id, "Unrelated widget", true).await;

    let repository = PgCandidateRepository::new(pool);
    let ctx = ranking_ctx(10, false, "need urgent installation help");

    let candidates = repository.rank_for_keyword(keyword_id, &ctx).await.unwrap();

    assert_eq!(candidates.len(), 1);
    let candidate = &candidates[0];
    assert_eq!(candidate.store_id, store_id);
    // 2 products match "plumbing" (10 pts each) + 1 distinct description
    // word ("installation") matches a product name (1 pt) = 21.
    assert_eq!(candidate.relevance_score, Decimal::from(21));
    assert_eq!(candidate.user_ids, vec![owner_id, team_low, team_high]);
}

#[sqlx::test(migrations = "../../migrations")]
async fn rank_for_keyword_orders_by_score_desc_with_deterministic_tiebreak(pool: PgPool) {
    let keyword_id = seed_keyword(&pool, "plumbing").await;

    let owner_high = UserId::generate();
    seed_user(&pool, owner_high, true).await;
    let high_score_store = seed_store(&pool, owner_high, "High", "active", days_ago(1)).await;
    seed_product(&pool, high_score_store, "Plumbing repair", true).await;
    seed_product(&pool, high_score_store, "Plumbing install", true).await;

    let owner_tie_1 = UserId::generate();
    seed_user(&pool, owner_tie_1, true).await;
    let tie_earlier = seed_store(&pool, owner_tie_1, "TieEarlier", "active", days_ago(3)).await;
    seed_product(&pool, tie_earlier, "Plumbing repair", true).await;

    let owner_tie_2 = UserId::generate();
    seed_user(&pool, owner_tie_2, true).await;
    let tie_later = seed_store(&pool, owner_tie_2, "TieLater", "active", days_ago(2)).await;
    seed_product(&pool, tie_later, "Plumbing repair", true).await;

    let repository = PgCandidateRepository::new(pool);
    let ctx = ranking_ctx(10, false, "");

    let candidates = repository.rank_for_keyword(keyword_id, &ctx).await.unwrap();

    let ordered_ids: Vec<StoreId> = candidates.iter().map(|c| c.store_id).collect();
    assert_eq!(ordered_ids, vec![high_score_store, tie_earlier, tie_later]);
}

#[sqlx::test(migrations = "../../migrations")]
async fn rank_for_keyword_caps_by_pool_cap(pool: PgPool) {
    let keyword_id = seed_keyword(&pool, "plumbing").await;
    let mut store_ids = Vec::new();
    for age in [3, 2, 1] {
        let owner_id = UserId::generate();
        seed_user(&pool, owner_id, true).await;
        let store_id = seed_store(&pool, owner_id, "Store", "active", days_ago(age)).await;
        seed_product(&pool, store_id, "Plumbing repair", true).await;
        store_ids.push(store_id);
    }

    let repository = PgCandidateRepository::new(pool);
    let ctx = ranking_ctx(2, false, "");

    let candidates = repository.rank_for_keyword(keyword_id, &ctx).await.unwrap();

    assert_eq!(candidates.len(), 2);
}

#[sqlx::test(migrations = "../../migrations")]
async fn rank_for_keyword_ignores_requires_escrow_no_op(pool: PgPool) {
    let owner_id = UserId::generate();
    seed_user(&pool, owner_id, true).await;
    let keyword_id = seed_keyword(&pool, "plumbing").await;
    let store_id = seed_store(&pool, owner_id, "Fix It", "active", Utc::now()).await;
    seed_product(&pool, store_id, "Plumbing repair", true).await;

    let repository = PgCandidateRepository::new(pool);
    // No `escrow_enabled` column exists in this schema (see module doc) --
    // requesting escrow must not exclude a store that would otherwise be
    // eligible.
    let ctx = ranking_ctx(10, true, "");

    let candidates = repository.rank_for_keyword(keyword_id, &ctx).await.unwrap();

    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0].store_id, store_id);
}

#[sqlx::test(migrations = "../../migrations")]
async fn rank_for_keyword_excludes_inactive_store_and_no_callable_recipient(pool: PgPool) {
    let keyword_id = seed_keyword(&pool, "plumbing").await;

    let eligible_owner = UserId::generate();
    seed_user(&pool, eligible_owner, true).await;
    let eligible_store = seed_store(&pool, eligible_owner, "Eligible", "active", Utc::now()).await;
    seed_product(&pool, eligible_store, "Plumbing repair", true).await;

    let inactive_owner = UserId::generate();
    seed_user(&pool, inactive_owner, true).await;
    let inactive_store =
        seed_store(&pool, inactive_owner, "Inactive", "inactive", Utc::now()).await;
    seed_product(&pool, inactive_store, "Plumbing repair", true).await;

    let unreachable_owner = UserId::generate();
    seed_user(&pool, unreachable_owner, false).await;
    let unreachable_store = seed_store(
        &pool,
        unreachable_owner,
        "Unreachable",
        "active",
        Utc::now(),
    )
    .await;
    seed_product(&pool, unreachable_store, "Plumbing repair", true).await;

    let repository = PgCandidateRepository::new(pool);
    let ctx = ranking_ctx(10, false, "");

    let candidates = repository.rank_for_keyword(keyword_id, &ctx).await.unwrap();

    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0].store_id, eligible_store);
}

#[sqlx::test(migrations = "../../migrations")]
async fn rank_for_keyword_returns_empty_for_unknown_keyword(pool: PgPool) {
    let repository = PgCandidateRepository::new(pool);
    let ctx = ranking_ctx(10, false, "");

    let candidates = repository
        .rank_for_keyword(KeywordId::generate(), &ctx)
        .await
        .unwrap();

    assert!(candidates.is_empty());
}

#[sqlx::test(migrations = "../../migrations")]
async fn rank_for_category_always_returns_empty_documented_gap(pool: PgPool) {
    let repository = PgCandidateRepository::new(pool);
    let ctx = ranking_ctx(10, false, "");

    let candidates = repository.rank_for_category(41, &ctx).await.unwrap();

    assert!(candidates.is_empty());
}
