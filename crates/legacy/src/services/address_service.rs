use crate::errors::AppError;
use crate::models::address::{
    CreatePreferredAddressRequest, PreferredAddress, PreferredAddressListResponse,
    PreferredAddressResponse, UpdatePreferredAddressRequest,
};
use crate::utils::validation::validate_phone_number;
use sqlx::PgPool;
use uuid::Uuid;

pub struct AddressService;

impl AddressService {
    /// Create a new preferred address for a user
    pub async fn create_preferred_address(
        db: &PgPool,
        user_id: Uuid,
        req: CreatePreferredAddressRequest,
    ) -> Result<PreferredAddressResponse, AppError> {
        // Validate phone number
        if !validate_phone_number(&req.phone_number) {
            return Err(AppError::ValidationError(
                "Invalid phone number format".to_string(),
            ));
        }

        let mut tx = db.begin().await?;

        // If this is set as default, unset all other defaults for this user
        let is_default = req.is_default.unwrap_or(false);
        if is_default {
            sqlx::query!(
                "UPDATE preferred_addresses SET is_default = false WHERE user_id = $1",
                user_id
            )
            .execute(&mut *tx)
            .await?;
        }

        // Create the new address
        let address = sqlx::query_as!(
            PreferredAddress,
            r#"
            INSERT INTO preferred_addresses (user_id, full_name, phone_number, address, state, city, is_default)
            VALUES ($1, $2, $3, $4, $5, $6, $7)
            RETURNING *
            "#,
            user_id,
            req.full_name,
            req.phone_number,
            req.address,
            req.state,
            req.city,
            is_default
        )
        .fetch_one(&mut *tx)
        .await?;

        tx.commit().await?;

        Ok(PreferredAddressResponse::from(address))
    }

    /// Get all preferred addresses for a user with pagination
    pub async fn get_user_addresses(
        db: &PgPool,
        user_id: Uuid,
        page: i64,
        limit: i64,
    ) -> Result<PreferredAddressListResponse, AppError> {
        let offset = (page - 1) * limit;

        // Get total count
        let total = sqlx::query_scalar!(
            "SELECT COUNT(*) FROM preferred_addresses WHERE user_id = $1",
            user_id
        )
        .fetch_one(db)
        .await?
        .unwrap_or(0);

        // Get addresses with pagination
        let addresses = sqlx::query_as!(
            PreferredAddress,
            r#"
            SELECT * FROM preferred_addresses 
            WHERE user_id = $1 
            ORDER BY is_default DESC, created_at DESC
            LIMIT $2 OFFSET $3
            "#,
            user_id,
            limit,
            offset as i64
        )
        .fetch_all(db)
        .await?
        .into_iter()
        .map(PreferredAddressResponse::from)
        .collect();

        Ok(PreferredAddressListResponse { addresses, total })
    }

    /// Get a specific preferred address by ID
    pub async fn get_address_by_id(
        db: &PgPool,
        user_id: Uuid,
        address_id: i32,
    ) -> Result<PreferredAddressResponse, AppError> {
        let address = sqlx::query_as!(
            PreferredAddress,
            "SELECT * FROM preferred_addresses WHERE id = $1 AND user_id = $2",
            address_id,
            user_id
        )
        .fetch_optional(db)
        .await?
        .ok_or_else(|| AppError::NotFoundError("Address not found".to_string()))?;

        Ok(PreferredAddressResponse::from(address))
    }

    /// Get the default address for a user
    pub async fn get_default_address(
        db: &PgPool,
        user_id: Uuid,
    ) -> Result<Option<PreferredAddressResponse>, AppError> {
        let address = sqlx::query_as!(
            PreferredAddress,
            "SELECT * FROM preferred_addresses WHERE user_id = $1 AND is_default = true",
            user_id
        )
        .fetch_optional(db)
        .await?;

        Ok(address.map(PreferredAddressResponse::from))
    }

    /// Update a preferred address
    pub async fn update_preferred_address(
        db: &PgPool,
        user_id: Uuid,
        address_id: i32,
        req: UpdatePreferredAddressRequest,
    ) -> Result<PreferredAddressResponse, AppError> {
        // Validate phone number if provided
        if let Some(ref phone) = req.phone_number {
            if !validate_phone_number(phone) {
                return Err(AppError::ValidationError(
                    "Invalid phone number format".to_string(),
                ));
            }
        }

        let mut tx = db.begin().await?;

        // Check if address exists and belongs to user
        let existing_address = sqlx::query!(
            "SELECT id FROM preferred_addresses WHERE id = $1 AND user_id = $2",
            address_id,
            user_id
        )
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| AppError::NotFoundError("Address not found".to_string()))?;

