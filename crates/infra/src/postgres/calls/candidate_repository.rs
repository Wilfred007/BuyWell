//! `PgCandidateRepository`: the Postgres adapter for both
//! [`BulkCandidateRanker`] (B1's immediate keyword/category dispatch) and
//! [`RoutingCandidateSource`] (B2's batch-preview flow). One adapter, one
//! shared eligibility query, so the two callers cannot drift into
//! disagreeing about who is eligible — see [`fetch_eligible_stores`].
//!
//! ## Reduced scope (owner-approved)
//!
//! `artifacts/plans/2026-08-31-phase14-c-infra-adapters.md`'s "Open Question
//! 2" flagged that the clean schema has none of legacy's
//! `keyword_public_stores`/`category_public_stores` views, store geo
//! columns, `store_reviews`, or a per-store escrow flag — and that
//! `crates/domain/src/catalog/entity/keyword.rs` already documents the
//! missing store-category link as a known gap. The owner approved a reduced
//! eligibility/ranking model for this slice (recorded in
//! `.agent-swarm/state.json`'s C3 entry) instead of inventing schema this
//! task's write-scope has no authority to add:
//!
//! - **Eligibility** (shared by both ports) = active store, plus at least
//!   one active product whose name contains the keyword's name
//!   (case-insensitive substring), plus at least one callable recipient
//!   (the store's owner or any team member with a registered device token).
//!   This is the closest honest analogue to legacy's `keyword_public_stores`
//!   view available in this schema: the product catalog stands in for the
//!   missing keyword-to-store link.
//! - **Category targets have no data source at all.** There is no category
//!   table and no store-category link of any kind, so
//!   [`BulkCandidateRanker::rank_for_category`] and
//!   [`RoutingCandidateSource::preview`] for a [`BulkTarget::Category`]
//!   always return an empty pool. This is a documented gap, not a filtering
//!   bug — never fabricate a category-to-store mapping that isn't there.
//! - **Ranking (B1 only)** scores each eligible store by how many active
//!   products match the keyword name plus how many distinct words of the
//!   caller's free-text request match an active product name — both plain
//!   integer counts turned into a [`Decimal`], never an `f64`, matching
//!   [`BulkDispatchCandidate::relevance_score`]'s own doc note that this
//!   project's float ban applies to ranking scores, not just money.
//! - **Escrow** (`BulkRankingContext::requires_escrow`) is accepted but
//!   never filters anything: no store carries an escrow flag in this
//!   schema, so this is a documented no-op rather than a silently-wrong
//!   filter.
//! - **Fairness** (legacy's random score-band shuffle) is replaced by a
//!   fully deterministic tie-break (`created_at`, then `id`) — this port's
//!   test contract requires stable, repeatable ordering, which a shuffle
//!   cannot give.
//!
//! Geo, reviews, order-derived popularity, and AI-assistant sequencing are
//! out of scope entirely: [`RoutingCandidate::rating_score`],
//! [`RoutingCandidate::distance_km`], and [`RoutingCandidate::response_rate`]
//! always come back `None` — never a fabricated neutral value.

use std::collections::{HashMap, HashSet};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use kudicall_common::{KeywordId, StoreId, UserId};
use kudicall_domain::calls::port::{
    BulkCandidateRanker, BulkRankingContext, RoutingCandidate, RoutingCandidateSource,
};
use kudicall_domain::calls::{BulkDispatchCandidate, BulkTarget};
use kudicall_domain::error::DomainError;
use rust_decimal::Decimal;
use sqlx::PgPool;
use uuid::Uuid;

use crate::postgres::map_sqlx;

/// Postgres-backed adapter for [`BulkCandidateRanker`] and
/// [`RoutingCandidateSource`].
pub struct PgCandidateRepository {
    pool: PgPool,
}

