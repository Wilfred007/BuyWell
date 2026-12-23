//! Commerce handlers: `/v1/stores/*`, `/v1/products/*`, `/v1/cart/*`,
//! `/v1/orders/*`.

use std::sync::Arc;

use actix_web::web;

use kudicall_app::commerce::{
    AddProductImage, AddProductToGroup, AddTeamMember, AddToCart, AttachProductComplimentaryGroup,
    AttachProductExtrasGroup, AttachServiceComplimentaryGroup, AttachServiceExtrasGroup,
    CancelOrder, CancelOrderOutcome, CloneStore, ConfirmDelivery, ConfirmDeliveryOutcome,
    CreateProduct, CreateProductGroup, CreateService, CreateServicePackage, CreateStore,
    DeactivateProduct, DeleteProductGroup, DeleteReview, DeleteService, DeleteServicePackage,
    DetachProductComplimentaryGroup, DetachProductExtrasGroup, DetachServiceComplimentaryGroup,
    DetachServiceExtrasGroup, GetCart, GetOrder, GetProductLikeStats, GetProductsLikeStatus,
    GetService, GetStore, GetStoreHierarchy, GetStoreItems, GetUserReview, ListGroupMembers,
    ListLikedProducts, ListMyCloneStores, ListMyMasterStores, ListMyOrders,
    ListProductComplimentaryGroups, ListProductExtrasGroups, ListProductImages, ListProductLikers,
    ListServiceCategories, ListServiceComplimentaryGroups, ListServiceExtrasGroups,
    ListServicePackages, ListStoreGroups, ListStoreOrders, ListStoreProducts, ListStoreReviews,
    ListStoreServices, PlaceOrder, PlaceOrderOutcome, RateStore, RemoveFromCart,
    RemoveProductFromGroup, RemoveProductImage, RemoveServiceImages, RemoveTeamMember,
    SearchServicesByCategory, SetCartItemQuantity, SetProductLike, ToggleProductLike,
    UpdateProduct, UpdateProductGroup, UpdateService, UpdateServicePackage, UpdateStoreHours,
};
use kudicall_common::{
    CatalogCategoryId, OrderId, ProductGroupId, ProductId, ServiceId, StoreId, UserId,
};

use crate::authz::{Authorized, ManageStore};
use crate::error::ApiError;
use crate::extractor::auth::AuthenticatedUser;
use crate::extractor::idempotency::Idempotent;
use crate::extractor::{ValidatedJson, ValidatedQuery};
use crate::openapi::tags;
use crate::user::commerce::dto::{
    parse_attachment_product_id, parse_attachment_service_id, parse_product_ids_query,
    to_add_product_image_command, to_add_team_member_command, to_add_to_cart_command,
    to_attach_product_complimentary_group_command, to_attach_product_extras_group_command,
    to_attach_service_complimentary_group_command, to_attach_service_extras_group_command,
    to_cancel_order_command, to_clone_store_command, to_confirm_delivery_command,
    to_create_product_command, to_create_product_group_command, to_create_service_command,
    to_create_service_package_command, to_create_store_command, to_deactivate_product_command,
    to_delete_product_group_command, to_delete_review_command, to_delete_service_command,
    to_delete_service_package_command, to_detach_product_complimentary_group_command,
    to_detach_product_extras_group_command, to_detach_service_complimentary_group_command,
    to_detach_service_extras_group_command, to_get_store_items_command,
    to_group_membership_command, to_list_liked_products_command, to_list_my_orders_command,
    to_list_store_orders_command, to_list_store_products_command, to_list_store_services_command,
    to_place_order_command, to_rate_store_command, to_remove_from_cart_command,
    to_remove_product_image_command, to_remove_service_images_command,
    to_remove_team_member_command, to_search_services_query, to_set_cart_item_quantity_command,
    to_set_like_command, to_toggle_like_command, to_update_product_command,
    to_update_product_group_command, to_update_service_command, to_update_service_package_command,
    to_update_store_hours_command, AddCartItemRequest, AddProductImageRequest,
    AddTeamMemberRequest, AttachComplimentaryGroupRequest, CartResponse, CheckoutAccepted,
    CheckoutResponse, CloneStoreRequest, CloneStoreResponse, CreateProductGroupRequest,
    CreateProductRequest, CreateServicePackageRequest, CreateServiceRequest, CreateStoreRequest,
    LikedProductsQuery, LikedProductsResponse, OrderDetailResponse, OrderListQuery,
    OrderListResponse, OrderMoneyAccepted, OrderMoneyReceiptResponse,
    ProductComplimentaryGroupListResponse, ProductCreated, ProductExtrasGroupListResponse,
    ProductGroupAck, ProductGroupCreated, ProductGroupListResponse, ProductGroupMembersResponse,
    ProductGroupResponse, ProductImageAck, ProductImageCreated, ProductImageListResponse,
    ProductImageResponse, ProductLikeStatsResponse, ProductLikersResponse, ProductListResponse,
    ProductResponse, ProductsLikeStatusQuery, ProductsLikeStatusResponse, RateStoreRequest,
    RemoveServiceImagesRequest, RemoveTeamMemberResponse, ServiceCategoryListResponse,
    ServiceComplimentaryGroupListResponse, ServiceCreated, ServiceExtrasGroupListResponse,
    ServiceGroupAck, ServiceListResponse, ServicePackageAck, ServicePackageCreated,
    ServicePackageListResponse, ServicePackageResponse, ServiceResponse, ServiceSearchQuery,
    SetCartItemQuantityRequest, StoreCloned, StoreCreated, StoreHierarchyResponse, StoreItemsQuery,
    StoreItemsResponse, StoreResponse, StoreReviewListResponse, StoreReviewResponse,
    StoreServicesQuery, TeamMemberAdded, TeamMemberResponse, ToggleLikeResponse,
    UpdateProductGroupRequest, UpdateProductRequest, UpdateServicePackageRequest,
    UpdateServiceRequest, UpdateStoreHoursRequest,
};

