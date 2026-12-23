use crate::config::Config;
use crate::models::response::ApiResponse;
use crate::models::service::{
    CreateServiceRequest, RemoveServiceImagesRequest, ServiceImageDetails,
    ServiceWithImagesResponse, UpdateServiceRequest,
};
use crate::services::cloudflare_service::CloudflareService;
use crate::services::ServiceService;
use actix_web::{web, HttpMessage, HttpRequest, HttpResponse};
use sqlx::PgPool;

use crate::errors::AppError;
use crate::middleware::auth::{extract_store_id, AuthenticatedUser};
use actix_multipart::Multipart;
use bytes::BytesMut;
use futures::TryStreamExt;
use validator::Validate;

use uuid::Uuid;

#[derive(serde::Deserialize)]
pub struct CreateServiceQueryParams {
    pub store_id: Option<Uuid>,
}

#[derive(serde::Deserialize)]
pub struct ServiceQueryParams {
    pub page: Option<i64>,
    pub limit: Option<i64>,
    pub category_id: Option<i32>,
    pub store_id: Option<Uuid>,
}

#[derive(serde::Deserialize)]
pub struct StoreIdQueryParams {
    pub store_id: Option<Uuid>,
}

pub async fn get_store_services(
    req: HttpRequest,
    query: web::Query<ServiceQueryParams>,
    db: web::Data<PgPool>,
    config: web::Data<Config>,
) -> Result<HttpResponse, AppError> {
    // Use the helper function to resolve store ID
    let store_id = resolve_store_id(&req, &db, &config, query.store_id).await?;

    let page = query.page.unwrap_or(1);
    let limit = query.limit.unwrap_or(60);

    if page < 1 || limit < 1 || limit > 100 {
        return Err(AppError::BadRequestError(
            "Invalid pagination parameters".to_string(),
        ));
    }

    let services =
        ServiceService::get_store_services(&db, store_id, page, limit, query.category_id, &config)
            .await?;

    let response = ApiResponse::success(services, "Services retrieved successfully");
    Ok(HttpResponse::Ok().json(response))
}

// Helper function to get service's store_id and verify user access
// Helper function to resolve store ID and validate access
async fn resolve_store_id(
    req: &HttpRequest,
    db: &PgPool,
    _config: &Config,
    query_store_id: Option<Uuid>,
) -> Result<Uuid, AppError> {
    match query_store_id {
        Some(store_id) => {
            // Validate that the user has access to this store
            let extensions = req.extensions();
            let authenticated_user = extensions
                .get::<crate::middleware::auth::AuthenticatedUser>()
                .ok_or_else(|| {
                    AppError::AuthenticationError("Authentication required.".to_string())
                })?;
            let user_id = authenticated_user.user_id;

            // Check if user has access to this store (direct ownership, team member, or master store access)
            let has_access = sqlx::query_scalar::<_, bool>(
                r#"
                SELECT EXISTS(
                    -- Direct ownership of the store
                    SELECT 1 FROM stores WHERE id = $1 AND owner_id = $2 AND status = 'active'
                    UNION
                    -- Team member of the store
                    SELECT 1 FROM store_team_members stm 
                    WHERE stm.store_id = $1 AND stm.user_id = $2 AND stm.status = 'active'
                    UNION
                    -- For cloned stores: owner or team member of the master store
                    SELECT 1 FROM stores s
                    JOIN stores master ON s.master_store_id = master.id
                    WHERE s.id = $1 AND s.store_hierarchy_type = 'clone' AND master.owner_id = $2
                    UNION
                    SELECT 1 FROM stores s
                    JOIN store_team_members stm ON s.master_store_id = stm.store_id
                    WHERE s.id = $1 AND s.store_hierarchy_type = 'clone' 
                    AND stm.user_id = $2 AND stm.status = 'active'
                )
                "#,
            )
            .bind(store_id)
            .bind(user_id)
            .fetch_one(db)
            .await?;

            if !has_access {
                return Err(AppError::ForbiddenError(
                    "Access denied to this store".to_string(),
                ));
            }

            Ok(store_id)
        }
        None => {
            // Extract from authenticated user's default store
            extract_store_id(&req, &db).await
        }
    }
}