impl PgCandidateRepository {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Shared implementation behind [`BulkCandidateRanker::rank_for_keyword`]:
    /// fetch the eligible pool (identical to what [`RoutingCandidateSource`]
    /// would return for the same keyword), then apply B1's score-based
    /// reordering and cap on top.
    async fn rank_eligible_stores(
        &self,
        keyword_name: &str,
        ctx: &BulkRankingContext,
    ) -> Result<Vec<BulkDispatchCandidate>, DomainError> {
        let stores = fetch_eligible_stores(&self.pool, keyword_name).await?;
        if stores.is_empty() {
            return Ok(Vec::new());
        }

        let store_ids: Vec<Uuid> = stores.iter().map(|store| store.store_id).collect();
        let team_rows = fetch_team_members(&self.pool, &store_ids).await?;
        let product_rows = fetch_active_product_names(&self.pool, &store_ids).await?;

        let mut products_by_store: HashMap<Uuid, Vec<String>> = HashMap::new();
        for row in product_rows {
            products_by_store
                .entry(row.store_id)
                .or_default()
                .push(row.name);
        }

        // `ctx.requires_escrow` is intentionally not read here — see this
        // module's doc comment on the escrow no-op.
        let mut scored: Vec<(EligibleStoreRow, Decimal, Vec<UserId>)> = stores
            .into_iter()
            .map(|store| {
                let empty = Vec::new();
                let product_names = products_by_store.get(&store.store_id).unwrap_or(&empty);
                let score = relevance_score(keyword_name, &ctx.request_description, product_names);
                let user_ids = build_user_ids(store.owner_user_id, store.store_id, &team_rows);
                (store, score, user_ids)
            })
            .collect();

        scored.sort_by(|(store_a, score_a, _), (store_b, score_b, _)| {
            score_b
                .cmp(score_a)
                .then_with(|| store_a.created_at.cmp(&store_b.created_at))
                .then_with(|| store_a.store_id.cmp(&store_b.store_id))
        });
        scored.truncate(ctx.pool_cap as usize);

        Ok(scored
            .into_iter()
            .map(|(store, score, user_ids)| BulkDispatchCandidate {
                store_id: StoreId::from_uuid(store.store_id),
                user_ids,
                relevance_score: score,
                outcome: None,
                ring_started_at: None,
                ring_ended_at: None,
            })
            .collect())
    }
}

/// One eligible store, before any B1-only scoring. Shared by both ports so
/// eligibility cannot drift between B1's ranking and B2's preview.
struct EligibleStoreRow {
    store_id: Uuid,
    owner_user_id: Uuid,
    name: String,
    created_at: DateTime<Utc>,
}

/// One `(store_id, user_id)` team-membership row.
struct TeamMemberRow {
    store_id: Uuid,
    user_id: Uuid,
}

/// One active product's name, for scoring only (never returned to a caller).
struct ProductNameRow {
    store_id: Uuid,
    name: String,
}

/// Active store, with at least one active product matching `name_pattern`
/// (case-insensitive substring) and at least one callable owner/team member.
/// Ordered by `(created_at, id)` — a stable base order both B1 (which
/// re-sorts by score) and B2 (which uses this order directly) build on
/// deterministically.
///
/// The `%...%` wildcarding is built by Postgres's own `||` operator over a
/// bound parameter, not by concatenating the query text in Rust — no
/// string-built SQL.
async fn fetch_eligible_stores(
    pool: &PgPool,
    name_pattern: &str,
) -> Result<Vec<EligibleStoreRow>, DomainError> {
    sqlx::query_as!(
        EligibleStoreRow,
        r#"
        SELECT
            s.id AS store_id,
            s.owner_user_id AS owner_user_id,
            s.name AS name,
            s.created_at AS created_at
        FROM stores s
        WHERE s.status = 'active'
          AND EXISTS (
              SELECT 1 FROM products p
              WHERE p.store_id = s.id
                AND p.is_active
                AND p.name ILIKE '%' || $1 || '%'
          )
          AND EXISTS (
              SELECT 1
              FROM (
                  SELECT s.owner_user_id AS user_id
                  UNION
                  SELECT stm.user_id FROM store_team_members stm WHERE stm.store_id = s.id
              ) team
              JOIN device_tokens dt ON dt.user_id = team.user_id
              WHERE dt.token <> ''
          )
        ORDER BY s.created_at, s.id
        "#,
        name_pattern,
    )
    .fetch_all(pool)
    .await
    .map_err(map_sqlx)
}

/// Every `store_team_members` row for the given stores, ordered by
/// `(store_id, user_id)` so callers can build a deterministic recipient list.
async fn fetch_team_members(
    pool: &PgPool,
    store_ids: &[Uuid],
) -> Result<Vec<TeamMemberRow>, DomainError> {
    if store_ids.is_empty() {
        return Ok(Vec::new());
    }
    sqlx::query_as!(
        TeamMemberRow,
        r#"
        SELECT store_id, user_id
        FROM store_team_members
        WHERE store_id = ANY($1::uuid[])
        ORDER BY store_id, user_id
        "#,
        store_ids,
    )
    .fetch_all(pool)
    .await
    .map_err(map_sqlx)
}

