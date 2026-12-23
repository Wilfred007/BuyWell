//! DTOs for the contact-group endpoints (`/v1/contact-groups/*`). Product/API
//! terminology stays "group"; the domain/infra layer calls this concept
//! `ContactCircle` to avoid a shared-database table-name collision with
//! legacy (spec §1) — this file's `From`/`TryFrom`-style conversions are the
//! ordinary DTO-to-domain boundary where that rename happens.

use actix_web::body::BoxBody;
use actix_web::{HttpRequest, HttpResponse, Responder};
use kudicall_app::contacts::create_circle::CreateCircleCommand;
use kudicall_app::contacts::get_circle_with_members::CircleWithMembers;
use kudicall_common::UserId;
use kudicall_domain::contacts::{CircleMembership, CircleType, ContactCircle};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use validator::Validate;

use crate::error::{ApiError, FieldError};

fn default_true() -> bool {
    true
}

/// Create a new contact group.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct CreateGroupRequest {
    #[validate(length(min = 1, max = 255))]
    #[schema(example = "Family")]
    pub name: String,
    #[validate(length(max = 1000))]
    pub description: Option<String>,
    /// One of `personal`, `business`, `community`, `family`.
    #[schema(example = "family")]
    pub group_type: String,
    #[serde(default = "default_true")]
    pub is_private: bool,
    /// Member cap; omitted uses the default (1000).
    pub max_members: Option<i32>,
}

/// A contact group.
#[derive(Debug, Serialize, ToSchema)]
pub struct GroupResponse {
    pub id: String,
    pub creator_id: String,
    pub name: String,
    pub description: Option<String>,
    /// One of `personal`, `business`, `community`, `family`.
    pub group_type: String,
    pub is_private: bool,
    pub max_members: i32,
    /// RFC 3339 timestamp.
    pub created_at: String,
    /// RFC 3339 timestamp.
    pub updated_at: String,
}

impl From<ContactCircle> for GroupResponse {
    fn from(c: ContactCircle) -> Self {
        Self {
            id: c.id.to_string(),
            creator_id: c.creator_id.to_string(),
            name: c.name.as_str().to_string(),
            description: c.description,
            group_type: c.circle_type.as_str().to_string(),
            is_private: c.is_private,
            max_members: c.max_members,
            created_at: c.created_at.to_rfc3339(),
            updated_at: c.updated_at.to_rfc3339(),
        }
    }
}

impl Responder for GroupResponse {
    type Body = BoxBody;

    /// `create_group_handler` responds **201 Created** — the group now
    /// exists as a resource. Handlers returning `GroupResponse` nested
    /// inside another DTO go through `web::Json` instead, keeping its own
    /// 200 default; this impl only takes effect when `GroupResponse` is the
    /// handler's direct return type.
    fn respond_to(self, _req: &HttpRequest) -> HttpResponse<Self::Body> {
        HttpResponse::Created().json(self)
    }
}

/// The list of groups the caller belongs to.
#[derive(Debug, Serialize, ToSchema)]
pub struct ListGroupsResponse {
    pub groups: Vec<GroupResponse>,
}

/// One group member.
#[derive(Debug, Serialize, ToSchema)]
pub struct GroupMemberResponse {
    pub user_id: String,
    /// One of `admin`, `moderator`, `member`.
    pub role: String,
    pub added_by: String,
    /// RFC 3339 timestamp.
    pub joined_at: String,
}

impl From<CircleMembership> for GroupMemberResponse {
    fn from(m: CircleMembership) -> Self {
        Self {
            user_id: m.member_id.to_string(),
            role: m.role.as_str().to_string(),
            added_by: m.added_by.to_string(),
            joined_at: m.joined_at.to_rfc3339(),
        }
    }
}

/// A group plus its full member list.
#[derive(Debug, Serialize, ToSchema)]
pub struct GroupWithMembersResponse {
    pub group: GroupResponse,
    pub members: Vec<GroupMemberResponse>,
}

impl From<CircleWithMembers> for GroupWithMembersResponse {
    fn from(c: CircleWithMembers) -> Self {
        Self {
            group: c.circle.into(),
            members: c.members.into_iter().map(Into::into).collect(),
        }
    }
}

/// Add an existing registered user to a group by id.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct AddGroupMemberRequest {
    #[validate(length(min = 1))]
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub user_id: String,
}

/// Acknowledges a member was added.
#[derive(Debug, Serialize, ToSchema)]
pub struct AddGroupMemberResponse {
    pub added: bool,
}

/// Converts the create-group DTO into the use-case command, given the
/// caller's own id.
pub fn to_create_circle_command(
    req: CreateGroupRequest,
    creator_id: UserId,
) -> Result<CreateCircleCommand, ApiError> {
    let group_type = CircleType::parse(&req.group_type).ok_or_else(|| {
        ApiError::validation(vec![FieldError {
            field: "group_type".to_string(),
            message: "must be one of personal, business, community, family".to_string(),
        }])
    })?;
    Ok(CreateCircleCommand {
        creator_id,
        name: req.name,
        description: req.description,
        circle_type: group_type,
        is_private: req.is_private,
        max_members: req.max_members,
    })
}

/// Parses a target user id out of the request body. A client-supplied id is
/// untrusted input, not a domain `UserId` yet — this is the boundary where
/// it becomes one.
pub fn parse_target_user_id(raw: &str) -> Result<UserId, ApiError> {
    raw.parse::<uuid::Uuid>()
        .map(UserId::from_uuid)
        .map_err(|_| {
            ApiError::validation(vec![FieldError {
                field: "user_id".to_string(),
                message: "must be a valid UUID".to_string(),
            }])
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use actix_web::ResponseError;

    #[test]
    fn to_create_circle_command_rejects_an_unknown_group_type() {
        let req = CreateGroupRequest {
            name: "Test".to_string(),
            description: None,
            group_type: "not-a-type".to_string(),
            is_private: true,
            max_members: None,
        };
        let err = to_create_circle_command(req, UserId::generate()).unwrap_err();
        assert_eq!(
            err.status_code(),
            actix_web::http::StatusCode::UNPROCESSABLE_ENTITY
        );
    }

    #[test]
    fn to_create_circle_command_succeeds_with_a_known_group_type() {
        let req = CreateGroupRequest {
            name: "Test".to_string(),
            description: None,
            group_type: "family".to_string(),
            is_private: true,
            max_members: Some(5),
        };
        let cmd = to_create_circle_command(req, UserId::generate()).unwrap();
        assert_eq!(cmd.max_members, Some(5));
    }

    #[test]
    fn parse_target_user_id_rejects_a_malformed_uuid() {
        let err = parse_target_user_id("not-a-uuid").unwrap_err();
        assert_eq!(
            err.status_code(),
            actix_web::http::StatusCode::UNPROCESSABLE_ENTITY
        );
    }

    #[test]
    fn parse_target_user_id_accepts_a_valid_uuid() {
        let id = UserId::generate();
        assert_eq!(parse_target_user_id(&id.to_string()).unwrap(), id);
    }
}
