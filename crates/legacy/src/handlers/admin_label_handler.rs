use actix_web::{web, HttpMessage, HttpRequest, HttpResponse, Responder, Result};
use serde_json::json;
use sqlx::{Pool, Postgres};
use std::sync::Arc;
use uuid::Uuid;

use crate::errors::AppError;
use crate::jobs::store_sync::sync_all_stores_to_typesense as sync_stores_with_prices;
use crate::middleware::auth::AuthenticatedAdmin;
use crate::models::response::ApiResponse;
use crate::services::automatic_label_service::AutomaticLabelService;
use crate::services::label_service::{CreateLabelRequest, LabelAssignmentRequest};
use crate::services::store_service::StoreService;
use crate::services::typesense_service::TypesenseService;
use crate::services::LabelService;

#[derive(serde::Deserialize)]
pub struct PaginationQuery {
    pub _page: Option<i64>,
    pub _limit: Option<i64>,
}

/// Create a new label
pub async fn create_label(
    req: HttpRequest,
    label_service: web::Data<Arc<LabelService>>,
    payload: web::Json<CreateLabelRequest>,
) -> Result<impl Responder, AppError> {
    let extensions = req.extensions();
    let authenticated_admin = extensions
        .get::<AuthenticatedAdmin>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required".to_string()))?;
    match label_service.create_label(&payload.label_text).await {
        Ok(label) => Ok(HttpResponse::Created().json(ApiResponse::success(
            json!({
                "id": label.id,
                "label_text": label.label_text,
                "created_at": label.created_at,
                "updated_at": label.updated_at
            }),
            "Label created successfully",
        ))),
        Err(e) => Ok(HttpResponse::BadRequest().json(ApiResponse::<()>::error(&e.to_string()))),
    }
}

/// Get all labels
pub async fn get_labels(
    req: HttpRequest,
    _query: web::Query<PaginationQuery>,
    label_service: web::Data<Arc<LabelService>>,
) -> Result<impl Responder, AppError> {
    let extensions = req.extensions();
    let _authenticated_admin = extensions
        .get::<AuthenticatedAdmin>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required".to_string()))?;

    match label_service.get_all_labels().await {
        Ok(labels) => Ok(HttpResponse::Ok().json(ApiResponse::success(
            labels,
            "Labels retrieved successfully",
        ))),
        Err(e) => {
            Ok(HttpResponse::InternalServerError().json(ApiResponse::<()>::error(&e.to_string())))
        }
    }
}

/// Get label by ID
pub async fn get_label_by_id(
    req: HttpRequest,
    path: web::Path<i32>,
    label_service: web::Data<Arc<LabelService>>,
) -> Result<impl Responder, AppError> {
    let extensions = req.extensions();
    let _authenticated_admin = extensions
        .get::<AuthenticatedAdmin>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required".to_string()))?;

    let label_id = path.into_inner();

    match label_service.get_label_by_id(label_id).await {
        Ok(Some(label)) => Ok(
            HttpResponse::Ok().json(ApiResponse::success(label, "Label retrieved successfully"))
        ),
        Ok(None) => Ok(HttpResponse::NotFound().json(ApiResponse::<()>::error("Label not found"))),
        Err(e) => {
            Ok(HttpResponse::InternalServerError().json(ApiResponse::<()>::error(&e.to_string())))
        }
    }
}

/// Search labels
pub async fn search_labels(
    req: HttpRequest,
    query: web::Query<SearchLabelsQuery>,
    label_service: web::Data<Arc<LabelService>>,
) -> Result<impl Responder, AppError> {
    let extensions = req.extensions();
    let _authenticated_admin = extensions
        .get::<AuthenticatedAdmin>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required".to_string()))?;

    match label_service
        .search_labels(&query.search, query.limit)
        .await
    {
        Ok(labels) => {
            Ok(HttpResponse::Ok().json(ApiResponse::success(labels, "Labels found successfully")))
        }
        Err(e) => {
            Ok(HttpResponse::InternalServerError().json(ApiResponse::<()>::error(&e.to_string())))
        }
    }
}

