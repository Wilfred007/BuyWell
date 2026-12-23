//! DTOs for the commerce endpoints (`/v1/stores/*`, `/v1/products/*`).

use std::str::FromStr;

use actix_web::body::BoxBody;
use actix_web::{HttpRequest, HttpResponse, Responder};
use chrono::{NaiveTime, Weekday};
use kudicall_app::commerce::list_my_orders::ListMyOrdersCommand;
use kudicall_app::commerce::order_page::OrderSummaryPage;
use kudicall_app::commerce::CartView;
use kudicall_app::commerce::OrderDetail;
use kudicall_app::commerce::{
    AddProductImageCommand, AddTeamMemberCommand, AddToCartCommand,
    AttachProductComplimentaryGroupCommand, AttachProductExtrasGroupCommand,
    AttachServiceComplimentaryGroupCommand, AttachServiceExtrasGroupCommand, CancelOrderCommand,
    CancelOrderReceipt, CategoryItems, CloneProfileField, CloneStoreCommand, CloneStoreResult,
    ConfirmDeliveryCommand, ConfirmDeliveryReceipt, CreateProductCommand,
    CreateProductGroupCommand, CreateServiceCommand, CreateServicePackageCommand,
    CreateStoreCommand, DeactivateProductCommand, DeleteProductGroupCommand, DeleteReviewCommand,
    DeleteServiceCommand, DeleteServicePackageCommand, DetachProductComplimentaryGroupCommand,
    DetachProductExtrasGroupCommand, DetachServiceComplimentaryGroupCommand,
    DetachServiceExtrasGroupCommand, GetStoreItemsCommand, ItemsPage, ListStoreOrdersCommand,
    ListStoreProductsCommand, ListStoreServicesCommand, PlaceOrderCommand, PlaceOrderReceipt,
    ProductItem, ProductLikeStats, RateStoreCommand, RemoveFromCartCommand,
    RemoveProductImageCommand, RemoveServiceImagesCommand, RemoveTeamMemberCommand,
    SearchServicesByCategoryQuery, ServiceItem, SetCartItemQuantityCommand,
    SetProductGroupMembershipCommand, StoreHierarchy, StoreItems, ToggleProductLikeCommand,
    ToggleProductLikeReceipt, UpdateProductCommand, UpdateProductGroupCommand,
    UpdateServiceCommand, UpdateServicePackageCommand, UpdateStoreHoursCommand,
};
use kudicall_app::commerce::{LikedProductsPage, ListLikedProductsCommand, SetProductLikeCommand};
use kudicall_common::{
    CatalogCategoryId, Currency, IdempotencyKey, MediaId, Money, OrderId, ProductGroupId,
    ProductId, ServiceId, ServicePackageId, StoreId, StoreReviewId, UserId,
};
use kudicall_domain::commerce::{
    CatalogCategory, DayHours, LikedProduct, OrderBuyer, OrderStatus, OrderSummary, Price, Product,
    ProductComplimentaryGroup, ProductExtrasGroup, ProductGroup, ProductImage, Service,
    ServiceComplimentaryGroup, ServiceExtrasGroup, ServicePackage, ServicePage, Store, StoreHours,
    StoreReview, StoreTeamMember, TeamRole,
};
use kudicall_domain::wallet::port::RequestFingerprint;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use validator::Validate;

use crate::error::{ApiError, FieldError};
use crate::user::commerce::liked_cursor::{self, LikedCursorScope};
use crate::user::commerce::order_cursor::{self, CursorScope};

/// Render a `Money` amount as a decimal string with the currency's natural
/// scale — mirrors `crates/api/src/user/wallet/dto.rs`'s private helper of
/// the same name; not exported, each module keeps its own.
fn render_amount(money: Money) -> String {
    let places = money.currency().minor_units().ilog10() as usize;
    format!("{:.*}", places, money.amount())
}

/// Parse a client-supplied price string into `Money` (always NGN this
/// slice — no currency field on `Product`).
fn parse_price(raw: &str) -> Result<Money, ApiError> {
    let amount = Decimal::from_str(raw.trim()).map_err(|_| {
        ApiError::validation(vec![FieldError {
            field: "price".to_string(),
            message: "must be a decimal amount".to_string(),
        }])
    })?;
    Money::new(amount, Currency::Ngn).map_err(|_| {
        ApiError::validation(vec![FieldError {
            field: "price".to_string(),
            message: "not a valid amount".to_string(),
        }])
    })
}

fn parse_weekday(raw: &str) -> Option<Weekday> {
    match raw.to_lowercase().as_str() {
        "monday" | "mon" => Some(Weekday::Mon),
        "tuesday" | "tue" => Some(Weekday::Tue),
        "wednesday" | "wed" => Some(Weekday::Wed),
        "thursday" | "thu" => Some(Weekday::Thu),
        "friday" | "fri" => Some(Weekday::Fri),
        "saturday" | "sat" => Some(Weekday::Sat),
        "sunday" | "sun" => Some(Weekday::Sun),
        _ => None,
    }
}

fn render_weekday(w: Weekday) -> &'static str {
    match w {
        Weekday::Mon => "monday",
        Weekday::Tue => "tuesday",
        Weekday::Wed => "wednesday",
        Weekday::Thu => "thursday",
        Weekday::Fri => "friday",
        Weekday::Sat => "saturday",
        Weekday::Sun => "sunday",
    }
}

fn parse_time(raw: &str) -> Result<NaiveTime, ApiError> {
    NaiveTime::parse_from_str(raw, "%H:%M:%S")
        .or_else(|_| NaiveTime::parse_from_str(raw, "%H:%M"))
        .map_err(|_| {
            ApiError::validation(vec![FieldError {
                field: "hours".to_string(),
                message: "open_time/close_time must be HH:MM:SS or HH:MM".to_string(),
            }])
        })
}

/// One weekday's open/close window in the wire format.
#[derive(Debug, Deserialize, ToSchema)]
pub struct DayHoursRequest {
    /// Full weekday name, case-insensitive (`"monday"`) or its three-letter
    /// abbreviation (`"mon"`).
    #[schema(example = "monday")]
    pub day_of_week: String,
    /// `HH:MM:SS`, or `null` if closed this day. Both `open_time` and
    /// `close_time` must be set together, or both absent.
    #[schema(example = "09:00:00")]
    pub open_time: Option<String>,
    /// `HH:MM:SS`, or `null` if closed this day.
    #[schema(example = "17:00:00")]
    pub close_time: Option<String>,
}

/// One weekday's open/close window, as returned to the client.
#[derive(Debug, Serialize, ToSchema)]
pub struct DayHoursResponse {
    #[schema(example = "monday")]
    pub day_of_week: String,
    #[schema(example = "09:00:00")]
    pub open_time: Option<String>,
    #[schema(example = "17:00:00")]
    pub close_time: Option<String>,
}

fn to_store_hours(days: Vec<DayHoursRequest>) -> Result<StoreHours, ApiError> {
    let parsed = days
        .into_iter()
        .map(|d| {
            let day_of_week = parse_weekday(&d.day_of_week).ok_or_else(|| {
                ApiError::validation(vec![FieldError {
                    field: "hours.day_of_week".to_string(),
                    message: "must be a weekday name".to_string(),
                }])
            })?;
            let open_time = d.open_time.map(|s| parse_time(&s)).transpose()?;
            let close_time = d.close_time.map(|s| parse_time(&s)).transpose()?;
            Ok(DayHours {
                day_of_week,
                open_time,
                close_time,
            })
        })
        .collect::<Result<Vec<_>, ApiError>>()?;
    StoreHours::new(parsed).map_err(|_| {
        ApiError::validation(vec![FieldError {
            field: "hours".to_string(),
            message: "must have exactly one entry per weekday, no duplicates, and matching open/close times".to_string(),
        }])
    })
}

fn from_store_hours(hours: &StoreHours) -> Vec<DayHoursResponse> {
    hours
        .days()
        .iter()
        .map(|d| DayHoursResponse {
            day_of_week: render_weekday(d.day_of_week).to_string(),
            open_time: d.open_time.map(|t| t.format("%H:%M:%S").to_string()),
            close_time: d.close_time.map(|t| t.format("%H:%M:%S").to_string()),
        })
        .collect()
}

/// A new store.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct CreateStoreRequest {
    /// The store's display name.
    #[validate(length(min = 1, max = 255))]
    #[schema(example = "Ada's Fabrics")]
    pub name: String,
    /// Optional longer description.
    #[validate(length(max = 2000))]
    pub description: Option<String>,
    /// `"product"` or `"service"`.
    #[schema(example = "product")]
    pub store_type: String,
    /// The store's weekly schedule — exactly seven entries, one per weekday.
    pub hours: Vec<DayHoursRequest>,
}

/// A store, as returned to the client.
#[derive(Debug, Serialize, ToSchema)]
pub struct StoreResponse {
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub id: String,
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub owner_user_id: String,
    /// Root store id for a clone; absent for a master store.
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub master_store_id: Option<String>,
    /// Whether this store has its own identity under a root store.
    #[schema(example = true)]
    pub is_clone: bool,
    #[schema(example = "Ada's Fabrics")]
    pub name: String,
    pub description: Option<String>,
    #[schema(example = "product")]
    pub store_type: String,
    #[schema(example = "active")]
    pub status: String,
    pub hours: Vec<DayHoursResponse>,
    pub created_at: String,
    pub updated_at: String,
}

impl From<Store> for StoreResponse {
    fn from(s: Store) -> Self {
        let master_store_id = s.master_store_id.map(|id| id.to_string());
        Self {
            id: s.id.to_string(),
            owner_user_id: s.owner_user_id.to_string(),
            is_clone: master_store_id.is_some(),
            master_store_id,
            name: s.name,
            description: s.description,
            store_type: s.store_type.as_str().to_string(),
            status: s.status.as_str().to_string(),
            hours: from_store_hours(&s.hours),
            created_at: s.created_at.to_rfc3339(),
            updated_at: s.updated_at.to_rfc3339(),
        }
    }
}

/// Optional canonical profile overrides for a new store clone.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct CloneStoreRequest {
    /// Clone-specific display name. Omit to use `<master name> - Branch`.
    #[validate(length(min = 1, max = 255))]
    #[schema(example = "Ada's Fabrics - Lekki")]
    pub name: Option<String>,
    /// Clone-specific description. Omit to inherit the master's description.
    #[validate(length(max = 2000))]
    #[schema(example = "Lekki pickup and fulfilment branch")]
    pub description: Option<String>,
}

/// Convert a clone request into its owner-scoped use-case command.
pub fn to_clone_store_command(
    req: CloneStoreRequest,
    actor_user_id: UserId,
    master_store_id: StoreId,
) -> Result<CloneStoreCommand, ApiError> {
    let name = req.name.map(|name| name.trim().to_string());
    if name.as_ref().is_some_and(String::is_empty) {
        return Err(ApiError::validation(vec![FieldError {
            field: "name".to_string(),
            message: "must not be blank".to_string(),
        }]));
    }
    Ok(CloneStoreCommand {
        actor_user_id,
        master_store_id,
        name,
        description: req.description,
    })
}

/// The newly created clone together with its root store.
#[derive(Debug, Serialize, ToSchema)]
pub struct CloneStoreResponse {
    /// The newly created, independently identified clone.
    pub clone_store: StoreResponse,
    /// The root store whose canonical profile was inherited.
    pub master_store: StoreResponse,
    /// Canonical profile fields explicitly overridden by the caller.
    #[schema(example = json!(["name", "description"]))]
    pub overridden_fields: Vec<String>,
}

impl From<CloneStoreResult> for CloneStoreResponse {
    fn from(result: CloneStoreResult) -> Self {
        Self {
            clone_store: result.clone_store.into(),
            master_store: result.master_store.into(),
            overridden_fields: result
                .overridden_fields
                .into_iter()
                .map(|field| match field {
                    CloneProfileField::Name => "name".to_string(),
                    CloneProfileField::Description => "description".to_string(),
                })
                .collect(),
        }
    }
}

/// A master store and all of its active direct clones.
#[derive(Debug, Serialize, ToSchema)]
pub struct StoreHierarchyResponse {
    /// The hierarchy root.
    pub master_store: StoreResponse,
    /// Active clones pointing directly to the root.
    pub clone_stores: Vec<StoreResponse>,
    /// Number of returned active clones.
    #[schema(example = 2)]
    pub total_clones: usize,
}

