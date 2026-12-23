use actix_web::{web, HttpRequest, HttpResponse, HttpMessage};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use uuid::Uuid;
use chrono::{Utc, Duration};
use log::{info, error};

use crate::errors::AppError;
use crate::middleware::auth::AuthenticatedUser;
use crate::models::response::ApiResponse;

#[derive(Debug, Deserialize)]
pub struct BatchCandidatesRequest {
    pub id_type: String,  // "keyword" | "category"
    pub source_id: String,   // keyword UUID or category integer ID
    pub call_type: String, // "audio" | "video"
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct CandidateInfo {
    pub store_id: String,
    pub position: i32,
    pub name: String,
    pub image_url: Option<String>,
    pub status: String,
}

#[derive(Debug, Serialize)]
pub struct BatchCandidatesResponse {
    pub batch_id: Option<Uuid>,
    pub expires_at: Option<String>,
    pub id_type: String,
    pub source_id: String,
    pub call_type: String,
    pub candidates: Vec<CandidateInfo>,
}

/// POST /v1/calls/batch-candidates
/// Fetch qualified vendors before starting the call
/// Creates an immutable 5-minute snapshot with stable batch_id
pub async fn get_batch_candidates(
    req: HttpRequest,
    pool: web::Data<PgPool>,
    body: web::Json<BatchCandidatesRequest>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required".to_string()))?;

    let caller_id = authenticated_user.user_id;

    info!(
        "Creating batch candidates for user {} - type: {}, source: {}, call_type: {}",
        caller_id, body.id_type, body.source_id, body.call_type
    );

    // Validate id_type
    if body.id_type != "keyword" && body.id_type != "category" {
        return Err(AppError::ValidationError(
            "id_type must be 'keyword' or 'category'".to_string(),
        ));
    }

    // Validate call_type
    if body.call_type != "audio" && body.call_type != "video" {
        return Err(AppError::ValidationError(
            "call_type must be 'audio' or 'video'".to_string(),
        ));
    }

    // Query stores based on id_type
    let candidates = if body.id_type == "keyword" {
        // Parse keyword_id as UUID
        let keyword_uuid = Uuid::parse_str(&body.source_id)
            .map_err(|_| AppError::ValidationError("source_id must be a valid UUID for keyword".to_string()))?;
        
        // Get stores linked to this keyword (matching bulk_dispatch filters)
        sqlx::query_as::<_, (Uuid, String, Option<String>)>(
            r#"
            SELECT 
                s.id as store_id,
                s.name as store_name,
                s.logo_image_id
            FROM keyword_stores ks
            JOIN stores s ON ks.store_id = s.id
            JOIN users u ON u.id = s.owner_id
            LEFT JOIN call_settings cs ON cs.user_id = s.owner_id
            LEFT JOIN store_hours_settings shs ON shs.store_id = s.id
            WHERE ks.keyword_id = $1
              AND s.status = 'active'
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
            ORDER BY ks.relevance_score DESC, s.created_at DESC
            LIMIT 7
            "#
        )
        .bind(keyword_uuid)
        .fetch_all(pool.get_ref())
        .await?
    } else {
        // Parse category_id as integer
        let category_id: i32 = body.source_id.parse()
            .map_err(|_| AppError::ValidationError("source_id must be a valid integer for category".to_string()))?;
        
        // Get stores in this category (matching bulk_dispatch filters)
        sqlx::query_as::<_, (Uuid, String, Option<String>)>(
            r#"
            SELECT 
                s.id as store_id,
                s.name as store_name,
                s.logo_image_id
            FROM stores s
            JOIN users u ON u.id = s.owner_id
            LEFT JOIN call_settings cs ON cs.user_id = s.owner_id
            LEFT JOIN store_hours_settings shs ON shs.store_id = s.id
            WHERE s.category_id = $1
              AND s.status = 'active'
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
            ORDER BY s.created_at DESC
            LIMIT 7
            "#
        )
        .bind(category_id)
        .fetch_all(pool.get_ref())
        .await?
    };

    // If no candidates, return empty result
    if candidates.is_empty() {
        info!("No qualified candidates found for {} {}", body.id_type, body.source_id);
        return Ok(HttpResponse::Ok().json(ApiResponse::success(
            BatchCandidatesResponse {
                batch_id: None,
                expires_at: None,
                id_type: body.id_type.clone(),
                source_id: body.source_id.clone(),
                call_type: body.call_type.clone(),
                candidates: Vec::new(),
            },
            "No candidates available",
        )));
    }

    info!("Found {} candidate stores, creating snapshot", candidates.len());

    // Create immutable snapshot in database
    let batch_id = Uuid::new_v4();
    let expires_at = Utc::now() + Duration::minutes(5);

    // Parse source_id based on type for routing_sessions table
    let keyword_id = if body.id_type == "keyword" {
        // routing_sessions.keyword_id is UUID
        Uuid::parse_str(&body.source_id).ok()
    } else {
        None
    };

    let category_id = if body.id_type == "category" {
        body.source_id.parse::<i32>().ok()
    } else {
        None
    };

    // Create routing_session with PREVIEWED status (no channel yet)
    let session_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO routing_sessions (
            batch_id, customer_id, channel_id, keyword_id, category_id,
            status, expires_at, call_type,
            intent_type, request_description, urgency_level, 
            is_one_time, frequency_type, revision
        ) VALUES (
            $1, $2, NULL, $3, $4, 'PREVIEWED', $5, $6,
            'browsing_inquiry', '', 'not_urgent', 
            false, 'once', 1
        )
        RETURNING id
        "#
    )
    .bind(batch_id)
    .bind(caller_id)
    .bind(keyword_id)
    .bind(category_id)
    .bind(expires_at)
    .bind(&body.call_type)
    .fetch_one(pool.get_ref())
    .await
    .map_err(|e| {
        error!("Failed to create routing session: {}", e);
        AppError::DatabaseError(e.to_string())
    })?;

