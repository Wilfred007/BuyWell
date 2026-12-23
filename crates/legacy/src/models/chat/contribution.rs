use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use uuid::Uuid;

#[derive(Debug, Serialize, Deserialize, Clone, FromRow)]
pub struct Contribution {
    pub id: Uuid,
    pub group_id: Uuid,
    pub creator_id: Uuid,
    pub recipient_id: Uuid,
    pub admin_id: Uuid,
    pub name: String,
    pub description: Option<String>,
    pub status: String,
    pub target_amount: Option<Decimal>,
    pub balance: Decimal,
    pub min_amount_per_donation: Option<Decimal>,
    pub max_amount_per_person: Option<Decimal>,
    pub release_approval_needed: bool,
    pub shareable_by_link: bool,
    pub end_date: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize, Clone, FromRow)]
pub struct ContributionDonation {
    pub id: Uuid,
    pub contribution_id: Uuid,
    pub user_id: Uuid,
    pub amount: Decimal,
    pub is_anonymous: bool,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct CreateContributionRequest {
    pub group_id: Uuid,
    pub name: String,
    pub description: Option<String>,
    pub recipient_id: Uuid,
    pub admin_id: Uuid,
    pub target_amount: Option<Decimal>,
    pub min_amount_per_donation: Option<Decimal>,
    pub max_amount_per_person: Option<Decimal>,
    pub release_approval_needed: bool,
    pub shareable_by_link: bool,
    pub end_date: Option<DateTime<Utc>>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct UpdateContributionRequest {
    pub name: Option<String>,
    pub description: Option<String>,
    pub target_amount: Option<Decimal>,
    pub min_amount_per_donation: Option<Decimal>,
    pub max_amount_per_person: Option<Decimal>,
    pub end_date: Option<DateTime<Utc>>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct DonateRequest {
    pub amount: Decimal,
    pub is_anonymous: bool,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ContributorDto {
    pub user_id: Uuid,
    pub name: String,
    pub avatar_url: Option<String>,
    pub total_donated: Decimal,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ContributionDto {
    pub id: Uuid,
    pub group_id: Uuid,
    pub name: String,
    pub description: Option<String>,
    pub status: String,
    pub target_amount: Option<Decimal>,
    pub balance: Decimal,
    pub creator_name: String,
    pub creator_avatar: Option<String>,
    pub recipient_name: String,
    pub recipient_avatar: Option<String>,
    pub min_amount_per_donation: Option<Decimal>,
    pub max_amount_per_person: Option<Decimal>,
    pub end_date: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub top_contributors: Vec<ContributorDto>,
}
