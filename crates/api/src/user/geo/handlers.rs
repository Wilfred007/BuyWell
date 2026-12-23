//! Address-book handlers: `/v1/addresses/*`.

use std::sync::Arc;

use actix_web::web;

use kudicall_app::geo::create_address::CreateAddress;
use kudicall_app::geo::delete_address::DeleteAddress;
use kudicall_app::geo::list_addresses::ListAddresses;
use kudicall_app::geo::set_default_address::SetDefaultAddress;
use kudicall_app::geo::update_address::UpdateAddress;
use kudicall_common::AddressId;

use crate::authz::{Authorized, ManageAddresses};
use crate::error::ApiError;
use crate::extractor::ValidatedJson;
use crate::openapi::tags;
use crate::user::geo::dto::{
    to_create_address_command, to_update_address_command, AddressCreated, AddressResponse,
    CreateAddressRequest, DeleteAddressResponse, ListAddressesResponse, UpdateAddressRequest,
};

/// Save a new delivery address.
///
/// The first address a user creates is not automatically made default —
/// pass `is_default: true` explicitly. Requires `manage_addresses`, held by
/// every role.
#[utoipa::path(
    post,
    path = "/v1/addresses",
    tag = tags::PROFILE,
    request_body = CreateAddressRequest,
    responses(
        (status = 201, description = "The saved address", body = AddressResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 422, description = "Invalid field value", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn create_address_handler(
    actor: Authorized<ManageAddresses>,
    body: ValidatedJson<CreateAddressRequest>,
    uc: web::Data<Arc<CreateAddress>>,
) -> Result<AddressCreated, ApiError> {
    let cmd = to_create_address_command(body.into_inner(), actor.user_id())?;
    let address = uc.execute(cmd).await?;
    Ok(AddressCreated(address.into()))
}

/// List the caller's saved delivery addresses.
///
/// Requires `manage_addresses`, held by every role.
#[utoipa::path(
    get,
    path = "/v1/addresses",
    tag = tags::PROFILE,
    responses(
        (status = 200, description = "The caller's saved addresses", body = ListAddressesResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn list_addresses_handler(
    actor: Authorized<ManageAddresses>,
    uc: web::Data<Arc<ListAddresses>>,
) -> Result<web::Json<ListAddressesResponse>, ApiError> {
    let addresses = uc.execute(actor.user_id()).await?;
    Ok(web::Json(ListAddressesResponse {
        addresses: addresses.into_iter().map(Into::into).collect(),
    }))
}

/// Partially update one of the caller's own saved addresses.
///
/// Requires `manage_addresses`, held by every role.
#[utoipa::path(
    patch,
    path = "/v1/addresses/{id}",
    tag = tags::PROFILE,
    params(("id" = String, Path, description = "The address's id")),
    request_body = UpdateAddressRequest,
    responses(
        (status = 200, description = "The updated address", body = AddressResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 404, description = "No such address", body = ApiError),
        (status = 422, description = "Invalid field value", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn update_address_handler(
    actor: Authorized<ManageAddresses>,
    path: web::Path<uuid::Uuid>,
    body: ValidatedJson<UpdateAddressRequest>,
    uc: web::Data<Arc<UpdateAddress>>,
) -> Result<web::Json<AddressResponse>, ApiError> {
    let id = AddressId::from_uuid(path.into_inner());
    let cmd = to_update_address_command(body.into_inner(), actor.user_id(), id)?;
    let address = uc.execute(cmd).await?;
    Ok(web::Json(address.into()))
}

/// Delete one of the caller's own saved addresses.
///
/// Requires `manage_addresses`, held by every role.
#[utoipa::path(
    delete,
    path = "/v1/addresses/{id}",
    tag = tags::PROFILE,
    params(("id" = String, Path, description = "The address's id")),
    responses(
        (status = 200, description = "The address was deleted", body = DeleteAddressResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 404, description = "No such address", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn delete_address_handler(
    actor: Authorized<ManageAddresses>,
    path: web::Path<uuid::Uuid>,
    uc: web::Data<Arc<DeleteAddress>>,
) -> Result<web::Json<DeleteAddressResponse>, ApiError> {
    let id = AddressId::from_uuid(path.into_inner());
    uc.execute(actor.user_id(), id).await?;
    Ok(web::Json(DeleteAddressResponse { deleted: true }))
}

/// Mark one of the caller's own saved addresses as the default, unsetting
/// the previous one.
///
/// Requires `manage_addresses`, held by every role.
#[utoipa::path(
    post,
    path = "/v1/addresses/{id}/default",
    tag = tags::PROFILE,
    params(("id" = String, Path, description = "The address's id")),
    responses(
        (status = 200, description = "The address is now the default", body = AddressResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 404, description = "No such address", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn set_default_address_handler(
    actor: Authorized<ManageAddresses>,
    path: web::Path<uuid::Uuid>,
    uc: web::Data<Arc<SetDefaultAddress>>,
) -> Result<web::Json<AddressResponse>, ApiError> {
    let id = AddressId::from_uuid(path.into_inner());
    let address = uc.execute(actor.user_id(), id).await?;
    Ok(web::Json(address.into()))
}