impl From<StoreHierarchy> for StoreHierarchyResponse {
    fn from(hierarchy: StoreHierarchy) -> Self {
        let clone_stores: Vec<_> = hierarchy.clone_stores.into_iter().map(Into::into).collect();
        Self {
            master_store: hierarchy.master_store.into(),
            total_clones: clone_stores.len(),
            clone_stores,
        }
    }
}

/// A clone-creation response with HTTP 201 semantics.
pub struct StoreCloned(pub CloneStoreResponse);

impl Responder for StoreCloned {
    type Body = BoxBody;

    fn respond_to(self, _req: &HttpRequest) -> HttpResponse<Self::Body> {
        HttpResponse::Created().json(self.0)
    }
}

/// Wraps [`StoreResponse`] for the create endpoint, which responds **201
/// Created** (mirrors `AddressCreated`'s dedicated-status wrapper).
pub struct StoreCreated(pub StoreResponse);

impl Responder for StoreCreated {
    type Body = BoxBody;
    fn respond_to(self, _req: &HttpRequest) -> HttpResponse<Self::Body> {
        HttpResponse::Created().json(self.0)
    }
}

/// Convert the create-store DTO into the use-case command, given the
/// caller's own id.
pub fn to_create_store_command(
    req: CreateStoreRequest,
    owner_user_id: UserId,
) -> Result<CreateStoreCommand, ApiError> {
    let store_type =
        kudicall_domain::commerce::StoreType::parse(&req.store_type).ok_or_else(|| {
            ApiError::validation(vec![FieldError {
                field: "store_type".to_string(),
                message: "must be \"product\" or \"service\"".to_string(),
            }])
        })?;
    let hours = to_store_hours(req.hours)?;
    Ok(CreateStoreCommand {
        owner_user_id,
        name: req.name,
        description: req.description,
        store_type,
        hours,
    })
}

/// A replacement weekly schedule.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct UpdateStoreHoursRequest {
    /// Exactly seven entries, one per weekday.
    pub hours: Vec<DayHoursRequest>,
}

/// Convert the update-hours DTO into the use-case command.
pub fn to_update_store_hours_command(
    req: UpdateStoreHoursRequest,
    actor_user_id: UserId,
    store_id: StoreId,
) -> Result<UpdateStoreHoursCommand, ApiError> {
    let hours = to_store_hours(req.hours)?;
    Ok(UpdateStoreHoursCommand {
        actor_user_id,
        store_id,
        hours,
    })
}

/// Grant a user a role on a store's team.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct AddTeamMemberRequest {
    /// The user being granted access.
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    #[validate(length(min = 1, message = "is required"))]
    pub target_user_id: String,
    /// `"owner"`, `"manager"`, or `"staff"`.
    #[schema(example = "manager")]
    pub role: String,
}

/// A store team member, as returned to the client.
#[derive(Debug, Serialize, ToSchema)]
pub struct TeamMemberResponse {
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub store_id: String,
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub user_id: String,
    #[schema(example = "manager")]
    pub role: String,
    pub created_at: String,
}

impl From<StoreTeamMember> for TeamMemberResponse {
    fn from(m: StoreTeamMember) -> Self {
        Self {
            store_id: m.store_id.to_string(),
            user_id: m.user_id.to_string(),
            role: m.role.as_str().to_string(),
            created_at: m.created_at.to_rfc3339(),
        }
    }
}

/// Wraps [`TeamMemberResponse`] for the add-member endpoint, **201 Created**.
pub struct TeamMemberAdded(pub TeamMemberResponse);

impl Responder for TeamMemberAdded {
    type Body = BoxBody;
    fn respond_to(self, _req: &HttpRequest) -> HttpResponse<Self::Body> {
        HttpResponse::Created().json(self.0)
    }
}

/// Convert the add-team-member DTO into the use-case command.
pub fn to_add_team_member_command(
    req: AddTeamMemberRequest,
    actor_user_id: UserId,
    store_id: StoreId,
) -> Result<AddTeamMemberCommand, ApiError> {
    let target_user_id = uuid::Uuid::parse_str(&req.target_user_id)
        .map(UserId::from_uuid)
        .map_err(|_| {
            ApiError::validation(vec![FieldError {
                field: "target_user_id".to_string(),
                message: "must be a UUID".to_string(),
            }])
        })?;
    let role = TeamRole::parse(&req.role).ok_or_else(|| {
        ApiError::validation(vec![FieldError {
            field: "role".to_string(),
            message: "must be \"owner\", \"manager\", or \"staff\"".to_string(),
        }])
    })?;
    Ok(AddTeamMemberCommand {
        actor_user_id,
        store_id,
        target_user_id,
        role,
    })
}

/// Build the remove-team-member command from the two path ids.
pub fn to_remove_team_member_command(
    actor_user_id: UserId,
    store_id: StoreId,
    target_user_id: UserId,
) -> RemoveTeamMemberCommand {
    RemoveTeamMemberCommand {
        actor_user_id,
        store_id,
        target_user_id,
    }
}

/// Acknowledges a team member was removed.
#[derive(Debug, Serialize, ToSchema)]
pub struct RemoveTeamMemberResponse {
    pub removed: bool,
}

/// A new product.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct CreateProductRequest {
    /// The product's display name.
    #[validate(length(min = 1, max = 255))]
    #[schema(example = "Ankara fabric, 6 yards")]
    pub name: String,
    /// Optional longer description.
    #[validate(length(max = 2000))]
    pub description: Option<String>,
    /// Listing price, as a decimal string. Must be strictly positive.
    #[schema(example = "2500.00", value_type = String)]
    #[validate(length(min = 1, message = "is required"))]
    pub price: String,
}

/// A product, as returned to the client.
#[derive(Debug, Serialize, ToSchema)]
pub struct ProductResponse {
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub id: String,
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub store_id: String,
    #[schema(example = "Ankara fabric, 6 yards")]
    pub name: String,
    pub description: Option<String>,
    #[schema(example = "2500.00", value_type = String)]
    pub price: String,
    pub is_active: bool,
    pub created_at: String,
    pub updated_at: String,
}

impl From<Product> for ProductResponse {
    fn from(p: Product) -> Self {
        Self {
            id: p.id.to_string(),
            store_id: p.store_id.to_string(),
            name: p.name,
            description: p.description,
            price: render_amount(p.price.money()),
            is_active: p.is_active,
            created_at: p.created_at.to_rfc3339(),
            updated_at: p.updated_at.to_rfc3339(),
        }
    }
}

/// Wraps [`ProductResponse`] for the create endpoint, **201 Created**.
pub struct ProductCreated(pub ProductResponse);

impl Responder for ProductCreated {
    type Body = BoxBody;
    fn respond_to(self, _req: &HttpRequest) -> HttpResponse<Self::Body> {
        HttpResponse::Created().json(self.0)
    }
}

/// Convert the create-product DTO into the use-case command.
pub fn to_create_product_command(
    req: CreateProductRequest,
    actor_user_id: UserId,
    store_id: StoreId,
) -> Result<CreateProductCommand, ApiError> {
    let price = parse_price(&req.price)?;
    Ok(CreateProductCommand {
        actor_user_id,
        store_id,
        name: req.name,
        description: req.description,
        price,
    })
}

/// A partial update to a product. Omitted fields are left unchanged.
/// **Cannot clear an existing description to empty** through this DTO — the
/// same limitation `UpdateAddressRequest` already accepts elsewhere in this
/// codebase, not a bug specific to this endpoint.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct UpdateProductRequest {
    #[serde(default)]
    #[validate(length(min = 1, max = 255))]
    pub name: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    /// New price, as a decimal string, if changing.
    #[serde(default)]
    #[schema(value_type = Option<String>)]
    pub price: Option<String>,
}

/// Convert the update-product DTO into the use-case command.
pub fn to_update_product_command(
    req: UpdateProductRequest,
    actor_user_id: UserId,
    product_id: ProductId,
) -> Result<UpdateProductCommand, ApiError> {
    let price = req.price.map(|p| parse_price(&p)).transpose()?;
    Ok(UpdateProductCommand {
        actor_user_id,
        product_id,
        name: req.name,
        description: req.description.map(Some),
        price,
    })
}

/// Build the deactivate-product command from the path id.
pub fn to_deactivate_product_command(
    actor_user_id: UserId,
    product_id: ProductId,
) -> DeactivateProductCommand {
    DeactivateProductCommand {
        actor_user_id,
        product_id,
    }
}

/// Build the list-products command from the path store id.
pub fn to_list_store_products_command(
    requester_user_id: UserId,
    store_id: StoreId,
) -> ListStoreProductsCommand {
    ListStoreProductsCommand {
        requester_user_id,
        store_id,
    }
}

/// A store's product listing.
#[derive(Debug, Serialize, ToSchema)]
pub struct ProductListResponse {
    pub products: Vec<ProductResponse>,
}

// ── Service listings ─────────────────────────────────────────────────────

fn parse_uuid_id<T>(
    raw: &str,
    field: &str,
    wrap: impl FnOnce(uuid::Uuid) -> T,
) -> Result<T, ApiError> {
    uuid::Uuid::parse_str(raw).map(wrap).map_err(|_| {
        ApiError::validation(vec![FieldError {
            field: field.to_string(),
            message: "must be a UUID".to_string(),
        }])
    })
}

fn parse_media_ids(raw: Vec<String>) -> Result<Vec<MediaId>, ApiError> {
    raw.into_iter()
        .map(|id| parse_uuid_id(&id, "image_ids", MediaId::from_uuid))
        .collect()
}

/// Query parameters for the authenticated store service listing.
#[derive(Debug, Deserialize, Validate, ToSchema, utoipa::IntoParams)]
pub struct StoreServicesQuery {
    /// Store whose management listing is requested.
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub store_id: String,
    /// Optional shared category filter.
    #[schema(example = "c4f1c2d4-5e6f-7081-92a3-b4c5d6e7f810")]
    pub category_id: Option<String>,
    /// One-based page, default 1.
    #[serde(default = "default_page")]
    #[validate(range(min = 1))]
    #[schema(example = 1)]
    pub page: i64,
    /// Rows per page, default 60, maximum 100.
    #[serde(default = "default_service_per_page")]
    #[validate(range(min = 1, max = 100))]
    #[schema(example = 60)]
    pub limit: i64,
}

fn default_page() -> i64 {
    1
}
fn default_service_per_page() -> i64 {
    60
}

/// Query parameters for public service discovery in one category.
#[derive(Debug, Deserialize, Validate, ToSchema, utoipa::IntoParams)]
pub struct ServiceSearchQuery {
    /// Optional case-insensitive name or description fragment.
    #[validate(length(min = 1, max = 255))]
    #[schema(example = "bridal")]
    pub keyword: Option<String>,
    /// One-based page, default 1.
    #[serde(default = "default_page")]
    #[validate(range(min = 1))]
    #[schema(example = 1)]
    pub page: i64,
    /// Rows per page, default 60, maximum 100.
    #[serde(default = "default_service_per_page")]
    #[validate(range(min = 1, max = 100))]
    #[schema(example = 60)]
    pub limit: i64,
}

/// A new service listing. Images must already be confirmed through `/v1/media`.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct CreateServiceRequest {
    /// Store offering the service.
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    #[validate(length(min = 1))]
    pub store_id: String,
    /// Platform-managed catalog category.
    #[schema(example = "c4f1c2d4-5e6f-7081-92a3-b4c5d6e7f810")]
    #[validate(length(min = 1))]
    pub category_id: String,
    /// Display name.
    #[validate(length(min = 1, max = 255))]
    #[schema(example = "Bridal hair styling")]
    pub name: String,
    /// Optional longer description.
    #[validate(length(max = 2000))]
    #[schema(example = "On-location styling for the bridal party")]
    pub description: Option<String>,
    /// Current authoritative price as a decimal NGN string.
    #[validate(length(min = 1))]
    #[schema(example = "25000.00", value_type = String)]
    pub price: String,
    /// Up to five ready image-media ids owned by the caller.
    #[validate(length(max = 5))]
    #[schema(example = json!(["d5f1c2d4-5e6f-7081-92a3-b4c5d6e7f811"]))]
    pub image_ids: Vec<String>,
}

