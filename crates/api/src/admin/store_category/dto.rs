//! DTOs for the admin store-taxonomy endpoints
//! (`/v1/admin/store-categories/*`).

use actix_web::body::BoxBody;
use actix_web::{HttpRequest, HttpResponse, Responder};
use kudicall_app::commerce::{CreateStoreCategoryCommand, UpdateStoreCategoryCommand};
use kudicall_common::{MediaId, StoreCategoryId};
use kudicall_domain::commerce::StoreCategory;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use validator::Validate;

use crate::error::{ApiError, FieldError};

fn parse_media_id(raw: &str) -> Result<MediaId, ApiError> {
    uuid::Uuid::parse_str(raw)
        .map(MediaId::from_uuid)
        .map_err(|_| {
            ApiError::validation(vec![FieldError {
                field: "icon_media_id".to_string(),
                message: "must be a UUID".to_string(),
            }])
        })
}

/// A new store-taxonomy category.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct CreateStoreCategoryRequest {
    /// Display name, globally unique.
    #[validate(length(min = 1, max = 100))]
    #[schema(example = "Restaurant")]
    pub name: String,
    /// Optional explanatory text.
    #[validate(length(max = 500))]
    pub description: Option<String>,
    /// Optional icon, a confirmed media id.
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub icon_media_id: Option<String>,
}

/// A store-taxonomy category.
#[derive(Debug, Serialize, ToSchema)]
pub struct StoreCategoryResponse {
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub id: String,
    #[schema(example = "Restaurant")]
    pub name: String,
    pub description: Option<String>,
    pub icon_media_id: Option<String>,
    pub is_active: bool,
}

impl From<StoreCategory> for StoreCategoryResponse {
    fn from(c: StoreCategory) -> Self {
        Self {
            id: c.id.to_string(),
            name: c.name,
            description: c.description,
            icon_media_id: c.icon_media_id.map(|id| id.to_string()),
            is_active: c.is_active,
        }
    }
}

/// Wraps [`StoreCategoryResponse`] for the create endpoint's **201 Created**.
pub struct StoreCategoryCreated(pub StoreCategoryResponse);

impl Responder for StoreCategoryCreated {
    type Body = BoxBody;

    fn respond_to(self, _req: &HttpRequest) -> HttpResponse<Self::Body> {
        HttpResponse::Created().json(self.0)
    }
}

/// Every store-taxonomy category.
#[derive(Debug, Serialize, ToSchema)]
pub struct ListStoreCategoriesResponse {
    pub categories: Vec<StoreCategoryResponse>,
}

/// A partial update to a category. Omitted fields are left unchanged.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct UpdateStoreCategoryRequest {
    #[validate(length(min = 1, max = 100))]
    pub name: Option<String>,
    #[validate(length(max = 500))]
    pub description: Option<String>,
    pub icon_media_id: Option<String>,
    pub is_active: Option<bool>,
}

/// Acknowledges a category was deleted.
#[derive(Debug, Serialize, ToSchema)]
pub struct DeleteStoreCategoryResponse {
    pub deleted: bool,
}

/// Converts the create-category DTO into the use-case command.
pub fn to_create_store_category_command(
    req: CreateStoreCategoryRequest,
) -> Result<CreateStoreCategoryCommand, ApiError> {
    let icon_media_id = req
        .icon_media_id
        .as_deref()
        .map(parse_media_id)
        .transpose()?;
    Ok(CreateStoreCategoryCommand {
        name: req.name,
        description: req.description,
        icon_media_id,
    })
}

/// Converts the update-category DTO into the use-case command, given the
/// category being updated.
pub fn to_update_store_category_command(
    req: UpdateStoreCategoryRequest,
    id: StoreCategoryId,
) -> Result<UpdateStoreCategoryCommand, ApiError> {
    let icon_media_id = req
        .icon_media_id
        .as_deref()
        .map(parse_media_id)
        .transpose()?;
    Ok(UpdateStoreCategoryCommand {
        id,
        name: req.name,
        description: req.description.map(Some),
        icon_media_id: icon_media_id.map(Some),
        is_active: req.is_active,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use actix_web::ResponseError;

    #[test]
    fn to_create_store_category_command_rejects_a_malformed_icon_id() {
        let req = CreateStoreCategoryRequest {
            name: "Restaurant".to_string(),
            description: None,
            icon_media_id: Some("not-a-uuid".to_string()),
        };
        let err = to_create_store_category_command(req).unwrap_err();
        assert_eq!(
            err.status_code(),
            actix_web::http::StatusCode::UNPROCESSABLE_ENTITY
        );
    }

    #[test]
    fn to_update_store_category_command_carries_the_partial_fields() {
        let req = UpdateStoreCategoryRequest {
            name: None,
            description: Some("Updated".to_string()),
            icon_media_id: None,
            is_active: Some(false),
        };
        let id = StoreCategoryId::generate();
        let cmd = to_update_store_category_command(req, id).unwrap();
        assert_eq!(cmd.id, id);
        assert_eq!(cmd.description, Some(Some("Updated".to_string())));
        assert_eq!(cmd.is_active, Some(false));
    }
}
