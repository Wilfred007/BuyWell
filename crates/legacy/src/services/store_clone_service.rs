use crate::{
    config::Config,
    errors::AppError,
    models::store::store::{
        Store, StoreCloneRequest, StoreCloneResponse, StoreDto, StoreHierarchyResponse,
    },
};
use serde_json;
use sqlx::{Pool, Postgres};
use uuid::Uuid;

pub struct StoreCloneService {
    db: Pool<Postgres>,
    config: Config,
}

impl StoreCloneService {
    pub fn new(db: Pool<Postgres>, config: Config) -> Self {
        Self { db, config }
    }

    pub async fn clone_store(
        &self,
        user_id: Uuid,
        master_store_id: Uuid,
        request: StoreCloneRequest,
    ) -> Result<StoreCloneResponse, AppError> {
        // Verify user owns the master store
        let owns_store = self.user_owns_store(user_id, master_store_id).await?;
        if !owns_store {
            return Err(AppError::AuthorizationError(
                "You can only clone stores you own".to_string(),
            ));
        }

        // Get the master store
        let master_store = sqlx::query_as::<_, Store>(
            "SELECT id, owner_id, name, description, logo_url, banner_url, contact_email, store_type, settings, status, created_at, updated_at, logo_image_id, banner_image_id, location, address, latitude, longitude, master_store_id, store_hierarchy_type, cloned_profile_fields, suspension_reason, needs_typesense_sync, last_synced_at, is_hidden FROM stores WHERE id = $1 AND status = 'active' AND store_hierarchy_type = 'master'"
        )
        .bind(master_store_id)
        .fetch_optional(&self.db)
        .await?
        .ok_or_else(|| AppError::NotFoundError("Master store not found or is not a master store".to_string()))?;

        // Validate clone request
        if let Some(name) = &request.name {
            if name.trim().is_empty() {
                return Err(AppError::ValidationError(
                    "Store name cannot be empty".to_string(),
                ));
            }
        }

        // Start transaction
        let mut tx = self.db.begin().await?;

        // Prepare cloned profile fields tracking
        let mut cloned_fields = Vec::new();
        let mut cloned_profile_data = serde_json::Map::new();

        // Use provided values or inherit from master store
        let clone_name = if let Some(name) = &request.name {
            cloned_fields.push("name".to_string());
            cloned_profile_data.insert("name".to_string(), serde_json::Value::String(name.clone()));
            name.clone()
        } else {
            format!("{} - Branch", master_store.name)
        };

        let clone_description = if let Some(description) = &request.description {
            cloned_fields.push("description".to_string());
            cloned_profile_data.insert(
                "description".to_string(),
                serde_json::Value::String(description.clone()),
            );
            Some(description.clone())
        } else {
            master_store.description.clone()
        };

        let clone_address = if let Some(address) = &request.address {
            cloned_fields.push("address".to_string());
            cloned_profile_data.insert(
                "address".to_string(),
                serde_json::Value::String(address.clone()),
            );
            Some(address.clone())
        } else {
            master_store.address.clone()
        };

        let clone_latitude = if let Some(latitude) = request.latitude {
            cloned_fields.push("latitude".to_string());
            cloned_profile_data.insert(
                "latitude".to_string(),
                serde_json::Value::Number(serde_json::Number::from_f64(latitude).unwrap()),
            );
            Some(latitude)
        } else {
            master_store.latitude
        };

        let clone_longitude = if let Some(longitude) = request.longitude {
            cloned_fields.push("longitude".to_string());
            cloned_profile_data.insert(
                "longitude".to_string(),
                serde_json::Value::Number(serde_json::Number::from_f64(longitude).unwrap()),
            );
            Some(longitude)
        } else {
            master_store.longitude
        };

        // Create cloned profile fields JSON
        let cloned_profile_fields = if !cloned_profile_data.is_empty() {
            Some(serde_json::Value::Object(cloned_profile_data))
        } else {
            None
        };

        // Create the clone store
        let clone_store = sqlx::query_as::<_, Store>(
            r#"
            INSERT INTO stores (
                owner_id, name, description, logo_url, banner_url,
                logo_image_id, banner_image_id, contact_email, store_type,
                location, address, latitude, longitude, settings,
                master_store_id, store_hierarchy_type, cloned_profile_fields
            ) VALUES (
                $1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, 'clone', $16
            )
            RETURNING *
            "#,
        )
        .bind(master_store.owner_id)
        .bind(&clone_name)
        .bind(&clone_description)
        .bind(&master_store.logo_url)
        .bind(&master_store.banner_url)
        .bind(&master_store.logo_image_id)
        .bind(&master_store.banner_image_id)
        .bind(&master_store.contact_email)
        .bind(master_store.store_type)
        .bind(&master_store.location)
        .bind(&clone_address)
        .bind(clone_latitude)
        .bind(clone_longitude)
        .bind(&master_store.settings)
        .bind(master_store_id)
        .bind(cloned_profile_fields)
        .fetch_one(&mut *tx)
        .await
        .map_err(|e| {
            log::error!("Failed to create clone store: {}", e);
            AppError::DatabaseError("Failed to create clone store".to_string())
        })?;

        // Commit transaction
        tx.commit().await?;

        log::info!(
            "Store cloned successfully: master_id={}, clone_id={}, user_id={}",
            master_store_id,
            clone_store.id,
            user_id
        );

        // Return response with both stores
        Ok(StoreCloneResponse {
            clone_store: StoreDto::from(clone_store),
            master_store: StoreDto::from(master_store),
            cloned_fields,
        })
    }