/// Partial update to a service listing.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct UpdateServiceRequest {
    /// Replacement category, if changing.
    #[schema(example = "c4f1c2d4-5e6f-7081-92a3-b4c5d6e7f810")]
    pub category_id: Option<String>,
    /// Replacement display name.
    #[validate(length(min = 1, max = 255))]
    #[schema(example = "Bridal styling and makeup")]
    pub name: Option<String>,
    /// Replacement description. Omission leaves it unchanged.
    #[validate(length(max = 2000))]
    #[schema(example = "On-location hair and makeup")]
    pub description: Option<String>,
    /// Replacement authoritative price as a decimal NGN string.
    #[schema(example = "30000.00", value_type = Option<String>)]
    pub price: Option<String>,
    /// Replacement complete image list; omission leaves images unchanged.
    #[validate(length(max = 5))]
    #[schema(example = json!(["d5f1c2d4-5e6f-7081-92a3-b4c5d6e7f811"]))]
    pub image_ids: Option<Vec<String>>,
}

/// Image references to detach from a service listing.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct RemoveServiceImagesRequest {
    /// One or more media ids currently attached to the listing.
    #[validate(length(min = 1, max = 5))]
    #[schema(example = json!(["d5f1c2d4-5e6f-7081-92a3-b4c5d6e7f811"]))]
    pub image_ids: Vec<String>,
}

/// A ready media attachment displayed on a service listing.
#[derive(Debug, Serialize, ToSchema)]
pub struct ServiceImageResponse {
    /// Media id used by the detach endpoint.
    #[schema(example = "d5f1c2d4-5e6f-7081-92a3-b4c5d6e7f811")]
    pub media_id: String,
    /// Public delivery URL produced by the media context.
    #[schema(example = "https://imagedelivery.net/account/image/public")]
    pub url: String,
}

/// A service listing at its current authoritative catalog price.
#[derive(Debug, Serialize, ToSchema)]
pub struct ServiceResponse {
    /// Listing id.
    #[schema(example = "e6f1c2d4-5e6f-7081-92a3-b4c5d6e7f812")]
    pub id: String,
    /// Store offering the service.
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub store_id: String,
    /// Shared category id.
    #[schema(example = "c4f1c2d4-5e6f-7081-92a3-b4c5d6e7f810")]
    pub category_id: String,
    /// Display name.
    #[schema(example = "Bridal hair styling")]
    pub name: String,
    /// Optional longer description.
    pub description: Option<String>,
    /// Current authoritative NGN price, encoded as a decimal string.
    #[schema(example = "25000.00", value_type = String)]
    pub price: String,
    /// Whether the listing is discoverable.
    pub is_active: bool,
    /// Ordered ready image attachments.
    pub images: Vec<ServiceImageResponse>,
    /// RFC 3339 creation timestamp.
    #[schema(example = "2026-09-04T10:00:00Z")]
    pub created_at: String,
    /// RFC 3339 last-update timestamp.
    #[schema(example = "2026-09-04T10:00:00Z")]
    pub updated_at: String,
}

impl From<Service> for ServiceResponse {
    fn from(service: Service) -> Self {
        Self {
            id: service.id.to_string(),
            store_id: service.store_id.to_string(),
            category_id: service.category_id.to_string(),
            name: service.name,
            description: service.description,
            price: render_amount(service.price.money()),
            is_active: service.is_active,
            images: service
                .images
                .into_iter()
                .map(|image| ServiceImageResponse {
                    media_id: image.media_id.to_string(),
                    url: image.url,
                })
                .collect(),
            created_at: service.created_at.to_rfc3339(),
            updated_at: service.updated_at.to_rfc3339(),
        }
    }
}

/// Paginated service listing response.
#[derive(Debug, Serialize, ToSchema)]
pub struct ServiceListResponse {
    /// Listings on this page.
    pub services: Vec<ServiceResponse>,
    /// Total matching rows before pagination.
    #[schema(example = 42)]
    pub total: i64,
    /// One-based page.
    #[schema(example = 1)]
    pub page: i64,
    /// Requested page size.
    #[schema(example = 60)]
    pub limit: i64,
}

impl From<ServicePage> for ServiceListResponse {
    fn from(page: ServicePage) -> Self {
        Self {
            services: page.services.into_iter().map(Into::into).collect(),
            total: page.total,
            page: page.page,
            limit: page.per_page,
        }
    }
}

/// A shared platform catalog category.
#[derive(Debug, Serialize, ToSchema)]
pub struct ServiceCategoryResponse {
    /// Category id.
    #[schema(example = "c4f1c2d4-5e6f-7081-92a3-b4c5d6e7f810")]
    pub id: String,
    /// Category name.
    #[schema(example = "Beauty & Wellness")]
    pub name: String,
    /// Optional explanatory text.
    pub description: Option<String>,
    /// Optional icon media id.
    pub icon_media_id: Option<String>,
}

impl From<CatalogCategory> for ServiceCategoryResponse {
    fn from(category: CatalogCategory) -> Self {
        Self {
            id: category.id.to_string(),
            name: category.name,
            description: category.description,
            icon_media_id: category.icon_media_id.map(|id| id.to_string()),
        }
    }
}

/// Active catalog categories available for service filtering.
#[derive(Debug, Serialize, ToSchema)]
pub struct ServiceCategoryListResponse {
    /// Categories in stable name order.
    pub categories: Vec<ServiceCategoryResponse>,
}

/// Wraps a newly created service for a 201 response.
pub struct ServiceCreated(pub ServiceResponse);
impl Responder for ServiceCreated {
    type Body = BoxBody;
    fn respond_to(self, _req: &HttpRequest) -> HttpResponse<Self::Body> {
        HttpResponse::Created().json(self.0)
    }
}

/// Convert a create request into a use-case command.
pub fn to_create_service_command(
    req: CreateServiceRequest,
    actor_user_id: UserId,
) -> Result<CreateServiceCommand, ApiError> {
    Ok(CreateServiceCommand {
        actor_user_id,
        store_id: parse_uuid_id(&req.store_id, "store_id", StoreId::from_uuid)?,
        category_id: parse_uuid_id(
            &req.category_id,
            "category_id",
            CatalogCategoryId::from_uuid,
        )?,
        name: req.name,
        description: req.description,
        price: parse_price(&req.price)?,
        image_ids: parse_media_ids(req.image_ids)?,
    })
}

/// Convert an update request into a use-case command.
pub fn to_update_service_command(
    req: UpdateServiceRequest,
    actor_user_id: UserId,
    service_id: ServiceId,
) -> Result<UpdateServiceCommand, ApiError> {
    Ok(UpdateServiceCommand {
        actor_user_id,
        service_id,
        category_id: req
            .category_id
            .map(|id| parse_uuid_id(&id, "category_id", CatalogCategoryId::from_uuid))
            .transpose()?,
        name: req.name,
        description: req.description.map(Some),
        price: req.price.map(|price| parse_price(&price)).transpose()?,
        image_ids: req.image_ids.map(parse_media_ids).transpose()?,
    })
}

/// Build a delist command.
pub fn to_delete_service_command(
    actor_user_id: UserId,
    service_id: ServiceId,
) -> DeleteServiceCommand {
    DeleteServiceCommand {
        actor_user_id,
        service_id,
    }
}

/// Convert store-list query parameters into a use-case command.
pub fn to_list_store_services_command(
    query: StoreServicesQuery,
    actor_user_id: UserId,
) -> Result<ListStoreServicesCommand, ApiError> {
    Ok(ListStoreServicesCommand {
        actor_user_id,
        store_id: parse_uuid_id(&query.store_id, "store_id", StoreId::from_uuid)?,
        category_id: query
            .category_id
            .map(|id| parse_uuid_id(&id, "category_id", CatalogCategoryId::from_uuid))
            .transpose()?,
        page: query.page,
        per_page: query.limit,
    })
}

/// Convert category-search parameters into a use-case query.
pub fn to_search_services_query(
    query: ServiceSearchQuery,
    category_id: CatalogCategoryId,
) -> SearchServicesByCategoryQuery {
    SearchServicesByCategoryQuery {
        category_id,
        query: query.keyword,
        page: query.page,
        per_page: query.limit,
    }
}

/// Convert a detach request into a use-case command.
pub fn to_remove_service_images_command(
    req: RemoveServiceImagesRequest,
    actor_user_id: UserId,
    service_id: ServiceId,
) -> Result<RemoveServiceImagesCommand, ApiError> {
    Ok(RemoveServiceImagesCommand {
        actor_user_id,
        service_id,
        image_ids: parse_media_ids(req.image_ids)?,
    })
}

// ── Cart ──────────────────────────────────────────────────────────────────

/// Add a product to the cart.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct AddCartItemRequest {
    /// The product to add.
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    #[validate(length(min = 1, message = "is required"))]
    pub product_id: String,
    /// How many. Must be at least 1.
    #[schema(example = 1)]
    #[validate(range(min = 1, message = "must be at least 1"))]
    pub quantity: u32,
}

/// Set an existing cart item's quantity exactly. `0` removes it.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct SetCartItemQuantityRequest {
    #[schema(example = 2)]
    pub quantity: u32,
}

fn parse_product_id(raw: &str, field: &str) -> Result<ProductId, ApiError> {
    uuid::Uuid::parse_str(raw)
        .map(ProductId::from_uuid)
        .map_err(|_| {
            ApiError::validation(vec![FieldError {
                field: field.to_string(),
                message: "must be a UUID".to_string(),
            }])
        })
}

/// Build the add-to-cart command.
pub fn to_add_to_cart_command(
    req: AddCartItemRequest,
    buyer_user_id: UserId,
) -> Result<AddToCartCommand, ApiError> {
    Ok(AddToCartCommand {
        buyer_user_id,
        product_id: parse_product_id(&req.product_id, "product_id")?,
        quantity: req.quantity,
    })
}

/// Build the set-quantity command from the path product id.
pub fn to_set_cart_item_quantity_command(
    req: SetCartItemQuantityRequest,
    buyer_user_id: UserId,
    product_id: ProductId,
) -> SetCartItemQuantityCommand {
    SetCartItemQuantityCommand {
        buyer_user_id,
        product_id,
        quantity: req.quantity,
    }
}

/// Build the remove-from-cart command from the path product id.
pub fn to_remove_from_cart_command(
    buyer_user_id: UserId,
    product_id: ProductId,
) -> RemoveFromCartCommand {
    RemoveFromCartCommand {
        buyer_user_id,
        product_id,
    }
}

/// One resolved cart line, as returned to the client.
#[derive(Debug, Serialize, ToSchema)]
pub struct CartLineResponse {
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub product_id: String,
    #[schema(example = "Ankara fabric, 6 yards")]
    pub product_name: String,
    #[schema(example = "2500.00", value_type = String)]
    pub unit_price: String,
    #[schema(example = 2)]
    pub quantity: u32,
    #[schema(example = "5000.00", value_type = String)]
    pub line_total: String,
}

/// The buyer's cart, resolved for display.
#[derive(Debug, Serialize, ToSchema)]
pub struct CartResponse {
    pub lines: Vec<CartLineResponse>,
    /// Advisory — the real total is computed again, per store, at checkout.
    #[schema(example = "5000.00", value_type = Option<String>)]
    pub total: Option<String>,
}

impl From<CartView> for CartResponse {
    fn from(view: CartView) -> Self {
        Self {
            lines: view
                .lines
                .into_iter()
                .map(|line| CartLineResponse {
                    product_id: line.product_id.to_string(),
                    product_name: line.product_name,
                    unit_price: render_amount(line.unit_price.money()),
                    quantity: line.quantity,
                    line_total: render_amount(line.line_total),
                })
                .collect(),
            total: view.total.map(render_amount),
        }
    }
}

// ── Orders ────────────────────────────────────────────────────────────────

/// The store an order was placed with.
#[derive(Debug, Serialize, ToSchema)]
pub struct OrderStoreResponse {
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub id: String,
    #[schema(example = "Ada Fabrics")]
    pub name: String,
    /// Always `null` for now: stores have no image in this API yet.
    pub image_url: Option<String>,
}

/// The rider delivering an order.
#[derive(Debug, Serialize, ToSchema)]
pub struct OrderRiderResponse {
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub id: String,
    #[schema(example = "Tunde Bello")]
    pub name: String,
}

/// One step in an order's history.
#[derive(Debug, Serialize, ToSchema)]
pub struct OrderStatusHistoryEntry {
    #[schema(example = "placed")]
    pub status: String,
    /// When the order reached this status, RFC 3339 UTC.
    #[schema(example = "2026-09-30T09:00:00+00:00")]
    pub occurred_at: String,
}

/// Where and when an order is delivered.
#[derive(Debug, Serialize, ToSchema)]
pub struct OrderDeliveryResponse {
    /// Always `null` for now: orders do not record a delivery address yet.
    pub address: Option<String>,
    /// Always `null` for now: there is no delivery estimate yet.
    pub estimated_at: Option<String>,
}

