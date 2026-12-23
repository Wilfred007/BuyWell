//! DTOs for the personal-category endpoints (`/v1/user-categories/*`).

use actix_web::body::BoxBody;
use actix_web::{HttpRequest, HttpResponse, Responder};
use kudicall_app::commerce::user_category::{
    AssignableCategory, CreateUserCategoryCommand, UpdateUserCategoryCommand,
};
use kudicall_common::{MediaId, UserCategoryId, UserId};
use kudicall_domain::commerce::UserCategory;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use validator::Validate;

use crate::error::{ApiError, FieldError};
use crate::user::commerce::dto::ServiceCategoryResponse;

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

/// A new private category.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct CreateUserCategoryRequest {
    /// Display name, unique among the caller's own categories.
    #[validate(length(min = 1, max = 100))]
    #[schema(example = "Suppliers")]
    pub name: String,
    /// Optional longer description.
    #[validate(length(max = 500))]
    #[schema(example = "People I buy from")]
    pub description: Option<String>,
    /// Optional icon, a confirmed media id the caller owns.
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub icon_media_id: Option<String>,
}

/// One of the caller's own private categories.
#[derive(Debug, Serialize, ToSchema)]
pub struct UserCategoryResponse {
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub id: String,
    #[schema(example = "Suppliers")]
    pub name: String,
    pub description: Option<String>,
    pub icon_media_id: Option<String>,
}

impl From<UserCategory> for UserCategoryResponse {
    fn from(c: UserCategory) -> Self {
        Self {
            id: c.id.to_string(),
            name: c.name,
            description: c.description,
            icon_media_id: c.icon_media_id.map(|id| id.to_string()),
        }
    }
}

/// Wraps [`UserCategoryResponse`] for the create endpoint's **201 Created**.
pub struct UserCategoryCreated(pub UserCategoryResponse);

impl Responder for UserCategoryCreated {
    type Body = BoxBody;

    fn respond_to(self, _req: &HttpRequest) -> HttpResponse<Self::Body> {
        HttpResponse::Created().json(self.0)
    }
}

/// The caller's own private categories.
#[derive(Debug, Serialize, ToSchema)]
pub struct ListUserCategoriesResponse {
    pub categories: Vec<UserCategoryResponse>,
}

/// A partial update to one of the caller's categories. Omitted fields are
/// left unchanged. Clearing `description`/`icon_media_id` to null is not yet
/// exposed over HTTP — only setting them to a new value is.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct UpdateUserCategoryRequest {
    #[validate(length(min = 1, max = 100))]
    pub name: Option<String>,
    #[validate(length(max = 500))]
    pub description: Option<String>,
    pub icon_media_id: Option<String>,
}

/// Acknowledges a category was deleted.
#[derive(Debug, Serialize, ToSchema)]
pub struct DeleteUserCategoryResponse {
    pub deleted: bool,
}

/// One category the caller may assign, discriminating its source.
#[derive(Debug, Serialize, ToSchema)]
#[serde(tag = "category_type", rename_all = "snake_case")]
pub enum AssignableCategoryResponse {
    /// A shared, platform-managed category.
    System(ServiceCategoryResponse),
    /// One of the caller's own private categories.
    Personal(UserCategoryResponse),
}

impl From<AssignableCategory> for AssignableCategoryResponse {
    fn from(c: AssignableCategory) -> Self {
        match c {
            AssignableCategory::System(c) => Self::System(c.into()),
            AssignableCategory::Personal(c) => Self::Personal(c.into()),
        }
    }
}

/// Every category the caller may assign.
#[derive(Debug, Serialize, ToSchema)]
pub struct ListAssignableCategoriesResponse {
    pub categories: Vec<AssignableCategoryResponse>,
}

/// Converts the create-category DTO into the use-case command, given the
/// caller's own id.
pub fn to_create_user_category_command(
    req: CreateUserCategoryRequest,
    user_id: UserId,
) -> Result<CreateUserCategoryCommand, ApiError> {
    let icon_media_id = req
        .icon_media_id
        .as_deref()
        .map(parse_media_id)
        .transpose()?;
    Ok(CreateUserCategoryCommand {
        user_id,
        name: req.name,
        description: req.description,
        icon_media_id,
    })
}

/// Converts the update-category DTO into the use-case command, given the
/// caller's own id and the category being updated.
pub fn to_update_user_category_command(
    req: UpdateUserCategoryRequest,
    user_id: UserId,
    id: UserCategoryId,
) -> Result<UpdateUserCategoryCommand, ApiError> {
    let icon_media_id = req
        .icon_media_id
        .as_deref()
        .map(parse_media_id)
        .transpose()?;
    Ok(UpdateUserCategoryCommand {
        user_id,
        id,
        name: req.name,
        description: req.description.map(Some),
        icon_media_id: icon_media_id.map(Some),
    })
}

#[cfg(test)]
mod tests {
    use actix_web::ResponseError;

    use super::*;

    #[test]
    fn to_create_user_category_command_rejects_a_malformed_icon_id() {
        let req = CreateUserCategoryRequest {
            name: "Suppliers".to_string(),
            description: None,
            icon_media_id: Some("not-a-uuid".to_string()),
        };
        let err = to_create_user_category_command(req, UserId::generate()).unwrap_err();
        assert_eq!(
            err.status_code(),
            actix_web::http::StatusCode::UNPROCESSABLE_ENTITY
        );
    }

    #[test]
    fn to_create_user_category_command_accepts_a_valid_icon_id() {
        let icon = MediaId::generate();
        let req = CreateUserCategoryRequest {
            name: "Suppliers".to_string(),
            description: Some("People I buy from".to_string()),
            icon_media_id: Some(icon.to_string()),
        };
        let user_id = UserId::generate();
        let cmd = to_create_user_category_command(req, user_id).unwrap();
        assert_eq!(cmd.user_id, user_id);
        assert_eq!(cmd.icon_media_id, Some(icon));
    }

    #[test]
    fn to_update_user_category_command_carries_the_partial_fields() {
        let req = UpdateUserCategoryRequest {
            name: None,
            description: Some("Updated".to_string()),
            icon_media_id: None,
        };
        let user_id = UserId::generate();
        let id = UserCategoryId::generate();
        let cmd = to_update_user_category_command(req, user_id, id).unwrap();
        assert_eq!(cmd.user_id, user_id);
        assert_eq!(cmd.id, id);
        assert_eq!(cmd.description, Some(Some("Updated".to_string())));
        assert_eq!(cmd.name, None);
        assert_eq!(cmd.icon_media_id, None);
    }
}