        // If setting as default, unset all other defaults for this user
        if req.is_default == Some(true) {
            sqlx::query!(
                "UPDATE preferred_addresses SET is_default = false WHERE user_id = $1 AND id != $2",
                user_id,
                address_id
            )
            .execute(&mut *tx)
            .await?;
        }

        // Build dynamic update query
        let mut query_parts = Vec::new();
        let mut param_count = 3; // Starting from $3 since $1 is address_id and $2 is user_id
        let mut params: Vec<Box<dyn sqlx::Encode<'_, sqlx::Postgres> + Send + Sync>> =
            vec![Box::new(address_id), Box::new(user_id)];

        if let Some(ref full_name) = req.full_name {
            query_parts.push(format!("full_name = ${}", param_count));
            params.push(Box::new(full_name));
            param_count += 1;
        }

        if let Some(ref phone_number) = req.phone_number {
            query_parts.push(format!("phone_number = ${}", param_count));
            params.push(Box::new(phone_number));
            param_count += 1;
        }

        if let Some(ref address) = req.address {
            query_parts.push(format!("address = ${}", param_count));
            params.push(Box::new(address));
            param_count += 1;
        }

        if let Some(ref state) = req.state {
            query_parts.push(format!("state = ${}", param_count));
            params.push(Box::new(state));
            param_count += 1;
        }

        if let Some(ref city) = req.city {
            query_parts.push(format!("city = ${}", param_count));
            params.push(Box::new(city));
            param_count += 1;
        }

        if let Some(is_default) = req.is_default {
            query_parts.push(format!("is_default = ${}", param_count));
            params.push(Box::new(is_default));
            param_count += 1;
        }

        if query_parts.is_empty() {
            return Err(AppError::ValidationError("No fields to update".to_string()));
        }

        // Add updated_at
        query_parts.push("updated_at = NOW()".to_string());

        let query = format!(
            "UPDATE preferred_addresses SET {} WHERE id = $1 AND user_id = $2 RETURNING *",
            query_parts.join(", ")
        );

        // For simplicity, let's use individual field updates
        let updated_address = sqlx::query_as!(
            PreferredAddress,
            r#"
            UPDATE preferred_addresses 
            SET 
                full_name = COALESCE($3, full_name),
                phone_number = COALESCE($4, phone_number),
                address = COALESCE($5, address),
                state = COALESCE($6, state),
                city = COALESCE($7, city),
                is_default = COALESCE($8, is_default),
                updated_at = NOW()
            WHERE id = $1 AND user_id = $2
            RETURNING *
            "#,
            address_id,
            user_id,
            req.full_name,
            req.phone_number,
            req.address,
            req.state,
            req.city,
            req.is_default
        )
        .fetch_one(&mut *tx)
        .await?;

        tx.commit().await?;

        Ok(PreferredAddressResponse::from(updated_address))
    }

    /// Delete a preferred address
    pub async fn delete_preferred_address(
        db: &PgPool,
        user_id: Uuid,
        address_id: i32,
    ) -> Result<(), AppError> {
        let result = sqlx::query!(
            "DELETE FROM preferred_addresses WHERE id = $1 AND user_id = $2",
            address_id,
            user_id
        )
        .execute(db)
        .await?;

        if result.rows_affected() == 0 {
            return Err(AppError::NotFoundError("Address not found".to_string()));
        }

        Ok(())
    }

    /// Set an address as default (and unset others)
    pub async fn set_default_address(
        db: &PgPool,
        user_id: Uuid,
        address_id: i32,
    ) -> Result<PreferredAddressResponse, AppError> {
        let mut tx = db.begin().await?;

        // Check if address exists and belongs to user
        let existing_address = sqlx::query!(
            "SELECT id FROM preferred_addresses WHERE id = $1 AND user_id = $2",
            address_id,
            user_id
        )
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| AppError::NotFoundError("Address not found".to_string()))?;

        // Unset all defaults for this user
        sqlx::query!(
            "UPDATE preferred_addresses SET is_default = false WHERE user_id = $1",
            user_id
        )
        .execute(&mut *tx)
        .await?;

        // Set the specified address as default
        let updated_address = sqlx::query_as!(
            PreferredAddress,
            r#"
            UPDATE preferred_addresses 
            SET is_default = true, updated_at = NOW()
            WHERE id = $1 AND user_id = $2
            RETURNING *
            "#,
            address_id,
            user_id
        )
        .fetch_one(&mut *tx)
        .await?;

        tx.commit().await?;

        Ok(PreferredAddressResponse::from(updated_address))
    }
}