/// An add-on chosen with an order line.
#[derive(Debug, Serialize, ToSchema)]
pub struct OrderAdditionalItemResponse {
    #[schema(example = "Extra pepper")]
    pub name: String,
    #[schema(example = 1)]
    pub quantity: u32,
    #[schema(example = "100.00", value_type = String)]
    pub unit_price: String,
}

/// One line of an order.
#[derive(Debug, Serialize, ToSchema)]
pub struct OrderLineResponse {
    /// Always `product` for now: orders only contain products.
    #[schema(example = "product")]
    pub kind: String,
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub line_id: String,
    /// The catalog item (product) this line was bought from.
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub catalog_item_id: String,
    /// The product's name when the order was placed.
    #[schema(example = "Ankara fabric, 6 yards")]
    pub name: String,
    /// The product's current first image, or `null`.
    pub image_url: Option<String>,
    /// The price per unit when the order was placed.
    #[schema(example = "2500.00", value_type = String)]
    pub unit_price: String,
    #[schema(example = 2)]
    pub quantity: u32,
    /// `unit_price` times `quantity`.
    #[schema(example = "5000.00", value_type = String)]
    pub line_total: String,
    /// Always `null` for now: lines carry no buyer note yet.
    pub note: Option<String>,
    /// Always empty for now: orders carry no add-ons yet.
    pub additional_items: Vec<OrderAdditionalItemResponse>,
}

/// What was charged and, for the store, what it receives. Amounts are strings.
#[derive(Debug, Serialize, ToSchema)]
pub struct OrderMoneyResponse {
    #[schema(example = "NGN")]
    pub currency: String,
    /// The sum of every line total.
    #[schema(example = "5000.00", value_type = String)]
    pub gross: String,
    /// The platform fee, taken out of the store's side, not added for the buyer.
    #[schema(example = "250.0000", value_type = String)]
    pub fee: String,
    /// What the buyer paid. Equal to `gross`: the fee is not charged on top.
    #[schema(example = "5000.00", value_type = String)]
    pub total_charged: String,
    /// `gross` minus `fee`: what the store receives on delivery. Only shown
    /// to members of the store, `null` for the buyer.
    #[schema(example = "4750.0000", value_type = Option<String>)]
    pub seller_receivable: Option<String>,
    /// Always `null` for now: orders do not keep the payment provider's reference.
    pub payment_reference: Option<String>,
    /// When the buyer paid: the order is paid for at placement, so this is
    /// the placement time.
    #[schema(example = "2026-09-30T09:00:00+00:00")]
    pub paid_at: String,
}

/// What the caller may do with an order right now.
#[derive(Debug, Serialize, ToSchema)]
pub struct OrderPermissionsResponse {
    /// The order is still placed and the caller is the buyer, or an owner or
    /// manager of the store.
    pub can_cancel: bool,
    /// The order is still placed and the caller is the buyer.
    pub can_confirm_delivery: bool,
    /// Always `false` for now: there is no fulfilment status to update.
    pub can_update_status: bool,
    /// Always `false` for now: order sharing is not available.
    pub can_share: bool,
}

/// An order with everything its detail screen shows, from the caller's side.
#[derive(Debug, Serialize, ToSchema)]
pub struct OrderDetailResponse {
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub id: String,
    pub store: OrderStoreResponse,
    pub buyer: OrderBuyerResponse,
    /// Always `null` for now: there is no rider assignment yet.
    pub rider: Option<OrderRiderResponse>,
    #[schema(example = "placed")]
    pub status: String,
    /// Transitions, oldest first. Empty means the history is unknown (an
    /// order from before history was recorded), not that nothing happened.
    pub status_history: Vec<OrderStatusHistoryEntry>,
    pub delivery: OrderDeliveryResponse,
    pub items: Vec<OrderLineResponse>,
    pub money: OrderMoneyResponse,
    pub permissions: OrderPermissionsResponse,
    #[schema(example = "2026-09-30T09:00:00+00:00")]
    pub created_at: String,
    #[schema(example = "2026-09-30T09:00:00+00:00")]
    pub updated_at: String,
}

impl From<OrderDetail> for OrderDetailResponse {
    fn from(detail: OrderDetail) -> Self {
        let OrderDetail {
            order,
            store_name,
            buyer,
            item_image_urls,
            status_history,
            viewer,
        } = detail;
        // SAFETY: every persisted order's items and fee are same-currency NGN
        // with scale <=4 (enforced at write time), so neither the sum nor the
        // fee subtraction can hit a currency mismatch; a fee above the total
        // is rejected at placement.
        let gross = order
            .items_total()
            .expect("persisted order items are same-currency, in-scale NGN");
        let receivable = order
            .escrow_held()
            .expect("persisted order fee never exceeds its items total");
        let placed = order.status == OrderStatus::Placed;
        let items = order
            .items
            .iter()
            .map(|item| {
                let line_total = item
                    .unit_price
                    .money()
                    .multiply_by_quantity(item.quantity)
                    .expect("persisted line price times quantity stays in scale");
                OrderLineResponse {
                    kind: "product".to_string(),
                    line_id: item.id.to_string(),
                    catalog_item_id: item.product_id.to_string(),
                    name: item.product_name.clone(),
                    image_url: item_image_urls.get(&item.id).cloned(),
                    unit_price: render_amount(item.unit_price.money()),
                    quantity: item.quantity,
                    line_total: render_amount(line_total),
                    note: None,
                    additional_items: Vec::new(),
                }
            })
            .collect();
        Self {
            id: order.id.to_string(),
            store: OrderStoreResponse {
                id: order.store_id.to_string(),
                name: store_name,
                image_url: None,
            },
            buyer: buyer_response(&buyer),
            rider: None,
            status: order.status.as_str().to_string(),
            status_history: status_history
                .into_iter()
                .map(|entry| OrderStatusHistoryEntry {
                    status: entry.status.as_str().to_string(),
                    occurred_at: entry.occurred_at.to_rfc3339(),
                })
                .collect(),
            delivery: OrderDeliveryResponse {
                address: None,
                estimated_at: None,
            },
            items,
            money: OrderMoneyResponse {
                currency: gross.currency().to_string(),
                gross: render_amount(gross),
                fee: render_amount(order.fee),
                total_charged: render_amount(gross),
                seller_receivable: viewer.is_store_member().then(|| render_amount(receivable)),
                payment_reference: None,
                paid_at: order.created_at.to_rfc3339(),
            },
            permissions: OrderPermissionsResponse {
                can_cancel: placed && (viewer.is_buyer || viewer.is_store_manager()),
                can_confirm_delivery: placed && viewer.is_buyer,
                can_update_status: false,
                can_share: false,
            },
            created_at: order.created_at.to_rfc3339(),
            updated_at: order.updated_at.to_rfc3339(),
        }
    }
}

/// Query parameters for both order lists.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct OrderListQuery {
    /// Rows per page, 1 to 50. Defaults to 30.
    #[validate(range(min = 1, max = 50))]
    #[schema(example = 30)]
    pub limit: Option<u32>,
    /// The `next_cursor` of the previous page. Omit for the first page. Only
    /// valid for the same list and the same `contact_user_id`.
    #[schema(example = "76312d31...")]
    pub cursor: Option<String>,
    /// On your own orders: only orders placed with stores this user owns. On a
    /// store's queue: only orders placed by this user. Applied before paging.
    #[schema(value_type = Option<String>, example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub contact_user_id: Option<uuid::Uuid>,
}

/// Who placed an order, as much of them as a store's queue shows.
#[derive(Debug, Serialize, ToSchema)]
pub struct OrderBuyerResponse {
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub id: String,
    /// First and last name joined, or `null` if the buyer has set neither.
    #[schema(example = "Ada Okafor")]
    pub name: Option<String>,
    /// The buyer's profile image id, or `null`. An id, not a URL, like the
    /// profile endpoint returns.
    #[schema(example = "8f1c2a4e-3b5d-4c6f-9a7b-1d2e3f405162")]
    pub profile_image_id: Option<String>,
}

/// The buyer as a response, with first and last name joined.
fn buyer_response(buyer: &OrderBuyer) -> OrderBuyerResponse {
    let name = [buyer.first_name.as_deref(), buyer.last_name.as_deref()]
        .into_iter()
        .flatten()
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    OrderBuyerResponse {
        id: buyer.id.to_string(),
        name: (!name.is_empty()).then_some(name),
        profile_image_id: buyer.profile_image_id.clone(),
    }
}

/// One row of an order list. No delivery details, line items, payment
/// references or status history: open the order for those.
#[derive(Debug, Serialize, ToSchema)]
pub struct OrderSummaryResponse {
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub id: String,
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub store_id: String,
    #[schema(example = "Ada Fabrics")]
    pub store_name: String,
    /// Always `null` for now: stores have no image in this API yet. Clients
    /// should fall back to a placeholder.
    pub store_image_url: Option<String>,
    /// The buyer. Present on a store's queue, `null` on your own orders.
    pub buyer: Option<OrderBuyerResponse>,
    #[schema(example = "placed")]
    pub status: String,
    /// When the status last changed, RFC 3339 UTC.
    #[schema(example = "2026-09-30T10:00:00+00:00")]
    pub status_updated_at: String,
    /// What the buyer was charged: the sum of every line's price times quantity.
    #[schema(example = "5000.00", value_type = String)]
    pub total: String,
    #[schema(example = "NGN")]
    pub currency: String,
    /// Units across all lines: a line of quantity 3 counts 3.
    #[schema(example = 2)]
    pub items_count: u32,
    /// The first image of the first ordered product, or `null`.
    pub primary_item_image_url: Option<String>,
    #[schema(example = "2026-09-30T09:00:00+00:00")]
    pub created_at: String,
}

impl OrderSummaryResponse {
    /// `include_buyer` is true for a store's queue and false for the caller's
    /// own orders, where the buyer is the caller.
    fn from_summary(summary: OrderSummary, include_buyer: bool) -> Self {
        let buyer = include_buyer.then(|| buyer_response(&summary.buyer));
        Self {
            id: summary.id.to_string(),
            store_id: summary.store_id.to_string(),
            store_name: summary.store_name,
            store_image_url: None,
            buyer,
            status: summary.status.as_str().to_string(),
            status_updated_at: summary.status_updated_at.to_rfc3339(),
            total: render_amount(summary.total),
            currency: summary.total.currency().to_string(),
            items_count: summary.items_count,
            primary_item_image_url: summary.primary_item_image_url,
            created_at: summary.created_at.to_rfc3339(),
        }
    }
}

/// Where the next page starts.
#[derive(Debug, Serialize, ToSchema)]
pub struct OrderPageInfo {
    /// Pass as `cursor` to fetch the next page, or `null` on the last page.
    pub next_cursor: Option<String>,
    /// Whether another page exists.
    pub has_next_page: bool,
}

/// One page of orders, newest first.
#[derive(Debug, Serialize, ToSchema)]
pub struct OrderListResponse {
    pub orders: Vec<OrderSummaryResponse>,
    pub pagination: OrderPageInfo,
}

impl OrderListResponse {
    /// Build the response for a page, encoding its continuation cursor for
    /// `scope`. `include_buyer` as in [`OrderSummaryResponse::from_summary`].
    pub fn from_page(page: OrderSummaryPage, scope: &CursorScope, include_buyer: bool) -> Self {
        let next_cursor = page
            .next_cursor
            .map(|cursor| order_cursor::encode(scope, &cursor));
        Self {
            orders: page
                .orders
                .into_iter()
                .map(|summary| OrderSummaryResponse::from_summary(summary, include_buyer))
                .collect(),
            pagination: OrderPageInfo {
                has_next_page: next_cursor.is_some(),
                next_cursor,
            },
        }
    }
}

/// One store's placed order, as summarized in a checkout response — lighter
/// than [`OrderDetailResponse`], mirroring the receipt shape
/// `PlaceOrder`/`ConfirmDelivery`/`CancelOrder` actually produce rather than
/// re-fetching each full `Order` afterward (same reasoning
/// `WithdrawAccepted` returns a receipt, not a re-fetched `Wallet`).
#[derive(Debug, Serialize, ToSchema)]
pub struct PlacedOrderResponse {
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub order_id: String,
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub store_id: String,
    #[schema(example = "2500.00", value_type = String)]
    pub gross: String,
    #[schema(example = "125.0000", value_type = String)]
    pub fee: String,
}