/// Create a store. The caller becomes its first `Owner`.
///
/// Requires `manage_store` (Seller role only).
#[utoipa::path(
    post,
    path = "/v1/stores",
    tag = tags::STORE,
    request_body = CreateStoreRequest,
    responses(
        (status = 201, description = "The created store", body = StoreResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "Caller is not a seller", body = ApiError),
        (status = 422, description = "Invalid field value", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn create_store_handler(
    actor: Authorized<ManageStore>,
    body: ValidatedJson<CreateStoreRequest>,
    uc: web::Data<Arc<CreateStore>>,
) -> Result<StoreCreated, ApiError> {
    let cmd = to_create_store_command(body.into_inner(), actor.user_id())?;
    let store = uc.execute(cmd).await?;
    Ok(StoreCreated(store.into()))
}

/// List the caller's active clone stores.
#[utoipa::path(
    get, path = "/v1/stores/clones", tag = tags::STORE,
    responses(
        (status = 200, description = "Active clone stores owned by the caller", body = [StoreResponse]),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "Caller is not a seller", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn list_my_clone_stores_handler(
    actor: Authorized<ManageStore>,
    uc: web::Data<Arc<ListMyCloneStores>>,
) -> Result<web::Json<Vec<StoreResponse>>, ApiError> {
    let stores = uc.execute(actor.user_id()).await?;
    Ok(web::Json(stores.into_iter().map(Into::into).collect()))
}

/// List the caller's active root stores that may be cloned.
#[utoipa::path(
    get, path = "/v1/stores/masters", tag = tags::STORE,
    responses(
        (status = 200, description = "Active master stores owned by the caller", body = [StoreResponse]),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "Caller is not a seller", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn list_my_master_stores_handler(
    actor: Authorized<ManageStore>,
    uc: web::Data<Arc<ListMyMasterStores>>,
) -> Result<web::Json<Vec<StoreResponse>>, ApiError> {
    let stores = uc.execute(actor.user_id()).await?;
    Ok(web::Json(stores.into_iter().map(Into::into).collect()))
}

/// Clone an active root store owned by the caller.
#[utoipa::path(
    post, path = "/v1/stores/{master_store_id}/clone", tag = tags::STORE,
    params(("master_store_id" = String, Path, description = "The owned root store's id")),
    request_body = CloneStoreRequest,
    responses(
        (status = 201, description = "The independently identified clone and its root", body = CloneStoreResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "Caller does not own the master store", body = ApiError),
        (status = 404, description = "No such store", body = ApiError),
        (status = 422, description = "Invalid override or target is not an active master", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn clone_store_handler(
    actor: Authorized<ManageStore>,
    path: web::Path<uuid::Uuid>,
    body: ValidatedJson<CloneStoreRequest>,
    uc: web::Data<Arc<CloneStore>>,
) -> Result<StoreCloned, ApiError> {
    let master_store_id = StoreId::from_uuid(path.into_inner());
    let command = to_clone_store_command(body.into_inner(), actor.user_id(), master_store_id)?;
    Ok(StoreCloned(uc.execute(command).await?.into()))
}

/// Return an owned master store and all of its active direct clones.
#[utoipa::path(
    get, path = "/v1/stores/{master_store_id}/hierarchy", tag = tags::STORE,
    params(("master_store_id" = String, Path, description = "The owned root store's id")),
    responses(
        (status = 200, description = "The owner-scoped store hierarchy", body = StoreHierarchyResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "Caller does not own the master store", body = ApiError),
        (status = 404, description = "No such store", body = ApiError),
        (status = 422, description = "Target is not an active master store", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn get_store_hierarchy_handler(
    actor: Authorized<ManageStore>,
    path: web::Path<uuid::Uuid>,
    uc: web::Data<Arc<GetStoreHierarchy>>,
) -> Result<web::Json<StoreHierarchyResponse>, ApiError> {
    let hierarchy = uc
        .execute(actor.user_id(), StoreId::from_uuid(path.into_inner()))
        .await?;
    Ok(web::Json(hierarchy.into()))
}

/// Look up a store by id.
///
/// Any authenticated user may browse any store.
#[utoipa::path(
    get,
    path = "/v1/stores/{id}",
    tag = tags::STORE,
    params(("id" = String, Path, description = "The store's id")),
    responses(
        (status = 200, description = "The store", body = StoreResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 404, description = "No such store", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn get_store_handler(
    _actor: AuthenticatedUser,
    path: web::Path<uuid::Uuid>,
    uc: web::Data<Arc<GetStore>>,
) -> Result<web::Json<StoreResponse>, ApiError> {
    let id = StoreId::from_uuid(path.into_inner());
    let store = uc.execute(id).await?;
    Ok(web::Json(store.into()))
}

/// Replace a store's weekly hours.
///
/// Requires `manage_store` and the caller to be an `Owner`/`Manager` of this
/// specific store.
#[utoipa::path(
    patch,
    path = "/v1/stores/{id}/hours",
    tag = tags::STORE,
    params(("id" = String, Path, description = "The store's id")),
    request_body = UpdateStoreHoursRequest,
    responses(
        (status = 200, description = "The store with its updated hours", body = StoreResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "Not authorized for this store", body = ApiError),
        (status = 404, description = "No such store", body = ApiError),
        (status = 422, description = "Invalid field value", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn update_store_hours_handler(
    actor: Authorized<ManageStore>,
    path: web::Path<uuid::Uuid>,
    body: ValidatedJson<UpdateStoreHoursRequest>,
    update_uc: web::Data<Arc<UpdateStoreHours>>,
    get_uc: web::Data<Arc<GetStore>>,
) -> Result<web::Json<StoreResponse>, ApiError> {
    let id = StoreId::from_uuid(path.into_inner());
    let cmd = to_update_store_hours_command(body.into_inner(), actor.user_id(), id)?;
    update_uc.execute(cmd).await?;
    let store = get_uc.execute(id).await?;
    Ok(web::Json(store.into()))
}

/// Add a team member to a store.
///
/// Requires `manage_store` and the caller to be an `Owner` of this specific
/// store.
#[utoipa::path(
    post,
    path = "/v1/stores/{id}/team",
    tag = tags::STORE,
    params(("id" = String, Path, description = "The store's id")),
    request_body = AddTeamMemberRequest,
    responses(
        (status = 201, description = "The new team membership", body = TeamMemberResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "Not authorized for this store", body = ApiError),
        (status = 422, description = "Invalid field value, or already a member", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn add_team_member_handler(
    actor: Authorized<ManageStore>,
    path: web::Path<uuid::Uuid>,
    body: ValidatedJson<AddTeamMemberRequest>,
    uc: web::Data<Arc<AddTeamMember>>,
) -> Result<TeamMemberAdded, ApiError> {
    let store_id = StoreId::from_uuid(path.into_inner());
    let cmd = to_add_team_member_command(body.into_inner(), actor.user_id(), store_id)?;
    let member = uc.execute(cmd).await?;
    Ok(TeamMemberAdded(member.into()))
}

/// Remove a team member from a store.
///
/// Requires `manage_store` and the caller to be an `Owner` of this specific
/// store. Refuses to remove the store's last `Owner`.
#[utoipa::path(
    delete,
    path = "/v1/stores/{id}/team/{user_id}",
    tag = tags::STORE,
    params(
        ("id" = String, Path, description = "The store's id"),
        ("user_id" = String, Path, description = "The member being removed"),
    ),
    responses(
        (status = 200, description = "The member was removed", body = RemoveTeamMemberResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "Not authorized for this store", body = ApiError),
        (status = 404, description = "No such team member", body = ApiError),
        (status = 409, description = "Cannot remove the store's last owner", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn remove_team_member_handler(
    actor: Authorized<ManageStore>,
    path: web::Path<(uuid::Uuid, uuid::Uuid)>,
    uc: web::Data<Arc<RemoveTeamMember>>,
) -> Result<web::Json<RemoveTeamMemberResponse>, ApiError> {
    let (store_uuid, user_uuid) = path.into_inner();
    let store_id = StoreId::from_uuid(store_uuid);
    let target_user_id = UserId::from_uuid(user_uuid);
    let cmd = to_remove_team_member_command(actor.user_id(), store_id, target_user_id);
    uc.execute(cmd).await?;
    Ok(web::Json(RemoveTeamMemberResponse { removed: true }))
}

/// List a store's products.
///
/// Any authenticated user may browse; a team member of the store additionally
/// sees deactivated products, a stranger sees only active ones.
#[utoipa::path(
    get,
    path = "/v1/stores/{id}/products",
    tag = tags::CATALOG,
    params(("id" = String, Path, description = "The store's id")),
    responses(
        (status = 200, description = "The store's products", body = ProductListResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn list_store_products_handler(
    actor: AuthenticatedUser,
    path: web::Path<uuid::Uuid>,
    uc: web::Data<Arc<ListStoreProducts>>,
) -> Result<web::Json<ProductListResponse>, ApiError> {
    let store_id = StoreId::from_uuid(path.into_inner());
    let cmd = to_list_store_products_command(actor.user_id, store_id);
    let products = uc.execute(cmd).await?;
    Ok(web::Json(ProductListResponse {
        products: products.into_iter().map(Into::into).collect(),
    }))
}

/// List a new product in a store.
///
/// Requires `manage_store` and the caller to be an `Owner`/`Manager` of an
/// `Active` store.
#[utoipa::path(
    post,
    path = "/v1/stores/{id}/products",
    tag = tags::CATALOG,
    params(("id" = String, Path, description = "The store's id")),
    request_body = CreateProductRequest,
    responses(
        (status = 201, description = "The created product", body = ProductResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "Not authorized for this store", body = ApiError),
        (status = 404, description = "No such store", body = ApiError),
        (status = 422, description = "Invalid field value, or the store is suspended", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn create_product_handler(
    actor: Authorized<ManageStore>,
    path: web::Path<uuid::Uuid>,
    body: ValidatedJson<CreateProductRequest>,
    uc: web::Data<Arc<CreateProduct>>,
) -> Result<ProductCreated, ApiError> {
    let store_id = StoreId::from_uuid(path.into_inner());
    let cmd = to_create_product_command(body.into_inner(), actor.user_id(), store_id)?;
    let product = uc.execute(cmd).await?;
    Ok(ProductCreated(product.into()))
}

/// Update a product's name, description, or price.
///
/// Requires `manage_store` and the caller to be an `Owner`/`Manager` of an
/// `Active` store. The product must currently be active.
#[utoipa::path(
    patch,
    path = "/v1/products/{id}",
    tag = tags::CATALOG,
    params(("id" = String, Path, description = "The product's id")),
    request_body = UpdateProductRequest,
    responses(
        (status = 200, description = "The updated product", body = ProductResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "Not authorized for this store", body = ApiError),
        (status = 404, description = "No such product", body = ApiError),
        (status = 422, description = "Invalid field value, the product is inactive, or the store is suspended", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn update_product_handler(
    actor: Authorized<ManageStore>,
    path: web::Path<uuid::Uuid>,
    body: ValidatedJson<UpdateProductRequest>,
    uc: web::Data<Arc<UpdateProduct>>,
) -> Result<web::Json<ProductResponse>, ApiError> {
    let id = ProductId::from_uuid(path.into_inner());
    let cmd = to_update_product_command(body.into_inner(), actor.user_id(), id)?;
    let product = uc.execute(cmd).await?;
    Ok(web::Json(product.into()))
}

/// Deactivate (soft-delist) a product.
///
/// Requires `manage_store` and the caller to be an `Owner`/`Manager` of the
/// product's store. Works even if the store is currently suspended.
#[utoipa::path(
    delete,
    path = "/v1/products/{id}",
    tag = tags::CATALOG,
    params(("id" = String, Path, description = "The product's id")),
    responses(
        (status = 200, description = "The product, now deactivated", body = ProductResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "Not authorized for this store", body = ApiError),
        (status = 404, description = "No such product", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn deactivate_product_handler(
    actor: Authorized<ManageStore>,
    path: web::Path<uuid::Uuid>,
    uc: web::Data<Arc<DeactivateProduct>>,
) -> Result<web::Json<ProductResponse>, ApiError> {
    let id = ProductId::from_uuid(path.into_inner());
    let cmd = to_deactivate_product_command(actor.user_id(), id);
    let product = uc.execute(cmd).await?;
    Ok(web::Json(product.into()))
}

/// List a store's service listings for its team.
#[utoipa::path(
    get, path = "/v1/services", tag = tags::CATALOG,
    params(StoreServicesQuery),
    responses(
        (status = 200, description = "The store's service listings", body = ServiceListResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "Not a member of this store", body = ApiError),
        (status = 422, description = "Invalid pagination", body = ApiError),
    ), security(("bearer_auth" = [])),
)]
pub async fn list_store_services_handler(
    actor: AuthenticatedUser,
    query: ValidatedQuery<StoreServicesQuery>,
    uc: web::Data<Arc<ListStoreServices>>,
) -> Result<web::Json<ServiceListResponse>, ApiError> {
    let command = to_list_store_services_command(query.into_inner(), actor.user_id)?;
    Ok(web::Json(uc.execute(command).await?.into()))
}

/// Create a service listing from already-confirmed media objects.
#[utoipa::path(
    post, path = "/v1/services", tag = tags::CATALOG,
    request_body = CreateServiceRequest,
    responses(
        (status = 201, description = "The created service listing", body = ServiceResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "Not authorized for this store", body = ApiError),
        (status = 404, description = "Store or category does not exist", body = ApiError),
        (status = 422, description = "Invalid price, fields, or media", body = ApiError),
    ), security(("bearer_auth" = [])),
)]
pub async fn create_service_handler(
    actor: Authorized<ManageStore>,
    body: ValidatedJson<CreateServiceRequest>,
    uc: web::Data<Arc<CreateService>>,
) -> Result<ServiceCreated, ApiError> {
    let command = to_create_service_command(body.into_inner(), actor.user_id())?;
    Ok(ServiceCreated(uc.execute(command).await?.into()))
}

/// Fetch an active service listing at its current authoritative price.
#[utoipa::path(
    get, path = "/v1/services/{service_id}", tag = tags::CATALOG,
    params(("service_id" = String, Path, description = "The service listing id")),
    responses(
        (status = 200, description = "The service listing", body = ServiceResponse),
        (status = 404, description = "No such active service listing", body = ApiError),
    ),
)]
pub async fn get_service_handler(
    path: web::Path<uuid::Uuid>,
    uc: web::Data<Arc<GetService>>,
) -> Result<web::Json<ServiceResponse>, ApiError> {
    Ok(web::Json(
        uc.execute(ServiceId::from_uuid(path.into_inner()))
            .await?
            .into(),
    ))
}

/// Update an active service listing.
#[utoipa::path(
    put, path = "/v1/services/{service_id}", tag = tags::CATALOG,
    params(("service_id" = String, Path, description = "The service listing id")),
    request_body = UpdateServiceRequest,
    responses(
        (status = 200, description = "The updated service listing", body = ServiceResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "Not authorized for this store", body = ApiError),
        (status = 404, description = "Service or category does not exist", body = ApiError),
        (status = 422, description = "Invalid price, fields, media, or listing state", body = ApiError),
    ), security(("bearer_auth" = [])),
)]
pub async fn update_service_handler(
    actor: Authorized<ManageStore>,
    path: web::Path<uuid::Uuid>,
    body: ValidatedJson<UpdateServiceRequest>,
    uc: web::Data<Arc<UpdateService>>,
) -> Result<web::Json<ServiceResponse>, ApiError> {
    let command = to_update_service_command(
        body.into_inner(),
        actor.user_id(),
        ServiceId::from_uuid(path.into_inner()),
    )?;
    Ok(web::Json(uc.execute(command).await?.into()))
}

/// Soft-delist a service listing.
#[utoipa::path(
    delete, path = "/v1/services/{service_id}", tag = tags::CATALOG,
    params(("service_id" = String, Path, description = "The service listing id")),
    responses(
        (status = 200, description = "The deactivated service listing", body = ServiceResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "Not authorized for this store", body = ApiError),
        (status = 404, description = "No such service listing", body = ApiError),
    ), security(("bearer_auth" = [])),
)]
pub async fn delete_service_handler(
    actor: Authorized<ManageStore>,
    path: web::Path<uuid::Uuid>,
    uc: web::Data<Arc<DeleteService>>,
) -> Result<web::Json<ServiceResponse>, ApiError> {
    let command =
        to_delete_service_command(actor.user_id(), ServiceId::from_uuid(path.into_inner()));
    Ok(web::Json(uc.execute(command).await?.into()))
}

/// Detach selected images without deleting their reusable media objects.
#[utoipa::path(
    delete, path = "/v1/services/{service_id}/images", tag = tags::CATALOG,
    params(("service_id" = String, Path, description = "The service listing id")),
    request_body = RemoveServiceImagesRequest,
    responses(
        (status = 200, description = "The listing with remaining images", body = ServiceResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "Not authorized for this store", body = ApiError),
        (status = 404, description = "No such service listing", body = ApiError),
        (status = 422, description = "Invalid or empty image id list", body = ApiError),
    ), security(("bearer_auth" = [])),
)]
pub async fn remove_service_images_handler(
    actor: Authorized<ManageStore>,
    path: web::Path<uuid::Uuid>,
    body: ValidatedJson<RemoveServiceImagesRequest>,
    uc: web::Data<Arc<RemoveServiceImages>>,
) -> Result<web::Json<ServiceResponse>, ApiError> {
    let command = to_remove_service_images_command(
        body.into_inner(),
        actor.user_id(),
        ServiceId::from_uuid(path.into_inner()),
    )?;
    Ok(web::Json(uc.execute(command).await?.into()))
}

/// Search active service listings in one shared category.
#[utoipa::path(
    get, path = "/v1/services/category/{category_id}", tag = tags::CATALOG,
    params(
        ("category_id" = String, Path, description = "Shared catalog category id"),
        ServiceSearchQuery,
    ),
    responses(
        (status = 200, description = "Matching active service listings", body = ServiceListResponse),
        (status = 422, description = "Invalid pagination or keyword", body = ApiError),
    ),
)]
pub async fn search_services_by_category_handler(
    path: web::Path<uuid::Uuid>,
    query: ValidatedQuery<ServiceSearchQuery>,
    uc: web::Data<Arc<SearchServicesByCategory>>,
) -> Result<web::Json<ServiceListResponse>, ApiError> {
    let query = to_search_services_query(
        query.into_inner(),
        CatalogCategoryId::from_uuid(path.into_inner()),
    );
    Ok(web::Json(uc.execute(query).await?.into()))
}

/// List active shared catalog categories available to service listings.
#[utoipa::path(
    get, path = "/v1/service-categories", tag = tags::CATALOG,
    responses((status = 200, description = "Active catalog categories", body = ServiceCategoryListResponse)),
)]
pub async fn list_service_categories_handler(
    uc: web::Data<Arc<ListServiceCategories>>,
) -> Result<web::Json<ServiceCategoryListResponse>, ApiError> {
    let categories = uc.execute().await?.into_iter().map(Into::into).collect();
    Ok(web::Json(ServiceCategoryListResponse { categories }))
}

// ── Cart ──────────────────────────────────────────────────────────────────

/// Read your cart, resolved against live product prices.
#[utoipa::path(
    get,
    path = "/v1/cart",
    tag = tags::CART,
    responses(
        (status = 200, description = "The buyer's cart", body = CartResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn get_cart_handler(
    actor: AuthenticatedUser,
    uc: web::Data<Arc<GetCart>>,
) -> Result<web::Json<CartResponse>, ApiError> {
    let cart = uc.execute(actor.user_id).await?;
    Ok(web::Json(cart.into()))
}

/// Add a product to your cart.
///
/// Not money-mutating — nothing is charged until checkout.
#[utoipa::path(
    post,
    path = "/v1/cart/items",
    tag = tags::CART,
    request_body = AddCartItemRequest,
    responses(
        (status = 200, description = "The buyer's cart, with the item added", body = CartResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 422, description = "Unknown/deactivated product, or invalid quantity", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn add_to_cart_handler(
    actor: AuthenticatedUser,
    body: ValidatedJson<AddCartItemRequest>,
    add_uc: web::Data<Arc<AddToCart>>,
    get_uc: web::Data<Arc<GetCart>>,
) -> Result<web::Json<CartResponse>, ApiError> {
    let cmd = to_add_to_cart_command(body.into_inner(), actor.user_id)?;
    add_uc.execute(cmd).await?;
    let cart = get_uc.execute(actor.user_id).await?;
    Ok(web::Json(cart.into()))
}

/// Set a cart item's quantity exactly. `0` removes it.
#[utoipa::path(
    patch,
    path = "/v1/cart/items/{product_id}",
    tag = tags::CART,
    params(("product_id" = String, Path, description = "The product to update")),
    request_body = SetCartItemQuantityRequest,
    responses(
        (status = 200, description = "The buyer's cart, updated", body = CartResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 404, description = "No such item in the cart", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn set_cart_item_quantity_handler(
    actor: AuthenticatedUser,
    path: web::Path<uuid::Uuid>,
    body: ValidatedJson<SetCartItemQuantityRequest>,
    set_uc: web::Data<Arc<SetCartItemQuantity>>,
    get_uc: web::Data<Arc<GetCart>>,
) -> Result<web::Json<CartResponse>, ApiError> {
    let product_id = ProductId::from_uuid(path.into_inner());
    let cmd = to_set_cart_item_quantity_command(body.into_inner(), actor.user_id, product_id);
    set_uc.execute(cmd).await?;
    let cart = get_uc.execute(actor.user_id).await?;
    Ok(web::Json(cart.into()))
}

/// Remove a product from your cart. Idempotent — removing something already
/// absent is not an error.
#[utoipa::path(
    delete,
    path = "/v1/cart/items/{product_id}",
    tag = tags::CART,
    params(("product_id" = String, Path, description = "The product to remove")),
    responses(
        (status = 200, description = "The buyer's cart, with the item removed", body = CartResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn remove_from_cart_handler(
    actor: AuthenticatedUser,
    path: web::Path<uuid::Uuid>,
    remove_uc: web::Data<Arc<RemoveFromCart>>,
    get_uc: web::Data<Arc<GetCart>>,
) -> Result<web::Json<CartResponse>, ApiError> {
    let product_id = ProductId::from_uuid(path.into_inner());
    let cmd = to_remove_from_cart_command(actor.user_id, product_id);
    remove_uc.execute(cmd).await?;
    let cart = get_uc.execute(actor.user_id).await?;
    Ok(web::Json(cart.into()))
}

// ── Orders ────────────────────────────────────────────────────────────────

/// Check out your cart.
///
/// Splits a multi-store cart into one order per store, each paid in full
/// from your wallet. All or nothing — a shortfall on any one store's share
/// refuses the whole checkout, not just that store's order.
///
/// Retrying with the same `Idempotency-Key` returns the original receipt and
/// charges nothing a second time.
#[utoipa::path(
    post,
    path = "/v1/orders",
    tag = tags::ORDERS,
    params(
        ("Idempotency-Key" = String, Header, description = "Client-generated UUID. Required. Reuse it verbatim when retrying."),
    ),
    responses(
        (status = 202, description = "Orders placed and paid for", body = CheckoutResponse),
        (status = 400, description = "Idempotency-Key header missing or not a UUID", body = ApiError),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 404, description = "The caller has no wallet", body = ApiError),
        (status = 409, description = "The key was reused for a different cart, or an earlier attempt is still running", body = ApiError),
        (status = 422, description = "The cart is empty, a product no longer resolves, or the balance is too low", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn checkout_handler(
    actor: AuthenticatedUser,
    idem: Idempotent,
    cart_uc: web::Data<Arc<GetCart>>,
    uc: web::Data<Arc<PlaceOrder>>,
) -> Result<CheckoutAccepted, ApiError> {
    let cart = cart_uc.execute(actor.user_id).await?;
    let mut parts: Vec<String> = cart
        .lines
        .iter()
        .map(|line| format!("{}:{}", line.product_id, line.quantity))
        .collect();
    parts.sort();
    let cmd = to_place_order_command(actor.user_id, idem.key, &parts.join(","));
    let receipt = match uc.execute(cmd).await? {
        PlaceOrderOutcome::Placed(receipt) => receipt,
        PlaceOrderOutcome::Replayed(receipt) => {
            tracing::info!("checkout replayed from an idempotency record");
            receipt
        }
    };
    Ok(CheckoutAccepted(receipt.into()))
}

/// Open an order.
///
/// Visible to the order's buyer and to any member of the store it was placed
/// with. Anyone else gets the same 404 as for an id that doesn't exist, so an
/// order's existence is not disclosed. `money.seller_receivable` and the
/// action flags in `permissions` depend on who is asking.
#[utoipa::path(
    get,
    path = "/v1/orders/{id}",
    tag = tags::ORDERS,
    params(("id" = String, Path, description = "The order's id")),
    responses(
        (status = 200, description = "The order, as seen by the caller", body = OrderDetailResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 404, description = "No such order, or the caller is neither its buyer nor a member of its store", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn get_order_handler(
    actor: AuthenticatedUser,
    path: web::Path<uuid::Uuid>,
    uc: web::Data<Arc<GetOrder>>,
) -> Result<web::Json<OrderDetailResponse>, ApiError> {
    let id = OrderId::from_uuid(path.into_inner());
    let detail = uc.execute(actor.user_id, id).await?;
    Ok(web::Json(detail.into()))
}

/// List your own order history.
///
/// Newest first, cursor-paginated. `contact_user_id` limits it to orders placed
/// with stores that user owns, applied before paging so pages stay full.
#[utoipa::path(
    get,
    path = "/v1/orders",
    tag = tags::ORDERS,
    params(
        ("limit" = Option<u32>, Query, description = "Rows per page, 1-50, default 30"),
        ("cursor" = Option<String>, Query, description = "The previous page's next_cursor. Only valid for the same contact_user_id"),
        ("contact_user_id" = Option<String>, Query, description = "Only orders placed with stores this user owns"),
    ),
    responses(
        (status = 200, description = "One page of the buyer's orders, most recent first", body = OrderListResponse),
        (status = 400, description = "The cursor is invalid or was issued for a different list or filter", body = ApiError),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 422, description = "limit out of range or contact_user_id not a UUID", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn list_my_orders_handler(
    actor: AuthenticatedUser,
    query: ValidatedQuery<OrderListQuery>,
    uc: web::Data<Arc<ListMyOrders>>,
) -> Result<web::Json<OrderListResponse>, ApiError> {
    let (cmd, scope) = to_list_my_orders_command(actor.user_id, &query.into_inner())?;
    let page = uc.execute(cmd).await?;
    Ok(web::Json(OrderListResponse::from_page(page, &scope, false)))
}

/// List a store's order queue.
///
/// Requires `manage_store` and the caller to be a member of this specific
/// store (any role; sellers see their own order queue). Newest first,
/// cursor-paginated. `contact_user_id` limits it to that buyer's orders.
#[utoipa::path(
    get,
    path = "/v1/stores/{id}/orders",
    tag = tags::ORDERS,
    params(
        ("id" = String, Path, description = "The store's id"),
        ("limit" = Option<u32>, Query, description = "Rows per page, 1-50, default 30"),
        ("cursor" = Option<String>, Query, description = "The previous page's next_cursor. Only valid for the same store and contact_user_id"),
        ("contact_user_id" = Option<String>, Query, description = "Only orders placed by this buyer"),
    ),
    responses(
        (status = 200, description = "One page of the store's orders, most recent first", body = OrderListResponse),
        (status = 400, description = "The cursor is invalid or was issued for a different list or filter", body = ApiError),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "Not authorized for this store", body = ApiError),
        (status = 422, description = "limit out of range or contact_user_id not a UUID", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn list_store_orders_handler(
    actor: Authorized<ManageStore>,
    path: web::Path<uuid::Uuid>,
    query: ValidatedQuery<OrderListQuery>,
    uc: web::Data<Arc<ListStoreOrders>>,
) -> Result<web::Json<OrderListResponse>, ApiError> {
    let store_id = StoreId::from_uuid(path.into_inner());
    let (cmd, scope) =
        to_list_store_orders_command(actor.user_id(), store_id, &query.into_inner())?;
    let page = uc.execute(cmd).await?;
    Ok(web::Json(OrderListResponse::from_page(page, &scope, true)))
}

/// Confirm delivery of an order, releasing escrow to the seller.
///
/// Buyer-only. Retrying with the same `Idempotency-Key` replays the original
/// receipt and releases nothing a second time.
#[utoipa::path(
    post,
    path = "/v1/orders/{id}/confirm-delivery",
    tag = tags::ORDERS,
    params(
        ("id" = String, Path, description = "The order's id"),
        ("Idempotency-Key" = String, Header, description = "Client-generated UUID. Required."),
    ),
    responses(
        (status = 202, description = "Escrow released to the seller", body = OrderMoneyReceiptResponse),
        (status = 400, description = "Idempotency-Key header missing or not a UUID", body = ApiError),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "Caller is not this order's buyer", body = ApiError),
        (status = 404, description = "No such order", body = ApiError),
        (status = 409, description = "The order is not in a state that permits this, or the key is in flight", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn confirm_delivery_handler(
    actor: AuthenticatedUser,
    path: web::Path<uuid::Uuid>,
    idem: Idempotent,
    uc: web::Data<Arc<ConfirmDelivery>>,
) -> Result<OrderMoneyAccepted, ApiError> {
    let order_id = OrderId::from_uuid(path.into_inner());
    let cmd = to_confirm_delivery_command(actor.user_id, order_id, idem.key);
    let receipt = match uc.execute(cmd).await? {
        ConfirmDeliveryOutcome::Confirmed(receipt) => receipt,
        ConfirmDeliveryOutcome::Replayed(receipt) => {
            tracing::info!("confirm-delivery replayed from an idempotency record");
            receipt
        }
    };
    Ok(OrderMoneyAccepted(receipt.into()))
}

/// Cancel an order before delivery, refunding the buyer in full (including
/// the platform fee).
///
/// The buyer, or an `Owner`/`Manager` of the order's store, may cancel.
/// Retrying with the same `Idempotency-Key` replays the original receipt and
/// refunds nothing a second time.
#[utoipa::path(
    post,
    path = "/v1/orders/{id}/cancel",
    tag = tags::ORDERS,
    params(
        ("id" = String, Path, description = "The order's id"),
        ("Idempotency-Key" = String, Header, description = "Client-generated UUID. Required."),
    ),
    responses(
        (status = 202, description = "Order cancelled and refunded in full", body = OrderMoneyReceiptResponse),
        (status = 400, description = "Idempotency-Key header missing or not a UUID", body = ApiError),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "Caller is neither the buyer nor authorized for this store", body = ApiError),
        (status = 404, description = "No such order", body = ApiError),
        (status = 409, description = "The order is not in a state that permits this, or the key is in flight", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn cancel_order_handler(
    actor: AuthenticatedUser,
    path: web::Path<uuid::Uuid>,
    idem: Idempotent,
    uc: web::Data<Arc<CancelOrder>>,
) -> Result<OrderMoneyAccepted, ApiError> {
    let order_id = OrderId::from_uuid(path.into_inner());
    let cmd = to_cancel_order_command(actor.user_id, order_id, idem.key);
    let receipt = match uc.execute(cmd).await? {
        CancelOrderOutcome::Cancelled(receipt) => receipt,
        CancelOrderOutcome::Replayed(receipt) => {
            tracing::info!("cancel-order replayed from an idempotency record");
            receipt
        }
    };
    Ok(OrderMoneyAccepted(receipt.into()))
}

// ── Store reviews ─────────────────────────────────────────────────────────

/// Rate a store, or replace the caller's existing rating of it.
///
/// Any authenticated user may review any store — this is not a store-team
/// action.
#[utoipa::path(
    post, path = "/v1/stores/{id}/reviews", tag = tags::CATALOG,
    params(("id" = String, Path, description = "The store's id")),
    request_body = RateStoreRequest,
    responses(
        (status = 200, description = "The saved review", body = StoreReviewResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 404, description = "No such store", body = ApiError),
        (status = 422, description = "Rating out of range, or invalid fields", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn rate_store_handler(
    actor: AuthenticatedUser,
    path: web::Path<uuid::Uuid>,
    body: ValidatedJson<RateStoreRequest>,
    uc: web::Data<Arc<RateStore>>,
) -> Result<web::Json<StoreReviewResponse>, ApiError> {
    let store_id = StoreId::from_uuid(path.into_inner());
    let cmd = to_rate_store_command(body.into_inner(), actor.user_id, store_id);
    let review = uc.execute(cmd).await?;
    Ok(web::Json(review.into()))
}

/// List a store's reviews.
#[utoipa::path(
    get, path = "/v1/stores/{id}/reviews", tag = tags::CATALOG,
    params(("id" = String, Path, description = "The store's id")),
    responses(
        (status = 200, description = "The store's reviews", body = StoreReviewListResponse),
    ),
)]
pub async fn list_store_reviews_handler(
    path: web::Path<uuid::Uuid>,
    uc: web::Data<Arc<ListStoreReviews>>,
) -> Result<web::Json<StoreReviewListResponse>, ApiError> {
    let store_id = StoreId::from_uuid(path.into_inner());
    let reviews = uc.execute(store_id).await?;
    Ok(web::Json(StoreReviewListResponse {
        reviews: reviews.into_iter().map(Into::into).collect(),
    }))
}

/// Fetch the caller's own review of a store, if they have written one.
#[utoipa::path(
    get, path = "/v1/stores/{id}/reviews/me", tag = tags::CATALOG,
    params(("id" = String, Path, description = "The store's id")),
    responses(
        (status = 200, description = "The caller's review, or null", body = Option<StoreReviewResponse>),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn get_my_store_review_handler(
    actor: AuthenticatedUser,
    path: web::Path<uuid::Uuid>,
    uc: web::Data<Arc<GetUserReview>>,
) -> Result<web::Json<Option<StoreReviewResponse>>, ApiError> {
    let store_id = StoreId::from_uuid(path.into_inner());
    let review = uc.execute(store_id, actor.user_id).await?;
    Ok(web::Json(review.map(Into::into)))
}

/// Delete the caller's own review.
#[utoipa::path(
    delete, path = "/v1/reviews/{review_id}", tag = tags::CATALOG,
    params(("review_id" = String, Path, description = "The review's id")),
    responses(
        (status = 200, description = "The review was deleted", body = ProductGroupAck),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "Not the review's own author", body = ApiError),
        (status = 404, description = "No such review", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn delete_review_handler(
    actor: AuthenticatedUser,
    path: web::Path<String>,
    uc: web::Data<Arc<DeleteReview>>,
) -> Result<web::Json<ProductGroupAck>, ApiError> {
    let cmd = to_delete_review_command(actor.user_id, &path.into_inner())?;
    uc.execute(cmd).await?;
    Ok(web::Json(ProductGroupAck { ok: true }))
}

// ── Product groups ────────────────────────────────────────────────────────

/// Create a store-scoped product group.
///
/// Requires `manage_store` and the caller to be an `Owner`/`Manager` of this
/// specific store.
#[utoipa::path(
    post, path = "/v1/stores/{id}/groups", tag = tags::CATALOG,
    params(("id" = String, Path, description = "The store's id")),
    request_body = CreateProductGroupRequest,
    responses(
        (status = 201, description = "The created group", body = ProductGroupResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "Not authorized for this store", body = ApiError),
        (status = 404, description = "No such store", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn create_product_group_handler(
    actor: Authorized<ManageStore>,
    path: web::Path<uuid::Uuid>,
    body: ValidatedJson<CreateProductGroupRequest>,
    uc: web::Data<Arc<CreateProductGroup>>,
) -> Result<ProductGroupCreated, ApiError> {
    let store_id = StoreId::from_uuid(path.into_inner());
    let cmd = to_create_product_group_command(body.into_inner(), actor.user_id(), store_id);
    let group = uc.execute(cmd).await?;
    Ok(ProductGroupCreated(group.into()))
}

/// List a store's product groups.
#[utoipa::path(
    get, path = "/v1/stores/{id}/groups", tag = tags::CATALOG,
    params(("id" = String, Path, description = "The store's id")),
    responses(
        (status = 200, description = "The store's groups", body = ProductGroupListResponse),
    ),
)]
pub async fn list_store_groups_handler(
    path: web::Path<uuid::Uuid>,
    uc: web::Data<Arc<ListStoreGroups>>,
) -> Result<web::Json<ProductGroupListResponse>, ApiError> {
    let store_id = StoreId::from_uuid(path.into_inner());
    let groups = uc.execute(store_id).await?;
    Ok(web::Json(ProductGroupListResponse {
        groups: groups.into_iter().map(Into::into).collect(),
    }))
}

/// Rename a product group.
#[utoipa::path(
    put, path = "/v1/groups/{group_id}", tag = tags::CATALOG,
    params(("group_id" = String, Path, description = "The group's id")),
    request_body = UpdateProductGroupRequest,
    responses(
        (status = 200, description = "The renamed group", body = ProductGroupResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "Not authorized for this store", body = ApiError),
        (status = 404, description = "No such group", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn update_product_group_handler(
    actor: Authorized<ManageStore>,
    path: web::Path<String>,
    body: ValidatedJson<UpdateProductGroupRequest>,
    uc: web::Data<Arc<UpdateProductGroup>>,
) -> Result<web::Json<ProductGroupResponse>, ApiError> {
    let cmd =
        to_update_product_group_command(body.into_inner(), actor.user_id(), &path.into_inner())?;
    let group = uc.execute(cmd).await?;
    Ok(web::Json(group.into()))
}

/// Delete a product group. Member products are not deleted, only ungrouped.
#[utoipa::path(
    delete, path = "/v1/groups/{group_id}", tag = tags::CATALOG,
    params(("group_id" = String, Path, description = "The group's id")),
    responses(
        (status = 200, description = "The group was deleted", body = ProductGroupAck),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "Not authorized for this store", body = ApiError),
        (status = 404, description = "No such group", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn delete_product_group_handler(
    actor: Authorized<ManageStore>,
    path: web::Path<String>,
    uc: web::Data<Arc<DeleteProductGroup>>,
) -> Result<web::Json<ProductGroupAck>, ApiError> {
    let cmd = to_delete_product_group_command(actor.user_id(), &path.into_inner())?;
    uc.execute(cmd).await?;
    Ok(web::Json(ProductGroupAck { ok: true }))
}

/// List a group's member products.
#[utoipa::path(
    get, path = "/v1/groups/{group_id}/products", tag = tags::CATALOG,
    params(("group_id" = String, Path, description = "The group's id")),
    responses(
        (status = 200, description = "The group's member products", body = ProductGroupMembersResponse),
    ),
)]
pub async fn list_group_members_handler(
    path: web::Path<String>,
    uc: web::Data<Arc<ListGroupMembers>>,
) -> Result<web::Json<ProductGroupMembersResponse>, ApiError> {
    let group_id = uuid::Uuid::parse_str(&path.into_inner())
        .map(ProductGroupId::from_uuid)
        .map_err(|_| {
            crate::error::ApiError::validation(vec![crate::error::FieldError {
                field: "group_id".to_string(),
                message: "must be a UUID".to_string(),
            }])
        })?;
    let products = uc.execute(group_id).await?;
    Ok(web::Json(ProductGroupMembersResponse {
        products: products.into_iter().map(Into::into).collect(),
    }))
}

/// Assign a product to a group. Both must belong to the same store the
/// caller manages.
#[utoipa::path(
    post, path = "/v1/groups/{group_id}/products/{product_id}", tag = tags::CATALOG,
    params(
        ("group_id" = String, Path, description = "The group's id"),
        ("product_id" = String, Path, description = "The product's id"),
    ),
    responses(
        (status = 200, description = "The product was assigned", body = ProductGroupAck),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "Not authorized for this store", body = ApiError),
        (status = 404, description = "No such group, or the product belongs to a different store", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn add_product_to_group_handler(
    actor: Authorized<ManageStore>,
    path: web::Path<(String, String)>,
    uc: web::Data<Arc<AddProductToGroup>>,
) -> Result<web::Json<ProductGroupAck>, ApiError> {
    let (group_id, product_id) = path.into_inner();
    let cmd = to_group_membership_command(actor.user_id(), &group_id, &product_id)?;
    uc.execute(cmd).await?;
    Ok(web::Json(ProductGroupAck { ok: true }))
}

/// Remove a product from a group.
#[utoipa::path(
    delete, path = "/v1/groups/{group_id}/products/{product_id}", tag = tags::CATALOG,
    params(
        ("group_id" = String, Path, description = "The group's id"),
        ("product_id" = String, Path, description = "The product's id"),
    ),
    responses(
        (status = 200, description = "The product was removed", body = ProductGroupAck),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "Not authorized for this store", body = ApiError),
        (status = 404, description = "No such group, or the product belongs to a different store", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn remove_product_from_group_handler(
    actor: Authorized<ManageStore>,
    path: web::Path<(String, String)>,
    uc: web::Data<Arc<RemoveProductFromGroup>>,
) -> Result<web::Json<ProductGroupAck>, ApiError> {
    let (group_id, product_id) = path.into_inner();
    let cmd = to_group_membership_command(actor.user_id(), &group_id, &product_id)?;
    uc.execute(cmd).await?;
    Ok(web::Json(ProductGroupAck { ok: true }))
}

// ── Product likes ─────────────────────────────────────────────────────────

/// Toggle the caller's like on an active product.
///
/// Not retry-safe: after a timeout the client cannot tell whether a repeat
/// would apply the intended state or undo a completed toggle. Prefer
/// `PUT`/`DELETE /v1/products/{id}/like`, which are idempotent.
#[utoipa::path(
    post, path = "/v1/products/{id}/like", tag = tags::CATALOG,
    params(("id" = String, Path, description = "The product's id")),
    responses(
        (status = 200, description = "The caller's new like state", body = ToggleLikeResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 404, description = "No such product", body = ApiError),
        (status = 422, description = "The product is not active", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn toggle_product_like_handler(
    actor: AuthenticatedUser,
    path: web::Path<uuid::Uuid>,
    uc: web::Data<Arc<ToggleProductLike>>,
) -> Result<web::Json<ToggleLikeResponse>, ApiError> {
    let product_id = ProductId::from_uuid(path.into_inner());
    let cmd = to_toggle_like_command(actor.user_id, product_id);
    let receipt = uc.execute(cmd).await?;
    Ok(web::Json(receipt.into()))
}

/// Like a product.
///
/// Idempotent: liking an already-liked product succeeds and leaves it liked,
/// so a client may safely retry after a timeout. The product must be active.
#[utoipa::path(
    put, path = "/v1/products/{id}/like", tag = tags::CATALOG,
    params(("id" = String, Path, description = "The product's id")),
    responses(
        (status = 200, description = "The product is now liked; `liked` is always true", body = ToggleLikeResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 404, description = "No such product", body = ApiError),
        (status = 422, description = "The product is not active", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn like_product_handler(
    actor: AuthenticatedUser,
    path: web::Path<uuid::Uuid>,
    uc: web::Data<Arc<SetProductLike>>,
) -> Result<web::Json<ToggleLikeResponse>, ApiError> {
    let product_id = ProductId::from_uuid(path.into_inner());
    let receipt = uc
        .execute(to_set_like_command(actor.user_id, product_id, true))
        .await?;
    Ok(web::Json(receipt.into()))
}

/// Remove the caller's like from a product.
///
/// Idempotent: unliking a product that is not liked (or that no longer
/// exists or is delisted) succeeds and leaves it unliked, so a client may
/// safely retry after a timeout.
#[utoipa::path(
    delete, path = "/v1/products/{id}/like", tag = tags::CATALOG,
    params(("id" = String, Path, description = "The product's id")),
    responses(
        (status = 200, description = "The product is no longer liked; `liked` is always false", body = ToggleLikeResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn unlike_product_handler(
    actor: AuthenticatedUser,
    path: web::Path<uuid::Uuid>,
    uc: web::Data<Arc<SetProductLike>>,
) -> Result<web::Json<ToggleLikeResponse>, ApiError> {
    let product_id = ProductId::from_uuid(path.into_inner());
    let receipt = uc
        .execute(to_set_like_command(actor.user_id, product_id, false))
        .await?;
    Ok(web::Json(receipt.into()))
}

/// List the products the caller currently likes.
///
/// Most recently liked first, cursor-paginated. Each row carries its store
/// name and first image, so a card needs no follow-up requests.
#[utoipa::path(
    get, path = "/v1/products/liked", tag = tags::CATALOG,
    params(LikedProductsQuery),
    responses(
        (status = 200, description = "One page of the caller's liked products", body = LikedProductsResponse),
        (status = 400, description = "The cursor is invalid or was issued to a different caller", body = ApiError),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 422, description = "limit out of range", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn list_liked_products_handler(
    actor: AuthenticatedUser,
    query: ValidatedQuery<LikedProductsQuery>,
    uc: web::Data<Arc<ListLikedProducts>>,
) -> Result<web::Json<LikedProductsResponse>, ApiError> {
    let (cmd, scope) = to_list_liked_products_command(actor.user_id, &query.into_inner())?;
    let page = uc.execute(cmd).await?;
    Ok(web::Json(LikedProductsResponse::from_page(page, &scope)))
}

/// List the users who currently like a product.
#[utoipa::path(
    get, path = "/v1/products/{id}/likers", tag = tags::CATALOG,
    params(("id" = String, Path, description = "The product's id")),
    responses(
        (status = 200, description = "Ids of users who like this product", body = ProductLikersResponse),
    ),
)]
pub async fn list_product_likers_handler(
    path: web::Path<uuid::Uuid>,
    uc: web::Data<Arc<ListProductLikers>>,
) -> Result<web::Json<ProductLikersResponse>, ApiError> {
    let product_id = ProductId::from_uuid(path.into_inner());
    let user_ids = uc.execute(product_id).await?;
    Ok(web::Json(ProductLikersResponse {
        user_ids: user_ids.into_iter().map(|id| id.to_string()).collect(),
    }))
}

/// Fetch a product's like count and the caller's own like state.
#[utoipa::path(
    get, path = "/v1/products/{id}/like-stats", tag = tags::CATALOG,
    params(("id" = String, Path, description = "The product's id")),
    responses(
        (status = 200, description = "The product's like stats", body = ProductLikeStatsResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn get_product_like_stats_handler(
    actor: AuthenticatedUser,
    path: web::Path<uuid::Uuid>,
    uc: web::Data<Arc<GetProductLikeStats>>,
) -> Result<web::Json<ProductLikeStatsResponse>, ApiError> {
    let product_id = ProductId::from_uuid(path.into_inner());
    let stats = uc.execute(product_id, actor.user_id).await?;
    Ok(web::Json(stats.into()))
}

/// For a batch of products, report which the caller likes.
#[utoipa::path(
    get, path = "/v1/products/like-status", tag = tags::CATALOG,
    params(ProductsLikeStatusQuery),
    responses(
        (status = 200, description = "The subset the caller likes", body = ProductsLikeStatusResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 422, description = "Invalid or too many product ids", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn get_products_like_status_handler(
    actor: AuthenticatedUser,
    query: ValidatedQuery<ProductsLikeStatusQuery>,
    uc: web::Data<Arc<GetProductsLikeStatus>>,
) -> Result<web::Json<ProductsLikeStatusResponse>, ApiError> {
    let ids = parse_product_ids_query(&query.into_inner().product_ids)?;
    let liked = uc.execute(&ids, actor.user_id).await?;
    Ok(web::Json(ProductsLikeStatusResponse {
        liked_product_ids: liked.into_iter().map(|id| id.to_string()).collect(),
    }))
}

// ── Product images ───────────────────────────────────────────────────────

/// Attach a ready image media object to a product the caller manages.
///
/// Requires `manage_store` and the caller to be an `Owner`/`Manager` of this
/// product's store.
#[utoipa::path(
    post, path = "/v1/products/{id}/images", tag = tags::CATALOG,
    params(("id" = String, Path, description = "The product's id")),
    request_body = AddProductImageRequest,
    responses(
        (status = 201, description = "The attached product image", body = ProductImageResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "Not authorized for this store", body = ApiError),
        (status = 404, description = "No such product", body = ApiError),
        (status = 422, description = "Invalid field value or image attachment", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn add_product_image_handler(
    actor: Authorized<ManageStore>,
    path: web::Path<String>,
    body: ValidatedJson<AddProductImageRequest>,
    uc: web::Data<Arc<AddProductImage>>,
) -> Result<ProductImageCreated, ApiError> {
    let cmd = to_add_product_image_command(body.into_inner(), actor.user_id(), &path.into_inner())?;
    let image = uc.execute(cmd).await?;
    Ok(ProductImageCreated(image.into()))
}

/// Detach an image from a product the caller manages.
///
/// Requires `manage_store` and the caller to be an `Owner`/`Manager` of this
/// product's store.
#[utoipa::path(
    delete, path = "/v1/products/{id}/images/{media_id}", tag = tags::CATALOG,
    params(
        ("id" = String, Path, description = "The product's id"),
        ("media_id" = String, Path, description = "The media object's id"),
    ),
    responses(
        (status = 200, description = "The product image was detached", body = ProductImageAck),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "Not authorized for this store", body = ApiError),
        (status = 404, description = "No such product", body = ApiError),
        (status = 422, description = "Invalid product or media id", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn remove_product_image_handler(
    actor: Authorized<ManageStore>,
    path: web::Path<(String, String)>,
    uc: web::Data<Arc<RemoveProductImage>>,
) -> Result<web::Json<ProductImageAck>, ApiError> {
    let (product_id, media_id) = path.into_inner();
    let cmd = to_remove_product_image_command(actor.user_id(), &product_id, &media_id)?;
    uc.execute(cmd).await?;
    Ok(web::Json(ProductImageAck { ok: true }))
}

/// List a product's buyer-facing images in display order.
#[utoipa::path(
    get, path = "/v1/products/{id}/images", tag = tags::CATALOG,
    params(("id" = String, Path, description = "The product's id")),
    responses(
        (status = 200, description = "The product's images", body = ProductImageListResponse),
        (status = 422, description = "Invalid product id", body = ApiError),
    ),
)]
pub async fn list_product_images_handler(
    path: web::Path<String>,
    uc: web::Data<Arc<ListProductImages>>,
) -> Result<web::Json<ProductImageListResponse>, ApiError> {
    let product_id = parse_attachment_product_id(&path.into_inner())?;
    let images = uc.execute(product_id).await?;
    Ok(web::Json(ProductImageListResponse {
        images: images.into_iter().map(Into::into).collect(),
    }))
}

// ── Service packages ─────────────────────────────────────────────────────

/// Create a priced package for a service.
///
/// Requires `manage_store` and the caller to be an `Owner`/`Manager` of this
/// service's store.
#[utoipa::path(
    post, path = "/v1/services/{id}/packages", tag = tags::CATALOG,
    params(("id" = String, Path, description = "The service's id")),
    request_body = CreateServicePackageRequest,
    responses(
        (status = 201, description = "The created package", body = ServicePackageResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "Not authorized for this store", body = ApiError),
        (status = 404, description = "No such service", body = ApiError),
        (status = 422, description = "Invalid field value", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn create_service_package_handler(
    actor: Authorized<ManageStore>,
    path: web::Path<uuid::Uuid>,
    body: ValidatedJson<CreateServicePackageRequest>,
    uc: web::Data<Arc<CreateServicePackage>>,
) -> Result<ServicePackageCreated, ApiError> {
    let service_id_raw = path.into_inner().to_string();
    let cmd =
        to_create_service_package_command(body.into_inner(), actor.user_id(), &service_id_raw)?;
    let package = uc.execute(cmd).await?;
    Ok(ServicePackageCreated(package.into()))
}

/// List a service's packages.
#[utoipa::path(
    get, path = "/v1/services/{id}/packages", tag = tags::CATALOG,
    params(("id" = String, Path, description = "The service's id")),
    responses(
        (status = 200, description = "The service's packages", body = ServicePackageListResponse),
    ),
)]
pub async fn list_service_packages_handler(
    path: web::Path<uuid::Uuid>,
    uc: web::Data<Arc<ListServicePackages>>,
) -> Result<web::Json<ServicePackageListResponse>, ApiError> {
    let service_id = ServiceId::from_uuid(path.into_inner());
    let packages = uc.execute(service_id).await?;
    Ok(web::Json(ServicePackageListResponse {
        packages: packages.into_iter().map(Into::into).collect(),
    }))
}

/// Update a service package's fields. Omitted fields are left unchanged.
///
/// Requires `manage_store` and the caller to be an `Owner`/`Manager` of this
/// service's store.
#[utoipa::path(
    patch, path = "/v1/packages/{package_id}", tag = tags::CATALOG,
    params(("package_id" = String, Path, description = "The package's id")),
    request_body = UpdateServicePackageRequest,
    responses(
        (status = 200, description = "The updated package", body = ServicePackageResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "Not authorized for this store", body = ApiError),
        (status = 404, description = "No such package", body = ApiError),
        (status = 422, description = "Invalid field value", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn update_service_package_handler(
    actor: Authorized<ManageStore>,
    path: web::Path<String>,
    body: ValidatedJson<UpdateServicePackageRequest>,
    uc: web::Data<Arc<UpdateServicePackage>>,
) -> Result<web::Json<ServicePackageResponse>, ApiError> {
    let cmd =
        to_update_service_package_command(body.into_inner(), actor.user_id(), &path.into_inner())?;
    let package = uc.execute(cmd).await?;
    Ok(web::Json(package.into()))
}

/// Delete a service package.
///
/// Requires `manage_store` and the caller to be an `Owner`/`Manager` of this
/// service's store.
#[utoipa::path(
    delete, path = "/v1/packages/{package_id}", tag = tags::CATALOG,
    params(("package_id" = String, Path, description = "The package's id")),
    responses(
        (status = 200, description = "The package was deleted", body = ServicePackageAck),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "Not authorized for this store", body = ApiError),
        (status = 404, description = "No such package", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn delete_service_package_handler(
    actor: Authorized<ManageStore>,
    path: web::Path<String>,
    uc: web::Data<Arc<DeleteServicePackage>>,
) -> Result<web::Json<ServicePackageAck>, ApiError> {
    let cmd = to_delete_service_package_command(actor.user_id(), &path.into_inner())?;
    uc.execute(cmd).await?;
    Ok(web::Json(ServicePackageAck { ok: true }))
}

// ── Product and service group attachments ────────────────────────────────

/// Attach a required complimentary group to a product the caller manages.
#[utoipa::path(
    post, path = "/v1/products/{product_id}/complimentary-groups/{group_id}", tag = tags::CATALOG,
    params(
        ("product_id" = String, Path, description = "The product's id"),
        ("group_id" = String, Path, description = "The product group's id"),
    ),
    request_body = AttachComplimentaryGroupRequest,
    responses(
        (status = 200, description = "The complimentary group was attached", body = ProductGroupAck),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "Not authorized for this store", body = ApiError),
        (status = 404, description = "No such product or compatible group", body = ApiError),
        (status = 422, description = "Invalid id or selection range", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn attach_product_complimentary_group_handler(
    actor: Authorized<ManageStore>,
    path: web::Path<(String, String)>,
    body: ValidatedJson<AttachComplimentaryGroupRequest>,
    uc: web::Data<Arc<AttachProductComplimentaryGroup>>,
) -> Result<web::Json<ProductGroupAck>, ApiError> {
    let (product_id, group_id) = path.into_inner();
    let cmd = to_attach_product_complimentary_group_command(
        body.into_inner(),
        actor.user_id(),
        &product_id,
        &group_id,
    )?;
    uc.execute(cmd).await?;
    Ok(web::Json(ProductGroupAck { ok: true }))
}

/// Detach a required complimentary group from a product the caller manages.
#[utoipa::path(
    delete, path = "/v1/products/{product_id}/complimentary-groups/{group_id}", tag = tags::CATALOG,
    params(
        ("product_id" = String, Path, description = "The product's id"),
        ("group_id" = String, Path, description = "The product group's id"),
    ),
    responses(
        (status = 200, description = "The complimentary group was detached", body = ProductGroupAck),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "Not authorized for this store", body = ApiError),
        (status = 404, description = "No such product or compatible group", body = ApiError),
        (status = 422, description = "Invalid product or group id", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn detach_product_complimentary_group_handler(
    actor: Authorized<ManageStore>,
    path: web::Path<(String, String)>,
    uc: web::Data<Arc<DetachProductComplimentaryGroup>>,
) -> Result<web::Json<ProductGroupAck>, ApiError> {
    let (product_id, group_id) = path.into_inner();
    let cmd =
        to_detach_product_complimentary_group_command(actor.user_id(), &product_id, &group_id)?;
    uc.execute(cmd).await?;
    Ok(web::Json(ProductGroupAck { ok: true }))
}

/// List a product's buyer-facing complimentary groups.
#[utoipa::path(
    get, path = "/v1/products/{product_id}/complimentary-groups", tag = tags::CATALOG,
    params(("product_id" = String, Path, description = "The product's id")),
    responses(
        (status = 200, description = "The product's complimentary groups", body = ProductComplimentaryGroupListResponse),
        (status = 422, description = "Invalid product id", body = ApiError),
    ),
)]
pub async fn list_product_complimentary_groups_handler(
    path: web::Path<String>,
    uc: web::Data<Arc<ListProductComplimentaryGroups>>,
) -> Result<web::Json<ProductComplimentaryGroupListResponse>, ApiError> {
    let product_id = parse_attachment_product_id(&path.into_inner())?;
    let groups = uc.execute(product_id).await?;
    Ok(web::Json(ProductComplimentaryGroupListResponse {
        groups: groups.into_iter().map(Into::into).collect(),
    }))
}

/// Attach an optional extras group to a product the caller manages.
#[utoipa::path(
    post, path = "/v1/products/{product_id}/extras-groups/{group_id}", tag = tags::CATALOG,
    params(
        ("product_id" = String, Path, description = "The product's id"),
        ("group_id" = String, Path, description = "The product group's id"),
    ),
    responses(
        (status = 200, description = "The extras group was attached", body = ProductGroupAck),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "Not authorized for this store", body = ApiError),
        (status = 404, description = "No such product or compatible group", body = ApiError),
        (status = 422, description = "Invalid product or group id", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn attach_product_extras_group_handler(
    actor: Authorized<ManageStore>,
    path: web::Path<(String, String)>,
    uc: web::Data<Arc<AttachProductExtrasGroup>>,
) -> Result<web::Json<ProductGroupAck>, ApiError> {
    let (product_id, group_id) = path.into_inner();
    let cmd = to_attach_product_extras_group_command(actor.user_id(), &product_id, &group_id)?;
    uc.execute(cmd).await?;
    Ok(web::Json(ProductGroupAck { ok: true }))
}

/// Detach an optional extras group from a product the caller manages.
#[utoipa::path(
    delete, path = "/v1/products/{product_id}/extras-groups/{group_id}", tag = tags::CATALOG,
    params(
        ("product_id" = String, Path, description = "The product's id"),
        ("group_id" = String, Path, description = "The product group's id"),
    ),
    responses(
        (status = 200, description = "The extras group was detached", body = ProductGroupAck),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "Not authorized for this store", body = ApiError),
        (status = 404, description = "No such product or compatible group", body = ApiError),
        (status = 422, description = "Invalid product or group id", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn detach_product_extras_group_handler(
    actor: Authorized<ManageStore>,
    path: web::Path<(String, String)>,
    uc: web::Data<Arc<DetachProductExtrasGroup>>,
) -> Result<web::Json<ProductGroupAck>, ApiError> {
    let (product_id, group_id) = path.into_inner();
    let cmd = to_detach_product_extras_group_command(actor.user_id(), &product_id, &group_id)?;
    uc.execute(cmd).await?;
    Ok(web::Json(ProductGroupAck { ok: true }))
}

/// List a product's buyer-facing extras groups.
#[utoipa::path(
    get, path = "/v1/products/{product_id}/extras-groups", tag = tags::CATALOG,
    params(("product_id" = String, Path, description = "The product's id")),
    responses(
        (status = 200, description = "The product's extras groups", body = ProductExtrasGroupListResponse),
        (status = 422, description = "Invalid product id", body = ApiError),
    ),
)]
pub async fn list_product_extras_groups_handler(
    path: web::Path<String>,
    uc: web::Data<Arc<ListProductExtrasGroups>>,
) -> Result<web::Json<ProductExtrasGroupListResponse>, ApiError> {
    let product_id = parse_attachment_product_id(&path.into_inner())?;
    let groups = uc.execute(product_id).await?;
    Ok(web::Json(ProductExtrasGroupListResponse {
        groups: groups.into_iter().map(Into::into).collect(),
    }))
}

/// Attach a required complimentary group to a service the caller manages.
#[utoipa::path(
    post, path = "/v1/services/{service_id}/complimentary-groups/{group_id}", tag = tags::CATALOG,
    params(
        ("service_id" = String, Path, description = "The service's id"),
        ("group_id" = String, Path, description = "The product group's id"),
    ),
    request_body = AttachComplimentaryGroupRequest,
    responses(
        (status = 200, description = "The complimentary group was attached", body = ServiceGroupAck),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "Not authorized for this store", body = ApiError),
        (status = 404, description = "No such service or compatible group", body = ApiError),
        (status = 422, description = "Invalid id or selection range", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn attach_service_complimentary_group_handler(
    actor: Authorized<ManageStore>,
    path: web::Path<(String, String)>,
    body: ValidatedJson<AttachComplimentaryGroupRequest>,
    uc: web::Data<Arc<AttachServiceComplimentaryGroup>>,
) -> Result<web::Json<ServiceGroupAck>, ApiError> {
    let (service_id, group_id) = path.into_inner();
    let cmd = to_attach_service_complimentary_group_command(
        body.into_inner(),
        actor.user_id(),
        &service_id,
        &group_id,
    )?;
    uc.execute(cmd).await?;
    Ok(web::Json(ServiceGroupAck { ok: true }))
}

/// Detach a required complimentary group from a service the caller manages.
#[utoipa::path(
    delete, path = "/v1/services/{service_id}/complimentary-groups/{group_id}", tag = tags::CATALOG,
    params(
        ("service_id" = String, Path, description = "The service's id"),
        ("group_id" = String, Path, description = "The product group's id"),
    ),
    responses(
        (status = 200, description = "The complimentary group was detached", body = ServiceGroupAck),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "Not authorized for this store", body = ApiError),
        (status = 404, description = "No such service or compatible group", body = ApiError),
        (status = 422, description = "Invalid service or group id", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn detach_service_complimentary_group_handler(
    actor: Authorized<ManageStore>,
    path: web::Path<(String, String)>,
    uc: web::Data<Arc<DetachServiceComplimentaryGroup>>,
) -> Result<web::Json<ServiceGroupAck>, ApiError> {
    let (service_id, group_id) = path.into_inner();
    let cmd =
        to_detach_service_complimentary_group_command(actor.user_id(), &service_id, &group_id)?;
    uc.execute(cmd).await?;
    Ok(web::Json(ServiceGroupAck { ok: true }))
}

/// List a service's buyer-facing complimentary groups.
#[utoipa::path(
    get, path = "/v1/services/{service_id}/complimentary-groups", tag = tags::CATALOG,
    params(("service_id" = String, Path, description = "The service's id")),
    responses(
        (status = 200, description = "The service's complimentary groups", body = ServiceComplimentaryGroupListResponse),
        (status = 422, description = "Invalid service id", body = ApiError),
    ),
)]
pub async fn list_service_complimentary_groups_handler(
    path: web::Path<String>,
    uc: web::Data<Arc<ListServiceComplimentaryGroups>>,
) -> Result<web::Json<ServiceComplimentaryGroupListResponse>, ApiError> {
    let service_id = parse_attachment_service_id(&path.into_inner())?;
    let groups = uc.execute(service_id).await?;
    Ok(web::Json(ServiceComplimentaryGroupListResponse {
        groups: groups.into_iter().map(Into::into).collect(),
    }))
}

/// Attach an optional extras group to a service the caller manages.
#[utoipa::path(
    post, path = "/v1/services/{service_id}/extras-groups/{group_id}", tag = tags::CATALOG,
    params(
        ("service_id" = String, Path, description = "The service's id"),
        ("group_id" = String, Path, description = "The product group's id"),
    ),
    responses(
        (status = 200, description = "The extras group was attached", body = ServiceGroupAck),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "Not authorized for this store", body = ApiError),
        (status = 404, description = "No such service or compatible group", body = ApiError),
        (status = 422, description = "Invalid service or group id", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn attach_service_extras_group_handler(
    actor: Authorized<ManageStore>,
    path: web::Path<(String, String)>,
    uc: web::Data<Arc<AttachServiceExtrasGroup>>,
) -> Result<web::Json<ServiceGroupAck>, ApiError> {
    let (service_id, group_id) = path.into_inner();
    let cmd = to_attach_service_extras_group_command(actor.user_id(), &service_id, &group_id)?;
    uc.execute(cmd).await?;
    Ok(web::Json(ServiceGroupAck { ok: true }))
}

/// Detach an optional extras group from a service the caller manages.
#[utoipa::path(
    delete, path = "/v1/services/{service_id}/extras-groups/{group_id}", tag = tags::CATALOG,
    params(
        ("service_id" = String, Path, description = "The service's id"),
        ("group_id" = String, Path, description = "The product group's id"),
    ),
    responses(
        (status = 200, description = "The extras group was detached", body = ServiceGroupAck),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "Not authorized for this store", body = ApiError),
        (status = 404, description = "No such service or compatible group", body = ApiError),
        (status = 422, description = "Invalid service or group id", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn detach_service_extras_group_handler(
    actor: Authorized<ManageStore>,
    path: web::Path<(String, String)>,
    uc: web::Data<Arc<DetachServiceExtrasGroup>>,
) -> Result<web::Json<ServiceGroupAck>, ApiError> {
    let (service_id, group_id) = path.into_inner();
    let cmd = to_detach_service_extras_group_command(actor.user_id(), &service_id, &group_id)?;
    uc.execute(cmd).await?;
    Ok(web::Json(ServiceGroupAck { ok: true }))
}

/// List a service's buyer-facing extras groups.
#[utoipa::path(
    get, path = "/v1/services/{service_id}/extras-groups", tag = tags::CATALOG,
    params(("service_id" = String, Path, description = "The service's id")),
    responses(
        (status = 200, description = "The service's extras groups", body = ServiceExtrasGroupListResponse),
        (status = 422, description = "Invalid service id", body = ApiError),
    ),
)]
pub async fn list_service_extras_groups_handler(
    path: web::Path<String>,
    uc: web::Data<Arc<ListServiceExtrasGroups>>,
) -> Result<web::Json<ServiceExtrasGroupListResponse>, ApiError> {
    let service_id = parse_attachment_service_id(&path.into_inner())?;
    let groups = uc.execute(service_id).await?;
    Ok(web::Json(ServiceExtrasGroupListResponse {
        groups: groups.into_iter().map(Into::into).collect(),
    }))
}

// ── Store items feed ─────────────────────────────────────────────────────

/// List a store's full catalog feed for its owner/team: paginated
/// products, and services grouped by shared category.
///
/// Not a public buyer-browse endpoint — requires the caller to be the
/// store's owner or a team member, matching the legacy `/items` endpoint
/// this ports.
#[utoipa::path(
    get, path = "/v1/stores/{id}/items", tag = tags::CATALOG,
    params(
        ("id" = String, Path, description = "The store's id"),
        StoreItemsQuery,
    ),
    responses(
        (status = 200, description = "The store's catalog feed", body = StoreItemsResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "Not the store's owner or a team member", body = ApiError),
        (status = 422, description = "Invalid pagination", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn get_store_items_handler(
    actor: AuthenticatedUser,
    path: web::Path<uuid::Uuid>,
    query: ValidatedQuery<StoreItemsQuery>,
    uc: web::Data<Arc<GetStoreItems>>,
) -> Result<web::Json<StoreItemsResponse>, ApiError> {
    let store_id = StoreId::from_uuid(path.into_inner());
    let cmd = to_get_store_items_command(query.into_inner(), actor.user_id, store_id);
    let items = uc.execute(cmd).await?;
    Ok(web::Json(items.into()))
}
