use crate::config::Config;
use crate::db::DbPool;
use crate::handlers::ws_handler::{SendText, UserConnMap, WsOutgoingMessage};
use crate::models::call::ParticipantProfile;
use crate::services::call::notification::CallNotificationService;
use chrono::Utc;
use dashmap::DashMap;
use log::info;
use rand::seq::SliceRandom;
use serde::{Deserialize, Serialize};
use sqlx::Row;
use std::sync::Arc;
use tokio::sync::mpsc;
use uuid::Uuid;

// ---------------------------------------------------------------------------
// Public types
// ---------------------------------------------------------------------------

pub type BulkDispatchSignalMap =
    Arc<DashMap<String, mpsc::UnboundedSender<BulkSignal>>>;

#[derive(Debug, Clone)]
pub enum BulkSignal {
    Accepted { vendor_user_id: String },
    Declined,
    Reviewing,  // Vendor opened the IncomingCall screen
    CallerHungUp,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DispatchQueueEntry {
    pub store_id: String,
    pub relevance_score: f64,
    pub user_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AttemptRecord {
    pub store_id: String,
    pub started_at: String,
    pub ended_at: String,
    pub outcome: String,
}

#[derive(Debug, Clone)]
pub struct BulkCallContext {
    pub channel_id: String,
    pub caller_id: String,
    pub call_type: String,
    pub id_type: String,
    pub callee_id: String,
    pub intent_type: Option<String>,
    pub request_description: Option<String>,
    pub urgency_level: Option<String>,
    pub is_one_time: Option<bool>,
    pub location_type: Option<String>,
    pub frequency_type: Option<String>,
    pub call_request_images: Option<Vec<String>>,
    pub caller_name: Option<String>,
    pub caller_full_name: Option<String>,
    pub caller_profile_image_url: Option<String>,
}

// ---------------------------------------------------------------------------
// Internal data — full vendor record produced by Stage 1
// ---------------------------------------------------------------------------

struct EligibleStore {
    store_id: Uuid,
    store_name: String,
    owner_id: Uuid,
    latitude: Option<f64>,
    longitude: Option<f64>,
    /// Owner + active team member UUIDs (resolved after Stage 1 SQL).
    user_ids: Vec<String>,
    // Stage 2 fields
    offline_calls_enabled: bool,
    is_ai_assistant: bool,
    escrow_enabled: bool,
    // Stage 3 ranking signals (raw, normalized in Stage 3)
    keyword_score: f64,
    avg_rating: f64,
    recent_order_count: i64,
    recent_call_count: i64,
    total_revenue: f64,
    team_size: i64,
    response_rate: f64,
}

// ---------------------------------------------------------------------------
// Public entry points
// ---------------------------------------------------------------------------

pub async fn build_keyword_candidates(
    pool: &DbPool,
    keyword_id: Uuid,
    request_description: &str,
    pool_cap: usize,
    caller_latitude: Option<f64>,
    caller_longitude: Option<f64>,
    requires_escrow: bool,
    user_map: &UserConnMap,
) -> Result<Vec<DispatchQueueEntry>, Box<dyn std::error::Error + Send + Sync>> {
    // Stage 1 — eligibility hard filters
    let eligible = stage1_keyword_eligibility(pool, keyword_id, pool_cap).await?;

    // Stage 2 — availability dynamic filters
    let available = stage2_availability(eligible, user_map, requires_escrow);

    // Stage 3 — score + rank + rotate
    let queue = stage3_rank(pool, available, request_description, pool_cap, caller_latitude, caller_longitude, true).await;

    Ok(queue)
}

pub async fn build_category_candidates(
    pool: &DbPool,
    category_id: i32,
    request_description: &str,
    pool_cap: usize,
    caller_latitude: Option<f64>,
    caller_longitude: Option<f64>,
    requires_escrow: bool,
    user_map: &UserConnMap,
) -> Result<Vec<DispatchQueueEntry>, Box<dyn std::error::Error + Send + Sync>> {
    // Stage 1 — eligibility hard filters
    let eligible = stage1_category_eligibility(pool, category_id, pool_cap).await?;

    // Stage 2 — availability dynamic filters
    let available = stage2_availability(eligible, user_map, requires_escrow);

    // Stage 3 — score + rank + rotate
    let queue = stage3_rank(pool, available, request_description, pool_cap, caller_latitude, caller_longitude, false).await;

    Ok(queue)
}

// ---------------------------------------------------------------------------
// Stage 1 — Eligibility (hard SQL filters)
// Hard filters applied here:
//   active store, cooldown exclusion, plus whatever vendor_eligibility_rules
//   currently has switched on (KYC, keyword/product tag, vendor agreement,
//   availability, business hours) via keyword_public_stores /
//   category_public_stores — see migration 20260811060000. Keeping the rule
//   in the view, not here, is what stops this query and the listing screens
//   from disagreeing about who is eligible.
// ---------------------------------------------------------------------------

async fn stage1_keyword_eligibility(
    pool: &DbPool,
    keyword_id: Uuid,
    pool_cap: usize,
) -> Result<Vec<EligibleStore>, Box<dyn std::error::Error + Send + Sync>> {
    let limit = (pool_cap * 3) as i64;

    let rows = sqlx::query(
        r#"
        WITH cooldown AS (
            SELECT DISTINCT elem->>'store_id' AS store_id
            FROM calls c, jsonb_array_elements(c.attempt_history) AS elem
            WHERE c.attempt_history IS NOT NULL
              AND jsonb_array_length(c.attempt_history) > 0
              AND c.created_at > NOW() - INTERVAL '5 minutes'
              AND elem->>'outcome' IN ('declined', 'timeout')
              AND elem->>'store_id' IS NOT NULL
              AND length(elem->>'store_id') = 36
        ),
        response_rate AS (
            SELECT
                elem->>'store_id'                                                          AS store_id,
                CAST(SUM(CASE WHEN elem->>'outcome' = 'accepted' THEN 1.0 ELSE 0.0 END)
                    AS FLOAT8) / NULLIF(COUNT(*), 0)                                      AS rate
            FROM calls c, jsonb_array_elements(c.attempt_history) AS elem
            WHERE c.attempt_history IS NOT NULL
              AND jsonb_array_length(c.attempt_history) > 0
              AND c.created_at > NOW() - INTERVAL '30 days'
              AND elem->>'store_id' IS NOT NULL
              AND length(elem->>'store_id') = 36
            GROUP BY elem->>'store_id'
        )
        SELECT
            s.id                                                        AS store_id,
            s.name                                                      AS store_name,
            s.owner_id                                                  AS owner_id,
            s.latitude                                                  AS latitude,
            s.longitude                                                 AS longitude,
            s.escrow_enabled                                            AS escrow_enabled,
            CAST(COALESCE(ks.relevance_score, 0) AS FLOAT8)            AS keyword_score,
            CAST(COALESCE(ar.avg_rating, 0) AS FLOAT8)                 AS avg_rating,
            COALESCE(ro.order_count, 0)::bigint                         AS recent_order_count,
            COALESCE(rc.call_count, 0)::bigint                          AS recent_call_count,
            CAST(COALESCE(sr.total_revenue, 0) AS FLOAT8)              AS total_revenue,
            COALESCE(tm.member_count, 1)::bigint                        AS team_size,
            CAST(COALESCE(rr.rate, 0) AS FLOAT8)                       AS response_rate,
            COALESCE(cs.offline_calls_enabled, false)                   AS offline_calls_enabled,
            COALESCE(cs.is_ai_assistant, false)                         AS is_ai_assistant
        FROM keyword_public_stores ks
        JOIN stores s ON s.id = ks.store_id
        LEFT JOIN call_settings cs ON cs.user_id = s.owner_id
        LEFT JOIN (
            SELECT store_id, AVG(rating) AS avg_rating
            FROM store_reviews GROUP BY store_id
        ) ar ON ar.store_id = s.id
        LEFT JOIN (
            SELECT store_id, COUNT(*) AS order_count
            FROM orders
            WHERE created_at > NOW() - INTERVAL '30 days'
            GROUP BY store_id
        ) ro ON ro.store_id = s.id
        LEFT JOIN (
            SELECT store_id, COUNT(*) AS call_count
            FROM calls
            WHERE status = 'accepted'
              AND created_at > NOW() - INTERVAL '30 days'
              AND store_id IS NOT NULL
            GROUP BY store_id
        ) rc ON rc.store_id = s.id::text
        LEFT JOIN (
            SELECT store_id, CAST(COALESCE(SUM(total_amount), 0) AS FLOAT8) AS total_revenue
            FROM orders GROUP BY store_id
        ) sr ON sr.store_id = s.id
        LEFT JOIN (
            SELECT store_id, COUNT(*) AS member_count
            FROM store_team_members
            WHERE status = 'active'
            GROUP BY store_id
        ) tm ON tm.store_id = s.id
        LEFT JOIN response_rate rr ON rr.store_id = s.id::text
        WHERE ks.keyword_id = $1
          AND s.status = 'active'
          AND s.id::text NOT IN (SELECT store_id FROM cooldown)
          -- Exclude stores with no callable team members (owner or team members with push tokens)
          AND EXISTS (
              SELECT 1
              FROM (
                  -- Get owner
                  SELECT s.owner_id AS user_id
                  UNION
                  -- Get active team members
                  SELECT stm.user_id
                  FROM store_team_members stm
                  WHERE stm.store_id = s.id
                    AND stm.status = 'active'
              ) team
              JOIN user_devices ud ON ud.user_id = team.user_id
              WHERE (
                  (ud.voip_token IS NOT NULL AND ud.voip_token != '')
                  OR (ud.fcm_token IS NOT NULL AND ud.fcm_token != '')
              )
              LIMIT 1
          )
        ORDER BY ks.relevance_score DESC
        LIMIT $2
        "#,
    )
    .bind(keyword_id)
    .bind(limit)
    .fetch_all(pool)
    .await?;

    parse_and_resolve(pool, rows, true).await
}

async fn stage1_category_eligibility(
    pool: &DbPool,
    category_id: i32,
    pool_cap: usize,
) -> Result<Vec<EligibleStore>, Box<dyn std::error::Error + Send + Sync>> {
    let limit = (pool_cap * 3) as i64;

    let rows = sqlx::query(
        r#"
        WITH cooldown AS (
            SELECT DISTINCT elem->>'store_id' AS store_id
            FROM calls c, jsonb_array_elements(c.attempt_history) AS elem
            WHERE c.attempt_history IS NOT NULL
              AND jsonb_array_length(c.attempt_history) > 0
              AND c.created_at > NOW() - INTERVAL '5 minutes'
              AND elem->>'outcome' IN ('declined', 'timeout')
              AND elem->>'store_id' IS NOT NULL
              AND length(elem->>'store_id') = 36
        ),
        response_rate AS (
            SELECT
                elem->>'store_id'                                                          AS store_id,
                CAST(SUM(CASE WHEN elem->>'outcome' = 'accepted' THEN 1.0 ELSE 0.0 END)
                    AS FLOAT8) / NULLIF(COUNT(*), 0)                                      AS rate
            FROM calls c, jsonb_array_elements(c.attempt_history) AS elem
            WHERE c.attempt_history IS NOT NULL
              AND jsonb_array_length(c.attempt_history) > 0
              AND c.created_at > NOW() - INTERVAL '30 days'
              AND elem->>'store_id' IS NOT NULL
              AND length(elem->>'store_id') = 36
            GROUP BY elem->>'store_id'
        )
        SELECT
            s.id                                                        AS store_id,
            s.name                                                      AS store_name,
            s.owner_id                                                  AS owner_id,
            s.latitude                                                  AS latitude,
            s.longitude                                                 AS longitude,
            s.escrow_enabled                                            AS escrow_enabled,
            CAST(COALESCE(ar.avg_rating, 0) AS FLOAT8)                 AS avg_rating,
            COALESCE(ro.order_count, 0)::bigint                         AS recent_order_count,
            COALESCE(rc.call_count, 0)::bigint                          AS recent_call_count,
            CAST(COALESCE(sr.total_revenue, 0) AS FLOAT8)              AS total_revenue,
            COALESCE(tm.member_count, 1)::bigint                        AS team_size,
            CAST(COALESCE(rr.rate, 0) AS FLOAT8)                       AS response_rate,
            COALESCE(cs.offline_calls_enabled, false)                   AS offline_calls_enabled,
            COALESCE(cs.is_ai_assistant, false)                         AS is_ai_assistant
        FROM category_public_stores sca
        JOIN stores s ON s.id = sca.store_id
        LEFT JOIN call_settings cs ON cs.user_id = s.owner_id
        LEFT JOIN (
            SELECT store_id, AVG(rating) AS avg_rating
            FROM store_reviews GROUP BY store_id
        ) ar ON ar.store_id = s.id
        LEFT JOIN (
            SELECT store_id, COUNT(*) AS order_count
            FROM orders
            WHERE created_at > NOW() - INTERVAL '30 days'
            GROUP BY store_id
        ) ro ON ro.store_id = s.id
        LEFT JOIN (
            SELECT store_id, COUNT(*) AS call_count
            FROM calls
            WHERE status = 'accepted'
              AND created_at > NOW() - INTERVAL '30 days'
              AND store_id IS NOT NULL
            GROUP BY store_id
        ) rc ON rc.store_id = s.id::text
        LEFT JOIN (
            SELECT store_id, CAST(COALESCE(SUM(total_amount), 0) AS FLOAT8) AS total_revenue
            FROM orders GROUP BY store_id
        ) sr ON sr.store_id = s.id
        LEFT JOIN (
            SELECT store_id, COUNT(*) AS member_count
            FROM store_team_members
            WHERE status = 'active'
            GROUP BY store_id
        ) tm ON tm.store_id = s.id
        LEFT JOIN response_rate rr ON rr.store_id = s.id::text
        WHERE sca.category_id = $1
          AND s.status = 'active'
          AND s.id::text NOT IN (SELECT store_id FROM cooldown)
          -- Exclude stores with no callable team members (owner or team members with push tokens)
          AND EXISTS (
              SELECT 1
              FROM (
                  -- Get owner
                  SELECT s.owner_id AS user_id
                  UNION
                  -- Get active team members
                  SELECT stm.user_id
                  FROM store_team_members stm
                  WHERE stm.store_id = s.id
                    AND stm.status = 'active'
              ) team
              JOIN user_devices ud ON ud.user_id = team.user_id
              WHERE (
                  (ud.voip_token IS NOT NULL AND ud.voip_token != '')
                  OR (ud.fcm_token IS NOT NULL AND ud.fcm_token != '')
              )
              LIMIT 1
          )
        LIMIT $2
        "#,
    )
    .bind(category_id)
    .bind(limit)
    .fetch_all(pool)
    .await?;

    parse_and_resolve(pool, rows, false).await
}

/// Parse raw DB rows into `EligibleStore` structs and batch-fetch user_ids.
async fn parse_and_resolve(
    pool: &DbPool,
    rows: Vec<sqlx::postgres::PgRow>,
    has_keyword_score: bool,
) -> Result<Vec<EligibleStore>, Box<dyn std::error::Error + Send + Sync>> {
    let mut stores: Vec<EligibleStore> = Vec::with_capacity(rows.len());

    for row in &rows {
        let store_id: Uuid = row.try_get("store_id")?;
        let owner_id: Uuid = row.try_get("owner_id")?;
        stores.push(EligibleStore {
            store_id,
            store_name: row.try_get("store_name")?,
            owner_id,
            latitude: row.try_get("latitude").unwrap_or(None),
            longitude: row.try_get("longitude").unwrap_or(None),
            user_ids: vec![owner_id.to_string()],
            offline_calls_enabled: row.try_get("offline_calls_enabled").unwrap_or(false),
            is_ai_assistant: row.try_get("is_ai_assistant").unwrap_or(false),
            escrow_enabled: row.try_get("escrow_enabled").unwrap_or(false),
            keyword_score: if has_keyword_score {
                row.try_get("keyword_score").unwrap_or(0.0)
            } else {
                0.0
            },
            avg_rating: row.try_get("avg_rating").unwrap_or(0.0),
            recent_order_count: row.try_get("recent_order_count").unwrap_or(0),
            recent_call_count: row.try_get("recent_call_count").unwrap_or(0),
            total_revenue: row.try_get("total_revenue").unwrap_or(0.0),
            team_size: row.try_get("team_size").unwrap_or(1),
            response_rate: row.try_get("response_rate").unwrap_or(0.0),
        });
    }

    if stores.is_empty() {
        return Ok(stores);
    }

    // Batch-fetch active team members for all eligible stores in one query.
    let store_ids: Vec<Uuid> = stores.iter().map(|s| s.store_id).collect();
    if let Ok(team_rows) = sqlx::query(
        "SELECT store_id, user_id FROM store_team_members WHERE store_id = ANY($1) AND status = 'active'",
    )
    .bind(&store_ids)
    .fetch_all(pool)
    .await
    {
        for trow in team_rows {
            let sid: Uuid = trow.try_get("store_id").unwrap_or_default();
            let uid: Uuid = trow.try_get("user_id").unwrap_or_default();
            let uid_str = uid.to_string();
            if let Some(store) = stores.iter_mut().find(|s| s.store_id == sid) {
                if !store.user_ids.contains(&uid_str) {
                    store.user_ids.push(uid_str);
                }
            }
        }
    }

    Ok(stores)
}

// ---------------------------------------------------------------------------
// Stage 2 — Availability (pure Rust, no DB)
// Filters:
//   1. Escrow: exclude store if caller requires escrow and store doesn't support it.
//   2. Reachability: exclude stores where no user is online AND offline_calls_enabled = false.
//   3. Human first: sort human vendors before AI-assistant vendors.
// ---------------------------------------------------------------------------

fn stage2_availability(
    mut stores: Vec<EligibleStore>,
    user_map: &UserConnMap,
    requires_escrow: bool,
) -> Vec<EligibleStore> {
    stores.retain(|store| {
        // Escrow filter.
        if requires_escrow && !store.escrow_enabled {
            return false;
        }

        // Reachability: at least one team member is online OR offline calls enabled.
        let any_online = store.user_ids.iter().any(|uid| user_map.contains_key(uid.as_str()));
        if !any_online && !store.offline_calls_enabled {
            return false;
        }

        true
    });

    // Human-first: stable sort puts humans (is_ai_assistant = false) before AI vendors.
    stores.sort_by_key(|s| if s.is_ai_assistant { 1u8 } else { 0u8 });

    stores
}

// ---------------------------------------------------------------------------
// Stage 3 — Ranking (scoring + fair rotation)
// Spec weights:
//   25% Response Rate | 20% Average Rating | 15% Recent Orders
//   15% Recent Calls  | 10% Distance       | 10% Revenue | 5% Team Size
// ---------------------------------------------------------------------------

async fn stage3_rank(
    pool: &DbPool,
    stores: Vec<EligibleStore>,
    request_description: &str,
    pool_cap: usize,
    caller_lat: Option<f64>,
    caller_lon: Option<f64>,
    is_keyword_call: bool,
) -> Vec<DispatchQueueEntry> {
    if stores.is_empty() {
        return vec![];
    }

    // Pool-level values for log-normalization.
    let order_vals: Vec<f64> = stores.iter().map(|s| s.recent_order_count as f64).collect();
    let call_vals:  Vec<f64> = stores.iter().map(|s| s.recent_call_count as f64).collect();
    let rev_vals:   Vec<f64> = stores.iter().map(|s| s.total_revenue).collect();
    let team_vals:  Vec<f64> = stores.iter().map(|s| s.team_size as f64).collect();

    let norm_orders = log_normalize(&order_vals);
    let norm_calls  = log_normalize(&call_vals);
    let norm_rev    = log_normalize(&rev_vals);
    let norm_team   = log_normalize(&team_vals);

    let mut scored: Vec<(f64, &EligibleStore)> = Vec::with_capacity(stores.len());

    for (i, store) in stores.iter().enumerate() {
        // Text relevance: checked per-store against caller's request description.
        let text_score = score_text_relevance(request_description, &store.store_name, pool, store.store_id).await;

        // Distance: 0–1 (closer = higher). Neutral 0.5 when no location.
        let dist_score = match (caller_lat, caller_lon, store.latitude, store.longitude) {
            (Some(clat), Some(clon), Some(slat), Some(slon)) => {
                let km = haversine_km(clat, clon, slat, slon);
                distance_score(km, 50.0)
            }
            _ => 0.5,
        };

        // Spec weights: 25/20/15/15/10/10/5
        // For keyword calls, blend keyword pre-score into the rating slot
        // (keyword_score already encodes relevance in [0,1]).
        let rating_score = (store.avg_rating / 5.0).min(1.0);
        let blended_rating = if is_keyword_call {
            0.6 * rating_score + 0.4 * store.keyword_score.min(1.0)
        } else {
            rating_score
        };

        let score = 0.25 * store.response_rate.min(1.0)
            + 0.20 * blended_rating
            + 0.15 * norm_orders[i]
            + 0.15 * norm_calls[i]
            + 0.10 * dist_score
            + 0.10 * norm_rev[i]
            + 0.05 * norm_team[i];

        // Text relevance modulates the final score: a store with zero keyword
        // overlap gets a 30% penalty; full overlap gets a 10% boost.
        let text_multiplier = 0.7 + 0.3 * text_score;
        scored.push((score * text_multiplier, store));
    }

    // Sort descending.
    scored.sort_by(|(a, _), (b, _)| b.partial_cmp(a).unwrap_or(std::cmp::Ordering::Equal));
    scored.truncate(pool_cap);

    // Fair rotation: shuffle within 0.05-wide score bands.
    const BAND: f64 = 0.05;
    let mut rng = rand::thread_rng();
    let mut i = 0;
    while i < scored.len() {
        let base = scored[i].0;
        let mut j = i + 1;
        while j < scored.len() && (base - scored[j].0).abs() <= BAND {
            j += 1;
        }
        scored[i..j].shuffle(&mut rng);
        i = j;
    }

    scored
        .into_iter()
        .map(|(score, store)| DispatchQueueEntry {
            store_id: store.store_id.to_string(),
            relevance_score: score,
            user_ids: store.user_ids.clone(),
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Math helpers
// ---------------------------------------------------------------------------

fn log_normalize(values: &[f64]) -> Vec<f64> {
    let max_log = values
        .iter()
        .map(|&v| (v.max(0.0) + 1.0).ln())
        .fold(0.0_f64, f64::max);
    if max_log == 0.0 {
        return vec![0.0; values.len()];
    }
    values
        .iter()
        .map(|&v| (v.max(0.0) + 1.0).ln() / max_log)
        .collect()
}

fn haversine_km(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    const R: f64 = 6371.0;
    let dlat = (lat2 - lat1).to_radians();
    let dlon = (lon2 - lon1).to_radians();
    let a = (dlat / 2.0).sin().powi(2)
        + lat1.to_radians().cos() * lat2.to_radians().cos() * (dlon / 2.0).sin().powi(2);
    2.0 * R * a.sqrt().asin()
}

fn distance_score(km: f64, max_km: f64) -> f64 {
    (1.0 - (km / max_km).min(1.0)).max(0.0)
}

// ---------------------------------------------------------------------------
// Text relevance
// ---------------------------------------------------------------------------

async fn score_text_relevance(
    request_description: &str,
    store_name: &str,
    pool: &DbPool,
    store_id: Uuid,
) -> f64 {
    const STOP: &[&str] = &[
        "i", "a", "an", "the", "to", "for", "in", "of", "and", "or", "is", "it", "my", "me",
    ];
    let query_tokens: std::collections::HashSet<String> = request_description
        .split_whitespace()
        .map(|w| w.to_lowercase().trim_matches(|c: char| !c.is_alphanumeric()).to_string())
        .filter(|w| w.len() > 2 && !STOP.contains(&w.as_str()))
        .collect();

    if query_tokens.is_empty() {
        return 0.0;
    }

    let mut catalog = store_name.to_lowercase();

    if let Ok(rows) = sqlx::query_scalar::<_, String>(
        "SELECT COALESCE(name,'') || ' ' || COALESCE(description,'') FROM products WHERE store_id = $1 LIMIT 30",
    )
    .bind(store_id)
    .fetch_all(pool)
    .await
    {
        for r in rows { catalog.push(' '); catalog.push_str(&r.to_lowercase()); }
    }

    if let Ok(rows) = sqlx::query_scalar::<_, String>(
        "SELECT COALESCE(service_name,'') || ' ' || COALESCE(description,'') FROM services WHERE store_id = $1 LIMIT 30",
    )
    .bind(store_id)
    .fetch_all(pool)
    .await
    {
        for r in rows { catalog.push(' '); catalog.push_str(&r.to_lowercase()); }
    }

    let catalog_tokens: std::collections::HashSet<String> = catalog
        .split_whitespace()
        .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()).to_string())
        .filter(|w| w.len() > 2)
        .collect();

    let hits = query_tokens.intersection(&catalog_tokens).count();
    hits as f64 / query_tokens.len() as f64
}

// ---------------------------------------------------------------------------
// Sequential dispatch loop (unchanged)
// ---------------------------------------------------------------------------

pub async fn run_bulk_dispatch(
    mut rx: mpsc::UnboundedReceiver<BulkSignal>,
    queue: Vec<DispatchQueueEntry>,
    ctx: BulkCallContext,
    pool: DbPool,
    config: Arc<Config>,
    user_map: UserConnMap,
    signal_map: BulkDispatchSignalMap,
    notification_service: Arc<CallNotificationService>,
) {
    let vendor_timeout = config.direct_call.bulk_dispatch_vendor_timeout_secs;
    let channel_id = ctx.channel_id.clone();

    if queue.is_empty() {
        send_dispatch_failed(&user_map, &ctx.caller_id, &channel_id, "no_vendors_available");
        persist_final_status(&pool, &channel_id, "no_vendors_available").await;
        signal_map.remove(&channel_id);
        return;
    }

    send_ws(
        &user_map,
        &ctx.caller_id,
        &WsOutgoingMessage::CallDispatchingStarted {
            event_id: Uuid::new_v4(),
            batch_id: None, // Legacy bulk dispatch doesn't use batch_id
            channel_id: channel_id.clone(),
            queue_size: queue.len() as i32,
            revision: 1,
        },
    );

    let mut attempt_history: Vec<AttemptRecord> = Vec::new();
    let mut accepted = false;
    let mut caller_hung_up = false;

    let mut i = 0usize;
    while i < queue.len() {
        let candidate = &queue[i];

        let _ = sqlx::query(
            "UPDATE calls SET current_attempt_index = $1 WHERE channel_id = $2",
        )
        .bind(i as i32)
        .bind(&channel_id)
        .execute(&pool)
        .await;

        let started_at = Utc::now();
        info!(
            "[BulkDispatch] channel={} attempt={}/{} store={}",
            channel_id,
            i + 1,
            queue.len(),
            candidate.store_id
        );

        ring_vendor(&ctx, candidate, &pool, &config, &user_map, &notification_service).await;

        let outcome = tokio::select! {
            _ = tokio::time::sleep(tokio::time::Duration::from_secs(vendor_timeout)) => {
                info!("[BulkDispatch] channel={} store={} timed out", channel_id, candidate.store_id);
                end_vendor_ring(&user_map, candidate, &channel_id, "timeout");
                "timeout"
            }
            signal = rx.recv() => {
                match signal {
                    Some(BulkSignal::Accepted { ref vendor_user_id }) => {
                        info!("[BulkDispatch] channel={} accepted by {}", channel_id, vendor_user_id);
                        accepted = true;
                        notify_caller_connected(&ctx, candidate, vendor_user_id, &pool, &config, &user_map).await;
                        "accepted"
                    }
                    Some(BulkSignal::Declined) => {
                        info!("[BulkDispatch] channel={} store={} declined", channel_id, candidate.store_id);
                        end_vendor_ring(&user_map, candidate, &channel_id, "declined");
                        "declined"
                    }
                    Some(BulkSignal::Reviewing) => {
                        info!("[BulkDispatch] channel={} store={} is reviewing", channel_id, candidate.store_id);
                        
                        // Fetch store name for the notification
                        let store_name: String = if let Ok(store_uuid) = Uuid::parse_str(&candidate.store_id) {
                            sqlx::query_scalar::<_, String>("SELECT name FROM stores WHERE id = $1")
                                .bind(store_uuid)
                                .fetch_optional(&pool)
                                .await
                                .unwrap_or(None)
                                .unwrap_or_else(|| "Vendor".to_string())
                        } else {
                            "Vendor".to_string()
                        };
                        
                        // Notify caller (UI update only)
                        send_ws(&user_map, &ctx.caller_id, &WsOutgoingMessage::VendorReviewing {
                            channel_id: channel_id.clone(),
                            vendor_name: store_name,
                            message: "The vendor is reviewing your request".to_string(),
                        });
                        
                        // IMPORTANT: Don't break! Keep waiting for timeout or accept/decline
                        continue;
                    }
                    Some(BulkSignal::CallerHungUp) | None => {
                        info!("[BulkDispatch] channel={} caller hung up", channel_id);
                        end_vendor_ring(&user_map, candidate, &channel_id, "cancelled");
                        caller_hung_up = true;
                        "cancelled"
                    }
                }
            }
        };

        attempt_history.push(AttemptRecord {
            store_id: candidate.store_id.clone(),
            started_at: started_at.to_rfc3339(),
            ended_at: Utc::now().to_rfc3339(),
            outcome: outcome.to_string(),
        });

        if accepted || caller_hung_up {
            break;
        }
        i += 1;
    }

    if let Ok(history_json) = serde_json::to_value(&attempt_history) {
        let _ = sqlx::query("UPDATE calls SET attempt_history = $1 WHERE channel_id = $2")
            .bind(history_json)
            .bind(&channel_id)
            .execute(&pool)
            .await;
    }

    if !accepted && !caller_hung_up {
        let reason = determine_failure_reason(&attempt_history);
        send_dispatch_failed(&user_map, &ctx.caller_id, &channel_id, reason);
        persist_final_status(&pool, &channel_id, reason).await;
    }

    signal_map.remove(&channel_id);
}

// ---------------------------------------------------------------------------
// Dispatch loop helpers
// ---------------------------------------------------------------------------

fn determine_failure_reason(history: &[AttemptRecord]) -> &'static str {
    if history.is_empty() { return "no_vendors_available"; }
    let has_declined = history.iter().any(|r| r.outcome == "declined");
    let has_timeout  = history.iter().any(|r| r.outcome == "timeout");
    match (has_declined, has_timeout) {
        (true, false) => "all_declined",
        (false, true) => "all_timed_out",
        _             => "mixed",
    }
}

fn send_ws(user_map: &UserConnMap, user_id: &str, msg: &WsOutgoingMessage) {
    if let Ok(json) = serde_json::to_string(msg) {
        if let Some(sessions) = user_map.get(user_id) {
            for s in sessions.iter() { s.do_send(SendText(json.clone())); }
        }
    }
}

fn send_dispatch_failed(user_map: &UserConnMap, caller_id: &str, channel_id: &str, reason: &str) {
    send_ws(user_map, caller_id, &WsOutgoingMessage::CallDispatchFailed {
        event_id: Uuid::new_v4(),
        batch_id: None, // Legacy bulk dispatch doesn't use batch_id
        channel_id: channel_id.to_string(),
        terminal_reason: reason.to_string(),
        message: reason.to_string(),
        tried_count: 0, // Will be overridden by caller if needed
        revision: 1,
    });
}

fn end_vendor_ring(user_map: &UserConnMap, candidate: &DispatchQueueEntry, channel_id: &str, reason: &str) {
    let msg = WsOutgoingMessage::CallEnded {
        channel_id: channel_id.to_string(),
        ended_by: "system".to_string(),
        reason: Some(reason.to_string()),
    };
    for uid in &candidate.user_ids { send_ws(user_map, uid, &msg); }
}

async fn persist_final_status(pool: &DbPool, channel_id: &str, status: &str) {
    let _ = sqlx::query("UPDATE calls SET status = $1 WHERE channel_id = $2")
        .bind(status)
        .bind(channel_id)
        .execute(pool)
        .await;
}

async fn ring_vendor(
    ctx: &BulkCallContext,
    candidate: &DispatchQueueEntry,
    pool: &DbPool,
    config: &Config,
    user_map: &UserConnMap,
    notification_service: &CallNotificationService,
) {
    let store_name: Option<String> = if let Ok(uuid) = Uuid::parse_str(&candidate.store_id) {
        sqlx::query_scalar::<_, String>("SELECT name FROM stores WHERE id = $1")
            .bind(uuid)
            .fetch_optional(pool)
            .await
            .unwrap_or(None)
    } else {
        None
    };

    for uid in &candidate.user_ids {
        let livekit_token = crate::utils::livekit::LiveKitTokenService::create_token(
            &config.direct_call.livekit_api_key,
            &config.direct_call.livekit_api_secret,
            uid,
            &ctx.channel_id,
            Some(3600),
        )
        .ok();

        send_ws(user_map, uid, &WsOutgoingMessage::IncomingCall {
            caller_id: ctx.caller_id.clone(),
            caller_name: ctx.caller_name.clone(),
            caller_full_name: ctx.caller_full_name.clone(),
            caller_profile_image_url: ctx.caller_profile_image_url.clone(),
            call_type: ctx.call_type.clone(),
            channel_id: ctx.channel_id.clone(),
            status: "ringing".to_string(),
            token: livekit_token,
            call_request: None,
            store_id: Some(candidate.store_id.clone()),
            store_name: store_name.clone(),
            intent_type: ctx.intent_type.clone(),
            request_description: ctx.request_description.clone(),
            urgency_level: ctx.urgency_level.clone(),
            is_one_time: ctx.is_one_time,
            location_type: ctx.location_type.clone(),
            frequency_type: ctx.frequency_type.clone(),
            call_request_images: ctx.call_request_images.clone(),
        });

        let notif_data = crate::models::call::CallNotificationData {
            callee_id: uid.clone(),
            caller_id: ctx.caller_id.clone(),
            caller_name: ctx.caller_name.clone(),
            caller_full_name: ctx.caller_full_name.clone(),
            caller_profile_image_url: ctx.caller_profile_image_url.clone(),
            call_type: ctx.call_type.clone(),
            channel_id: ctx.channel_id.clone(),
            call_request: None,
            store_id: Some(candidate.store_id.clone()),
            store_name: store_name.clone(),
            questionnaire: None,
            call_ui_type: Some("store".to_string()),
            call_uuid: None,
            token: None,
            intent_type: ctx.intent_type.clone(),
            request_description: ctx.request_description.clone(),
        };
        let svc = notification_service.clone();
        actix_rt::spawn(async move { svc.send_firebase_call_notification(&notif_data).await; });
    }
}

async fn notify_caller_connected(
    ctx: &BulkCallContext,
    candidate: &DispatchQueueEntry,
    vendor_user_id: &str,
    pool: &DbPool,
    config: &Config,
    user_map: &UserConnMap,
) {
    let caller_token = crate::utils::livekit::LiveKitTokenService::create_token(
        &config.direct_call.livekit_api_key,
        &config.direct_call.livekit_api_secret,
        &ctx.caller_id,
        &ctx.channel_id,
        Some(3600),
    )
    .ok();

    let profile: Option<ParticipantProfile> = if let Ok(uid) = Uuid::parse_str(vendor_user_id) {
        sqlx::query(
            "SELECT name, CONCAT(first_name,' ',last_name) AS full_name, profile_image_url FROM users WHERE id = $1",
        )
        .bind(uid)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten()
        .map(|r: sqlx::postgres::PgRow| ParticipantProfile {
            user_id: vendor_user_id.to_string(),
            store_id: Some(candidate.store_id.clone()),
            name: r.try_get("name").ok(),
            full_name: r.try_get("full_name").ok(),
            profile_image_url: r.try_get("profile_image_url").ok(),
        })
    } else {
        None
    };

    send_ws(user_map, &ctx.caller_id, &WsOutgoingMessage::CallStarted {
        channel_id: ctx.channel_id.clone(),
        status: "accepted".to_string(),
        callee_profiles: profile.into_iter().collect(),
        call_request: None,
        token: caller_token,
        id_type: Some(ctx.id_type.clone()),
    });

    let _ = sqlx::query(
        "UPDATE calls SET status = 'accepted', accepted_at = NOW() WHERE channel_id = $1",
    )
    .bind(&ctx.channel_id)
    .execute(pool)
    .await;
}

// ---------------------------------------------------------------------------
// Staleness check (used by HTTP /accept and /decline)
// ---------------------------------------------------------------------------

pub async fn current_ringing_user_ids(pool: &DbPool, channel_id: &str) -> Option<Vec<String>> {
    let row = sqlx::query(
        "SELECT id_type, dispatch_queue, current_attempt_index FROM calls WHERE channel_id = $1 LIMIT 1",
    )
    .bind(channel_id)
    .fetch_optional(pool)
    .await
    .ok()??;

    let id_type: Option<String> = row.try_get("id_type").ok()?;
    if !matches!(id_type?.as_str(), "category_id" | "keyword_id") {
        return None;
    }

    let dispatch_queue: Option<serde_json::Value> = row.try_get("dispatch_queue").ok()?;
    let queue: Vec<DispatchQueueEntry> = serde_json::from_value(dispatch_queue?).ok()?;

    let idx: Option<i32> = row.try_get("current_attempt_index").ok()?;
    let entry = queue.get(idx.unwrap_or(0) as usize)?;
    Some(entry.user_ids.clone())
}