/// What checking out produced: one order per store the cart's items span.
#[derive(Debug, Serialize, ToSchema)]
pub struct CheckoutResponse {
    pub orders: Vec<PlacedOrderResponse>,
    #[schema(example = "2500.00", value_type = String)]
    pub total_charged: String,
}

impl From<PlaceOrderReceipt> for CheckoutResponse {
    fn from(receipt: PlaceOrderReceipt) -> Self {
        Self {
            orders: receipt
                .orders
                .into_iter()
                .map(|placed| PlacedOrderResponse {
                    order_id: placed.order_id.to_string(),
                    store_id: placed.store_id.to_string(),
                    gross: render_amount(placed.gross),
                    fee: render_amount(placed.fee),
                })
                .collect(),
            total_charged: render_amount(receipt.total_charged),
        }
    }
}

/// Wraps [`CheckoutResponse`] — **202 Accepted**, money-mutating.
pub struct CheckoutAccepted(pub CheckoutResponse);

impl Responder for CheckoutAccepted {
    type Body = BoxBody;
    fn respond_to(self, _req: &HttpRequest) -> HttpResponse<Self::Body> {
        HttpResponse::Accepted().json(self.0)
    }
}

/// Build the checkout command. No request body — it checks out whatever the
/// buyer's cart currently holds; the fingerprint is derived from the cart's
/// own content (loaded by the handler) so a client cannot forge one that
/// doesn't match what is actually charged.
pub fn to_place_order_command(
    buyer_user_id: UserId,
    idempotency_key: IdempotencyKey,
    cart_fingerprint: &str,
) -> PlaceOrderCommand {
    PlaceOrderCommand {
        buyer: buyer_user_id,
        idempotency_key,
        fingerprint: RequestFingerprint::new(format!("{buyer_user_id}:{cart_fingerprint}")),
    }
}

/// A confirm-delivery or cancel receipt, as returned to the client.
#[derive(Debug, Serialize, ToSchema)]
pub struct OrderMoneyReceiptResponse {
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub order_id: String,
    #[schema(example = "placed")]
    pub status: String,
    #[schema(example = "2375.0000", value_type = String)]
    pub amount: String,
}

/// Wraps [`OrderMoneyReceiptResponse`] — **202 Accepted**.
pub struct OrderMoneyAccepted(pub OrderMoneyReceiptResponse);

impl Responder for OrderMoneyAccepted {
    type Body = BoxBody;
    fn respond_to(self, _req: &HttpRequest) -> HttpResponse<Self::Body> {
        HttpResponse::Accepted().json(self.0)
    }
}

impl From<ConfirmDeliveryReceipt> for OrderMoneyReceiptResponse {
    fn from(receipt: ConfirmDeliveryReceipt) -> Self {
        Self {
            order_id: receipt.order_id.to_string(),
            status: OrderStatus::Completed.as_str().to_string(),
            amount: render_amount(receipt.released),
        }
    }
}

impl From<CancelOrderReceipt> for OrderMoneyReceiptResponse {
    fn from(receipt: CancelOrderReceipt) -> Self {
        Self {
            order_id: receipt.order_id.to_string(),
            status: OrderStatus::Cancelled.as_str().to_string(),
            amount: render_amount(receipt.refunded),
        }
    }
}

/// Build the confirm-delivery command. The fingerprint is the order id
/// itself — the path already names exactly what is being confirmed, so a
/// key reused for a *different* order under the same path is what
/// "conflict" needs to catch, and nothing else varies per request.
pub fn to_confirm_delivery_command(
    actor: UserId,
    order_id: OrderId,
    idempotency_key: IdempotencyKey,
) -> ConfirmDeliveryCommand {
    ConfirmDeliveryCommand {
        actor,
        order_id,
        idempotency_key,
        fingerprint: RequestFingerprint::new(format!("confirm-delivery:{order_id}")),
    }
}

/// Build the cancel command. Same fingerprint reasoning as confirm-delivery.
pub fn to_cancel_order_command(
    actor: UserId,
    order_id: OrderId,
    idempotency_key: IdempotencyKey,
) -> CancelOrderCommand {
    CancelOrderCommand {
        actor,
        order_id,
        idempotency_key,
        fingerprint: RequestFingerprint::new(format!("cancel:{order_id}")),
    }
}

/// Build the command for one page of the caller's own orders. The cursor, if
/// any, is checked against the caller and filter it was issued for.
pub fn to_list_my_orders_command(
    buyer: UserId,
    query: &OrderListQuery,
) -> Result<(ListMyOrdersCommand, CursorScope), ApiError> {
    let store_owner = query.contact_user_id.map(UserId::from_uuid);
    let scope = CursorScope::buyer(buyer, store_owner);
    let after = query
        .cursor
        .as_deref()
        .map(|raw| order_cursor::decode(&scope, raw))
        .transpose()?;
    Ok((
        ListMyOrdersCommand {
            buyer,
            store_owner,
            after,
            limit: query.limit,
        },
        scope,
    ))
}

/// Build the command for one page of a store's order queue.
pub fn to_list_store_orders_command(
    actor: UserId,
    store_id: StoreId,
    query: &OrderListQuery,
) -> Result<(ListStoreOrdersCommand, CursorScope), ApiError> {
    let buyer = query.contact_user_id.map(UserId::from_uuid);
    let scope = CursorScope::store(store_id, buyer);
    let after = query
        .cursor
        .as_deref()
        .map(|raw| order_cursor::decode(&scope, raw))
        .transpose()?;
    Ok((
        ListStoreOrdersCommand {
            actor,
            store_id,
            buyer,
            after,
            limit: query.limit,
        },
        scope,
    ))
}

// ── Store reviews ─────────────────────────────────────────────────────────

/// A star rating and optional text review of a store.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct RateStoreRequest {
    /// 1 through 5.
    #[validate(range(min = 1, max = 5))]
    #[schema(example = 4)]
    pub rating: u8,
    /// Optional free-text review.
    #[validate(length(max = 2000))]
    #[schema(example = "Great food and fast service")]
    pub review_text: Option<String>,
}

/// A store review, as returned to the client.
#[derive(Debug, Serialize, ToSchema)]
pub struct StoreReviewResponse {
    #[schema(example = "f6f1c2d4-5e6f-7081-92a3-b4c5d6e7f813")]
    pub id: String,
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub store_id: String,
    #[schema(example = "a1f1c2d4-5e6f-7081-92a3-b4c5d6e7f814")]
    pub user_id: String,
    #[schema(example = 4)]
    pub rating: u8,
    pub review_text: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

impl From<StoreReview> for StoreReviewResponse {
    fn from(r: StoreReview) -> Self {
        Self {
            id: r.id.to_string(),
            store_id: r.store_id.to_string(),
            user_id: r.user_id.to_string(),
            rating: r.rating.value(),
            review_text: r.review_text,
            created_at: r.created_at.to_rfc3339(),
            updated_at: r.updated_at.to_rfc3339(),
        }
    }
}

/// A store's reviews.
#[derive(Debug, Serialize, ToSchema)]
pub struct StoreReviewListResponse {
    pub reviews: Vec<StoreReviewResponse>,
}

/// Build the rate-store command from the request and path store id.
pub fn to_rate_store_command(
    req: RateStoreRequest,
    actor_user_id: UserId,
    store_id: StoreId,
) -> RateStoreCommand {
    RateStoreCommand {
        actor_user_id,
        store_id,
        rating: req.rating,
        review_text: req.review_text,
    }
}

/// Parse a review id from its path segment.
pub fn to_delete_review_command(
    actor_user_id: UserId,
    review_id_raw: &str,
) -> Result<DeleteReviewCommand, ApiError> {
    let review_id = uuid::Uuid::parse_str(review_id_raw)
        .map(StoreReviewId::from_uuid)
        .map_err(|_| {
            ApiError::validation(vec![FieldError {
                field: "review_id".to_string(),
                message: "must be a UUID".to_string(),
            }])
        })?;
    Ok(DeleteReviewCommand {
        actor_user_id,
        review_id,
    })
}

// ── Product images ────────────────────────────────────────────────────────

/// A ready image media object to attach to a product.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct AddProductImageRequest {
    /// The caller-owned ready image media object's id.
    #[validate(length(min = 1))]
    #[schema(example = "a7f1c2d4-5e6f-7081-92a3-b4c5d6e7f815")]
    pub media_id: String,
    /// Display position, from zero through four.
    #[validate(range(max = 4))]
    #[schema(example = 0)]
    pub position: u8,
}

/// A product image attachment, as returned to the client.
#[derive(Debug, Serialize, ToSchema)]
pub struct ProductImageResponse {
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub product_id: String,
    #[schema(example = "a7f1c2d4-5e6f-7081-92a3-b4c5d6e7f815")]
    pub media_id: String,
    #[schema(example = "https://images.example.com/products/jollof-rice.jpg")]
    pub url: String,
    #[schema(example = 0)]
    pub position: u8,
    #[schema(example = "2026-09-07T12:00:00Z")]
    pub created_at: String,
}

impl From<ProductImage> for ProductImageResponse {
    fn from(image: ProductImage) -> Self {
        Self {
            product_id: image.product_id.to_string(),
            media_id: image.media_id.to_string(),
            url: image.url,
            position: image.position,
            created_at: image.created_at.to_rfc3339(),
        }
    }
}

/// A product's buyer-facing images.
#[derive(Debug, Serialize, ToSchema)]
pub struct ProductImageListResponse {
    pub images: Vec<ProductImageResponse>,
}

/// Whether a product image detach succeeded.
#[derive(Debug, Serialize, ToSchema)]
pub struct ProductImageAck {
    pub ok: bool,
}

/// Wraps [`ProductImageResponse`] for the attach endpoint, **201 Created**.
pub struct ProductImageCreated(pub ProductImageResponse);

impl Responder for ProductImageCreated {
    type Body = BoxBody;

    fn respond_to(self, _req: &HttpRequest) -> HttpResponse<Self::Body> {
        HttpResponse::Created().json(self.0)
    }
}

/// Build the attach-product-image command.
pub fn to_add_product_image_command(
    req: AddProductImageRequest,
    actor_user_id: UserId,
    product_id_raw: &str,
) -> Result<AddProductImageCommand, ApiError> {
    Ok(AddProductImageCommand {
        actor_user_id,
        product_id: parse_product_id(product_id_raw, "product_id")?,
        media_id: parse_uuid_id(&req.media_id, "media_id", MediaId::from_uuid)?,
        position: req.position,
    })
}

/// Build the detach-product-image command.
pub fn to_remove_product_image_command(
    actor_user_id: UserId,
    product_id_raw: &str,
    media_id_raw: &str,
) -> Result<RemoveProductImageCommand, ApiError> {
    Ok(RemoveProductImageCommand {
        actor_user_id,
        product_id: parse_product_id(product_id_raw, "product_id")?,
        media_id: parse_uuid_id(media_id_raw, "media_id", MediaId::from_uuid)?,
    })
}

// ── Product groups ────────────────────────────────────────────────────────

/// A new store-scoped product group.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct CreateProductGroupRequest {
    /// Display name, unique within this store.
    #[validate(length(min = 1, max = 255))]
    #[schema(example = "Combo meals")]
    pub name: String,
}

/// A replacement group name.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct UpdateProductGroupRequest {
    #[validate(length(min = 1, max = 255))]
    #[schema(example = "Weekend specials")]
    pub name: String,
}

/// A store-scoped product group, as returned to the client.
#[derive(Debug, Serialize, ToSchema)]
pub struct ProductGroupResponse {
    #[schema(example = "a7f1c2d4-5e6f-7081-92a3-b4c5d6e7f815")]
    pub id: String,
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub store_id: String,
    #[schema(example = "Combo meals")]
    pub name: String,
    pub created_at: String,
    pub updated_at: String,
}

impl From<ProductGroup> for ProductGroupResponse {
    fn from(g: ProductGroup) -> Self {
        Self {
            id: g.id.to_string(),
            store_id: g.store_id.to_string(),
            name: g.name,
            created_at: g.created_at.to_rfc3339(),
            updated_at: g.updated_at.to_rfc3339(),
        }
    }
}

/// Wraps [`ProductGroupResponse`] for the create endpoint, **201 Created**.
pub struct ProductGroupCreated(pub ProductGroupResponse);
impl Responder for ProductGroupCreated {
    type Body = BoxBody;
    fn respond_to(self, _req: &HttpRequest) -> HttpResponse<Self::Body> {
        HttpResponse::Created().json(self.0)
    }
}