    info!("Created routing session {} with batch_id {}", session_id, batch_id);

    // Build Cloudflare image URLs
    let cloudflare_url = std::env::var("CLOUDFLARE_IMAGES_DELIVERY_URL")
        .unwrap_or_else(|_| "https://imagedelivery.net/Cqu-eMglnJ-Y8eiFxgQPgQ".to_string());

    // Create vendor_queue entries with attempt_ids and snapshots
    let mut candidate_list = Vec::new();
    for (position, (store_id, store_name, logo_image_id)) in candidates.iter().enumerate() {
        let image_url = logo_image_id
            .as_ref()
            .filter(|id| !id.is_empty())
            .map(|id| format!("{}/{}/public", cloudflare_url, id));

        let attempt_id: Uuid = sqlx::query_scalar(
            r#"
            INSERT INTO vendor_queue (
                routing_session_id, attempt_id, store_id, position,
                status, snapshot_name, snapshot_image_url
            ) VALUES ($1, gen_random_uuid(), $2, $3, 'PENDING', $4, $5)
            RETURNING attempt_id
            "#
        )
        .bind(session_id)
        .bind(store_id)
        .bind(position as i32)
        .bind(store_name)
        .bind(&image_url)
        .fetch_one(pool.get_ref())
        .await
        .map_err(|e| {
            error!("Failed to create vendor queue entry: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        candidate_list.push(CandidateInfo {
            store_id: store_id.to_string(),
            position: (position + 1) as i32, // 1-indexed for display
            name: store_name.clone(),
            image_url,
            status: "pending".to_string(),
        });

        info!("Created attempt {} for store {} at position {}", attempt_id, store_id, position);
    }

    info!(
        "Batch snapshot created: batch_id={}, {} candidates, expires at {}",
        batch_id, candidate_list.len(), expires_at
    );

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        BatchCandidatesResponse {
            batch_id: Some(batch_id),
            expires_at: Some(expires_at.to_rfc3339()),
            id_type: body.id_type.clone(),
            source_id: body.source_id.clone(),
            call_type: body.call_type.clone(),
            candidates: candidate_list,
        },
        "Candidates retrieved successfully",
    )))
}