/// Every active product's name for the given stores, for B1's relevance
/// scoring only.
async fn fetch_active_product_names(
    pool: &PgPool,
    store_ids: &[Uuid],
) -> Result<Vec<ProductNameRow>, DomainError> {
    if store_ids.is_empty() {
        return Ok(Vec::new());
    }
    sqlx::query_as!(
        ProductNameRow,
        r#"
        SELECT store_id, name
        FROM products
        WHERE store_id = ANY($1::uuid[]) AND is_active
        "#,
        store_ids,
    )
    .fetch_all(pool)
    .await
    .map_err(map_sqlx)
}

/// The active keyword's name, or `None` if `keyword_id` does not name a
/// currently-active keyword. Never fabricated: an unknown/inactive keyword
/// yields no candidates rather than an invented name.
async fn fetch_active_keyword_name(
    pool: &PgPool,
    keyword_id: KeywordId,
) -> Result<Option<String>, DomainError> {
    let row = sqlx::query!(
        "SELECT name FROM keywords WHERE id = $1 AND is_active",
        keyword_id.as_uuid(),
    )
    .fetch_optional(pool)
    .await
    .map_err(map_sqlx)?;
    Ok(row.map(|row| row.name))
}

/// This candidate's recipient list: the store's owner first, then every
/// distinct team member in ascending `user_id` order — deterministic and
/// deduplicated (a `store_team_members` row that happens to name the owner
/// again is skipped, not double-rung).
fn build_user_ids(owner_user_id: Uuid, store_id: Uuid, team_rows: &[TeamMemberRow]) -> Vec<UserId> {
    let mut seen = HashSet::new();
    seen.insert(owner_user_id);
    let mut user_ids = vec![UserId::from_uuid(owner_user_id)];
    for row in team_rows.iter().filter(|row| row.store_id == store_id) {
        if seen.insert(row.user_id) {
            user_ids.push(UserId::from_uuid(row.user_id));
        }
    }
    user_ids
}

/// B1's relevance score for one store: ten points for every active product
/// whose name contains the keyword's name, plus one point for every distinct
/// word (three characters or longer) of the caller's free-text request that
/// also appears in an active product's name. Both terms are plain integer
/// counts, converted to [`Decimal`] only at the end — no `f64` anywhere.
fn relevance_score(
    keyword_name: &str,
    request_description: &str,
    product_names: &[String],
) -> Decimal {
    let keyword_needle = keyword_name.to_lowercase();
    let keyword_hits = product_names
        .iter()
        .filter(|name| name.to_lowercase().contains(&keyword_needle))
        .count();

    let description_words: HashSet<String> = request_description
        .split_whitespace()
        .map(|word| word.to_lowercase())
        .filter(|word| word.len() >= 3)
        .collect();
    let description_hits = description_words
        .iter()
        .filter(|word| {
            product_names
                .iter()
                .any(|name| name.to_lowercase().contains(word.as_str()))
        })
        .count();

    Decimal::from((keyword_hits * 10 + description_hits) as i64)
}

#[async_trait]
impl BulkCandidateRanker for PgCandidateRepository {
    async fn rank_for_keyword(
        &self,
        keyword_id: KeywordId,
        ctx: &BulkRankingContext,
    ) -> Result<Vec<BulkDispatchCandidate>, DomainError> {
        let Some(keyword_name) = fetch_active_keyword_name(&self.pool, keyword_id).await? else {
            return Ok(Vec::new());
        };
        self.rank_eligible_stores(&keyword_name, ctx).await
    }

    /// Always returns an empty pool — category candidate selection has no
    /// data source in this schema. See this module's doc comment.
    async fn rank_for_category(
        &self,
        _category_id: i32,
        _ctx: &BulkRankingContext,
    ) -> Result<Vec<BulkDispatchCandidate>, DomainError> {
        Ok(Vec::new())
    }
}

#[async_trait]
impl RoutingCandidateSource for PgCandidateRepository {
    async fn preview(
        &self,
        target: BulkTarget,
        limit: u32,
    ) -> Result<Vec<RoutingCandidate>, DomainError> {
        let keyword_id = match target {
            // No data source for category eligibility in this schema — see
            // this module's doc comment.
            BulkTarget::Category(_) => return Ok(Vec::new()),
            BulkTarget::Keyword(keyword_id) => keyword_id,
        };
        let Some(keyword_name) = fetch_active_keyword_name(&self.pool, keyword_id).await? else {
            return Ok(Vec::new());
        };
        let stores = fetch_eligible_stores(&self.pool, &keyword_name).await?;
        Ok(stores
            .into_iter()
            .take(limit as usize)
            .map(|store| RoutingCandidate {
                store_id: StoreId::from_uuid(store.store_id),
                rating_score: None,
                distance_km: None,
                response_rate: None,
                snapshot_name: Some(store.name),
                snapshot_image_url: None,
            })
            .collect())
    }
}