/// A store's product groups.
#[derive(Debug, Serialize, ToSchema)]
pub struct ProductGroupListResponse {
    pub groups: Vec<ProductGroupResponse>,
}

/// A group's member products.
#[derive(Debug, Serialize, ToSchema)]
pub struct ProductGroupMembersResponse {
    pub products: Vec<ProductResponse>,
}

/// Whether a group deletion or membership change succeeded.
#[derive(Debug, Serialize, ToSchema)]
pub struct ProductGroupAck {
    pub ok: bool,
}

/// Build the create-group command.
pub fn to_create_product_group_command(
    req: CreateProductGroupRequest,
    actor_user_id: UserId,
    store_id: StoreId,
) -> CreateProductGroupCommand {
    CreateProductGroupCommand {
        actor_user_id,
        store_id,
        name: req.name,
    }
}

fn parse_group_id(raw: &str) -> Result<ProductGroupId, ApiError> {
    uuid::Uuid::parse_str(raw)
        .map(ProductGroupId::from_uuid)
        .map_err(|_| {
            ApiError::validation(vec![FieldError {
                field: "group_id".to_string(),
                message: "must be a UUID".to_string(),
            }])
        })
}

/// Build the update-group command.
pub fn to_update_product_group_command(
    req: UpdateProductGroupRequest,
    actor_user_id: UserId,
    group_id_raw: &str,
) -> Result<UpdateProductGroupCommand, ApiError> {
    Ok(UpdateProductGroupCommand {
        actor_user_id,
        group_id: parse_group_id(group_id_raw)?,
        name: req.name,
    })
}

/// Build the delete-group command.
pub fn to_delete_product_group_command(
    actor_user_id: UserId,
    group_id_raw: &str,
) -> Result<DeleteProductGroupCommand, ApiError> {
    Ok(DeleteProductGroupCommand {
        actor_user_id,
        group_id: parse_group_id(group_id_raw)?,
    })
}

/// Build a group-membership command from path segments.
pub fn to_group_membership_command(
    actor_user_id: UserId,
    group_id_raw: &str,
    product_id_raw: &str,
) -> Result<SetProductGroupMembershipCommand, ApiError> {
    Ok(SetProductGroupMembershipCommand {
        actor_user_id,
        group_id: parse_group_id(group_id_raw)?,
        product_id: parse_product_id(product_id_raw, "product_id")?,
    })
}

// ── Product likes ─────────────────────────────────────────────────────────

/// Whether a like toggle resulted in a like or removed one.
#[derive(Debug, Serialize, ToSchema)]
pub struct ToggleLikeResponse {
    pub liked: bool,
}

impl From<ToggleProductLikeReceipt> for ToggleLikeResponse {
    fn from(r: ToggleProductLikeReceipt) -> Self {
        Self { liked: r.liked }
    }
}

/// Build the toggle-like command from the path product id.
pub fn to_toggle_like_command(
    actor_user_id: UserId,
    product_id: ProductId,
) -> ToggleProductLikeCommand {
    ToggleProductLikeCommand {
        actor_user_id,
        product_id,
    }
}

/// A product's like count and the caller's own like state.
#[derive(Debug, Serialize, ToSchema)]
pub struct ProductLikeStatsResponse {
    pub count: i64,
    pub liked_by_caller: bool,
}

impl From<ProductLikeStats> for ProductLikeStatsResponse {
    fn from(s: ProductLikeStats) -> Self {
        Self {
            count: s.count,
            liked_by_caller: s.liked_by_caller,
        }
    }
}

/// Query parameters for the liked-products list.
#[derive(Debug, Deserialize, Validate, ToSchema, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct LikedProductsQuery {
    /// Rows per page, 1 to 50. Defaults to 20.
    #[validate(range(min = 1, max = 50))]
    #[schema(example = 20)]
    pub limit: Option<u32>,
    /// The `pagination.next_cursor` of the previous page. Omit for the first
    /// page. Only valid for the caller it was issued to.
    #[schema(example = "76312d31...")]
    pub cursor: Option<String>,
}

/// A liked product with the store and image fields its card needs.
#[derive(Debug, Serialize, ToSchema)]
pub struct LikedProductResponse {
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub id: String,
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub store_id: String,
    #[schema(example = "Ankara fabric, 6 yards")]
    pub name: String,
    pub description: Option<String>,
    #[schema(example = "2500.00", value_type = String)]
    pub price: String,
    pub is_active: bool,
    pub created_at: String,
    pub updated_at: String,
    /// When the caller liked this product. The list is ordered by this,
    /// newest first.
    #[schema(example = "2026-09-30T12:00:00+00:00")]
    pub liked_at: String,
    /// The owning store's display name.
    #[schema(example = "Ada Fabrics")]
    pub store_name: String,
    /// Always `null` for now: stores have no image in this API yet. The key is
    /// always present so a client can rely on a placeholder.
    #[schema(example = "https://cdn.kudicall.com/stores/ada.jpg")]
    pub store_image_url: Option<String>,
    /// The product's first image, or `null` if it has none. The key is always
    /// present.
    #[schema(example = "https://cdn.kudicall.com/products/ankara.jpg")]
    pub image_url: Option<String>,
}

impl From<LikedProduct> for LikedProductResponse {
    fn from(l: LikedProduct) -> Self {
        let p = l.product;
        Self {
            id: p.id.to_string(),
            store_id: p.store_id.to_string(),
            name: p.name,
            description: p.description,
            price: render_amount(p.price.money()),
            is_active: p.is_active,
            created_at: p.created_at.to_rfc3339(),
            updated_at: p.updated_at.to_rfc3339(),
            liked_at: l.liked_at.to_rfc3339(),
            store_name: l.store_name,
            store_image_url: l.store_image_url,
            image_url: l.image_url,
        }
    }
}

/// Where the next liked-products page starts.
#[derive(Debug, Serialize, ToSchema)]
pub struct LikedPageInfo {
    /// Pass as `cursor` to fetch the next page, or `null` on the last page.
    pub next_cursor: Option<String>,
    /// Whether another page exists.
    pub has_next_page: bool,
}

/// One page of the products a user currently likes, most recently liked
/// first.
#[derive(Debug, Serialize, ToSchema)]
pub struct LikedProductsResponse {
    pub products: Vec<LikedProductResponse>,
    pub pagination: LikedPageInfo,
}

impl LikedProductsResponse {
    /// Build the response for a page, encoding its continuation cursor for
    /// `scope`.
    pub fn from_page(page: LikedProductsPage, scope: &LikedCursorScope) -> Self {
        let next_cursor = page
            .next_cursor
            .map(|cursor| liked_cursor::encode(scope, &cursor));
        Self {
            products: page.products.into_iter().map(Into::into).collect(),
            pagination: LikedPageInfo {
                has_next_page: next_cursor.is_some(),
                next_cursor,
            },
        }
    }
}

/// Build the command for one page of the caller's liked products. The cursor,
/// if any, is checked against the caller it was issued to.
pub fn to_list_liked_products_command(
    user_id: UserId,
    query: &LikedProductsQuery,
) -> Result<(ListLikedProductsCommand, LikedCursorScope), ApiError> {
    let scope = LikedCursorScope::for_user(user_id);
    let after = query
        .cursor
        .as_deref()
        .map(|raw| liked_cursor::decode(&scope, raw))
        .transpose()?;
    Ok((
        ListLikedProductsCommand {
            user_id,
            after,
            limit: query.limit,
        },
        scope,
    ))
}

/// Build the set-like command from the path product id and target state.
pub fn to_set_like_command(
    actor_user_id: UserId,
    product_id: ProductId,
    liked: bool,
) -> SetProductLikeCommand {
    SetProductLikeCommand {
        actor_user_id,
        product_id,
        liked,
    }
}

/// The users who currently like a product.
#[derive(Debug, Serialize, ToSchema)]
pub struct ProductLikersResponse {
    pub user_ids: Vec<String>,
}

/// Query parameters for a batch like-status check.
#[derive(Debug, Deserialize, Validate, ToSchema, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ProductsLikeStatusQuery {
    /// Comma-separated product ids to check, up to 100.
    #[validate(length(min = 1))]
    #[schema(
        example = "e6f1c2d4-5e6f-7081-92a3-b4c5d6e7f812,e6f1c2d4-5e6f-7081-92a3-b4c5d6e7f813"
    )]
    pub product_ids: String,
}

/// The subset of the queried products the caller likes.
#[derive(Debug, Serialize, ToSchema)]
pub struct ProductsLikeStatusResponse {
    pub liked_product_ids: Vec<String>,
}

/// Parse a comma-separated product-id query string, rejecting anything not a
/// UUID and capping the batch at 100 to keep the query cheap.
pub fn parse_product_ids_query(raw: &str) -> Result<Vec<ProductId>, ApiError> {
    let ids: Result<Vec<ProductId>, ApiError> = raw
        .split(',')
        .map(str::trim)
        .filter(|segment| !segment.is_empty())
        .map(|segment| parse_product_id(segment, "product_ids"))
        .collect();
    let ids = ids?;
    if ids.len() > 100 {
        return Err(ApiError::validation(vec![FieldError {
            field: "product_ids".to_string(),
            message: "must contain at most 100 ids".to_string(),
        }]));
    }
    Ok(ids)
}

// ── Service packages ─────────────────────────────────────────────────────

/// A new priced package for a service.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct CreateServicePackageRequest {
    /// Display name.
    #[validate(length(min = 1, max = 255))]
    #[schema(example = "Basic wash")]
    pub name: String,
    /// Optional longer description.
    #[serde(default)]
    pub description: Option<String>,
    /// The package's price, as a decimal string.
    #[schema(example = "5000.00", value_type = String)]
    pub price: String,
    /// Optional package-specific image, distinct from the service's own
    /// images.
    #[serde(default)]
    pub image_media_id: Option<String>,
}

/// A partial update to a service package. Omitted fields are left
/// unchanged. **Cannot clear an existing description to empty** through
/// this DTO, the same limitation `UpdateProductRequest` accepts elsewhere
/// in this file.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct UpdateServicePackageRequest {
    #[serde(default)]
    #[validate(length(min = 1, max = 255))]
    pub name: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    /// New price, as a decimal string, if changing.
    #[serde(default)]
    #[schema(value_type = Option<String>)]
    pub price: Option<String>,
    #[serde(default)]
    pub is_active: Option<bool>,
}