pub async fn update_service(
    req: HttpRequest,
    path: web::Path<i32>,
    query: web::Query<StoreIdQueryParams>,
    mut payload: Multipart,
    db: web::Data<PgPool>,
    config: web::Data<Config>,
) -> Result<HttpResponse, AppError> {
    let service_id = path.into_inner();
    let store_id = resolve_store_id(&req, &db, &config, query.store_id).await?;

    let mut service_data: Option<UpdateServiceRequest> = None;
    let mut images: Vec<String> = Vec::new();
    let mut remove_images: Vec<String> = Vec::new();
    let mut package_images: Vec<String> = Vec::new();

    // Process multipart form data
    while let Some(mut field) = payload.try_next().await? {
        let content_disposition = field
            .content_disposition()
            .ok_or_else(|| AppError::ValidationError("Missing content disposition".to_string()))?;
        let field_name = content_disposition
            .get_name()
            .ok_or_else(|| AppError::ValidationError("Missing field name".to_string()))?;

        match field_name {
            "service_data" => {
                let mut bytes = BytesMut::new();
                while let Some(chunk) = field.try_next().await? {
                    bytes.extend_from_slice(&chunk);
                }
                let json_str = String::from_utf8(bytes.to_vec()).map_err(|_| {
                    AppError::BadRequestError("Invalid UTF-8 in service data".to_string())
                })?;
                service_data = Some(serde_json::from_str(&json_str).map_err(|_| {
                    AppError::BadRequestError("Invalid JSON in service data".to_string())
                })?);
            }
            "images" => {
                let mut bytes = BytesMut::new();
                while let Some(chunk) = field.try_next().await? {
                    bytes.extend_from_slice(&chunk);
                }

                if !bytes.is_empty() {
                    let cloudflare_service = CloudflareService::new(config.get_ref().clone());

                    // Upload image directly to Cloudflare (no processing needed for services)
                    let filename = format!("service_image_{}.jpg", uuid::Uuid::new_v4());
                    let content_type = "image/jpeg".to_string();
                    let mut metadata = std::collections::HashMap::new();
                    metadata.insert(
                        "store_id".to_string(),
                        serde_json::Value::String(store_id.to_string()),
                    );
                    metadata.insert(
                        "purpose".to_string(),
                        serde_json::Value::String("service".to_string()),
                    );

                    let upload_result = cloudflare_service
                        .upload_image_with_retry(
                            &filename,
                            bytes.freeze(),
                            &content_type,
                            crate::services::cloudflare_service::ImageOwnerType::Store,
                            crate::services::cloudflare_service::ImageType::Product,
                            Some(serde_json::Value::Object(metadata.into_iter().collect())),
                            3,
                        )
                        .await?;
                    let image_id = upload_result.id;
                    images.push(image_id);
                }
            }
            "remove_images" => {
                let mut bytes = BytesMut::new();
                while let Some(chunk) = field.try_next().await? {
                    bytes.extend_from_slice(&chunk);
                }
                let json_str = String::from_utf8(bytes.to_vec()).map_err(|_| {
                    AppError::BadRequestError("Invalid UTF-8 in remove_images".to_string())
                })?;
                let remove_list: Vec<String> = serde_json::from_str(&json_str).map_err(|_| {
                    AppError::BadRequestError("Invalid JSON in remove_images".to_string())
                })?;
                remove_images.extend(remove_list);
            }
            field_name if field_name.starts_with("package_image_") => {
                let mut bytes = BytesMut::new();
                while let Some(chunk) = field.try_next().await? {
                    bytes.extend_from_slice(&chunk);
                }

                if !bytes.is_empty() {
                    let cloudflare_service = CloudflareService::new(config.get_ref().clone());
                    let filename = format!("package_image_{}.jpg", uuid::Uuid::new_v4());
                    let content_type = "image/jpeg".to_string();
                    let mut metadata = std::collections::HashMap::new();
                    metadata.insert(
                        "store_id".to_string(),
                        serde_json::Value::String(store_id.to_string()),
                    );
                    metadata.insert(
                        "purpose".to_string(),
                        serde_json::Value::String("package".to_string()),
                    );

                    let upload_result = cloudflare_service
                        .upload_image_with_retry(
                            &filename,
                            bytes.freeze(),
                            &content_type,
                            crate::services::cloudflare_service::ImageOwnerType::Store,
                            crate::services::cloudflare_service::ImageType::Product,
                            Some(serde_json::Value::Object(metadata.into_iter().collect())),
                            3,
                        )
                        .await?;
                    package_images.push(upload_result.id);
                }
            }
            _ => {
                // Skip unknown fields
                while let Some(_chunk) = field.try_next().await? {}
            }
        }
    }

    let mut update_request = service_data
        .ok_or_else(|| AppError::BadRequestError("service_data is required".to_string()))?;

    // Validate the request
    update_request
        .validate()
        .map_err(|e| AppError::ValidationError(e.to_string()))?;

    // Add images to the request
    if !images.is_empty() {
        update_request.add_images = Some(images);
    }
    if !remove_images.is_empty() {
        update_request.remove_images = Some(remove_images);
    }

    // Validate package images count if packages are provided
    if let Some(ref packages) = update_request.packages {
        if package_images.len() > packages.len() {
            return Err(AppError::BadRequestError(format!(
                "Too many package images. Expected at most {} (one per package), got {}",
                packages.len(),
                package_images.len()
            )));
        }
    }

    let service = ServiceService::update_service(
        &db,
        service_id,
        store_id,
        update_request,
        package_images,
        &config,
    )
    .await?;
    let service_response = ServiceService::get_service_response(&db, service, &config).await?;

    let response = ApiResponse::success(service_response, "Service updated successfully");
    Ok(HttpResponse::Ok().json(response))
}

