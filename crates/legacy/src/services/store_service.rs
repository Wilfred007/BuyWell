use crate::{
    config::Config,
    errors::AppError,
    models::{
        auth::{User, UserRole},
        product::{
            CategoryResponse, ProductImageDetails, ProductResponse, ProductWithImagesResponse,
        },
        store::{
            stats::StoreStatistics,
            store::{
                CategoryInfo, ServiceBrief, Store, StoreByCategoryResponse, StoreCategoryRequest,
                StoreCategoryResponse, StoreCreationRequest, StoreDto, StoreHierarchyType,
                StoreReviewBrief, StoreType, StoreUpdateRequest, StoreWithCategories,
                StoresByCategoriesResponse, VendorByCategoryResponse, VendorInfo,
                VendorReviewsInfo,
            },
            store_details::{
                AllProductsPagination, AllProductsSection, AllServicesPagination,
                AllServicesSection, CategoryPagination, CategoryWithProductsResponse,
                CategoryWithServicesResponse, ProductsPerCategoryPagination, ReviewPagination,
                ServicesPerCategoryPagination, StoreDetailsPagination, StoreDetailsQuery,
                StoreDetailsResponse, StoreInfoResponse, StoreReviewsSection,
            },
            store_rating::{
                RatingDistribution, StoreRatingRequest, StoreReview, StoreReviewDto,
                StoreReviewRequest, StoreReviewsResponse,
            },
        },
    },
    services::{
        cloudflare_service::CloudflareService, product_service::ProductWithCategory, KycService,
        ProductService, ServiceService,
    },
};
use futures_util::StreamExt;
use log::{info, warn};
use redis::{Client as RedisClient, Commands};
use serde_json;
use sqlx::{Pool, Postgres, Row};
use std::collections::HashMap;
use uuid::Uuid;
use uuid::Uuid as OtherUuid;

pub struct StoreService {
    db: Pool<Postgres>,
    config: Config,
    kyc_service: KycService,
}

impl StoreService {
    pub fn new(db: Pool<Postgres>, config: Config) -> Self {
        let kyc_service = KycService::new(db.clone(), config.clone());
        Self {
            db,
            config,
            kyc_service,
        }
    }
    /// Update store logo image
    pub async fn update_store_logo(
        &self,
        store_id: Uuid,
        image_id: String,
    ) -> Result<StoreDto, AppError> {
        // Update store in database
        let store = sqlx::query_as::<_, Store>(
            "UPDATE stores SET logo_image_id = $1, updated_at = NOW() WHERE id = $2 AND status = 'active' RETURNING *"
        )
        .bind(&image_id)
        .bind(store_id)
        .fetch_optional(&self.db)
        .await?
        .ok_or_else(|| AppError::NotFoundError("Store not found".to_string()))?;

        let labels = self.get_store_labels(store.id).await?;
        let mut store_dto = StoreDto::from(store);
        store_dto.labels = labels;
        Ok(store_dto)
    }

    /// Update store banner image
    pub async fn update_store_banner(
        &self,
        store_id: Uuid,
        image_id: String,
    ) -> Result<StoreDto, AppError> {
        // Update store in database
        let store = sqlx::query_as::<_, Store>(
            "UPDATE stores SET banner_image_id = $1, updated_at = NOW() WHERE id = $2 AND status = 'active' RETURNING *"
        )
        .bind(&image_id)
        .bind(store_id)
        .fetch_optional(&self.db)
        .await?
        .ok_or_else(|| AppError::NotFoundError("Store not found".to_string()))?;

        let labels = self.get_store_labels(store.id).await?;
        let mut store_dto = StoreDto::from(store);
        store_dto.labels = labels;
        Ok(store_dto)
    }