/// Assign labels to a store
pub async fn assign_labels_to_store(
    req: HttpRequest,
    label_service: web::Data<Arc<LabelService>>,
    path: web::Path<Uuid>,
    payload: web::Json<LabelAssignmentRequest>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_admin = extensions
        .get::<AuthenticatedAdmin>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required".to_string()))?;

    let store_id = path.into_inner();
    let admin_id = authenticated_admin.admin_id;

    match label_service
        .bulk_assign_labels_to_store(store_id, payload.label_ids.clone(), admin_id)
        .await
    {
        Ok(result) => {
            if result.failed_assignments.is_empty() {
                Ok(HttpResponse::Ok().json(ApiResponse::success(
                    json!({
                        "successful_assignments": result.successful_assignments,
                        "failed_assignments": result.failed_assignments
                    }),
                    "All labels assigned successfully",
                )))
            } else {
                Ok(HttpResponse::PartialContent().json(ApiResponse::success(
                    json!({
                        "successful_assignments": result.successful_assignments,
                        "failed_assignments": result.failed_assignments
                    }),
                    "Some labels failed to assign",
                )))
            }
        }
        Err(e) => Ok(HttpResponse::BadRequest().json(ApiResponse::<()>::error(&e.to_string()))),
    }
}

/// Get store labels
pub async fn get_store_labels(
    req: HttpRequest,
    path: web::Path<Uuid>,
    label_service: web::Data<Arc<LabelService>>,
) -> Result<impl Responder, AppError> {
    let extensions = req.extensions();
    let _authenticated_admin = extensions
        .get::<AuthenticatedAdmin>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required".to_string()))?;

    let store_id = path.into_inner();

    match label_service.get_store_labels(store_id).await {
        Ok(labels) => Ok(HttpResponse::Ok().json(ApiResponse::success(
            labels,
            "Store labels retrieved successfully",
        ))),
        Err(e) => {
            Ok(HttpResponse::InternalServerError().json(ApiResponse::<()>::error(&e.to_string())))
        }
    }
}

/// Remove a label from a store
pub async fn remove_store_label(
    req: HttpRequest,
    label_service: web::Data<Arc<LabelService>>,
    path: web::Path<(Uuid, i32)>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let _authenticated_admin = extensions
        .get::<AuthenticatedAdmin>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required".to_string()))?;

    let (store_id, label_id) = path.into_inner();

    match label_service.remove_store_label(store_id, label_id).await {
        Ok(_) => Ok(HttpResponse::Ok().json(ApiResponse::success(
            json!({}),
            "Label removed from store successfully",
        ))),
        Err(e) => Ok(HttpResponse::BadRequest().json(ApiResponse::<()>::error(&e.to_string()))),
    }
}

/// Get label usage statistics
pub async fn get_label_usage_stats(
    req: HttpRequest,
    label_service: web::Data<Arc<LabelService>>,
) -> Result<impl Responder, AppError> {
    let extensions = req.extensions();
    let _authenticated_admin = extensions
        .get::<AuthenticatedAdmin>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required".to_string()))?;

    match label_service.get_label_usage_stats().await {
        Ok(stats) => Ok(HttpResponse::Ok().json(ApiResponse::success(
            stats,
            "Label usage statistics retrieved successfully",
        ))),
        Err(e) => {
            Ok(HttpResponse::InternalServerError().json(ApiResponse::<()>::error(&e.to_string())))
        }
    }
}

/// Get label performance summary
pub async fn get_label_performance(
    req: HttpRequest,
    path: web::Path<i32>,
    _typesense_service: web::Data<TypesenseService>,
    _store_service: web::Data<StoreService>,
    _pool: web::Data<Pool<Postgres>>,
    label_service: web::Data<Arc<LabelService>>,
) -> Result<impl Responder, AppError> {
    let extensions = req.extensions();
    let _authenticated_admin = extensions
        .get::<AuthenticatedAdmin>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required".to_string()))?;

    let label_id = path.into_inner();

    match label_service.get_label_performance_summary(label_id).await {
        Ok(Some(performance)) => Ok(HttpResponse::Ok().json(ApiResponse::success(
            performance,
            "Label performance retrieved successfully",
        ))),
        Ok(None) => {
            Ok(HttpResponse::NotFound()
                .json(ApiResponse::<()>::error("Label performance not found")))
        }
        Err(e) => {
            Ok(HttpResponse::InternalServerError().json(ApiResponse::<()>::error(&e.to_string())))
        }
    }
}

/// Delete a label
pub async fn delete_label(
    req: HttpRequest,
    label_service: web::Data<Arc<LabelService>>,
    path: web::Path<i32>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let _authenticated_admin = extensions
        .get::<AuthenticatedAdmin>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required".to_string()))?;

    let label_id = path.into_inner();

    match label_service.delete_label(label_id).await {
        Ok(_) => Ok(HttpResponse::Ok().json(ApiResponse::success(
            json!({}),
            "Label deleted successfully",
        ))),
        Err(e) => {
            Ok(HttpResponse::InternalServerError().json(ApiResponse::<()>::error(&e.to_string())))
        }
    }
}