    /// Get store hierarchy (master store with all its clones)
    pub async fn get_store_hierarchy(
        &self,
        master_store_id: Uuid,
    ) -> Result<StoreHierarchyResponse, AppError> {
        // Get master store
        let master_store = sqlx::query_as::<_, Store>(
            "SELECT id, owner_id, name, description, logo_url, banner_url, contact_email, store_type, settings, status, created_at, updated_at, logo_image_id, banner_image_id, location, address, latitude, longitude, master_store_id, store_hierarchy_type, cloned_profile_fields, suspension_reason, needs_typesense_sync, last_synced_at, is_hidden FROM stores WHERE id = $1 AND status = 'active' AND store_hierarchy_type = 'master'"
        )
        .bind(master_store_id)
        .fetch_optional(&self.db)
        .await?
        .ok_or_else(|| AppError::NotFoundError("Master store not found".to_string()))?;

        // Get all clone stores
        let clone_stores = sqlx::query_as::<_, Store>(
            "SELECT id, owner_id, name, description, logo_url, banner_url, contact_email, store_type, settings, status, created_at, updated_at, logo_image_id, banner_image_id, location, address, latitude, longitude, master_store_id, store_hierarchy_type, cloned_profile_fields, suspension_reason, needs_typesense_sync, last_synced_at, is_hidden FROM stores WHERE master_store_id = $1 AND status = 'active' AND store_hierarchy_type = 'clone' ORDER BY created_at DESC"
        )
        .bind(master_store_id)
        .fetch_all(&self.db)
        .await?;

        let total_clones = clone_stores.len() as i64;
        let clone_dtos: Vec<StoreDto> = clone_stores.into_iter().map(StoreDto::from).collect();

        Ok(StoreHierarchyResponse {
            master_store: StoreDto::from(master_store),
            clone_stores: clone_dtos,
            total_clones,
        })
    }

    /// Get all clone stores for a user
    pub async fn get_user_clone_stores(&self, user_id: Uuid) -> Result<Vec<StoreDto>, AppError> {
        let clone_stores = sqlx::query_as::<_, Store>(
            "SELECT id, owner_id, name, description, logo_url, banner_url, contact_email, store_type, settings, status, created_at, updated_at, logo_image_id, banner_image_id, location, address, latitude, longitude, master_store_id, store_hierarchy_type, cloned_profile_fields, suspension_reason, needs_typesense_sync, last_synced_at, is_hidden FROM stores WHERE owner_id = $1 AND status = 'active' AND store_hierarchy_type = 'clone' ORDER BY created_at DESC"
        )
        .bind(user_id)
        .fetch_all(&self.db)
        .await?;

        Ok(clone_stores.into_iter().map(StoreDto::from).collect())
    }

    /// Get all master stores for a user (stores that can be cloned)
    pub async fn get_user_master_stores(&self, user_id: Uuid) -> Result<Vec<StoreDto>, AppError> {
        let master_stores = sqlx::query_as::<_, Store>(
            "SELECT id, owner_id, name, description, logo_url, banner_url, contact_email, store_type, settings, status, created_at, updated_at, logo_image_id, banner_image_id, location, address, latitude, longitude, master_store_id, store_hierarchy_type, cloned_profile_fields, suspension_reason, needs_typesense_sync, last_synced_at, is_hidden FROM stores WHERE owner_id = $1 AND status = 'active' AND store_hierarchy_type = 'master' ORDER BY created_at DESC"
        )
        .bind(user_id)
        .fetch_all(&self.db)
        .await?;

        Ok(master_stores.into_iter().map(StoreDto::from).collect())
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

    /// Check if a user owns a particular clone store
    pub async fn user_owns_clone_store(
        &self,
        user_id: Uuid,
        clone_store_id: Uuid,
    ) -> Result<bool, AppError> {
        let count = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM stores WHERE id = $1 AND owner_id = $2 AND status = 'active' AND store_hierarchy_type = 'clone'",
        )
        .bind(clone_store_id)
        .bind(user_id)
        .fetch_one(&self.db)
        .await?;

        Ok(count > 0)
    }
}
