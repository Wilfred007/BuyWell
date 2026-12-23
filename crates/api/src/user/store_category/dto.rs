//! DTOs for the user-facing store-taxonomy endpoints
//! (`/v1/store-categories/*`, `/v1/stores/{id}/categories/*`).

use kudicall_common::{StoreCategoryId, StoreId};
use kudicall_domain::commerce::StoreCategory;
use serde::Serialize;
use utoipa::ToSchema;

use crate::error::{ApiError, FieldError};
use crate::user::commerce::dto::StoreResponse;

/// A store-taxonomy category, as seen by a browsing user or a store owner.
#[derive(Debug, Serialize, ToSchema)]
pub struct StoreCategoryResponse {
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub id: String,
    #[schema(example = "Restaurant")]
    pub name: String,
    pub description: Option<String>,
    pub icon_media_id: Option<String>,
    /// The category's icon, ready to display, or `null` if it has none.
    #[schema(
        example = "https://imagedelivery.net/abc123/0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0/public"
    )]
    pub icon_url: Option<String>,
    /// How many active stores are tagged with this category.
    #[schema(example = 12)]
    pub total_stores: u64,
}

impl From<StoreCategory> for StoreCategoryResponse {
    fn from(c: StoreCategory) -> Self {
        Self {
            id: c.id.to_string(),
            name: c.name,
            description: c.description,
            icon_media_id: c.icon_media_id.map(|id| id.to_string()),
            icon_url: c.icon_url,
            total_stores: c.total_stores,
        }
    }
}

/// A list of store-taxonomy categories.
#[derive(Debug, Serialize, ToSchema)]
pub struct StoreCategoryListResponse {
    pub categories: Vec<StoreCategoryResponse>,
}

/// Active stores tagged with a category.
#[derive(Debug, Serialize, ToSchema)]
pub struct StoreCategoryStoresResponse {
    pub stores: Vec<StoreResponse>,
}

/// Acknowledges a store↔category assignment change.
#[derive(Debug, Serialize, ToSchema)]
pub struct StoreCategoryAssignmentAck {
    pub ok: bool,
}

/// Parses the `{store_id}/categories/{category_id}` path pair.
pub fn parse_store_category_path(
    store_id: &str,
    category_id: &str,
) -> Result<(StoreId, StoreCategoryId), ApiError> {
    let store_id = store_id
        .parse::<uuid::Uuid>()
        .map(StoreId::from_uuid)
        .map_err(|_| {
            ApiError::validation(vec![FieldError {
                field: "store_id".to_string(),
                message: "must be a UUID".to_string(),
            }])
        })?;
    let category_id = category_id
        .parse::<uuid::Uuid>()
        .map(StoreCategoryId::from_uuid)
        .map_err(|_| {
            ApiError::validation(vec![FieldError {
                field: "category_id".to_string(),
                message: "must be a UUID".to_string(),
            }])
        })?;
    Ok((store_id, category_id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use actix_web::ResponseError;
    use chrono::{TimeZone, Utc};

    #[test]
    fn parse_store_category_path_rejects_a_malformed_store_id() {
        let err = parse_store_category_path("not-a-uuid", &StoreCategoryId::generate().to_string())
            .unwrap_err();
        assert_eq!(
            err.status_code(),
            actix_web::http::StatusCode::UNPROCESSABLE_ENTITY
        );
    }

    #[test]
    fn parse_store_category_path_accepts_valid_ids() {
        let store_id = StoreId::generate();
        let category_id = StoreCategoryId::generate();
        let (parsed_store, parsed_category) =
            parse_store_category_path(&store_id.to_string(), &category_id.to_string()).unwrap();
        assert_eq!(parsed_store, store_id);
        assert_eq!(parsed_category, category_id);
    }

    #[test]
    fn the_response_carries_the_display_ready_icon_url() {
        let mut category = StoreCategory::new(
            StoreCategoryId::generate(),
            "Skincare".to_string(),
            None,
            None,
            Utc.timestamp_opt(1_700_000_000, 0).unwrap(),
        );
        assert!(StoreCategoryResponse::from(category.clone())
            .icon_url
            .is_none());
        category.icon_url = Some("https://img.test/a".to_string());
        let json = serde_json::to_value(StoreCategoryResponse::from(category)).unwrap();
        assert_eq!(json["icon_url"], "https://img.test/a");
        assert!(json["icon_media_id"].is_null());
        assert_eq!(json["total_stores"], 0);
    }
}