/// Get stores by label
pub async fn get_stores_by_label(
    req: HttpRequest,
    label_service: web::Data<Arc<LabelService>>,
    path: web::Path<i32>,
    _query: web::Query<PaginationQuery>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let _authenticated_admin = extensions
        .get::<AuthenticatedAdmin>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required".to_string()))?;

    let label_id = path.into_inner();

    // First get the label by ID to get its text
    match label_service.get_label_by_id(label_id).await {
        Ok(Some(label)) => {
            // Now get stores by label text
            match label_service.get_stores_by_label(&label.label_text).await {
                Ok(stores) => Ok(HttpResponse::Ok().json(ApiResponse::success(
                    stores,
                    "Stores retrieved successfully",
                ))),
                Err(e) => Ok(HttpResponse::InternalServerError()
                    .json(ApiResponse::<()>::error(&e.to_string()))),
            }
        }
        Ok(None) => Ok(HttpResponse::NotFound().json(ApiResponse::<()>::error("Label not found"))),
        Err(e) => {
            Ok(HttpResponse::InternalServerError().json(ApiResponse::<()>::error(&e.to_string())))
        }
    }
}

/// Sync all stores to Typesense
pub async fn sync_all_stores_to_typesense(
    req: HttpRequest,
    label_service: web::Data<Arc<LabelService>>,
    _typesense_service: web::Data<TypesenseService>,
    _store_service: web::Data<StoreService>,
    _pool: web::Data<Pool<Postgres>>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let _authenticated_admin = extensions
        .get::<AuthenticatedAdmin>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required".to_string()))?;

    match label_service.bulk_sync_all_stores_to_typesense().await {
        Ok(synced_count) => {
            let message = format!("Successfully synced {} stores to Typesense", synced_count);
            Ok(HttpResponse::Ok().json(ApiResponse::success(
                json!({ "synced_stores": synced_count }),
                &message,
            )))
        }
        Err(e) => {
            Ok(HttpResponse::InternalServerError().json(ApiResponse::<()>::error(&e.to_string())))
        }
    }
}

/// Sync store documents to Typesense with prices
pub async fn sync_store_documents_to_typesense(
    req: HttpRequest,
    label_service: web::Data<Arc<LabelService>>,
    typesense_service: web::Data<TypesenseService>,
    store_service: web::Data<StoreService>,
    pool: web::Data<Pool<Postgres>>,
    _path: web::Path<Uuid>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let _authenticated_admin = extensions
        .get::<AuthenticatedAdmin>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required".to_string()))?;

    match sync_stores_with_prices(
        pool.get_ref(),
        typesense_service.get_ref(),
        store_service.get_ref(),
        label_service.get_ref(),
    )
    .await
    {
        Ok(synced_count) => {
            let message = format!(
                "Successfully synced {} store documents to Typesense",
                synced_count
            );
            Ok(HttpResponse::Ok().json(ApiResponse::success(
                json!({ "synced_stores": synced_count }),
                &message,
            )))
        }
        Err(e) => {
            Ok(HttpResponse::InternalServerError().json(ApiResponse::<()>::error(&e.to_string())))
        }
    }
}

#[derive(serde::Deserialize)]
pub struct SearchLabelsQuery {
    pub search: String,
    pub limit: Option<i32>,
}

/// Manually trigger automatic label assignment (for testing)
pub async fn trigger_automatic_label_assignment(
    req: HttpRequest,
    automatic_label_service: web::Data<Arc<AutomaticLabelService>>,
) -> Result<impl Responder, AppError> {
    let extensions = req.extensions();
    let _authenticated_admin = extensions
        .get::<AuthenticatedAdmin>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required".to_string()))?;

    match automatic_label_service.run_automatic_assignment().await {
        Ok(results) => {
            let total_stores = results.len();
            let total_assigned: usize = results.iter().map(|r| r.labels_assigned.len()).sum();
            let total_removed: usize = results.iter().map(|r| r.labels_removed.len()).sum();

            Ok(HttpResponse::Ok().json(ApiResponse::success(
                json!({
                    "total_stores_processed": total_stores,
                    "total_labels_assigned": total_assigned,
                    "total_labels_removed": total_removed,
                    "results": results
                }),
                &format!(
                    "Automatic label assignment completed: {} stores processed, {} labels assigned, {} labels removed",
                    total_stores, total_assigned, total_removed
                ),
            )))
        }
        Err(e) => {
            Ok(HttpResponse::InternalServerError().json(ApiResponse::<()>::error(&e.to_string())))
        }
    }
}