pub async fn delete_service(
    req: HttpRequest,
    path: web::Path<i32>,
    query: web::Query<StoreIdQueryParams>,
    db: web::Data<PgPool>,
    config: web::Data<Config>,
) -> Result<HttpResponse, AppError> {
    let service_id = path.into_inner();
    let store_id = resolve_store_id(&req, &db, &config, query.store_id).await?;

    ServiceService::delete_service(&db, service_id, store_id).await?;

    let response = ApiResponse::success((), "Service deleted successfully");
    Ok(HttpResponse::Ok().json(response))
}

pub async fn get_service(
    path: web::Path<i32>,
    db: web::Data<PgPool>,
    config: web::Data<Config>,
) -> Result<HttpResponse, AppError> {
    let service_id = path.into_inner();

    let service = ServiceService::get_service(&db, service_id, &config).await?;

    // Get service images
    let images = sqlx::query!(
        "SELECT image_id FROM service_images WHERE service_id = $1 ORDER BY image_order",
        service_id
    )
    .fetch_all(&**db)
    .await?;

    let cloudflare_service = CloudflareService::new(config.get_ref().clone());
    let service_images: Vec<ServiceImageDetails> = images
        .into_iter()
        .map(|img| ServiceImageDetails {
            id: img.image_id.clone(),
            url: cloudflare_service.get_image_url(&img.image_id),
            filename: format!("service_image_{}.jpg", img.image_id),
        })
        .collect();

    let service_with_images = ServiceWithImagesResponse {
        service,
        images: service_images,
    };

    let response = ApiResponse::success(service_with_images, "Service retrieved successfully");
    Ok(HttpResponse::Ok().json(response))
}

pub async fn get_categories(db: web::Data<PgPool>) -> Result<HttpResponse, AppError> {
    let categories = ServiceService::get_categories(&db).await?;
    let response = ApiResponse::success(categories, "Categories retrieved successfully");
    Ok(HttpResponse::Ok().json(response))
}

/// POST /v1/services (JSON) - Create service with item_image_url
pub async fn create_service_json(
    req: HttpRequest,
    query: web::Query<CreateServiceQueryParams>,
    body: web::Json<CreateServiceRequest>,
    db: web::Data<PgPool>,
    config: web::Data<Config>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;

    // Resolve store ID
    let store_id = match query.store_id {
        Some(id) => {
            // Validate store access
            let has_access = sqlx::query_scalar::<_, bool>(
                r#"
                SELECT EXISTS(
                    SELECT 1 FROM stores WHERE id = $1 AND owner_id = $2 AND status = 'active'
                    UNION
                    SELECT 1 FROM store_team_members stm 
                    WHERE stm.store_id = $1 AND stm.user_id = $2 AND stm.status = 'active'
                )
                "#,
            )
            .bind(id)
            .bind(user_id)
            .fetch_one(&**db)
            .await?;

            if !has_access {
                return Err(AppError::ForbiddenError(
                    "Access denied to this store".to_string(),
                ));
            }
            id
        }
        None => extract_store_id(&req, &db).await?,
    };

    let create_request = body.into_inner();

    // Validate the request
    create_request
        .validate()
        .map_err(|e| AppError::ValidationError(e.to_string()))?;

    // Create the service (item_image_url will be handled inside create_service)
    let service = ServiceService::create_service(
        &db,
        store_id,
        user_id,
        create_request,
        vec![], // No package images for JSON endpoint
        &config,
    )
    .await?;

    let service_response = ServiceService::get_service_response(&db, service, &config).await?;

    // Get service images for response
    let service_images_data = sqlx::query!(
        "SELECT image_id FROM service_images WHERE service_id = $1 ORDER BY image_order",
        service_response.id
    )
    .fetch_all(&**db)
    .await?;

    let cloudflare_service = CloudflareService::new(config.get_ref().clone());
    let service_images: Vec<ServiceImageDetails> = service_images_data
        .into_iter()
        .map(|img| ServiceImageDetails {
            id: img.image_id.clone(),
            url: cloudflare_service.get_image_url(&img.image_id),
            filename: format!("service_image_{}.jpg", img.image_id),
        })
        .collect();

    let service_with_images = ServiceWithImagesResponse {
        service: service_response,
        images: service_images,
    };

    let response = ApiResponse::success(service_with_images, "Service created successfully");
    Ok(HttpResponse::Created().json(response))
}

