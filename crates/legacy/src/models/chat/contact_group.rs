use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use uuid::Uuid;
use validator::Validate;

#[derive(Debug, Serialize, Deserialize, sqlx::Type, Clone, Copy, PartialEq)]
#[sqlx(type_name = "group_type", rename_all = "lowercase")]
pub enum GroupType {
    Personal,
    Business,
    Community,
    Family,
}

#[derive(Debug, Serialize, Deserialize, sqlx::Type, Clone, Copy, PartialEq)]
#[sqlx(type_name = "group_role", rename_all = "lowercase")]
pub enum GroupRole {
    Admin,
    Moderator,
    Member,
}

#[derive(Debug, Serialize, Deserialize, sqlx::Type, Clone, Copy, PartialEq)]
#[sqlx(type_name = "invitation_status", rename_all = "lowercase")]
pub enum InvitationStatus {
    Pending,
    Accepted,
    Declined,
    Expired,
}

#[derive(Debug, Serialize, Deserialize, FromRow)]
pub struct ContactGroup {
    pub id: Uuid,
    pub creator_id: Uuid,
    pub group_name: String,
    pub description: Option<String>,
    pub group_type: GroupType,
    pub is_private: bool,
    pub group_image_id: Option<String>,
    pub store_id: Option<Uuid>,
    pub max_members: i32,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct ContactGroupResponse {
    pub id: Uuid,
    pub creator_id: Uuid,
    pub group_name: String,
    pub description: Option<String>,
    pub group_type: GroupType,
    pub is_private: bool,
    pub group_image_id: Option<String>,
    pub store_id: Option<Uuid>,
    pub store_name: Option<String>,
    pub store_logo_id: Option<String>,
    pub max_members: i32,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub conversation_id: Option<Uuid>,
    pub unread_count: Option<i64>,
    pub last_message: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, FromRow)]
pub struct GroupMember {
    pub id: Uuid,
    pub group_id: Uuid,
    pub member_id: Uuid,
    pub role: GroupRole,
    pub added_by: Uuid,
    pub joined_at: DateTime<Utc>,
    pub last_read_at: Option<DateTime<Utc>>,
    pub is_muted: bool,
}

#[derive(Debug, Serialize, Deserialize, Validate)]
pub struct CreateGroupRequest {
    #[validate(length(min = 1, max = 255))]
    pub group_name: String,
    #[validate(length(max = 1000))]
    pub description: Option<String>,
    pub group_type: GroupType,
    pub is_private: bool,
    pub group_image_id: Option<String>,
    pub store_id: Option<Uuid>,
    pub max_members: Option<i32>,
    pub initial_members: Option<Vec<Uuid>>,
}

#[derive(Debug, Serialize, Deserialize, Validate)]
pub struct AddMemberRequest {
    pub member_ids: Vec<Uuid>,
    pub phone_numbers: Vec<String>,
    pub message: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ContactGroupInvitation {
    pub id: Uuid,
    pub group_id: Uuid,
    pub inviter_id: Uuid,
    pub invitee_id: Option<Uuid>,
    pub invitee_phone: Option<String>,
    pub invitation_token: String,
    pub status: InvitationStatus,
    pub expires_at: DateTime<Utc>,
    pub message: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct ContactInfo {
    pub id: Uuid,
    pub first_name: Option<String>,
    pub last_name: Option<String>,
    pub phone_number: String,
    pub profile_image_id: Option<String>,
    pub is_online: bool,
    pub is_customer: bool,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct GroupedContacts {
    pub frequent: Vec<ContactInfo>,
    pub alphabetical: std::collections::BTreeMap<String, Vec<ContactInfo>>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ContactSearchQuery {
    pub q: Option<String>,
    pub store_id: Option<Uuid>,
}