/// A service's priced package, as returned to the client.
#[derive(Debug, Serialize, ToSchema)]
pub struct ServicePackageResponse {
    #[schema(example = "a7f1c2d4-5e6f-7081-92a3-b4c5d6e7f815")]
    pub id: String,
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub service_id: String,
    #[schema(example = "Basic wash")]
    pub name: String,
    pub description: Option<String>,
    #[schema(example = "5000.00", value_type = String)]
    pub price: String,
    pub is_active: bool,
    pub image_media_id: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

impl From<ServicePackage> for ServicePackageResponse {
    fn from(p: ServicePackage) -> Self {
        Self {
            id: p.id.to_string(),
            service_id: p.service_id.to_string(),
            name: p.name,
            description: p.description,
            price: render_amount(p.price.money()),
            is_active: p.is_active,
            image_media_id: p.image_media_id.map(|id| id.to_string()),
            created_at: p.created_at.to_rfc3339(),
            updated_at: p.updated_at.to_rfc3339(),
        }
    }
}

/// Wraps [`ServicePackageResponse`] for the create endpoint, **201 Created**.
pub struct ServicePackageCreated(pub ServicePackageResponse);
impl Responder for ServicePackageCreated {
    type Body = BoxBody;
    fn respond_to(self, _req: &HttpRequest) -> HttpResponse<Self::Body> {
        HttpResponse::Created().json(self.0)
    }
}

/// A service's packages.
#[derive(Debug, Serialize, ToSchema)]
pub struct ServicePackageListResponse {
    pub packages: Vec<ServicePackageResponse>,
}

/// Whether a package deletion succeeded.
#[derive(Debug, Serialize, ToSchema)]
pub struct ServicePackageAck {
    pub ok: bool,
}

fn parse_service_id(raw: &str) -> Result<ServiceId, ApiError> {
    parse_uuid_id(raw, "service_id", ServiceId::from_uuid)
}

fn parse_package_id(raw: &str) -> Result<ServicePackageId, ApiError> {
    parse_uuid_id(raw, "package_id", ServicePackageId::from_uuid)
}

/// Build the create-package command.
pub fn to_create_service_package_command(
    req: CreateServicePackageRequest,
    actor_user_id: UserId,
    service_id_raw: &str,
) -> Result<CreateServicePackageCommand, ApiError> {
    let price = Price::new(parse_price(&req.price)?).map_err(|_| {
        ApiError::validation(vec![FieldError {
            field: "price".to_string(),
            message: "must be a positive amount".to_string(),
        }])
    })?;
    let image_media_id = req
        .image_media_id
        .map(|raw| parse_uuid_id(&raw, "image_media_id", MediaId::from_uuid))
        .transpose()?;
    Ok(CreateServicePackageCommand {
        actor_user_id,
        service_id: parse_service_id(service_id_raw)?,
        name: req.name,
        description: req.description,
        price,
        image_media_id,
    })
}

/// Build the update-package command.
pub fn to_update_service_package_command(
    req: UpdateServicePackageRequest,
    actor_user_id: UserId,
    package_id_raw: &str,
) -> Result<UpdateServicePackageCommand, ApiError> {
    let price = req
        .price
        .map(|raw| {
            Price::new(parse_price(&raw)?).map_err(|_| {
                ApiError::validation(vec![FieldError {
                    field: "price".to_string(),
                    message: "must be a positive amount".to_string(),
                }])
            })
        })
        .transpose()?;
    Ok(UpdateServicePackageCommand {
        actor_user_id,
        package_id: parse_package_id(package_id_raw)?,
        name: req.name,
        description: req.description.map(Some),
        price,
        is_active: req.is_active,
    })
}

/// Build the delete-package command.
pub fn to_delete_service_package_command(
    actor_user_id: UserId,
    package_id_raw: &str,
) -> Result<DeleteServicePackageCommand, ApiError> {
    Ok(DeleteServicePackageCommand {
        actor_user_id,
        package_id: parse_package_id(package_id_raw)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use actix_web::ResponseError;

    fn closed_week() -> Vec<DayHoursRequest> {
        [
            "monday",
            "tuesday",
            "wednesday",
            "thursday",
            "friday",
            "saturday",
            "sunday",
        ]
        .into_iter()
        .map(|d| DayHoursRequest {
            day_of_week: d.to_string(),
            open_time: None,
            close_time: None,
        })
        .collect()
    }

    #[test]
    fn to_create_store_command_accepts_a_valid_request() {
        let req = CreateStoreRequest {
            name: "Ada's Fabrics".to_string(),
            description: None,
            store_type: "product".to_string(),
            hours: closed_week(),
        };
        let owner = UserId::generate();
        let cmd = to_create_store_command(req, owner).unwrap();
        assert_eq!(cmd.owner_user_id, owner);
        assert_eq!(cmd.name, "Ada's Fabrics");
    }

    #[test]
    fn to_create_store_command_rejects_an_unknown_store_type() {
        let req = CreateStoreRequest {
            name: "X".to_string(),
            description: None,
            store_type: "bogus".to_string(),
            hours: closed_week(),
        };
        let err = to_create_store_command(req, UserId::generate()).unwrap_err();
        assert_eq!(
            err.status_code(),
            actix_web::http::StatusCode::UNPROCESSABLE_ENTITY
        );
    }

    #[test]
    fn to_create_store_command_rejects_fewer_than_seven_days() {
        let mut hours = closed_week();
        hours.pop();
        let req = CreateStoreRequest {
            name: "X".to_string(),
            description: None,
            store_type: "product".to_string(),
            hours,
        };
        let err = to_create_store_command(req, UserId::generate()).unwrap_err();
        assert_eq!(
            err.status_code(),
            actix_web::http::StatusCode::UNPROCESSABLE_ENTITY
        );
    }

    #[test]
    fn to_add_team_member_command_parses_role_and_target() {
        let target = UserId::generate();
        let req = AddTeamMemberRequest {
            target_user_id: target.to_string(),
            role: "manager".to_string(),
        };
        let store_id = StoreId::generate();
        let cmd = to_add_team_member_command(req, UserId::generate(), store_id).unwrap();
        assert_eq!(cmd.target_user_id, target);
        assert_eq!(cmd.role, TeamRole::Manager);
    }

    #[test]
    fn to_add_team_member_command_rejects_a_non_uuid_target() {
        let req = AddTeamMemberRequest {
            target_user_id: "not-a-uuid".to_string(),
            role: "manager".to_string(),
        };
        let err =
            to_add_team_member_command(req, UserId::generate(), StoreId::generate()).unwrap_err();
        assert_eq!(
            err.status_code(),
            actix_web::http::StatusCode::UNPROCESSABLE_ENTITY
        );
    }

    #[test]
    fn to_create_product_command_parses_the_price() {
        let req = CreateProductRequest {
            name: "Fabric".to_string(),
            description: None,
            price: "2500.00".to_string(),
        };
        let cmd = to_create_product_command(req, UserId::generate(), StoreId::generate()).unwrap();
        assert_eq!(cmd.price.amount(), rust_decimal::Decimal::new(250000, 2));
    }

    #[test]
    fn to_create_product_command_rejects_a_malformed_price() {
        let req = CreateProductRequest {
            name: "Fabric".to_string(),
            description: None,
            price: "not-a-price".to_string(),
        };
        let err =
            to_create_product_command(req, UserId::generate(), StoreId::generate()).unwrap_err();
        assert_eq!(
            err.status_code(),
            actix_web::http::StatusCode::UNPROCESSABLE_ENTITY
        );
    }

    #[test]
    fn to_update_product_command_carries_the_partial_fields() {
        let req = UpdateProductRequest {
            name: None,
            description: Some("New description".to_string()),
            price: None,
        };
        let cmd =
            to_update_product_command(req, UserId::generate(), ProductId::generate()).unwrap();
        assert_eq!(cmd.name, None);
        assert_eq!(cmd.description, Some(Some("New description".to_string())));
        assert_eq!(cmd.price, None);
    }
}

// ── Product and service group attachments ────────────────────────────────

/// Selection limits for a required complimentary product group.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct AttachComplimentaryGroupRequest {
    /// Minimum number of products the buyer must select.
    #[schema(example = 1)]
    pub min_selections: u32,
    /// Maximum number of products the buyer may select.
    #[schema(example = 2)]
    pub max_selections: u32,
}

/// A required complimentary group attached to a product.
#[derive(Debug, Serialize, ToSchema)]
pub struct ProductComplimentaryGroupResponse {
    /// Product receiving the required selection.
    #[schema(example = "a7f1c2d4-5e6f-7081-92a3-b4c5d6e7f815")]
    pub product_id: String,
    /// Product group the buyer selects from.
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub group_id: String,
    /// Minimum number of products the buyer must select.
    #[schema(example = 1)]
    pub min_selections: u32,
    /// Maximum number of products the buyer may select.
    #[schema(example = 2)]
    pub max_selections: u32,
    /// When the attachment was created, as RFC 3339.
    #[schema(example = "2026-09-07T12:00:00Z")]
    pub created_at: String,
}

impl From<ProductComplimentaryGroup> for ProductComplimentaryGroupResponse {
    fn from(attachment: ProductComplimentaryGroup) -> Self {
        Self {
            product_id: attachment.product_id.to_string(),
            group_id: attachment.group_id.to_string(),
            min_selections: attachment.min_selections,
            max_selections: attachment.max_selections,
            created_at: attachment.created_at.to_rfc3339(),
        }
    }
}

/// Required complimentary groups attached to a product.
#[derive(Debug, Serialize, ToSchema)]
pub struct ProductComplimentaryGroupListResponse {
    /// The product's required group selections.
    pub groups: Vec<ProductComplimentaryGroupResponse>,
}

/// An optional extras group attached to a product.
#[derive(Debug, Serialize, ToSchema)]
pub struct ProductExtrasGroupResponse {
    /// Product receiving the optional add-on.
    #[schema(example = "a7f1c2d4-5e6f-7081-92a3-b4c5d6e7f815")]
    pub product_id: String,
    /// Product group the buyer may select extras from.
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub group_id: String,
    /// When the attachment was created, as RFC 3339.
    #[schema(example = "2026-09-07T12:00:00Z")]
    pub created_at: String,
}

impl From<ProductExtrasGroup> for ProductExtrasGroupResponse {
    fn from(attachment: ProductExtrasGroup) -> Self {
        Self {
            product_id: attachment.product_id.to_string(),
            group_id: attachment.group_id.to_string(),
            created_at: attachment.created_at.to_rfc3339(),
        }
    }
}

/// Optional extras groups attached to a product.
#[derive(Debug, Serialize, ToSchema)]
pub struct ProductExtrasGroupListResponse {
    /// The product's optional extras groups.
    pub groups: Vec<ProductExtrasGroupResponse>,
}

/// A required complimentary group attached to a service.
#[derive(Debug, Serialize, ToSchema)]
pub struct ServiceComplimentaryGroupResponse {
    /// Service receiving the required selection.
    #[schema(example = "c4f1c2d4-5e6f-7081-92a3-b4c5d6e7f812")]
    pub service_id: String,
    /// Product group the buyer selects from.
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub group_id: String,
    /// Minimum number of products the buyer must select.
    #[schema(example = 1)]
    pub min_selections: u32,
    /// Maximum number of products the buyer may select.
    #[schema(example = 2)]
    pub max_selections: u32,
    /// When the attachment was created, as RFC 3339.
    #[schema(example = "2026-09-07T12:00:00Z")]
    pub created_at: String,
}

impl From<ServiceComplimentaryGroup> for ServiceComplimentaryGroupResponse {
    fn from(attachment: ServiceComplimentaryGroup) -> Self {
        Self {
            service_id: attachment.service_id.to_string(),
            group_id: attachment.group_id.to_string(),
            min_selections: attachment.min_selections,
            max_selections: attachment.max_selections,
            created_at: attachment.created_at.to_rfc3339(),
        }
    }
}

/// Required complimentary groups attached to a service.
#[derive(Debug, Serialize, ToSchema)]
pub struct ServiceComplimentaryGroupListResponse {
    /// The service's required group selections.
    pub groups: Vec<ServiceComplimentaryGroupResponse>,
}

/// An optional extras group attached to a service.
#[derive(Debug, Serialize, ToSchema)]
pub struct ServiceExtrasGroupResponse {
    /// Service receiving the optional add-on.
    #[schema(example = "c4f1c2d4-5e6f-7081-92a3-b4c5d6e7f812")]
    pub service_id: String,
    /// Product group the buyer may select extras from.
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub group_id: String,
    /// When the attachment was created, as RFC 3339.
    #[schema(example = "2026-09-07T12:00:00Z")]
    pub created_at: String,
}

impl From<ServiceExtrasGroup> for ServiceExtrasGroupResponse {
    fn from(attachment: ServiceExtrasGroup) -> Self {
        Self {
            service_id: attachment.service_id.to_string(),
            group_id: attachment.group_id.to_string(),
            created_at: attachment.created_at.to_rfc3339(),
        }
    }
}

/// Optional extras groups attached to a service.
#[derive(Debug, Serialize, ToSchema)]
pub struct ServiceExtrasGroupListResponse {
    /// The service's optional extras groups.
    pub groups: Vec<ServiceExtrasGroupResponse>,
}

/// Whether a service group attachment change succeeded.
#[derive(Debug, Serialize, ToSchema)]
pub struct ServiceGroupAck {
    /// `true` when the requested change completed.
    #[schema(example = true)]
    pub ok: bool,
}

/// Parse a product id from an attachment route path segment.
pub fn parse_attachment_product_id(raw: &str) -> Result<ProductId, ApiError> {
    parse_product_id(raw, "product_id")
}

/// Parse a service id from an attachment route path segment.
pub fn parse_attachment_service_id(raw: &str) -> Result<ServiceId, ApiError> {
    parse_service_id(raw)
}

/// Build the command for attaching a required group to a product.
pub fn to_attach_product_complimentary_group_command(
    req: AttachComplimentaryGroupRequest,
    actor_user_id: UserId,
    product_id_raw: &str,
    group_id_raw: &str,
) -> Result<AttachProductComplimentaryGroupCommand, ApiError> {
    Ok(AttachProductComplimentaryGroupCommand {
        actor_user_id,
        product_id: parse_attachment_product_id(product_id_raw)?,
        group_id: parse_group_id(group_id_raw)?,
        min_selections: req.min_selections,
        max_selections: req.max_selections,
    })
}

/// Build the command for detaching a required group from a product.
pub fn to_detach_product_complimentary_group_command(
    actor_user_id: UserId,
    product_id_raw: &str,
    group_id_raw: &str,
) -> Result<DetachProductComplimentaryGroupCommand, ApiError> {
    Ok(DetachProductComplimentaryGroupCommand {
        actor_user_id,
        product_id: parse_attachment_product_id(product_id_raw)?,
        group_id: parse_group_id(group_id_raw)?,
    })
}

/// Build the command for attaching an optional extras group to a product.
pub fn to_attach_product_extras_group_command(
    actor_user_id: UserId,
    product_id_raw: &str,
    group_id_raw: &str,
) -> Result<AttachProductExtrasGroupCommand, ApiError> {
    Ok(AttachProductExtrasGroupCommand {
        actor_user_id,
        product_id: parse_attachment_product_id(product_id_raw)?,
        group_id: parse_group_id(group_id_raw)?,
    })
}

/// Build the command for detaching an optional extras group from a product.
pub fn to_detach_product_extras_group_command(
    actor_user_id: UserId,
    product_id_raw: &str,
    group_id_raw: &str,
) -> Result<DetachProductExtrasGroupCommand, ApiError> {
    Ok(DetachProductExtrasGroupCommand {
        actor_user_id,
        product_id: parse_attachment_product_id(product_id_raw)?,
        group_id: parse_group_id(group_id_raw)?,
    })
}

/// Build the command for attaching a required group to a service.
pub fn to_attach_service_complimentary_group_command(
    req: AttachComplimentaryGroupRequest,
    actor_user_id: UserId,
    service_id_raw: &str,
    group_id_raw: &str,
) -> Result<AttachServiceComplimentaryGroupCommand, ApiError> {
    Ok(AttachServiceComplimentaryGroupCommand {
        actor_user_id,
        service_id: parse_attachment_service_id(service_id_raw)?,
        group_id: parse_group_id(group_id_raw)?,
        min_selections: req.min_selections,
        max_selections: req.max_selections,
    })
}

/// Build the command for detaching a required group from a service.
pub fn to_detach_service_complimentary_group_command(
    actor_user_id: UserId,
    service_id_raw: &str,
    group_id_raw: &str,
) -> Result<DetachServiceComplimentaryGroupCommand, ApiError> {
    Ok(DetachServiceComplimentaryGroupCommand {
        actor_user_id,
        service_id: parse_attachment_service_id(service_id_raw)?,
        group_id: parse_group_id(group_id_raw)?,
    })
}

/// Build the command for attaching an optional extras group to a service.
pub fn to_attach_service_extras_group_command(
    actor_user_id: UserId,
    service_id_raw: &str,
    group_id_raw: &str,
) -> Result<AttachServiceExtrasGroupCommand, ApiError> {
    Ok(AttachServiceExtrasGroupCommand {
        actor_user_id,
        service_id: parse_attachment_service_id(service_id_raw)?,
        group_id: parse_group_id(group_id_raw)?,
    })
}

/// Build the command for detaching an optional extras group from a service.
pub fn to_detach_service_extras_group_command(
    actor_user_id: UserId,
    service_id_raw: &str,
    group_id_raw: &str,
) -> Result<DetachServiceExtrasGroupCommand, ApiError> {
    Ok(DetachServiceExtrasGroupCommand {
        actor_user_id,
        service_id: parse_attachment_service_id(service_id_raw)?,
        group_id: parse_group_id(group_id_raw)?,
    })
}

// ── Store items feed ──────────────────────────────────────────────────────

/// Query parameters for a store's catalog feed. Only the product side is
/// paginated — see [`kudicall_app::commerce::GetStoreItems`]'s doc for why.
#[derive(Debug, Deserialize, Validate, ToSchema, utoipa::IntoParams)]
pub struct StoreItemsQuery {
    /// One-based page of products, default 1.
    #[serde(default = "default_page")]
    #[validate(range(min = 1))]
    #[schema(example = 1)]
    pub page: i64,
    /// Products per page, default 20, maximum 100.
    #[serde(default = "default_items_per_page")]
    #[validate(range(min = 1, max = 100))]
    #[schema(example = 20)]
    pub limit: i64,
}

fn default_items_per_page() -> i64 {
    20
}

/// One product in the feed, joined with its buyer-facing selections.
#[derive(Debug, Serialize, ToSchema)]
pub struct StoreItemProductResponse {
    pub product: ProductResponse,
    pub complimentary_groups: Vec<ProductComplimentaryGroupResponse>,
    pub extras_groups: Vec<ProductExtrasGroupResponse>,
    pub images: Vec<ProductImageResponse>,
}

impl From<ProductItem> for StoreItemProductResponse {
    fn from(item: ProductItem) -> Self {
        Self {
            product: item.product.into(),
            complimentary_groups: item
                .complimentary_groups
                .into_iter()
                .map(Into::into)
                .collect(),
            extras_groups: item.extras_groups.into_iter().map(Into::into).collect(),
            images: item.images.into_iter().map(Into::into).collect(),
        }
    }
}

/// One service in the feed, joined with its buyer-facing selections and
/// packages.
#[derive(Debug, Serialize, ToSchema)]
pub struct StoreItemServiceResponse {
    pub service: ServiceResponse,
    pub complimentary_groups: Vec<ServiceComplimentaryGroupResponse>,
    pub extras_groups: Vec<ServiceExtrasGroupResponse>,
    pub packages: Vec<ServicePackageResponse>,
}

impl From<ServiceItem> for StoreItemServiceResponse {
    fn from(item: ServiceItem) -> Self {
        Self {
            service: item.service.into(),
            complimentary_groups: item
                .complimentary_groups
                .into_iter()
                .map(Into::into)
                .collect(),
            extras_groups: item.extras_groups.into_iter().map(Into::into).collect(),
            packages: item.packages.into_iter().map(Into::into).collect(),
        }
    }
}

/// A shared catalog category and the store's services in it.
#[derive(Debug, Serialize, ToSchema)]
pub struct StoreItemCategoryResponse {
    pub category: ServiceCategoryResponse,
    pub services: Vec<StoreItemServiceResponse>,
}

impl From<CategoryItems> for StoreItemCategoryResponse {
    fn from(bucket: CategoryItems) -> Self {
        Self {
            category: bucket.category.into(),
            services: bucket.services.into_iter().map(Into::into).collect(),
        }
    }
}

/// Pagination metadata over the product side of the feed.
#[derive(Debug, Serialize, ToSchema)]
pub struct StoreItemsPaginationResponse {
    pub page: i64,
    pub limit: i64,
    pub total: i64,
    pub total_pages: i64,
}

impl From<ItemsPage> for StoreItemsPaginationResponse {
    fn from(page: ItemsPage) -> Self {
        let total_pages = if page.per_page > 0 {
            (page.total as f64 / page.per_page as f64).ceil() as i64
        } else {
            0
        };
        Self {
            page: page.page,
            limit: page.per_page,
            total: page.total,
            total_pages,
        }
    }
}

/// A store's full catalog feed: paginated products, and services grouped
/// by shared category.
#[derive(Debug, Serialize, ToSchema)]
pub struct StoreItemsResponse {
    pub products: Vec<StoreItemProductResponse>,
    pub pagination: StoreItemsPaginationResponse,
    pub categories: Vec<StoreItemCategoryResponse>,
}

impl From<StoreItems> for StoreItemsResponse {
    fn from(items: StoreItems) -> Self {
        Self {
            products: items.products.into_iter().map(Into::into).collect(),
            pagination: items.pagination.into(),
            categories: items.categories.into_iter().map(Into::into).collect(),
        }
    }
}

/// Build the get-store-items command from the query and path store id.
pub fn to_get_store_items_command(
    query: StoreItemsQuery,
    actor_user_id: UserId,
    store_id: StoreId,
) -> GetStoreItemsCommand {
    GetStoreItemsCommand {
        actor_user_id,
        store_id,
        page: query.page,
        per_page: query.limit,
    }
}

#[cfg(test)]
mod order_detail_tests {
    use super::*;
    use chrono::TimeZone;
    use kudicall_app::commerce::OrderViewer;
    use kudicall_common::{
        Currency, LedgerTransactionId, Money, OrderId, OrderItemId, ProductId, StoreId, UserId,
    };
    use kudicall_domain::commerce::{Order, OrderItem, OrderStatusEntry};
    use rust_decimal::dec;
    use std::collections::HashMap;

    fn at() -> chrono::DateTime<chrono::Utc> {
        chrono::Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    /// One line of 2 x 1000.00 with a 100.00 fee.
    fn detail(viewer: OrderViewer, status: OrderStatus) -> OrderDetail {
        let buyer = UserId::generate();
        let line = OrderItemId::generate();
        let mut order = Order::new(
            OrderId::generate(),
            buyer,
            StoreId::generate(),
            vec![OrderItem {
                id: line,
                order_id: OrderId::generate(),
                product_id: ProductId::generate(),
                product_name: "Ankara".to_string(),
                unit_price: Price::new(Money::new(dec!(1000.00), Currency::Ngn).unwrap()).unwrap(),
                quantity: 2,
            }],
            Money::new(dec!(100.00), Currency::Ngn).unwrap(),
            LedgerTransactionId::generate(),
            at(),
        );
        order.status = status;
        OrderDetail {
            order,
            store_name: "Ada Fabrics".to_string(),
            buyer: OrderBuyer {
                id: buyer,
                first_name: Some("Ada".to_string()),
                last_name: None,
                profile_image_id: None,
            },
            item_image_urls: HashMap::from([(line, "https://img.test/a".to_string())]),
            status_history: vec![OrderStatusEntry {
                status: OrderStatus::Placed,
                occurred_at: at(),
            }],
            viewer,
        }
    }

    fn buyer() -> OrderViewer {
        OrderViewer {
            is_buyer: true,
            team_role: None,
        }
    }

    fn member(role: TeamRole) -> OrderViewer {
        OrderViewer {
            is_buyer: false,
            team_role: Some(role),
        }
    }

    #[test]
    fn the_buyer_is_charged_the_gross_and_does_not_see_the_sellers_side() {
        let json = serde_json::to_value(OrderDetailResponse::from(detail(
            buyer(),
            OrderStatus::Placed,
        )))
        .unwrap();
        assert_eq!(json["money"]["gross"], "2000.00");
        assert_eq!(json["money"]["total_charged"], "2000.00");
        assert_eq!(json["money"]["fee"], "100.00");
        assert!(json["money"]["seller_receivable"].is_null());
        assert_eq!(json["items"][0]["line_total"], "2000.00");
        assert_eq!(json["items"][0]["image_url"], "https://img.test/a");
        assert_eq!(json["items"][0]["kind"], "product");
        assert_eq!(json["buyer"]["name"], "Ada");
        assert_eq!(json["store"]["name"], "Ada Fabrics");
        assert!(json["rider"].is_null());
        assert_eq!(json["status_history"][0]["status"], "placed");
    }

    #[test]
    fn store_members_see_gross_minus_fee_as_receivable() {
        for role in [TeamRole::Owner, TeamRole::Manager, TeamRole::Staff] {
            let json = serde_json::to_value(OrderDetailResponse::from(detail(
                member(role),
                OrderStatus::Placed,
            )))
            .unwrap();
            assert_eq!(json["money"]["seller_receivable"], "1900.00", "{role:?}");
        }
    }

    fn flags(viewer: OrderViewer, status: OrderStatus) -> (bool, bool) {
        let p = OrderDetailResponse::from(detail(viewer, status)).permissions;
        assert!(!p.can_update_status && !p.can_share);
        (p.can_cancel, p.can_confirm_delivery)
    }

    #[test]
    fn permissions_follow_role_while_the_order_is_placed() {
        assert_eq!(flags(buyer(), OrderStatus::Placed), (true, true));
        assert_eq!(
            flags(member(TeamRole::Owner), OrderStatus::Placed),
            (true, false)
        );
        assert_eq!(
            flags(member(TeamRole::Manager), OrderStatus::Placed),
            (true, false)
        );
        assert_eq!(
            flags(member(TeamRole::Staff), OrderStatus::Placed),
            (false, false)
        );
    }

    #[test]
    fn nothing_can_be_done_once_the_order_has_left_placed() {
        for status in [OrderStatus::Completed, OrderStatus::Cancelled] {
            assert_eq!(flags(buyer(), status), (false, false), "{status:?}");
            assert_eq!(
                flags(member(TeamRole::Owner), status),
                (false, false),
                "{status:?}"
            );
        }
    }
}