    /// Create a new store for the user
    /// Requires the user to have completed KYC verification
    pub async fn create_store(
        &self,
        user_id: Uuid,
        request: StoreCreationRequest,
    ) -> Result<StoreDto, AppError> {
        info!("Starting store creation process for user_id: {}", user_id);

        // Get user to check if they can create a store
        let user = self.get_user(user_id).await?;

        // Check if KYC verification is completed - uncomment to enforce KYC
        // let is_kyc_verified = self.kyc_service.check_kyc_verification(user_id, "BVN").await?;
        //
        // if !is_kyc_verified {
        //     return Err(AppError::AuthorizationError(
        //         "KYC verification must be completed before creating a store".to_string(),
        //     ));
        // }

        // Validate store_type
        let store_type = match request.store_type.as_str() {
            "Product" => StoreType::Product,
            "Service" => StoreType::Service,
            _ => {
                return Err(AppError::ValidationError(
                    "Store type must be either 'Product' or 'Service'".to_string(),
                ))
            }
        };

        // Validate required fields
        if request.name.trim().is_empty() {
            return Err(AppError::ValidationError(
                "Store name is required".to_string(),
            ));
        }
        if let Some(ref description) = request.description {
            if description.trim().is_empty() {
                return Err(AppError::ValidationError(
                    "Store description cannot be empty".to_string(),
                ));
            }
        }
        if let Some(ref contact_email) = request.contact_email {
            if contact_email.trim().is_empty() {
                return Err(AppError::ValidationError(
                    "Store email cannot be empty".to_string(),
                ));
            }
        }

        // // Check if user already has a store
        // let existing_store = sqlx::query_as::<_, Store>(
        //     "SELECT id, owner_id, name, description, logo_url,
        //         banner_url, contact_email, store_type, settings, status, created_at,
        //         updated_at, logo_image_id, banner_image_id, location, address, latitude,
        //         longitude, master_store_id, store_hierarchy_type, cloned_profile_fields,
        //         suspension_reason, needs_typesense_sync, last_synced_at FROM stores WHERE owner_id = $1 AND status = 'active'",
        // )
        // .bind(user_id)
        // .fetch_optional(&self.db)
        // .await?;

        // if let Some(store) = existing_store {
        //     return Err(AppError::ConflictError(format!(
        //         "User already has an active store: {}",
        //         store.name
        //     )));
        // }

        // Begin database transaction
        let mut tx: sqlx::Transaction<'_, Postgres> = self.db.begin().await?;

        // Generate placeholder URLs - will be automatically generated from IDs in the DTO
        let empty_url = "".to_string();

        let locations_json =
            if let Some(locations) = &request.location {
                Some(serde_json::to_value(locations).map_err(|_| {
                    AppError::ValidationError("Invalid locations format".to_string())
                })?)
            } else {
                None
            };

        // Create the store
        let store = sqlx::query_as::<_, Store>(
            "INSERT INTO stores (
                owner_id,
                name,
                description,
                logo_url,
                banner_url,
                logo_image_id,
                banner_image_id,
                contact_email,
                store_type,
                location,
                address,
                latitude,
                longitude,
                master_store_id,
                store_hierarchy_type,
                needs_typesense_sync,
                last_synced_at
            ) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17)
            RETURNING *",
        )
        .bind(user_id)
        .bind(&request.name)
        .bind(&request.description)
        .bind(&empty_url) // placeholder for logo_url
        .bind(&empty_url) // placeholder for banner_url
        .bind(&request.logo_image_id)
        .bind(&request.banner_image_id)
        .bind(&request.contact_email)
        .bind(store_type)
        .bind(locations_json)
        .bind(&request.address)
        .bind(&request.latitude)
        .bind(&request.longitude)
        .bind(None::<Uuid>) // master_store_id is NULL for new stores
        .bind(StoreHierarchyType::Master) // new stores are master stores by default
        .bind(true) // needs_typesense_sync = true for new stores
        .bind(None::<chrono::DateTime<chrono::Utc>>) // last_synced_at is NULL for new stores
        .fetch_one(&mut *tx)
        .await?;

        // If user is not already a seller, update their role
        if user.role != UserRole::Seller {
            sqlx::query("UPDATE users SET role = 'Seller', updated_at = NOW() WHERE id = $1")
                .bind(user_id)
                .execute(&mut *tx)
                .await?;
        }

        // Assign categories to the store if provided
        if let Some(category_ids) = &request.category_ids {
            if !category_ids.is_empty() {
                // Validate that all category IDs exist
                let valid_categories = sqlx::query_scalar::<_, i32>(
                    "SELECT id FROM store_category_mappings WHERE id = ANY($1)",
                )
                .bind(category_ids)
                .fetch_all(&mut *tx)
                .await?;

                if valid_categories.len() != category_ids.len() {
                    return Err(AppError::ValidationError(
                        "One or more category IDs are invalid".to_string(),
                    ));
                }

                // Insert store-category assignments
                for category_id in category_ids {
                    sqlx::query(
                        "INSERT INTO store_category_assignments (store_id, category_type, category_id) VALUES ($1, 'system', $2)"
                    )
                    .bind(store.id)
                    .bind(category_id)
                    .execute(&mut *tx)
                    .await?;
                }
            }
        }

        // Ensure store owner has "Instant products" user category for instant product flows (complimentary/extras)
        sqlx::query(
            r#"
            INSERT INTO user_categories (user_id, name, created_at, updated_at)
            VALUES ($1, 'Instant products', NOW(), NOW())
            ON CONFLICT (user_id, name) DO NOTHING
            "#,
        )
        .bind(store.owner_id)
        .execute(&mut *tx)
        .await?;

        tx.commit().await?;

        info!("Store created successfully for user_id: {}", user_id);

        // Fetch category information for the newly created store
        let (category_ids, category_names) = self.get_store_category_assignments(store.id).await?;
        let labels = self.get_store_labels(store.id).await?;
        let store_dto =
            StoreDto::from_with_categories_and_labels(store, category_ids, category_names, labels);
        Ok(store_dto)
    }

    /// Get stores owned by a user
    pub async fn get_user_stores(&self, user_id: Uuid) -> Result<Vec<StoreDto>, AppError> {
        let stores = sqlx::query_as::<_, Store>(
            "SELECT id, owner_id, name, description, logo_url, banner_url, contact_email, store_type, settings, status, created_at, updated_at, logo_image_id, banner_image_id, location, address, latitude, longitude, master_store_id, store_hierarchy_type, cloned_profile_fields, suspension_reason, needs_typesense_sync, last_synced_at, is_hidden FROM stores WHERE owner_id = $1 AND status = 'active' ORDER BY created_at DESC",
        )
        .bind(user_id)
        .fetch_all(&self.db)
        .await?;

        let mut store_dtos = Vec::new();
        for store in stores {
            let (category_ids, category_names) =
                self.get_store_category_assignments(store.id).await?;
            let labels = self.get_store_labels(store.id).await?;
            let store_dto = StoreDto::from_with_categories_and_labels(
                store,
                category_ids,
                category_names,
                labels,
            );
            store_dtos.push(store_dto);
        }

        Ok(store_dtos)
    }

    /// Get store by ID
    pub async fn get_store_by_id(&self, store_id: Uuid) -> Result<StoreDto, AppError> {
        let store = sqlx::query_as::<_, Store>("SELECT id, owner_id, name, description, logo_url, banner_url, contact_email, store_type, settings, status, created_at, updated_at, logo_image_id, banner_image_id, location, address, latitude, longitude, master_store_id, store_hierarchy_type, cloned_profile_fields, suspension_reason, needs_typesense_sync, last_synced_at, is_hidden FROM stores WHERE id = $1 AND status = 'active' AND is_hidden = false")
            .bind(store_id)
            .fetch_optional(&self.db)
            .await?
            .ok_or_else(|| AppError::NotFoundError("Store not found".to_string()))?;

        let (category_ids, category_names) = self.get_store_category_assignments(store.id).await?;
        let labels = self.get_store_labels(store.id).await?;
        let store_dto =
            StoreDto::from_with_categories_and_labels(store, category_ids, category_names, labels);
        Ok(store_dto)
    }

    /// Get all active stores for synchronization
    pub async fn get_all_active_stores(&self) -> Result<Vec<Store>, AppError> {
        let stores = sqlx::query_as::<_, Store>(
            "SELECT id, owner_id, name, description, logo_url, banner_url, contact_email, store_type, settings, status, created_at, updated_at, logo_image_id, banner_image_id, location, address, latitude, longitude, master_store_id, store_hierarchy_type, cloned_profile_fields, suspension_reason, needs_typesense_sync, last_synced_at, is_hidden FROM stores WHERE status = 'active' AND is_hidden = false ORDER BY created_at DESC"
        )
        .fetch_all(&self.db)
        .await?;

        Ok(stores)
    }

    /// Check if a user owns a particular store
    pub async fn user_owns_store(&self, user_id: Uuid, store_id: Uuid) -> Result<bool, AppError> {
        let count = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM stores WHERE id = $1 AND owner_id = $2 AND status = 'active'",
        )
        .bind(store_id)
        .bind(user_id)
        .fetch_one(&self.db)
        .await?;

        Ok(count > 0)
    }

    /// Get user by ID
    async fn get_user(&self, user_id: Uuid) -> Result<User, AppError> {
        sqlx::query_as::<_, User>("SELECT * FROM users WHERE id = $1 AND status = 'active'")
            .bind(user_id)
            .fetch_optional(&self.db)
            .await?
            .ok_or_else(|| AppError::NotFoundError("User not found".to_string()))
    }

    /// Update store information
    pub async fn update_store(
        &self,
        store_id: Uuid,
        user_id: Uuid,
        request: StoreUpdateRequest,
    ) -> Result<StoreDto, AppError> {
        let owns_store = self.user_owns_store(user_id, store_id).await?;
        if !owns_store {
            return Err(AppError::AuthorizationError(
                "You do not own this store".to_string(),
            ));
        }
        let mut tx = self.db.begin().await?;
        let current_store = sqlx::query_as::<_, Store>(
            "SELECT id, owner_id, name, description, logo_url, banner_url, contact_email, store_type, settings, status, created_at, updated_at, logo_image_id, banner_image_id, location, address, latitude, longitude, master_store_id, store_hierarchy_type, cloned_profile_fields, suspension_reason, needs_typesense_sync, last_synced_at, is_hidden FROM stores WHERE id = $1 AND status = 'active'"
        )
        .bind(store_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(|_| AppError::NotFoundError("Store not found".to_string()))?;
        if let Some(name) = &request.name {
            if name.trim().is_empty() {
                return Err(AppError::ValidationError(
                    "Store name cannot be empty".to_string(),
                ));
            }
        }
        if let Some(description) = &request.description {
            if description.trim().is_empty() {
                return Err(AppError::ValidationError(
                    "Description cannot be empty".to_string(),
                ));
            }
        }
        if let Some(contact_email) = &request.contact_email {
            if contact_email.trim().is_empty() {
                return Err(AppError::ValidationError(
                    "Contact email cannot be empty".to_string(),
                ));
            }
        }
        if let Some(store_type_str) = &request.store_type {
            match store_type_str.as_str() {
                "Product" | "Service" => {}
                _ => {
                    return Err(AppError::ValidationError(
                        "Store type must be either 'Product' or 'Service'".to_string(),
                    ))
                }
            }
        }
        if let Some(logo_image_id) = &request.logo_image_id {
            if logo_image_id.trim().is_empty() {
                return Err(AppError::ValidationError(
                    "Logo image ID cannot be empty".to_string(),
                ));
            }
        }
        if let Some(banner_image_id) = &request.banner_image_id {
            if banner_image_id.trim().is_empty() {
                return Err(AppError::ValidationError(
                    "Banner image ID cannot be empty".to_string(),
                ));
            }
        }
        let updated_name = request.name.unwrap_or(current_store.name);
        let updated_description = request.description.or(current_store.description);
        let updated_contact_email = request.contact_email.or(current_store.contact_email);
        let updated_store_type = if let Some(store_type_str) = request.store_type {
            match store_type_str.as_str() {
                "Product" => StoreType::Product,
                "Service" => StoreType::Service,
                _ => current_store.store_type,
            }
        } else {
            current_store.store_type
        };
        let updated_logo_image_id = request.logo_image_id.or(current_store.logo_image_id);
        let updated_banner_image_id = request.banner_image_id.or(current_store.banner_image_id);
        let updated_settings = request
            .settings
            .unwrap_or(current_store.settings.unwrap_or_default());
        let updated_locations =
            if let Some(locations) = &request.location {
                Some(serde_json::to_value(locations).map_err(|_| {
                    AppError::ValidationError("Invalid locations format".to_string())
                })?)
            } else {
                current_store.location
            };
        let updated_address = request.address.or(current_store.address);
        let updated_latitude = request.latitude.or(current_store.latitude);
        let updated_longitude = request.longitude.or(current_store.longitude);
        let updated_store = sqlx::query_as::<_, Store>(
            "UPDATE stores 
             SET name = $1, description = $2, contact_email = $3, store_type = $4, 
                 logo_image_id = $5, banner_image_id = $6, settings = $7, 
                 location = $8, address = $9, latitude = $10, longitude = $11, 
                 updated_at = NOW() 
             WHERE id = $12 AND status = 'active' 
             RETURNING *",
        )
        .bind(&updated_name)
        .bind(&updated_description)
        .bind(&updated_contact_email)
        .bind(updated_store_type)
        .bind(&updated_logo_image_id)
        .bind(&updated_banner_image_id)
        .bind(&updated_settings)
        .bind(&updated_locations)
        .bind(&updated_address)
        .bind(&updated_latitude)
        .bind(&updated_longitude)
        .bind(store_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(|_| AppError::NotFoundError("Store not found after update".to_string()))?;

        // Handle category assignments if provided
        if let Some(category_ids) = &request.category_ids {
            // Delete existing category assignments
            sqlx::query("DELETE FROM store_category_assignments WHERE store_id = $1")
                .bind(store_id)
                .execute(&mut *tx)
                .await?;

            // Verify all categories exist in store_category_mappings
            for &category_id in category_ids {
                let category_exists = sqlx::query_scalar::<_, bool>(
                    "SELECT EXISTS(SELECT 1 FROM store_category_mappings WHERE id = $1)",
                )
                .bind(category_id)
                .fetch_one(&mut *tx)
                .await?;

                if !category_exists {
                    return Err(AppError::ValidationError(format!(
                        "Category with ID {} not found or not accessible",
                        category_id
                    )));
                }
            }

            // Insert new category assignments using store_category_mappings
            for &category_id in category_ids {
                sqlx::query(
                    r#"
                    INSERT INTO store_category_assignments (store_id, category_type, category_id)
                    VALUES ($1, 'system', $2)
                    "#,
                )
                .bind(store_id)
                .bind(category_id)
                .execute(&mut *tx)
                .await?;
            }
        }

        tx.commit().await?;

        // Fetch category information for the updated store
        let (category_ids, category_names) = self.get_store_category_assignments(store_id).await?;
        let labels = self.get_store_labels(updated_store.id).await?;
        let store_dto = StoreDto::from_with_categories_and_labels(
            updated_store,
            category_ids,
            category_names,
            labels,
        );
        Ok(store_dto)
    }

    /// Toggle store visibility (hide/unhide)
    pub async fn toggle_store_visibility(
        &self,
        store_id: Uuid,
        user_id: Uuid,
        is_hidden: bool,
    ) -> Result<StoreDto, AppError> {
        // Verify ownership
        let owns_store = self.user_owns_store(user_id, store_id).await?;
        if !owns_store {
            return Err(AppError::AuthorizationError(
                "You do not own this store".to_string(),
            ));
        }

        // Update the is_hidden field
        let store = sqlx::query_as::<_, Store>(
            "UPDATE stores SET is_hidden = $1, updated_at = NOW(), needs_typesense_sync = true WHERE id = $2 AND status = 'active' RETURNING id, owner_id, name, description, logo_url, banner_url, contact_email, store_type, settings, status, created_at, updated_at, logo_image_id, banner_image_id, location, address, latitude, longitude, master_store_id, store_hierarchy_type, cloned_profile_fields, suspension_reason, needs_typesense_sync, last_synced_at, is_hidden"
        )
        .bind(is_hidden)
        .bind(store_id)
        .fetch_optional(&self.db)
        .await?
        .ok_or_else(|| AppError::NotFoundError("Store not found".to_string()))?;

        // Get category information and labels
        let (category_ids, category_names) = self.get_store_category_assignments(store.id).await?;
        let labels = self.get_store_labels(store.id).await?;
        let store_dto =
            StoreDto::from_with_categories_and_labels(store, category_ids, category_names, labels);

        Ok(store_dto)
    }

    pub async fn rate_store(&self, user_id: Uuid, req: StoreRatingRequest) -> Result<(), AppError> {
        // Validate rating
        let valid_ratings: [f64; 9] = [1.0, 1.5, 2.0, 2.5, 3.0, 3.5, 4.0, 4.5, 5.0];
        if !valid_ratings.contains(&req.rating) {
            return Err(AppError::ValidationError(
                "Invalid rating value".to_string(),
            ));
        }

        // Insert rating (if not exists)
        sqlx::query!(
            "INSERT INTO store_ratings (user_id, store_id, rating) VALUES ($1, $2, $3)
             ON CONFLICT (user_id, store_id) DO UPDATE SET rating = $3, updated_at = NOW()",
            user_id,
            req.store_id,
            req.rating
        )
        .execute(&self.db)
        .await?;

        Ok(())
    }

    pub async fn get_user_store_rating(
        &self,
        user_id: Uuid,
        store_id: Uuid,
    ) -> Result<Option<f64>, AppError> {
        let rec = sqlx::query!(
            "SELECT rating FROM store_ratings WHERE user_id = $1 AND store_id = $2",
            user_id,
            store_id
        )
        .fetch_optional(&self.db)
        .await?;

        // If user doesn't have a rating, default to 5.0
        // After subsequent ratings, it will return the actual rating
        Ok(Some(rec.map(|r| r.rating).unwrap_or(5.0)))
    }

    /// Get store statistics for products and ratings
    pub async fn get_store_statistics(&self, store_id: Uuid) -> Result<StoreStatistics, AppError> {
        // Total products count
        let total_products = sqlx::query!(
            "SELECT COUNT(*) as count FROM products WHERE store_id = $1",
            store_id
        )
        .fetch_one(&self.db)
        .await?
        .count
        .unwrap_or(0);

        // Total distinct categories
        let total_categories = sqlx::query!(
            "SELECT COUNT(DISTINCT category_id) as count FROM products WHERE store_id = $1",
            store_id
        )
        .fetch_one(&self.db)
        .await?
        .count
        .unwrap_or(0);

        // Average rating - since we don't have a direct mapping from integer store_id to UUID
        // For this implementation, we'll use a hardcoded value or get an approximate
        // In a real implementation, you'd have a proper mapping between store_id (int) and store_id (UUID)
        let average_rating = 0.0; // Default value

        // Attempt to query ratings from the database (this is a simplified version)
        // This will likely return 0 since the UUID conversion is not accurate
        let rating_result = sqlx::query!(
            "SELECT COALESCE(AVG(rating), 0) as avg_rating FROM store_ratings LIMIT 1"
        )
        .fetch_one(&self.db)
        .await;

        // If we get a result, use it; otherwise, keep the default
        if let Ok(result) = rating_result {
            if let Some(avg) = result.avg_rating {
                return Ok(StoreStatistics {
                    total_products,
                    average_rating: avg as f64,
                    total_categories,
                    store_id,
                });
            }
        }

        // Return combined statistics
        Ok(StoreStatistics {
            total_products,
            average_rating,
            total_categories,
            store_id,
        })
    }

    pub async fn get_store_by_int_id(&self, store_id: Uuid) -> Result<StoreDto, AppError> {
        let store = sqlx::query_as::<_, Store>(
            "SELECT s.* FROM stores s WHERE CAST(s.id AS TEXT) = CAST($1 AS TEXT) AND s.status = 'active' AND s.is_hidden = false"
        )
        .bind(store_id)
        .fetch_optional(&self.db)
        .await?
        .ok_or_else(|| AppError::NotFoundError("Store not found".to_string()))?;

        Ok(StoreDto::from(store))
    }

    pub async fn create_or_update_review(
        &self,
        user_id: Uuid,
        req: StoreReviewRequest,
    ) -> Result<StoreReviewDto, AppError> {
        // Validate rating
        let valid_ratings: [f64; 9] = [1.0, 1.5, 2.0, 2.5, 3.0, 3.5, 4.0, 4.5, 5.0];
        if !valid_ratings.contains(&req.rating) {
            return Err(AppError::ValidationError(
                "Invalid rating value".to_string(),
            ));
        }

        // Verify store exists
        let _store = self.get_store_by_id(req.store_id).await?;

        // Determine review type (orders vs calls); default to "order" for existing clients
        let review_type = req.review_type.unwrap_or_else(|| "order".to_string());

        // Insert or update review
        let review = sqlx::query_as::<_, StoreReview>(
            r#"
            INSERT INTO store_reviews (user_id, store_id, rating, review_text, review_type)
            VALUES ($1, $2, $3, $4, $5)
            ON CONFLICT (user_id, store_id, review_type)
            DO UPDATE SET 
                rating = EXCLUDED.rating,
                review_text = EXCLUDED.review_text,
                updated_at = NOW()
            RETURNING *
            "#,
        )
        .bind(user_id)
        .bind(req.store_id)
        .bind(req.rating)
        .bind(&req.review_text)
        .bind(&review_type)
        .fetch_one(&self.db)
        .await?;

        // Get user name for response
        let user_name = sqlx::query_scalar::<_, String>(
            "SELECT COALESCE(first_name || ' ' || last_name, first_name, last_name, 'Anonymous') FROM users WHERE id = $1"
        )
        .bind(user_id)
        .fetch_optional(&self.db)
        .await?
        .unwrap_or_else(|| "Anonymous".to_string());

        let mut review_dto = StoreReviewDto::from(review);
        review_dto.user_name = Some(user_name);

        Ok(review_dto)
    }

    /// Get reviews for a store with pagination.
    /// Optionally filter by review_type (e.g. "order" or "call").
    pub async fn get_store_reviews(
        &self,
        store_id: Uuid,
        page: Option<i32>,
        limit: Option<i32>,
        review_type: Option<String>,
    ) -> Result<StoreReviewsResponse, AppError> {
        let page = page.unwrap_or(1).max(1);
        let limit = limit.unwrap_or(10).min(50).max(1);
        let offset = (page - 1) * limit;

        // Get reviews with user names - fix the username reference
        let reviews_with_names = sqlx::query!(
            r#"
            SELECT 
                sr.id,
                sr.user_id,
                sr.store_id,
                sr.rating,
                sr.review_text,
                sr.review_type,
                sr.created_at,
                sr.updated_at,
                CONCAT(u.first_name, ' ', u.last_name) as "user_name!",
                u.profile_image_id
            FROM store_reviews sr
            JOIN users u ON sr.user_id = u.id
            WHERE sr.store_id = $1
              AND ($2::TEXT IS NULL OR sr.review_type = $2)
            ORDER BY sr.created_at DESC
            LIMIT $3 OFFSET $4
            "#,
            store_id,
            review_type,
            limit as i64,
            offset as i64
        )
        .fetch_all(&self.db)
        .await?;

        let config = crate::config::Config::from_env();
        let delivery_url = &config.cloudflare.delivery_url;

        let reviews: Vec<StoreReviewDto> = reviews_with_names
            .into_iter()
            .map(|row| {
                let user_profile_image_url = row
                    .profile_image_id
                    .as_ref()
                    .map(|image_id| format!("{}/{}/public", delivery_url, image_id));

                StoreReviewDto {
                    id: row.id,
                    user_id: row.user_id,
                    store_id: row.store_id,
                    rating: row.rating as f64,
                    review_text: row.review_text,
                    review_type: row.review_type,
                    created_at: row.created_at.unwrap_or_else(|| chrono::Utc::now()),
                    updated_at: row.updated_at.unwrap_or_else(|| chrono::Utc::now()),
                    user_name: Some(row.user_name),
                    user_profile_image_url,
                }
            })
            .collect();

        // Get total count - remove unwrap_or since fetch_one returns i64 directly
        let total_count = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM store_reviews WHERE store_id = $1 AND ($2::TEXT IS NULL OR review_type = $2)",
        )
        .bind(store_id)
        .bind(&review_type)
        .fetch_one(&self.db)
        .await?;

        // Get average rating - this one is correct since AVG can return NULL
        let average_rating =
            sqlx::query_scalar::<_, Option<f64>>(
                "SELECT AVG(rating) FROM store_reviews WHERE store_id = $1 AND ($2::TEXT IS NULL OR review_type = $2)",
            )
            .bind(store_id)
            .bind(&review_type)
            .fetch_one(&self.db)
            .await?
            .unwrap_or(0.0);

        // Get rating distribution
        let rating_distribution = self
            .get_rating_distribution(store_id, review_type.clone())
            .await?;

        Ok(StoreReviewsResponse {
            reviews,
            total_count,
            average_rating,
            rating_distribution,
        })
    }

    /// Get user's review for a specific store.
    /// For now, this focuses on "order" reviews to preserve existing behavior.
    pub async fn get_user_review(
        &self,
        user_id: Uuid,
        store_id: Uuid,
    ) -> Result<Option<StoreReviewDto>, AppError> {
        let review = sqlx::query_as::<_, StoreReview>(
            "SELECT * FROM store_reviews WHERE user_id = $1 AND store_id = $2 AND review_type = 'order'",
        )
        .bind(user_id)
        .bind(store_id)
        .fetch_optional(&self.db)
        .await?;

        if let Some(review) = review {
            let user_name = sqlx::query_scalar::<_, String>(
                "SELECT COALESCE(first_name || ' ' || last_name, username) FROM users WHERE id = $1"
            )
            .bind(user_id)
            .fetch_optional(&self.db)
            .await?
            .unwrap_or_else(|| "Anonymous".to_string());

            let mut review_dto = StoreReviewDto::from(review);
            review_dto.user_name = Some(user_name);
            Ok(Some(review_dto))
        } else {
            Ok(None)
        }
    }

    /// Delete a user's review.
    /// For now, this only deletes "order" reviews to match get_user_review.
    pub async fn delete_review(&self, user_id: Uuid, store_id: Uuid) -> Result<(), AppError> {
        let result = sqlx::query(
            "DELETE FROM store_reviews WHERE user_id = $1 AND store_id = $2 AND review_type = 'order'",
        )
            .bind(user_id)
            .bind(store_id)
            .execute(&self.db)
            .await?;

        if result.rows_affected() == 0 {
            return Err(AppError::NotFoundError("Review not found".to_string()));
        }

        Ok(())
    }

    /// Get rating distribution for a store, optionally filtered by review_type.
    async fn get_rating_distribution(
        &self,
        store_id: Uuid,
        review_type: Option<String>,
    ) -> Result<RatingDistribution, AppError> {
        let distribution = sqlx::query!(
            r#"
            SELECT 
                COUNT(CASE WHEN rating >= 4.5 THEN 1 END) as five_star,
                COUNT(CASE WHEN rating >= 3.5 AND rating < 4.5 THEN 1 END) as four_star,
                COUNT(CASE WHEN rating >= 2.5 AND rating < 3.5 THEN 1 END) as three_star,
                COUNT(CASE WHEN rating >= 1.5 AND rating < 2.5 THEN 1 END) as two_star,
                COUNT(CASE WHEN rating < 1.5 THEN 1 END) as one_star
            FROM store_reviews 
            WHERE store_id = $1
              AND ($2::TEXT IS NULL OR review_type = $2)
            "#,
            store_id,
            review_type
        )
        .fetch_one(&self.db)
        .await?;

        Ok(RatingDistribution {
            five_star: distribution.five_star.unwrap_or(0),
            four_star: distribution.four_star.unwrap_or(0),
            three_star: distribution.three_star.unwrap_or(0),
            two_star: distribution.two_star.unwrap_or(0),
            one_star: distribution.one_star.unwrap_or(0),
        })
    }

    // Store Category Methods

    /// Get all available store categories
    pub async fn get_store_categories(
        &self,
        sort_by_stores: Option<bool>,
    ) -> Result<Vec<StoreCategoryResponse>, AppError> {
        info!(
            "get_store_categories called with sort_by_stores: {:?}",
            sort_by_stores
        );

        // Build query with proper sorting
        let should_sort_by_stores = sort_by_stores.unwrap_or(false);

        if should_sort_by_stores {
            info!("Using store count sorting for categories (DESC)");
            // Sort by store count descending, then by name ascending.
            // LEFT JOIN category_public_stores: the eligibility view still
            // decides which STORES count toward store_count, but a category
            // with zero eligible stores must still be listed (store_count =
            // 0) rather than disappear — owner decision 2026-08-24. Empty
            // categories are a first-class part of the product: a user can
            // open one and share it to a vendor who might fit there.
            let query = sqlx::query(
                r#"
                SELECT
                    scm.id,
                    scm.name,
                    scm.description,
                    scm.icon,
                    COUNT(DISTINCT cps.store_id) as store_count
                FROM store_category_mappings scm
                LEFT JOIN category_public_stores cps ON scm.id = cps.category_id
                GROUP BY scm.id, scm.name, scm.description, scm.icon
                ORDER BY store_count DESC, scm.name ASC
                "#,
            );

            let categories = query.fetch_all(&self.db).await?;

            let response = categories
                .into_iter()
                .map(|row| {
                    let store_count: i64 = row.get("store_count");

                    StoreCategoryResponse {
                        id: row.get("id"),
                        name: row.get("name"),
                        description: row.get("description"),
                        icon: row.get("icon"),
                        is_active: true, // all entries in store_category_mappings are active
                        store_count: Some(store_count),
                    }
                })
                .collect();

            Ok(response)
        } else {
            info!("Using alphabetical sorting for categories");
            // Sort alphabetically by name. Same LEFT JOIN treatment as the
            // store-count-sorted branch above.
            let query = sqlx::query(
                r#"
                SELECT
                    scm.id,
                    scm.name,
                    scm.description,
                    scm.icon,
                    COUNT(DISTINCT cps.store_id) as store_count
                FROM store_category_mappings scm
                LEFT JOIN category_public_stores cps ON scm.id = cps.category_id
                GROUP BY scm.id, scm.name, scm.description, scm.icon
                ORDER BY scm.name ASC
                "#,
            );

            let categories = query.fetch_all(&self.db).await?;

            let response = categories
                .into_iter()
                .map(|row| {
                    let store_count: i64 = row.get("store_count");

                    StoreCategoryResponse {
                        id: row.get("id"),
                        name: row.get("name"),
                        description: row.get("description"),
                        icon: row.get("icon"),
                        is_active: true, // all entries in store_category_mappings are active
                        store_count: Some(store_count),
                    }
                })
                .collect();

            Ok(response)
        }
    }

    /// Create a new store category (admin only)
    pub async fn create_store_category(
        &self,
        request: StoreCategoryRequest,
    ) -> Result<StoreCategoryResponse, AppError> {
        let category = sqlx::query(
            "INSERT INTO store_category_mappings (name, description, icon) VALUES ($1, $2, $3) RETURNING id, name, description, icon",
        )
        .bind(&request.name)
        .bind(&request.description)
        .bind(&request.icon)
        .fetch_one(&self.db)
        .await?;

        Ok(StoreCategoryResponse {
            id: category.get("id"),
            name: category.get("name"),
            description: category.get("description"),
            icon: category.get("icon"),
            is_active: true,   // all entries in store_category_mappings are active
            store_count: None, // Not calculated in create operation
        })
    }

    pub async fn update_store_category(
        &self,
        category_id: i32,
        request: StoreCategoryRequest,
    ) -> Result<StoreCategoryResponse, AppError> {
        let category = sqlx::query(
            "UPDATE store_category_mappings SET name = $1, description = $2, icon = $3, updated_at = NOW() 
             WHERE id = $4 RETURNING id, name, description, icon",
        )
        .bind(&request.name)
        .bind(&request.description)
        .bind(&request.icon)
        .bind(category_id)
        .fetch_optional(&self.db)
        .await?
        .ok_or_else(|| AppError::NotFoundError("Category not found".to_string()))?;

        Ok(StoreCategoryResponse {
            id: category.get("id"),
            name: category.get("name"),
            description: category.get("description"),
            icon: category.get("icon"),
            is_active: true,   // all entries in store_category_mappings are active
            store_count: None, // Not calculated in update operation
        })
    }

    pub async fn delete_store_category(&self, category_id: i32) -> Result<(), AppError> {
        let result = sqlx::query("DELETE FROM store_category_mappings WHERE id = $1")
            .bind(category_id)
            .execute(&self.db)
            .await?;

        if result.rows_affected() == 0 {
            return Err(AppError::NotFoundError("Category not found".to_string()));
        }

        Ok(())
    }

    /// Get category assignments for a store
    pub async fn get_store_category_assignments(
        &self,
        store_id: Uuid,
    ) -> Result<(Option<Vec<i32>>, Option<Vec<String>>), AppError> {
        let categories = sqlx::query!(
            r#"
            SELECT 
                sca.category_id,
                scm.name
            FROM store_category_assignments sca
            INNER JOIN store_category_mappings scm ON sca.category_id = scm.id
            WHERE sca.store_id = $1 AND sca.category_type = 'system'
            ORDER BY scm.name
            "#,
            store_id
        )
        .fetch_all(&self.db)
        .await?;

        if categories.is_empty() {
            Ok((None, None))
        } else {
            let category_ids: Vec<i32> =
                categories.iter().map(|c| c.category_id.unwrap()).collect();
            let category_names: Vec<String> = categories.iter().map(|c| c.name.clone()).collect();
            Ok((Some(category_ids), Some(category_names)))
        }
    }

    /// Assign categories to a store (deprecated - categories are now global)
    pub async fn assign_store_categories(
        &self,
        _store_id: Uuid,
        _category_ids: Vec<i32>,
    ) -> Result<(), AppError> {
        // Note: Store-category assignments are no longer supported in the refactored system
        // Categories are now global and not assigned to specific stores
        Err(AppError::ValidationError(
            "Store-category assignments are no longer supported. Categories are now global."
                .to_string(),
        ))
    }

    /// Get store with its categories (deprecated - stores no longer have assigned categories)
    pub async fn get_store_with_categories(
        &self,
        store_id: Uuid,
    ) -> Result<StoreWithCategories, AppError> {
        // Get the actual store from database to have complete Store struct
        let actual_store = sqlx::query_as::<_, Store>(
            "SELECT id, owner_id, name, description, logo_url, banner_url, contact_email, store_type, settings, status, created_at, updated_at, logo_image_id, banner_image_id, location, address, latitude, longitude, master_store_id, store_hierarchy_type, cloned_profile_fields, suspension_reason, needs_typesense_sync, last_synced_at, is_hidden FROM stores WHERE id = $1"
        )
        .bind(store_id)
        .fetch_one(&self.db)
        .await?;

        // Return store with empty categories since stores no longer have assigned categories
        Ok(StoreWithCategories {
            store: actual_store,
            categories: vec![], // Empty since stores no longer have assigned categories
        })
    }

    /// Get stores by category (deprecated - stores no longer have assigned categories)
    pub async fn get_stores_by_category(
        &self,
        _category_id: i32,
    ) -> Result<Vec<StoreDto>, AppError> {
        // Since stores no longer have assigned categories, return empty list
        Ok(vec![])
    }

    /// Remove category from store (deprecated - stores no longer have assigned categories)
    pub async fn remove_store_category(
        &self,
        _store_id: Uuid,
        _category_id: i32,
    ) -> Result<(), AppError> {
        Err(AppError::ValidationError(
            "Store-category assignments are no longer supported. Categories are now global."
                .to_string(),
        ))
    }

    /// Get comprehensive store details including products grouped by categories and reviews
    pub async fn get_store_details(
        &self,
        store_id: Uuid,
        query: StoreDetailsQuery,
    ) -> Result<StoreDetailsResponse, AppError> {
        // Set default values for pagination
        let all_page = query.all_page.unwrap_or(1);
        let all_limit = query.all_limit.unwrap_or(10);
        let category_page = query.category_page.unwrap_or(1);
        let category_limit = query.category_limit.unwrap_or(10);
        let products_per_category_page = query.products_per_category_page.unwrap_or(1);
        let products_per_category_limit = query.products_per_category_limit.unwrap_or(5);
        let review_page = query.review_page.unwrap_or(1);
        let review_limit = query.review_limit.unwrap_or(10);

        // Service pagination parameters
        let all_services_page = query.all_services_page.unwrap_or(1);
        let all_services_limit = query.all_services_limit.unwrap_or(10);
        let services_per_category_page = query.services_per_category_page.unwrap_or(1);
        let services_per_category_limit = query.services_per_category_limit.unwrap_or(5);

        // Extract search and type filter
        let search_term = query.search.as_deref();
        let type_filter = query.type_filter.as_deref();

        // Validate pagination parameters
        if all_page < 1
            || all_limit < 1
            || category_page < 1
            || category_limit < 1
            || products_per_category_page < 1
            || products_per_category_limit < 1
            || review_page < 1
            || review_limit < 1
            || all_services_page < 1
            || all_services_limit < 1
            || services_per_category_page < 1
            || services_per_category_limit < 1
        {
            return Err(AppError::ValidationError(
                "Pagination parameters must be positive".to_string(),
            ));
        }

        // 1. Get store information
        let store_info = self.get_store_info(store_id).await?;
        let store_type = &store_info.store_type;

        // Initialize optional fields
        let mut all_products_section = None;
        let mut all_services_section = None;
        let mut product_categories = None;
        let mut service_categories = None;
        let mut total_categories = 0;
        let mut total_service_categories = 0;

        // Determine what to fetch based on type_filter
        let should_fetch_products = match type_filter {
            Some("services") => false, // Only services
            Some("products") => true,  // Only products
            _ => true,                 // Both or no filter (default)
        };

        let should_fetch_services = match type_filter {
            Some("products") => false, // Only products
            Some("services") => true,  // Only services
            _ => true,                 // Both or no filter (default)
        };

        // 2. Get data based on store type and filters
        match store_type.as_str() {
            "product" => {
                if should_fetch_products {
                    // Get all products (paginated with search and smart sort)
                    all_products_section = Some(
                        self.get_all_products_section_with_search(
                            store_id,
                            all_page,
                            all_limit,
                            search_term,
                        )
                        .await?,
                    );

                    // Get categories with products (paginated with search)
                    product_categories = Some(
                        self.get_store_categories_with_products_and_search(
                            store_id,
                            category_page,
                            category_limit,
                            products_per_category_page,
                            products_per_category_limit,
                            search_term,
                        )
                        .await?,
                    );

                    // Get total category count for pagination
                    total_categories = self.get_store_categories_count(store_id).await?;
                }
            }
            "service" => {
                if should_fetch_services {
                    // Get all services (paginated with search)
                    all_services_section = Some(
                        self.get_all_services_section_with_search(
                            store_id,
                            all_services_page,
                            all_services_limit,
                            search_term,
                        )
                        .await?,
                    );

                    // Get categories with services (paginated with search)
                    service_categories = Some(
                        self.get_store_categories_with_services_and_search(
                            store_id,
                            category_page,
                            category_limit,
                            services_per_category_page,
                            services_per_category_limit,
                            search_term,
                        )
                        .await?,
                    );

                    // Get total service category count for pagination
                    total_service_categories =
                        self.get_store_service_categories_count(store_id).await?;
                }
            }
            _ => {
                // For mixed or unknown types, get both products and services (respecting filters)
                if should_fetch_products {
                    all_products_section = Some(
                        self.get_all_products_section_with_search(
                            store_id,
                            all_page,
                            all_limit,
                            search_term,
                        )
                        .await?,
                    );

                    product_categories = Some(
                        self.get_store_categories_with_products_and_search(
                            store_id,
                            category_page,
                            category_limit,
                            products_per_category_page,
                            products_per_category_limit,
                            search_term,
                        )
                        .await?,
                    );

                    total_categories = self.get_store_categories_count(store_id).await?;
                }

                if should_fetch_services {
                    all_services_section = Some(
                        self.get_all_services_section_with_search(
                            store_id,
                            all_services_page,
                            all_services_limit,
                            search_term,
                        )
                        .await?,
                    );

                    service_categories = Some(
                        self.get_store_categories_with_services_and_search(
                            store_id,
                            category_page,
                            category_limit,
                            services_per_category_page,
                            services_per_category_limit,
                            search_term,
                        )
                        .await?,
                    );

                    total_service_categories =
                        self.get_store_service_categories_count(store_id).await?;
                }
            }
        }

        // 3. Get store reviews (paginated)
        let reviews_section = self
            .get_store_reviews_section(store_id, review_page, review_limit)
            .await?;

        // 4. Build pagination information
        let pagination = StoreDetailsPagination {
            all: if all_products_section.is_some() {
                Some(AllProductsPagination {
                    current_page: all_page,
                    per_page: all_limit,
                    total_products: all_products_section.as_ref().unwrap().total_products,
                    has_next_page: (all_page * all_limit)
                        < all_products_section.as_ref().unwrap().total_products,
                    has_previous_page: all_page > 1,
                })
            } else {
                None
            },
            all_services: if all_services_section.is_some() {
                Some(AllServicesPagination {
                    current_page: all_services_page,
                    per_page: all_services_limit,
                    total_services: all_services_section.as_ref().unwrap().total_services,
                    has_next_page: (all_services_page * all_services_limit)
                        < all_services_section.as_ref().unwrap().total_services,
                    has_previous_page: all_services_page > 1,
                })
            } else {
                None
            },
            categories: if product_categories.is_some() {
                Some(CategoryPagination {
                    current_page: category_page,
                    per_page: category_limit,
                    total_categories,
                    has_next_page: (category_page * category_limit) < total_categories,
                    has_previous_page: category_page > 1,
                })
            } else {
                None
            },
            service_categories: if service_categories.is_some() {
                Some(CategoryPagination {
                    current_page: category_page,
                    per_page: category_limit,
                    total_categories: total_service_categories,
                    has_next_page: (category_page * category_limit) < total_service_categories,
                    has_previous_page: category_page > 1,
                })
            } else {
                None
            },
            products_per_category: if product_categories.is_some() {
                Some(ProductsPerCategoryPagination {
                    current_page: products_per_category_page,
                    per_page: products_per_category_limit,
                    has_next_page: products_per_category_limit < 20, // Assuming max products per category
                    has_previous_page: products_per_category_page > 1,
                })
            } else {
                None
            },
            services_per_category: if service_categories.is_some() {
                Some(ServicesPerCategoryPagination {
                    current_page: services_per_category_page,
                    per_page: services_per_category_limit,
                    has_next_page: services_per_category_limit < 20, // Assuming max services per category
                    has_previous_page: services_per_category_page > 1,
                })
            } else {
                None
            },
            reviews: ReviewPagination {
                current_page: review_page,
                per_page: review_limit,
                total_reviews: reviews_section.total_reviews,
                has_next_page: (review_page * review_limit) < reviews_section.total_reviews,
                has_previous_page: review_page > 1,
            },
        };

        Ok(StoreDetailsResponse {
            store: store_info,
            all: all_products_section,
            all_services: all_services_section,
            categories: product_categories,
            service_categories,
            reviews: reviews_section,
            pagination,
        })
    }

    /// Get all products section with pagination
    async fn get_all_products_section(
        &self,
        store_id: Uuid,
        page: i64,
        limit: i64,
    ) -> Result<AllProductsSection, AppError> {
        // Get all products for this store with pagination
        let products_response = ProductService::get_store_products(
            &self.db,
            store_id as OtherUuid,
            page,
            limit,
            None, // No category filter for all products
        )
        .await?;

        Ok(AllProductsSection {
            products: products_response.products,
            total_products: products_response.total,
            has_more_products: (page * limit) < products_response.total,
        })
    }

    /// Get all services section with pagination
    async fn get_all_services_section(
        &self,
        store_id: Uuid,
        page: i64,
        limit: i64,
    ) -> Result<AllServicesSection, AppError> {
        // Get all services for this store with pagination
        let services_response = ServiceService::get_store_services(
            &self.db,
            store_id as OtherUuid,
            page,
            limit,
            None, // No category filter for all services
            &self.config,
        )
        .await?;

        Ok(AllServicesSection {
            services: services_response.services,
            total_services: services_response.total,
            has_more_services: (page * limit) < services_response.total,
        })
    }

    /// Get store information
    async fn get_store_info(&self, store_id: Uuid) -> Result<StoreInfoResponse, AppError> {
        let store = sqlx::query!(
            r#"
            SELECT 
                id, owner_id, name, description, logo_url, banner_url, contact_email,
                store_type::text as store_type, location, address, latitude, longitude,
                master_store_id, store_hierarchy_type::text as store_hierarchy_type,
                logo_image_id, created_at, updated_at
            FROM stores 
            WHERE id = $1 AND status = 'active' AND is_hidden = false
            "#,
            store_id
        )
        .fetch_optional(&self.db)
        .await?
        .ok_or_else(|| AppError::NotFoundError("Store not found".to_string()))?;

        // Fetch store hours using StoreHoursService
        let store_hours_service = crate::services::store_hours_service::StoreHoursService::new(
            self.db.clone(),
            self.config.clone(),
        );
        let opening_hours = store_hours_service.get_store_hours(store_id).await?;
        let is_currently_open = store_hours_service
            .is_store_open_now(store_id)
            .await
            .unwrap_or_else(|_| true);

        // Fetch labels (vendor tags)
        let labels = self.get_store_labels(store_id).await?;

        // Get logo image URL if available
        let cloudflare_service = CloudflareService::new(self.config.clone());
        let logo_image_url = store.logo_image_id.as_ref().map(|image_id| {
            cloudflare_service.get_image_url(image_id)
        });

        Ok(StoreInfoResponse {
            id: store.id,
            name: store.name,
            description: Some(store.description),
            store_type: store.store_type.unwrap_or_default(),
            // FIX: Handle location based on whether it's nullable
            location: match &store.location {
                Some(v) => serde_json::to_string(v).unwrap_or_default(),
                None => String::new(),
            },
            // FIX: Handle address based on whether it's nullable
            address: store.address.unwrap_or_else(|| String::new()),
            latitude: store.latitude,
            longitude: store.longitude,
            owner_id: store.owner_id,
            master_store_id: store.master_store_id,
            store_hierarchy_type: store.store_hierarchy_type,
            logo_image_url,
            opening_hours,
            is_currently_open,
            labels,
            created_at: Some(store.created_at),
            updated_at: Some(store.updated_at),
        })
    }

    /// Get categories with their products for a store
    async fn get_store_categories_with_products(
        &self,
        store_id: Uuid,
        page: i64,
        limit: i64,
        products_page: i64,
        products_limit: i64,
    ) -> Result<Vec<CategoryWithProductsResponse>, AppError> {
        let offset = (page - 1) * limit;

        // Get categories that have products in this store
        let categories_with_count = sqlx::query!(
            r#"
            SELECT DISTINCT 
                uc.id, uc.name, uc.description, uc.icon, uc.created_at, uc.updated_at,
                COUNT(p.id) as product_count
            FROM user_categories uc
            INNER JOIN products p ON uc.id = p.category_id
            WHERE p.store_id = $1
            GROUP BY uc.id, uc.name, uc.description, uc.icon, uc.created_at, uc.updated_at
            ORDER BY uc.name
            LIMIT $2 OFFSET $3
            "#,
            store_id,
            limit,
            offset
        )
        .fetch_all(&self.db)
        .await?;

        let mut result = Vec::new();

        for category_row in categories_with_count {
            let icon_url = category_row
                .icon
                .as_ref()
                .map(|id| format!("{}/{}/public", self.config.cloudflare.delivery_url, id));

            let category = CategoryResponse {
                id: category_row.id,
                name: category_row.name,
                description: category_row.description,
                icon: category_row.icon,
                icon_url,
                is_active: true,
                created_at: category_row.created_at,
                updated_at: category_row.updated_at,
            };

            // Get products for this category (limited)
            let products = ProductService::get_store_products(
                &self.db,
                store_id as OtherUuid,
                products_page,
                products_limit,
                Some(category_row.id), // Filter by category
            )
            .await?;

            result.push(CategoryWithProductsResponse {
                category,
                products: products.products,
            });
        }

        Ok(result)
    }

    /// Get categories with their services for a store
    async fn get_store_categories_with_services(
        &self,
        store_id: Uuid,
        page: i64,
        limit: i64,
        services_page: i64,
        services_limit: i64,
    ) -> Result<Vec<CategoryWithServicesResponse>, AppError> {
        let offset = (page - 1) * limit;

        // Get categories that have services in this store
        let categories_with_count = sqlx::query!(
            r#"
            SELECT DISTINCT 
                uc.id, uc.name, uc.description, uc.icon, uc.created_at, uc.updated_at,
                COUNT(s.id) as service_count
            FROM user_categories uc
            INNER JOIN services s ON uc.id = s.category_id
            WHERE s.store_id = $1
            GROUP BY uc.id, uc.name, uc.description, uc.icon, uc.created_at, uc.updated_at
            ORDER BY uc.name
            LIMIT $2 OFFSET $3
            "#,
            store_id,
            limit,
            offset
        )
        .fetch_all(&self.db)
        .await?;

        let mut result = Vec::new();

        for category_row in categories_with_count {
            let icon_url = category_row
                .icon
                .as_ref()
                .map(|id| format!("{}/{}/public", self.config.cloudflare.delivery_url, id));

            let category = CategoryResponse {
                id: category_row.id,
                name: category_row.name,
                description: category_row.description,
                icon: category_row.icon,
                icon_url,
                is_active: true,
                created_at: category_row.created_at,
                updated_at: category_row.updated_at,
            };

            // Get services for this category (limited)
            let services = ServiceService::get_store_services(
                &self.db,
                store_id as OtherUuid,
                services_page,
                services_limit,
                Some(category_row.id), // Filter by category
                &self.config,
            )
            .await?;

            result.push(CategoryWithServicesResponse {
                category,
                services: services.services,
            });
        }

        Ok(result)
    }

    /// Get store reviews section with pagination
    async fn get_store_reviews_section(
        &self,
        store_id: Uuid,
        page: i64,
        limit: i64,
    ) -> Result<StoreReviewsSection, AppError> {
        // Get reviews with pagination
        let reviews_response = self
            // For now, use only "order" reviews in this aggregated section
            .get_store_reviews(
                store_id,
                Some(page as i32),
                Some(limit as i32),
                Some("order".to_string()),
            )
            .await?;

        // Get rating distribution
        let rating_distribution = self
            .get_rating_distribution(store_id, Some("order".to_string()))
            .await?;

        // Calculate average rating
        let average_rating = if rating_distribution.total_ratings() > 0 {
            (rating_distribution.five_star * 5
                + rating_distribution.four_star * 4
                + rating_distribution.three_star * 3
                + rating_distribution.two_star * 2
                + rating_distribution.one_star * 1) as f64
                / rating_distribution.total_ratings() as f64
        } else {
            0.0
        };

        let has_more_reviews = (page * limit) < reviews_response.total_count;

        Ok(StoreReviewsSection {
            reviews: reviews_response.reviews,
            rating_distribution,
            total_reviews: reviews_response.total_count,
            average_rating,
            has_more_reviews,
        })
    }

    /// Get total count of categories for a store (products)
    async fn get_store_categories_count(&self, store_id: Uuid) -> Result<i64, AppError> {
        let count = sqlx::query_scalar!(
            r#"
            SELECT COUNT(DISTINCT uc.id) as count
            FROM user_categories uc
            INNER JOIN products p ON uc.id = p.category_id
            WHERE p.store_id = $1
            "#,
            store_id
        )
        .fetch_one(&self.db)
        .await?;

        Ok(count.unwrap_or(0))
    }

    /// Get total count of service categories for a store
    async fn get_store_service_categories_count(&self, store_id: Uuid) -> Result<i64, AppError> {
        let count = sqlx::query_scalar!(
            r#"
            SELECT COUNT(DISTINCT uc.id) as count
            FROM user_categories uc
            INNER JOIN services s ON uc.id = s.category_id
            WHERE s.store_id = $1
            "#,
            store_id
        )
        .fetch_one(&self.db)
        .await?;

        Ok(count.unwrap_or(0))
    }

    /// Get stores grouped by categories with counts
    pub async fn get_stores_by_categories(&self) -> Result<StoresByCategoriesResponse, AppError> {
        // Store counts through category_public_stores — an empty category
        // (zero eligible vendors under vendor_eligibility_rules) still gets a
        // row here (store_count = 0) and is still returned below. Owner
        // decision 2026-08-24: categories are never hidden as containers,
        // only the vendor listing inside is eligibility-filtered.
        let category_rows = sqlx::query!(
            r#"
            SELECT
                scm.id as category_id,
                scm.name as category_name,
                COUNT(DISTINCT cps.store_id) as store_count
            FROM store_category_mappings scm
            LEFT JOIN category_public_stores cps ON scm.id = cps.category_id
            GROUP BY scm.id, scm.name
            ORDER BY scm.name
            "#
        )
        .fetch_all(&self.db)
        .await?;

        let mut categories = Vec::new();
        let mut total_stores = 0i64;

        // Process each category — a category with zero eligible vendors is
        // still included, with an empty store list, so it stays visible
        // (e.g. to be shared to a prospective vendor).
        for category_row in category_rows {
            let store_count = category_row.store_count.unwrap_or(0);
            total_stores += store_count;

            let stores = self
                .get_stores_for_category(category_row.category_id)
                .await?;

            let category_response = StoreByCategoryResponse {
                category_id: category_row.category_id,
                category_name: category_row.category_name,
                store_count,
                stores,
            };

            categories.push(category_response);
        }

        let total_categories = categories.len() as i64;

        Ok(StoresByCategoriesResponse {
            categories,
            total_categories,
            total_stores,
        })
    }

    /// Helper function to fetch stores for a specific category
    async fn get_stores_for_category(&self, category_id: i32) -> Result<Vec<StoreDto>, AppError> {
        let store_rows = sqlx::query!(
            r#"
            SELECT 
                s.id,
                s.name,
                s.description,
                s.logo_image_id,
                s.banner_image_id,
                s.contact_email,
                s.store_type::text as store_type,
                s.location,
                s.address,
                s.latitude,
                s.longitude,
                s.status,
                s.master_store_id,
                s.store_hierarchy_type::text as store_hierarchy_type,
                s.cloned_profile_fields,
                s.suspension_reason,
                s.created_at,
                s.owner_id
            FROM stores s
            INNER JOIN category_public_stores cps ON s.id = cps.store_id
            WHERE cps.category_id = $1
            ORDER BY s.name
            "#,
            category_id
        )
        .fetch_all(&self.db)
        .await?;

        let delivery_url = &self.config.cloudflare.delivery_url;
        let mut stores = Vec::with_capacity(store_rows.len());

        for row in store_rows {
            let store_hierarchy_type = row
                .store_hierarchy_type
                .unwrap_or_else(|| "master".to_string());

            let logo_image_url = row
                .logo_image_id
                .as_ref()
                .map(|id| format!("{}/{}/public", delivery_url, id));

            let labels = self.get_store_labels(row.id).await?;
            let store_dto = StoreDto {
                id: row.id,
                name: row.name,
                description: Some(row.description),
                logo_image_url,
                contact_email: Some(row.contact_email),
                store_type: row.store_type.unwrap_or_default(),
                location: row.location,
                address: row.address,
                latitude: row.latitude,
                longitude: row.longitude,
                distance_km: None,
                status: row.status,
                master_store_id: row.master_store_id,
                store_hierarchy_type: store_hierarchy_type.clone(),
                cloned_profile_fields: row.cloned_profile_fields,
                suspension_reason: row.suspension_reason,
                is_clone: store_hierarchy_type == "clone",
                created_at: row.created_at,
                category_ids: None,
                category_names: None,
                labels,
            };
            stores.push(store_dto);
        }

        Ok(stores)
    }

    /// Get vendors (stores) by category ID with their services and reviews
    /// Uses Redis caching for performance
    pub async fn get_vendors_by_category(
        &self,
        category_id: i32,
        page: Option<i32>,
        limit: Option<i32>,
        review_limit: Option<i32>,
        redis_client: Option<&RedisClient>,
    ) -> Result<VendorByCategoryResponse, AppError> {
        let page = page.unwrap_or(1).max(1);
        let limit = limit.unwrap_or(20).min(50).max(1);
        let review_limit = review_limit.unwrap_or(10).min(20).max(1);
        let offset = (page - 1) * limit;

        // Cache key
        let cache_key = format!(
            "category:{}:vendors:page:{}:limit:{}:review_limit:{}",
            category_id, page, limit, review_limit
        );

        // Try to get from Redis cache first
        if let Some(redis) = redis_client {
            if let Ok(mut conn) = redis.get_connection() {
                if let Ok(cached_data) = conn.get::<_, String>(&cache_key) {
                    info!("Cache hit for category {} vendors", category_id);
                    let response: VendorByCategoryResponse = serde_json::from_str(&cached_data)
                        .map_err(|e| {
                            warn!("Failed to deserialize cached data: {}", e);
                            AppError::InternalServerError(format!(
                                "Cache deserialization error: {}",
                                e
                            ))
                        })?;
                    return Ok(response);
                }
            }
        }

        info!(
            "Cache miss - fetching vendors for category {} from database",
            category_id
        );

        // 1. Get category info
        let category_row = sqlx::query(
            r#"
            SELECT id, name, description, icon
            FROM store_category_mappings
            WHERE id = $1
            "#,
        )
        .bind(category_id)
        .fetch_optional(&self.db)
        .await?;

        let category_row = category_row.ok_or_else(|| {
            AppError::NotFoundError(format!("Category with id {} not found", category_id))
        })?;

        let category_id_db: i32 = category_row.get("id");
        let category_name: String = category_row.get("name");
        let category_description: Option<String> = category_row.get("description");
        let category_icon: Option<String> = category_row.get("icon");

        let category_info = CategoryInfo {
            id: category_id_db,
            name: category_name,
            description: category_description,
            icon: category_icon,
        };

        // 2. Get stores for this category (paginated)
        let store_rows = sqlx::query!(
            r#"
            SELECT 
                s.id,
                s.name,
                s.description,
                s.logo_image_id,
                s.banner_image_id,
                s.contact_email,
                s.store_type::text as store_type,
                s.location,
                s.address,
                s.latitude,
                s.longitude,
                s.status,
                s.master_store_id,
                s.store_hierarchy_type::text as store_hierarchy_type,
                s.cloned_profile_fields,
                s.suspension_reason,
                s.created_at,
                s.owner_id
            FROM stores s
            INNER JOIN category_public_stores cps ON s.id = cps.store_id
            WHERE cps.category_id = $1
            ORDER BY s.name
            LIMIT $2 OFFSET $3
            "#,
            category_id,
            limit as i64,
            offset as i64
        )
        .fetch_all(&self.db)
        .await?;

        // Get total count
        let total_count = sqlx::query_scalar!(
            r#"
            SELECT COUNT(DISTINCT s.id)
            FROM stores s
            INNER JOIN category_public_stores cps ON s.id = cps.store_id
            WHERE cps.category_id = $1
            "#,
            category_id
        )
        .fetch_one(&self.db)
        .await?
        .unwrap_or(0);

        if store_rows.is_empty() {
            let response = VendorByCategoryResponse {
                category: category_info,
                vendors: vec![],
                total_vendors: total_count,
                total_products: 0,
                total_services: 0,
                total_reviews: 0,
            };

            // Cache empty result (shorter TTL)
            if let Some(redis) = redis_client {
                if let Ok(mut conn) = redis.get_connection() {
                    let cache_ttl = 300; // 5 minutes for empty results
                    if let Ok(json) = serde_json::to_string(&response) {
                        let _: () = conn
                            .set_ex(&cache_key, json, cache_ttl)
                            .unwrap_or_else(|e| {
                                warn!("Failed to cache empty result: {}", e);
                            });
                    }
                }
            }

            return Ok(response);
        }

        let delivery_url = &self.config.cloudflare.delivery_url;
        let store_ids: Vec<Uuid> = store_rows.iter().map(|r| r.id).collect();

        // 3. Batch fetch services for all stores
        let services_rows = sqlx::query!(
            r#"
            SELECT 
                id,
                store_id,
                service_name,
                pricing_type,
                status
            FROM services
            WHERE store_id = ANY($1)
            ORDER BY store_id, service_name
            "#,
            &store_ids[..]
        )
        .fetch_all(&self.db)
        .await?;

        // Group services by store_id
        let mut services_map: HashMap<Uuid, Vec<ServiceBrief>> = HashMap::new();
        for row in services_rows {
            let service = ServiceBrief {
                id: row.id,
                service_name: row.service_name,
                description: None, // Description not fetched in this query
                pricing_type: row.pricing_type,
                status: row.status,
                images: Vec::new(), // Will be populated later with images
            };

            services_map
                .entry(row.store_id)
                .or_insert_with(Vec::new)
                .push(service);
        }

        // 3b. Batch fetch service images for all services
        let service_ids: Vec<i32> = services_map
            .values()
            .flat_map(|services| services.iter().map(|s| s.id))
            .collect();
        let cloudflare_service = CloudflareService::new(self.config.clone());
        let service_images_map = if !service_ids.is_empty() {
            let images = sqlx::query!(
                r#"
                SELECT service_id, image_id, image_order
                FROM service_images
                WHERE service_id = ANY($1)
                ORDER BY service_id, image_order
                "#,
                &service_ids[..]
            )
            .fetch_all(&self.db)
            .await?;

            let mut images_map: HashMap<i32, Vec<crate::models::service::ServiceImageBrief>> =
                HashMap::new();
            for image in images {
                let image_brief = crate::models::service::ServiceImageBrief {
                    url: cloudflare_service.get_image_url(&image.image_id),
                    filename: format!("service_image_{}.jpg", image.image_id),
                };

                images_map
                    .entry(image.service_id)
                    .or_insert_with(Vec::new)
                    .push(image_brief);
            }
            images_map
        } else {
            HashMap::new()
        };

        // Update services with images
        for (store_id, services) in services_map.iter_mut() {
            for service in services.iter_mut() {
                service.images = service_images_map
                    .get(&service.id)
                    .cloned()
                    .unwrap_or_default();
            }
        }

        // 3c. Batch fetch products for all stores
        let products_rows = sqlx::query!(
            r#"
            SELECT 
                p.id,
                p.store_id,
                p.product_name,
                p.price::TEXT as price_str,
                p.status,
                p.description,
                COALESCE(uc.name, 'Uncategorized') as category_name
            FROM products p
            LEFT JOIN user_categories uc ON p.category_id = uc.id
            WHERE p.store_id = ANY($1)
            ORDER BY p.store_id, p.product_name
            "#,
            &store_ids[..]
        )
        .fetch_all(&self.db)
        .await?;

        // Group products by store_id
        let mut products_map: HashMap<
            Uuid,
            Vec<crate::models::product::product_brief::ProductBrief>,
        > = HashMap::new();
        let product_ids: Vec<i32> = products_rows.iter().map(|r| r.id).collect();

        // Fetch product images
        let product_images_map = if !product_ids.is_empty() {
            let images = sqlx::query!(
                r#"
                SELECT product_id, image_id, display_order
                FROM product_images
                WHERE product_id = ANY($1)
                ORDER BY product_id, display_order
                "#,
                &product_ids[..]
            )
            .fetch_all(&self.db)
            .await?;

            let mut images_map: HashMap<i32, Vec<crate::models::product::ProductImageDetails>> =
                HashMap::new();
            for image in images {
                let image_details = crate::models::product::ProductImageDetails {
                    id: image.image_id.clone(),
                    url: cloudflare_service.get_image_url(&image.image_id),
                    filename: format!("product_image_{}.jpg", image.image_id),
                };

                images_map
                    .entry(image.product_id)
                    .or_insert_with(Vec::new)
                    .push(image_details);
            }
            images_map
        } else {
            HashMap::new()
        };

        // Build ProductBrief for each product
        for row in products_rows {
            let price = row
                .price_str
                .ok_or_else(|| AppError::InternalServerError("price is NULL".to_string()))?
                .parse::<f64>()
                .map_err(|e| {
                    AppError::InternalServerError(format!("Failed to parse price: {}", e))
                })?;

            let images = product_images_map.get(&row.id).cloned().unwrap_or_default();

            let product = crate::models::product::product_brief::ProductBrief {
                id: row.id,
                product_name: row.product_name,
                images,
                price,
                category_name: row
                    .category_name
                    .unwrap_or_else(|| "Uncategorized".to_string()),
                status: row.status,
                description: row.description,
            };

            products_map
                .entry(row.store_id)
                .or_insert_with(Vec::new)
                .push(product);
        }

        // 4. Batch fetch review aggregates for all stores
        let review_aggregates = sqlx::query!(
            r#"
            SELECT 
                store_id,
                COUNT(*) as review_count,
                AVG(rating) as avg_rating,
                COUNT(*) FILTER (WHERE rating = 5.0) as five_star,
                COUNT(*) FILTER (WHERE rating = 4.0 OR rating = 4.5) as four_star,
                COUNT(*) FILTER (WHERE rating = 3.0 OR rating = 3.5) as three_star,
                COUNT(*) FILTER (WHERE rating = 2.0 OR rating = 2.5) as two_star,
                COUNT(*) FILTER (WHERE rating = 1.0 OR rating = 1.5) as one_star
            FROM store_reviews
            WHERE store_id = ANY($1)
            GROUP BY store_id
            "#,
            &store_ids[..]
        )
        .fetch_all(&self.db)
        .await?;

        // Create maps for review aggregates
        let mut review_counts_map: HashMap<Uuid, i64> = HashMap::new();
        let mut avg_ratings_map: HashMap<Uuid, f64> = HashMap::new();
        let mut rating_distributions_map: HashMap<Uuid, RatingDistribution> = HashMap::new();

        for row in review_aggregates {
            let store_id = row.store_id;
            review_counts_map.insert(store_id, row.review_count.unwrap_or(0));
            avg_ratings_map.insert(store_id, row.avg_rating.unwrap_or(0.0) as f64);

            rating_distributions_map.insert(
                store_id,
                RatingDistribution {
                    five_star: row.five_star.unwrap_or(0),
                    four_star: row.four_star.unwrap_or(0),
                    three_star: row.three_star.unwrap_or(0),
                    two_star: row.two_star.unwrap_or(0),
                    one_star: row.one_star.unwrap_or(0),
                },
            );
        }

        // 5. Batch fetch review details (limited per store)
        // Use window function to get top N reviews per store
        let reviews_rows = sqlx::query!(
            r#"
            SELECT 
                sr.id,
                sr.user_id,
                sr.store_id,
                sr.rating,
                sr.review_text,
                sr.created_at,
                CONCAT(u.first_name, ' ', u.last_name) as user_name,
                u.profile_image_id
            FROM (
                SELECT 
                    *,
                    ROW_NUMBER() OVER (PARTITION BY store_id ORDER BY created_at DESC) as rn
                FROM store_reviews
                WHERE store_id = ANY($1)
            ) sr
            JOIN users u ON sr.user_id = u.id
            WHERE sr.rn <= $2
            ORDER BY sr.store_id, sr.created_at DESC
            "#,
            &store_ids[..],
            review_limit as i64
        )
        .fetch_all(&self.db)
        .await?;

        // Group reviews by store_id
        let mut reviews_map: HashMap<Uuid, Vec<StoreReviewBrief>> = HashMap::new();
        for row in reviews_rows {
            let user_profile_image_url = row
                .profile_image_id
                .as_ref()
                .map(|image_id| format!("{}/{}/public", delivery_url, image_id));

            let review = StoreReviewBrief {
                id: row.id,
                user_id: row.user_id,
                rating: row.rating as f64,
                review_text: row.review_text,
                user_name: row.user_name,
                user_profile_image_url,
                created_at: row.created_at.unwrap_or_else(|| chrono::Utc::now()),
            };

            reviews_map
                .entry(row.store_id)
                .or_insert_with(Vec::new)
                .push(review);
        }

        // 6. Batch fetch category assignments for all stores
        let category_assignments = sqlx::query!(
            r#"
            SELECT 
                sca.store_id,
                sca.category_id,
                scm.name as category_name
            FROM store_category_assignments sca
            INNER JOIN store_category_mappings scm ON sca.category_id = scm.id
            WHERE sca.store_id = ANY($1) AND sca.category_type = 'system'
            ORDER BY sca.store_id, scm.name
            "#,
            &store_ids[..]
        )
        .fetch_all(&self.db)
        .await?;

        // Group categories by store_id
        let mut categories_map: HashMap<Uuid, (Vec<i32>, Vec<String>)> = HashMap::new();
        for assignment in category_assignments {
            let store_id = assignment.store_id;
            let category_id = assignment.category_id.unwrap();
            let category_name = assignment.category_name;

            let entry = categories_map
                .entry(store_id)
                .or_insert_with(|| (Vec::new(), Vec::new()));
            entry.0.push(category_id);
            entry.1.push(category_name);
        }

        // 7. Build response
        let mut vendors = Vec::with_capacity(store_rows.len());
        for row in store_rows {
            let store_id = row.id;
            let store_hierarchy_type = row
                .store_hierarchy_type
                .unwrap_or_else(|| "master".to_string());

            let logo_image_url = row
                .logo_image_id
                .as_ref()
                .map(|id| format!("{}/{}/public", delivery_url, id));

            // Get categories for this store
            let (category_ids, category_names) = categories_map
                .remove(&store_id)
                .map(|(ids, names)| (Some(ids), Some(names)))
                .unwrap_or((None, None));

            let labels = self.get_store_labels(row.id).await?;
            let store_dto = StoreDto {
                id: row.id,
                name: row.name,
                description: Some(row.description),
                logo_image_url,
                contact_email: Some(row.contact_email),
                store_type: row.store_type.unwrap_or_default(),
                location: row.location,
                address: row.address,
                latitude: row.latitude,
                longitude: row.longitude,
                distance_km: None,
                status: row.status,
                master_store_id: row.master_store_id,
                store_hierarchy_type: store_hierarchy_type.clone(),
                cloned_profile_fields: row.cloned_profile_fields,
                suspension_reason: row.suspension_reason,
                is_clone: store_hierarchy_type == "clone",
                created_at: row.created_at,
                category_ids,
                category_names,
                labels,
            };

            let services = services_map.remove(&store_id).unwrap_or_default();
            let reviews_list = reviews_map.remove(&store_id).unwrap_or_default();
            let review_count = review_counts_map.get(&store_id).copied().unwrap_or(0);
            let avg_rating = avg_ratings_map.get(&store_id).copied().unwrap_or(0.0);
            let rating_distribution =
                rating_distributions_map
                    .remove(&store_id)
                    .unwrap_or_else(|| RatingDistribution {
                        five_star: 0,
                        four_star: 0,
                        three_star: 0,
                        two_star: 0,
                        one_star: 0,
                    });

            let reviews_info = VendorReviewsInfo {
                reviews: reviews_list,
                total_count: review_count,
                average_rating: avg_rating,
                rating_distribution,
            };

            let products = products_map.remove(&store_id).unwrap_or_default();

            vendors.push(VendorInfo {
                store: store_dto,
                services,
                products,
                reviews: reviews_info,
            });
        }

        // Calculate totals
        let total_products: i64 = vendors.iter().map(|v| v.products.len() as i64).sum();
        let total_services: i64 = vendors.iter().map(|v| v.services.len() as i64).sum();
        let total_reviews: i64 = vendors.iter().map(|v| v.reviews.total_count).sum();

        let response = VendorByCategoryResponse {
            category: category_info,
            vendors,
            total_vendors: total_count,
            total_products,
            total_services,
            total_reviews,
        };

        // Cache the result in Redis (15 minutes TTL)
        if let Some(redis) = redis_client {
            if let Ok(mut conn) = redis.get_connection() {
                let cache_ttl = 900; // 15 minutes
                match serde_json::to_string(&response) {
                    Ok(json) => {
                        let _: () = conn
                            .set_ex(&cache_key, json, cache_ttl)
                            .unwrap_or_else(|e| {
                                warn!("Failed to cache vendors by category result: {}", e);
                            });
                        info!(
                            "Cached vendors by category result for category {}",
                            category_id
                        );
                    }
                    Err(e) => {
                        warn!("Failed to serialize vendors by category response: {}", e);
                    }
                }
            }
        }

        Ok(response)
    }

    /// Get all products section with pagination, search, and smart sorting
    /// Products with extras or complimentary items are prioritized
    async fn get_all_products_section_with_search(
        &self,
        store_id: Uuid,
        page: i64,
        limit: i64,
        search_term: Option<&str>,
    ) -> Result<AllProductsSection, AppError> {
        let offset = (page - 1) * limit;

        // Build search pattern
        let search_pattern = search_term.map(|term| format!("%{}%", term));

        // Query with smart sorting: products with extras/complimentary first
        let products = if let Some(pattern) = &search_pattern {
            sqlx::query_as!(
                ProductWithCategory,
                r#"
                SELECT
                    p.id, p.store_id as "store_id: OtherUuid", p.product_name, p.price as "price!",
                    p.category_id, p.status, p.quantity, p.description, p.created_at, p.updated_at,
                    uc.name as category_name,
                    COALESCE(st.name, 'Unknown Store') AS "store_name!: String",
                    st.logo_image_id AS store_logo_image_id
                FROM products p
                JOIN user_categories uc ON p.category_id = uc.id
                LEFT JOIN stores st ON p.store_id = st.id
                WHERE p.store_id = $1 
                  AND (p.product_name ILIKE $4 OR p.description ILIKE $4)
                ORDER BY 
                    CASE 
                        WHEN EXISTS (SELECT 1 FROM product_extras_groups WHERE product_id = p.id) 
                          OR EXISTS (SELECT 1 FROM product_complimentary_groups WHERE product_id = p.id)
                        THEN 0 
                        ELSE 1 
                    END,
                    p.created_at DESC
                LIMIT $2 OFFSET $3
                "#,
                store_id as OtherUuid,
                limit,
                offset,
                pattern
            )
            .fetch_all(&self.db)
            .await?
        } else {
            sqlx::query_as!(
                ProductWithCategory,
                r#"
                SELECT
                    p.id, p.store_id as "store_id: OtherUuid", p.product_name, p.price as "price!",
                    p.category_id, p.status, p.quantity, p.description, p.created_at, p.updated_at,
                    uc.name as category_name,
                    COALESCE(st.name, 'Unknown Store') AS "store_name!: String",
                    st.logo_image_id AS store_logo_image_id
                FROM products p
                JOIN user_categories uc ON p.category_id = uc.id
                LEFT JOIN stores st ON p.store_id = st.id
                WHERE p.store_id = $1
                ORDER BY 
                    CASE 
                        WHEN EXISTS (SELECT 1 FROM product_extras_groups WHERE product_id = p.id) 
                          OR EXISTS (SELECT 1 FROM product_complimentary_groups WHERE product_id = p.id)
                        THEN 0 
                        ELSE 1 
                    END,
                    p.created_at DESC
                LIMIT $2 OFFSET $3
                "#,
                store_id as OtherUuid,
                limit,
                offset
            )
            .fetch_all(&self.db)
            .await?
        };

        // Count total (with search filter)
        let total = if let Some(pattern) = &search_pattern {
            sqlx::query_scalar!(
                "SELECT COUNT(*) FROM products WHERE store_id = $1 AND (product_name ILIKE $2 OR description ILIKE $2)",
                store_id as OtherUuid,
                pattern
            )
            .fetch_one(&self.db)
            .await?
            .unwrap_or(0)
        } else {
            sqlx::query_scalar!(
                "SELECT COUNT(*) FROM products WHERE store_id = $1",
                store_id as OtherUuid
            )
            .fetch_one(&self.db)
            .await?
            .unwrap_or(0)
        };

        // Convert to ProductWithImagesResponse
        let config = crate::config::Config::from_env();
        let cloudflare_service = CloudflareService::new(config);

        let product_ids: Vec<i32> = products.iter().map(|p| p.id).collect();
        let mut images_map: HashMap<i32, Vec<ProductImageDetails>> = HashMap::new();

        if !product_ids.is_empty() {
            let mut stream = sqlx::query!(
                r#"
                SELECT 
                    product_id,
                    json_agg(
                        json_build_object(
                            'image_id', image_id,
                            'display_order', display_order
                        ) ORDER BY display_order
                    ) as images
                FROM product_images
                WHERE product_id = ANY($1)
                GROUP BY product_id
                "#,
                &product_ids
            )
            .fetch(&self.db);

            while let Some(row) = stream.next().await {
                let row = row?;
                log::info!("Fetching images for product_id: {}", row.product_id);
                let images: Vec<serde_json::Value> = match row.images {
                    Some(serde_json::Value::Array(arr)) => {
                        log::info!(
                            "Found {} images in array for product {}",
                            arr.len(),
                            row.product_id
                        );
                        arr
                    }
                    Some(other) => {
                        log::warn!(
                            "Expected array but got: {:?} for product {}",
                            other,
                            row.product_id
                        );
                        Vec::new()
                    }
                    None => {
                        log::warn!("No images field for product {}", row.product_id);
                        Vec::new()
                    }
                };
                let image_details: Vec<ProductImageDetails> = images
                    .into_iter()
                    .filter_map(|img| {
                        log::info!("Processing image JSON: {:?}", img);
                        let image_id = match img.get("image_id") {
                            Some(serde_json::Value::String(s)) => s.clone(),
                            Some(other) => {
                                log::warn!("image_id is not a string: {:?}", other);
                                return None;
                            }
                            None => {
                                log::warn!("image_id field missing in: {:?}", img);
                                return None;
                            }
                        };
                        let image_url = cloudflare_service.get_image_url(&image_id);
                        log::info!("Successfully parsed image_id: {}", image_id);
                        Some(ProductImageDetails {
                            id: image_id.clone(),
                            url: image_url,
                            filename: format!("product_image_{}.jpg", image_id),
                        })
                    })
                    .collect();
                log::info!(
                    "Total images parsed for product {}: {}",
                    row.product_id,
                    image_details.len()
                );
                images_map.insert(row.product_id, image_details);
            }
        }

        let groups_map = ProductService::fetch_product_groups(&self.db, &product_ids).await?;

        let product_responses = products
            .into_iter()
            .map(|p| {
                let (complimentary_groups, extras_groups) = groups_map
                    .get(&p.id)
                    .cloned()
                    .unwrap_or_else(|| (Vec::new(), Vec::new()));
                let images = images_map.get(&p.id).cloned().unwrap_or_default();
                let store_logo_url = p.store_logo_image_id.as_ref()
                    .map(|id| cloudflare_service.get_image_url(id));
                ProductWithImagesResponse {
                    product: ProductResponse {
                        id: p.id,
                        store_id: p.store_id,
                        store_name: p.store_name,
                        store_logo_url,
                        product_name: p.product_name,
                        price: p.price,
                        category_id: p.category_id,
                        category_name: p.category_name,
                        status: p.status,
                        quantity: p.quantity,
                        description: p.description,
                        complimentary_groups,
                        extras_groups,
                        created_at: p.created_at,
                        updated_at: p.updated_at,
                    },
                    images,
                }
            })
            .collect();

        Ok(AllProductsSection {
            products: product_responses,
            total_products: total,
            has_more_products: (page * limit) < total,
        })
    }

    /// Get all services section with pagination and search
    async fn get_all_services_section_with_search(
        &self,
        store_id: Uuid,
        page: i64,
        limit: i64,
        search_term: Option<&str>,
    ) -> Result<AllServicesSection, AppError> {
        // For now, use existing service fetching logic
        // TODO: Add search support to ServiceService
        let services_response = ServiceService::get_store_services(
            &self.db,
            store_id as OtherUuid,
            page,
            limit,
            None,
            &self.config,
        )
        .await?;

        Ok(AllServicesSection {
            services: services_response.services,
            total_services: services_response.total,
            has_more_services: (page * limit) < services_response.total,
        })
    }

    /// Get categories with products, search support, and smart sorting
    async fn get_store_categories_with_products_and_search(
        &self,
        store_id: Uuid,
        page: i64,
        limit: i64,
        products_page: i64,
        products_limit: i64,
        search_term: Option<&str>,
    ) -> Result<Vec<CategoryWithProductsResponse>, AppError> {
        // Reuse existing logic for now
        self.get_store_categories_with_products(
            store_id,
            page,
            limit,
            products_page,
            products_limit,
        )
        .await
    }

    /// Get categories with services and search support
    async fn get_store_categories_with_services_and_search(
        &self,
        store_id: Uuid,
        page: i64,
        limit: i64,
        services_page: i64,
        services_limit: i64,
        search_term: Option<&str>,
    ) -> Result<Vec<CategoryWithServicesResponse>, AppError> {
        // Reuse existing logic for now
        self.get_store_categories_with_services(
            store_id,
            page,
            limit,
            services_page,
            services_limit,
        )
        .await
    }

    /// Get store labels as strings
    async fn get_store_labels(&self, store_id: Uuid) -> Result<Option<Vec<String>>, AppError> {
        let labels = sqlx::query_scalar!(
            r#"
            SELECT l.label_text
            FROM store_labels sl
            JOIN labels l ON sl.label_id = l.id
            WHERE sl.store_id = $1 AND sl.is_active = true
            ORDER BY l.label_text
            "#,
            store_id
        )
        .fetch_all(&self.db)
        .await?;

        if labels.is_empty() {
            Ok(None)
        } else {
            Ok(Some(labels))
        }
    }

    /// Calculate distance between two points using Haversine formula
    fn calculate_distance_km(lat1: f64, lng1: f64, lat2: f64, lng2: f64) -> f64 {
        const EARTH_RADIUS_KM: f64 = 6371.0;

        let lat1_rad = lat1.to_radians();
        let lat2_rad = lat2.to_radians();
        let delta_lat = (lat2 - lat1).to_radians();
        let delta_lng = (lng2 - lng1).to_radians();

        let a = (delta_lat / 2.0).sin().powi(2)
            + lat1_rad.cos() * lat2_rad.cos() * (delta_lng / 2.0).sin().powi(2);
        let c = 2.0 * a.sqrt().atan2((1.0 - a).sqrt());

        EARTH_RADIUS_KM * c
    }

    /// Get paginated products for a category (for discovery screen products tab)
    pub async fn get_category_products(
        &self,
        category_id: i32,
        query: crate::models::keyword::keyword::ProductsQuery,
    ) -> Result<crate::models::store::store::CategoryProductsResponse, AppError> {
        let page = query.page.unwrap_or(1).max(1);
        let limit = query.limit.unwrap_or(20).min(50).max(1);
        let offset = (page - 1) * limit;

        // Get total count. Joins category_public_stores (not raw
        // store_category_assignments/stores) so a product never outlives its
        // own store's eligibility — the same drift bug vendor_eligibility_rules
        // was created to kill for keyword/category *store* listings applies
        // identically to products, and this method was the one place that
        // never got switched over (see the sibling category-store queries
        // elsewhere in this file, all of which already join
        // category_public_stores).
        let total_count = sqlx::query_scalar::<_, i64>(
            r#"
            SELECT COUNT(DISTINCT p.id)
            FROM products p
            INNER JOIN category_public_stores cps ON p.store_id = cps.store_id
            WHERE cps.category_id = $1
                AND p.status = 'active'
            "#
        )
        .bind(category_id)
        .fetch_one(&self.db)
        .await?;

        // Build query with filters
        let mut query_builder = sqlx::QueryBuilder::new(
            r#"
            SELECT
                p.id,
                p.product_name,
                p.description,
                p.price,
                p.store_id,
                s.name as store_name,
                s.logo_image_id as store_logo_image_id,
                s.latitude as store_latitude,
                s.longitude as store_longitude,
                COALESCE(AVG(sr.rating), 0) as rating
            FROM products p
            INNER JOIN category_public_stores cps ON p.store_id = cps.store_id
            INNER JOIN stores s ON s.id = p.store_id
            LEFT JOIN store_reviews sr ON s.id = sr.store_id
            WHERE cps.category_id = "#,
        );
        query_builder.push_bind(category_id);
        query_builder.push(" AND p.status = 'active'");
        
        // Add rating filter
        if let Some(ref rating_filter) = query.rating {
            if rating_filter == "top_rated_only" {
                query_builder.push(" GROUP BY p.id, p.product_name, p.description, p.price, p.store_id, s.name, s.logo_image_id, s.latitude, s.longitude HAVING AVG(sr.rating) >= 4.0");
            } else {
                query_builder.push(" GROUP BY p.id, p.product_name, p.description, p.price, p.store_id, s.name, s.logo_image_id, s.latitude, s.longitude");
            }
        } else {
            query_builder.push(" GROUP BY p.id, p.product_name, p.description, p.price, p.store_id, s.name, s.logo_image_id, s.latitude, s.longitude");
        }

        // Add sorting
        if let Some(ref sort) = query.product_sort {
            match sort.as_str() {
                "price_asc" => query_builder.push(" ORDER BY p.price ASC NULLS LAST"),
                "price_desc" => query_builder.push(" ORDER BY p.price DESC NULLS LAST"),
                _ => query_builder.push(" ORDER BY p.product_name ASC"),
            };
        } else if let Some(ref rating_filter) = query.rating {
            if rating_filter == "top_rated_first" {
                query_builder.push(" ORDER BY rating DESC, p.product_name ASC");
            } else {
                query_builder.push(" ORDER BY p.product_name ASC");
            }
        } else {
            query_builder.push(" ORDER BY p.product_name ASC");
        }

        query_builder.push(" LIMIT ");
        query_builder.push_bind(limit as i64);
        query_builder.push(" OFFSET ");
        query_builder.push_bind(offset as i64);

        let rows = query_builder.build().fetch_all(&self.db).await?;

        let delivery_url = &self.config.cloudflare.delivery_url;

        let mut products = Vec::new();
        for row in rows {
            let product_id: i32 = row.get("id");
            let store_id: Uuid = row.get("store_id");
            let store_logo_image_id: Option<String> = row.get("store_logo_image_id");
            let store_latitude: Option<f64> = row.get("store_latitude");
            let store_longitude: Option<f64> = row.get("store_longitude");

            // Calculate distance if user coordinates provided
            let distance_km = if let (Some(lat), Some(lng), Some(store_lat), Some(store_lng)) =
                (query.latitude, query.longitude, store_latitude, store_longitude)
            {
                Some(Self::calculate_distance_km(lat, lng, store_lat, store_lng))
            } else {
                None
            };

            // Get product images
            let image_rows = sqlx::query!(
                "SELECT image_id FROM product_images WHERE product_id = $1 ORDER BY display_order",
                product_id
            )
            .fetch_all(&self.db)
            .await?;

            let image_urls: Vec<String> = image_rows
                .iter()
                .map(|r| format!("{}/{}/public", delivery_url, r.image_id))
                .collect();

            let images: Vec<crate::models::product::ProductImageDetails> = image_rows
                .iter()
                .map(|r| crate::models::product::ProductImageDetails {
                    id: r.image_id.clone(),
                    url: format!("{}/{}/public", delivery_url, r.image_id),
                    filename: r.image_id.clone(),
                })
                .collect();

            products.push(crate::models::product::ProductBrief {
                id: product_id,
                product_name: row.get("product_name"),
                images,
                price: row.try_get::<Option<f64>, _>("price").ok().flatten().unwrap_or(0.0),
                category_name: "".to_string(), // Not fetched in this query
                status: "active".to_string(),
                description: row.get("description"),
            });
        }

        let last_page = ((total_count as f64) / (limit as f64)).ceil() as i32;

        Ok(crate::models::store::store::CategoryProductsResponse {
            products,
            meta: crate::models::store::store::PaginationMeta {
                current_page: page,
                last_page,
                total: total_count,
                per_page: limit,
            },
        })
    }

    /// Get paginated services for a category (for discovery screen services tab)
    pub async fn get_category_services(
        &self,
        category_id: i32,
        query: crate::models::keyword::keyword::ServicesQuery,
    ) -> Result<crate::models::store::store::CategoryServicesResponse, AppError> {
        let page = query.page.unwrap_or(1).max(1);
        let limit = query.limit.unwrap_or(20).min(50).max(1);
        let offset = (page - 1) * limit;

        // Get total count
        let total_count = sqlx::query_scalar::<_, i64>(
            r#"
            SELECT COUNT(DISTINCT serv.id)
            FROM services serv
            INNER JOIN stores s ON serv.store_id = s.id
            INNER JOIN store_category_assignments sca ON s.id = sca.store_id
            WHERE sca.category_id = $1
                AND sca.category_type = 'system'
                AND serv.status = 'active'
                AND s.status = 'active'
                AND s.is_hidden = false
            "#
        )
        .bind(category_id)
        .fetch_one(&self.db)
        .await?;

        // Build query with filters
        let mut query_builder = sqlx::QueryBuilder::new(
            r#"
            SELECT 
                serv.id,
                serv.service_name,
                serv.description,
                serv.pricing_type,
                serv.status,
                serv.store_id,
                s.name as store_name,
                s.logo_image_id as store_logo_image_id,
                s.latitude as store_latitude,
                s.longitude as store_longitude,
                s.updated_at as store_updated_at,
                COALESCE(AVG(sr.rating), 0) as rating
            FROM services serv
            INNER JOIN stores s ON serv.store_id = s.id
            INNER JOIN store_category_assignments sca ON s.id = sca.store_id
            LEFT JOIN store_reviews sr ON s.id = sr.store_id
            WHERE sca.category_id = "#,
        );
        query_builder.push_bind(category_id);
        query_builder.push(" AND sca.category_type = 'system' AND serv.status = 'active' AND s.status = 'active' AND s.is_hidden = false");

        // Add rating filter
        if let Some(ref rating_filter) = query.rating {
            if rating_filter == "top_rated_only" {
                query_builder.push(" GROUP BY serv.id, serv.service_name, serv.description, serv.pricing_type, serv.status, serv.store_id, s.name, s.logo_image_id, s.latitude, s.longitude, s.updated_at HAVING AVG(sr.rating) >= 4.0");
            } else {
                query_builder.push(" GROUP BY serv.id, serv.service_name, serv.description, serv.pricing_type, serv.status, serv.store_id, s.name, s.logo_image_id, s.latitude, s.longitude, s.updated_at");
            }
        } else {
            query_builder.push(" GROUP BY serv.id, serv.service_name, serv.description, serv.pricing_type, serv.status, serv.store_id, s.name, s.logo_image_id, s.latitude, s.longitude, s.updated_at");
        }

        // Add activity filter
        if let Some(ref activity) = query.activity {
            if activity == "online" {
                query_builder.push(" AND s.updated_at >= NOW() - INTERVAL '5 minutes'");
            } else if activity == "online_recently" {
                query_builder.push(" AND s.updated_at >= NOW() - INTERVAL '24 hours'");
            }
        }

        // Add sorting
        if let Some(ref rating_filter) = query.rating {
            if rating_filter == "top_rated_first" {
                query_builder.push(" ORDER BY rating DESC, serv.service_name ASC");
            } else {
                query_builder.push(" ORDER BY serv.service_name ASC");
            }
        } else {
            query_builder.push(" ORDER BY serv.service_name ASC");
        }

        query_builder.push(" LIMIT ");
        query_builder.push_bind(limit as i64);
        query_builder.push(" OFFSET ");
        query_builder.push_bind(offset as i64);

        let rows = query_builder.build().fetch_all(&self.db).await?;

        let delivery_url = &self.config.cloudflare.delivery_url;

        let mut services = Vec::new();
        for row in rows {
            let service_id: i32 = row.get("id");

            // Get service images
            let image_rows = sqlx::query(
                "SELECT image_id FROM service_images WHERE service_id = $1 ORDER BY display_order"
            )
            .bind(service_id)
            .fetch_all(&self.db)
            .await?;

            let images: Vec<crate::models::service::ServiceImageBrief> = image_rows
                .iter()
                .map(|r| {
                    let image_id: String = r.get("image_id");
                    crate::models::service::ServiceImageBrief {
                        url: format!("{}/{}/public", delivery_url, image_id),
                        filename: image_id,
                    }
                })
                .collect();

            services.push(ServiceBrief {
                id: service_id,
                service_name: row.get("service_name"),
                description: row.get("description"),
                pricing_type: row.get("pricing_type"),
                status: row.get("status"),
                images,
            });
        }

        let last_page = ((total_count as f64) / (limit as f64)).ceil() as i32;

        Ok(crate::models::store::store::CategoryServicesResponse {
            services,
            meta: crate::models::store::store::PaginationMeta {
                current_page: page,
                last_page,
                total: total_count,
                per_page: limit,
            },
        })
    }

    /// Get paginated reviews for a category (for discovery screen reviews tab)
    pub async fn get_category_reviews(
        &self,
        category_id: i32,
        query: crate::models::keyword::keyword::ReviewsQuery,
    ) -> Result<crate::models::store::store::CategoryReviewsResponse, AppError> {
        let page = query.page.unwrap_or(1).max(1);
        let limit = query.limit.unwrap_or(20).min(50).max(1);
        let offset = (page - 1) * limit;

        // Get total count
        let total_count = sqlx::query_scalar::<_, i64>(
            r#"
            SELECT COUNT(DISTINCT sr.id)
            FROM store_reviews sr
            INNER JOIN stores s ON sr.store_id = s.id
            INNER JOIN store_category_assignments sca ON s.id = sca.store_id
            WHERE sca.category_id = $1
                AND sca.category_type = 'system'
                AND s.status = 'active'
                AND s.is_hidden = false
            "#
        )
        .bind(category_id)
        .fetch_one(&self.db)
        .await?;

        // Get reviews
        let rows = sqlx::query(
            r#"
            SELECT 
                sr.id,
                sr.user_id,
                sr.rating,
                sr.review_text,
                sr.created_at,
                COALESCE(u.first_name || ' ' || u.last_name, u.first_name, u.last_name, 'Anonymous') as user_name,
                u.profile_image_id as user_profile_image_id
            FROM store_reviews sr
            INNER JOIN stores s ON sr.store_id = s.id
            INNER JOIN store_category_assignments sca ON s.id = sca.store_id
            LEFT JOIN users u ON sr.user_id = u.id
            WHERE sca.category_id = $1
                AND sca.category_type = 'system'
                AND s.status = 'active'
                AND s.is_hidden = false
            ORDER BY sr.created_at DESC
            LIMIT $2 OFFSET $3
            "#
        )
        .bind(category_id)
        .bind(limit as i64)
        .bind(offset as i64)
        .fetch_all(&self.db)
        .await?;

        let delivery_url = &self.config.cloudflare.delivery_url;

        let reviews: Vec<StoreReviewBrief> = rows
            .iter()
            .map(|row| {
                let profile_image_id: Option<String> = row.get("user_profile_image_id");
                let user_profile_image_url = profile_image_id
                    .map(|id| format!("{}/{}/public", delivery_url, id));

                StoreReviewBrief {
                    id: row.get("id"),
                    user_id: row.get("user_id"),
                    rating: row.get("rating"),
                    review_text: row.get("review_text"),
                    user_name: Some(row.get("user_name")),
                    user_profile_image_url,
                    created_at: row.get("created_at"),
                }
            })
            .collect();

        let last_page = ((total_count as f64) / (limit as f64)).ceil() as i32;

        Ok(crate::models::store::store::CategoryReviewsResponse {
            reviews,
            meta: crate::models::store::store::PaginationMeta {
                current_page: page,
                last_page,
                total: total_count,
                per_page: limit,
            },
        })
    }
}