pub async fn create_service_with_images(
    req: HttpRequest,
    query: web::Query<CreateServiceQueryParams>,
    mut payload: Multipart,
    db: web::Data<PgPool>,
    config: web::Data<Config>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;

    // Resolve store ID
    let store_id = match query.store_id {
        Some(id) => {
            // Validate store access
            let has_access = sqlx::query_scalar::<_, bool>(
                r#"
                SELECT EXISTS(
                    SELECT 1 FROM stores WHERE id = $1 AND owner_id = $2 AND status = 'active'
                    UNION
                    SELECT 1 FROM store_team_members stm 
                    WHERE stm.store_id = $1 AND stm.user_id = $2 AND stm.status = 'active'
                )
                "#,
            )
            .bind(id)
            .bind(user_id)
            .fetch_one(&**db)
            .await?;

            if !has_access {
                return Err(AppError::ForbiddenError(
                    "Access denied to this store".to_string(),
                ));
            }
            id
        }
        None => extract_store_id(&req, &db).await?,
    };

    let mut service_data: Option<CreateServiceRequest> = None;
    let mut images: Vec<String> = Vec::new();
    let mut package_images: Vec<String> = Vec::new();

    // Process multipart form data
    while let Some(mut field) = payload.try_next().await? {
        let content_disposition = field
            .content_disposition()
            .ok_or_else(|| AppError::ValidationError("Missing content disposition".to_string()))?;
        let field_name = content_disposition
            .get_name()
            .ok_or_else(|| AppError::ValidationError("Missing field name".to_string()))?;

        match field_name {
            "service_data" => {
                let mut bytes = BytesMut::new();
                while let Some(chunk) = field.try_next().await? {
                    bytes.extend_from_slice(&chunk);
                }
                let json_str = String::from_utf8(bytes.to_vec()).map_err(|_| {
                    AppError::BadRequestError("Invalid UTF-8 in service data".to_string())
                })?;
                service_data = Some(serde_json::from_str(&json_str).map_err(|_| {
                    AppError::BadRequestError("Invalid JSON in service data".to_string())
                })?);
            }
            "images" => {
                let mut bytes = BytesMut::new();
                while let Some(chunk) = field.try_next().await? {
                    bytes.extend_from_slice(&chunk);
                }

                if !bytes.is_empty() {
                    if images.len() >= 5 {
                        return Err(AppError::BadRequestError(
                            "A service cannot have more than 5 images".to_string(),
                        ));
                    }

                    let cloudflare_service = CloudflareService::new(config.as_ref().clone());

                    // Upload image directly to Cloudflare
                    let filename = format!("service_image_{}.jpg", uuid::Uuid::new_v4());
                    let content_type = "image/jpeg".to_string();
                    let mut metadata = std::collections::HashMap::new();
                    metadata.insert(
                        "store_id".to_string(),
                        serde_json::Value::String(store_id.to_string()),
                    );
                    metadata.insert(
                        "purpose".to_string(),
                        serde_json::Value::String("service".to_string()),
                    );

                    let upload_result = cloudflare_service
                        .upload_image_with_retry(
                            &filename,
                            bytes.freeze(),
                            &content_type,
                            crate::services::cloudflare_service::ImageOwnerType::Store,
                            crate::services::cloudflare_service::ImageType::Product,
                            Some(serde_json::Value::Object(metadata.into_iter().collect())),
                            3,
                        )
                        .await?;
                    let image_id = upload_result.id;
                    images.push(image_id);
                }
            }
            field_name if field_name.starts_with("package_image_") => {
                let mut bytes = BytesMut::new();
                while let Some(chunk) = field.try_next().await? {
                    bytes.extend_from_slice(&chunk);
                }

                if !bytes.is_empty() {
                    let cloudflare_service = CloudflareService::new(config.as_ref().clone());
                    let filename = format!("package_image_{}.jpg", uuid::Uuid::new_v4());
                    let content_type = "image/jpeg".to_string();
                    let mut metadata = std::collections::HashMap::new();
                    metadata.insert(
                        "store_id".to_string(),
                        serde_json::Value::String(store_id.to_string()),
                    );
                    metadata.insert(
                        "purpose".to_string(),
                        serde_json::Value::String("package".to_string()),
                    );

                    let upload_result = cloudflare_service
                        .upload_image_with_retry(
                            &filename,
                            bytes.freeze(),
                            &content_type,
                            crate::services::cloudflare_service::ImageOwnerType::Store,
                            crate::services::cloudflare_service::ImageType::Product,
                            Some(serde_json::Value::Object(metadata.into_iter().collect())),
                            3,
                        )
                        .await?;
                    package_images.push(upload_result.id);
                }
            }
            _ => {
                // Skip unknown fields
                while let Some(_chunk) = field.try_next().await? {}
            }
        }
    }

    let create_request = service_data
        .ok_or_else(|| AppError::BadRequestError("service_data is required".to_string()))?;

    // Validate the request
    create_request
        .validate()
        .map_err(|e| AppError::ValidationError(e.to_string()))?;

    // Create the service with packages
    let service = ServiceService::create_service(
        &db,
        store_id,
        user_id,
        create_request,
        package_images,
        &config,
    )
    .await?;

    // Add images if any
    if !images.is_empty() {
        for (index, image_id) in images.iter().enumerate() {
            sqlx::query!(
                "INSERT INTO service_images (service_id, image_id, image_order) VALUES ($1, $2, $3)",
                service.id,
                image_id,
                index as i32
            )
            .execute(&**db)
            .await?;
        }
    }

    let service_response = ServiceService::get_service_response(&db, service, &config).await?;

    // Get service images for response
    let service_images_data = sqlx::query!(
        "SELECT image_id FROM service_images WHERE service_id = $1 ORDER BY image_order",
        service_response.id
    )
    .fetch_all(&**db)
    .await?;

    let cloudflare_service = CloudflareService::new(config.get_ref().clone());
    let service_images: Vec<ServiceImageDetails> = service_images_data
        .into_iter()
        .map(|img| ServiceImageDetails {
            id: img.image_id.clone(),
            url: cloudflare_service.get_image_url(&img.image_id),
            filename: format!("service_image_{}.jpg", img.image_id),
        })
        .collect();

    let service_with_images = ServiceWithImagesResponse {
        service: service_response,
        images: service_images,
    };

    let response = ApiResponse::success(service_with_images, "Service created successfully");
    Ok(HttpResponse::Created().json(response))
}

pub async fn remove_service_images(
    req: HttpRequest,
    path: web::Path<i32>,
    query: web::Query<StoreIdQueryParams>,
    data: web::Json<RemoveServiceImagesRequest>,
    db: web::Data<PgPool>,
    config: web::Data<Config>,
) -> Result<HttpResponse, AppError> {
    let service_id = path.into_inner();
    let store_id = resolve_store_id(&req, &db, &config, query.store_id).await?;

    // Validate the request
    data.validate()
        .map_err(|e| AppError::ValidationError(e.to_string()))?;

    let result = ServiceService::remove_service_images(
        &db,
        service_id,
        store_id,
        data.into_inner(),
        &config,
    )
    .await?;

    let response = ApiResponse::success(result, "Service images removed successfully");
    Ok(HttpResponse::Ok().json(response))
}

pub async fn search_services_by_category(
    path: web::Path<i32>,
    query: web::Query<ServiceQueryParams>,
    db: web::Data<PgPool>,
    config: web::Data<Config>,
) -> Result<HttpResponse, AppError> {
    let category_id = path.into_inner();
    let page = query.page.unwrap_or(1);
    let limit = query.limit.unwrap_or(60);

    if page < 1 || limit < 1 || limit > 100 {
        return Err(AppError::BadRequestError(
            "Invalid pagination parameters".to_string(),
        ));
    }

    let services = ServiceService::search_services_by_category(
        &db,
        category_id,
        page,
        limit,
        None, // keyword search can be added later
        &config,
    )
    .await?;

    let response = ApiResponse::success(services, "Services retrieved successfully");
    Ok(HttpResponse::Ok().json(response))
}
