use crate::errors::AppError;
use crate::models::user_category::{
    CreateUserCategoryRequest, UpdateUserCategoryRequest, UserCategoriesListResponse, UserCategory,
    UserCategoryResponse,
};
use sqlx::{Pool, Postgres, Row};
use uuid::Uuid;

pub struct UserCategoryService {
    pool: Pool<Postgres>,
}

impl UserCategoryService {
    pub fn new(pool: Pool<Postgres>) -> Self {
        Self { pool }
    }
    /// Create a new user category
    pub async fn create_user_category(
        &self,
        user_id: Uuid,
        request: CreateUserCategoryRequest,
    ) -> Result<UserCategoryResponse, AppError> {
        // Check if user already has a category with this name
        let existing = sqlx::query!(
            "SELECT id FROM user_categories WHERE user_id = $1 AND name = $2",
            user_id,
            request.name
        )
        .fetch_optional(&self.pool)
        .await?;



        
        if existing.is_some() {
            return Err(AppError::ConflictError(
                "Category name already exists for this user".to_string(),
            ));
        }

        // Create the new category
        let category = sqlx::query_as!(
            UserCategory,
            r#"
            INSERT INTO user_categories (user_id, name, description, icon)
            VALUES ($1, $2, $3, $4)
            RETURNING id, user_id, name, description, icon, created_at, updated_at
            "#,
            user_id,
            request.name,
            request.description,
            request.icon
        )
        .fetch_one(&self.pool)
        .await?;

        Ok(category.into())
    }

    /// Get all user categories with pagination
    pub async fn get_user_categories(
        &self,
        user_id: Uuid,
        limit: Option<i64>,
        offset: Option<i64>,
    ) -> Result<UserCategoriesListResponse, AppError> {
        let limit = limit.unwrap_or(50);
        let offset = offset.unwrap_or(0);

        // Get categories with pagination
        let categories = sqlx::query_as!(
            UserCategory,
            r#"
            SELECT id, user_id, name, description, icon, created_at, updated_at
            FROM user_categories
            WHERE user_id = $1
            ORDER BY created_at DESC
            LIMIT $2 OFFSET $3
            "#,
            user_id,
            limit,
            offset
        )
        .fetch_all(&self.pool)
        .await?;

        // Get total count
        let total = sqlx::query!(
            "SELECT COUNT(*) as count FROM user_categories WHERE user_id = $1",
            user_id
        )
        .fetch_one(&self.pool)
        .await?
        .count
        .unwrap_or(0);

        let category_responses: Vec<UserCategoryResponse> =
            categories.into_iter().map(|c| c.into()).collect();

        Ok(UserCategoriesListResponse {
            categories: category_responses,
            total,
        })
    }

    /// Get a specific user category by ID
    pub async fn get_user_category_by_id(
        &self,
        user_id: Uuid,
        category_id: i32,
    ) -> Result<UserCategoryResponse, AppError> {
        let category = sqlx::query_as!(
            UserCategory,
            r#"
            SELECT id, user_id, name, description, icon, created_at, updated_at
            FROM user_categories
            WHERE id = $1 AND user_id = $2
            "#,
            category_id,
            user_id
        )
        .fetch_optional(&self.pool)
        .await?;

        match category {
            Some(cat) => Ok(cat.into()),
            None => Err(AppError::NotFoundError(
                "User category not found".to_string(),
            )),
        }
    }

    /// Update a user category
    pub async fn update_user_category(
        &self,
        user_id: Uuid,
        category_id: i32,
        request: UpdateUserCategoryRequest,
    ) -> Result<UserCategoryResponse, AppError> {
        // Check if category exists and belongs to user
        let existing = sqlx::query!(
            "SELECT id FROM user_categories WHERE id = $1 AND user_id = $2",
            category_id,
            user_id
        )
        .fetch_optional(&self.pool)
        .await?;

        if existing.is_none() {
            return Err(AppError::NotFoundError(
                "User category not found".to_string(),
            ));
        }

        // Check for name conflicts if name is being updated
        if let Some(ref new_name) = request.name {
            let name_conflict = sqlx::query!(
                "SELECT id FROM user_categories WHERE user_id = $1 AND name = $2 AND id != $3",
                user_id,
                new_name,
                category_id
            )
            .fetch_optional(&self.pool)
            .await?;

            if name_conflict.is_some() {
                return Err(AppError::ConflictError(
                    "Category name already exists for this user".to_string(),
                ));
            }
        }

        // Build dynamic update query
        let mut query_parts = Vec::new();
        let mut param_count = 3; // Starting from $3 since $1 is category_id and $2 is user_id

        if request.name.is_some() {
            query_parts.push(format!("name = ${}", param_count));
            param_count += 1;
        }
        if request.description.is_some() {
            query_parts.push(format!("description = ${}", param_count));
            param_count += 1;
        }
        if request.icon.is_some() {
            query_parts.push(format!("icon = ${}", param_count));
            param_count += 1;
        }

        if query_parts.is_empty() {
            // No updates requested, just return the current category
            return self.get_user_category_by_id(user_id, category_id).await;
        }

        query_parts.push("updated_at = NOW()".to_string());
        let set_clause = query_parts.join(", ");

        let query_str = format!(
            r#"
            UPDATE user_categories
            SET {}
            WHERE id = $1 AND user_id = $2
            RETURNING id, user_id, name, description, icon, created_at, updated_at
            "#,
            set_clause
        );

        let mut query = sqlx::query(&query_str).bind(category_id).bind(user_id);

        if let Some(name) = request.name {
            query = query.bind(name);
        }
        if let Some(description) = request.description {
            query = query.bind(description);
        }
        if let Some(icon) = request.icon {
            query = query.bind(icon);
        }

        let row = query.fetch_one(&self.pool).await?;

        let category = UserCategory {
            id: row.get("id"),
            user_id: row.get("user_id"),
            name: row.get("name"),
            description: row.get("description"),
            icon: row.get("icon"),
            created_at: row.get("created_at"),
            updated_at: row.get("updated_at"),
        };

        Ok(category.into())
    }

    /// Delete a user category
    pub async fn delete_user_category(
        &self,
        user_id: Uuid,
        category_id: i32,
    ) -> Result<(), AppError> {
        // Check if category is being used in any store assignments
        let usage_count = sqlx::query!(
            "SELECT COUNT(*) as count FROM store_category_assignments WHERE user_category_id = $1",
            category_id
        )
        .fetch_one(&self.pool)
        .await?
        .count
        .unwrap_or(0);

        if usage_count > 0 {
            return Err(AppError::ConflictError(
                "Cannot delete category that is assigned to stores".to_string(),
            ));
        }

        let result = sqlx::query!(
            "DELETE FROM user_categories WHERE id = $1 AND user_id = $2",
            category_id,
            user_id
        )
        .execute(&self.pool)
        .await?;

        if result.rows_affected() == 0 {
            return Err(AppError::NotFoundError(
                "User category not found".to_string(),
            ));
        }

        Ok(())
    }

    /// Get categories that can be assigned to a store (both system and user categories)
    pub async fn get_assignable_categories(
        &self,
        user_id: Uuid,
    ) -> Result<Vec<crate::models::user_category::CombinedCategoryResponse>, AppError> {
        let mut categories = Vec::new();

        // Get system categories
        let system_categories = sqlx::query!(
            r#"
            SELECT id, name, description, icon, created_at, updated_at
            FROM product_categories
            WHERE is_active = true
            ORDER BY name
            "#
        )
        .fetch_all(&self.pool)
        .await?;

        let config = crate::config::Config::from_env();
        let delivery_url = &config.cloudflare.delivery_url;

        for cat in system_categories {
            let icon_url = cat
                .icon
                .as_ref()
                .map(|id| format!("{}/{}/public", delivery_url, id));

            categories.push(crate::models::user_category::CombinedCategoryResponse {
                id: cat.id,
                name: cat.name,
                description: cat.description,
                icon: cat.icon,
                icon_url,
                category_type: "system".to_string(),
                created_at: cat.created_at,
                updated_at: cat.updated_at,
            });
        }

        // Get user categories
        let user_categories = sqlx::query_as!(
            UserCategory,
            r#"
            SELECT id, user_id, name, description, icon, created_at, updated_at
            FROM user_categories
            WHERE user_id = $1
            ORDER BY name
            "#,
            user_id
        )
        .fetch_all(&self.pool)
        .await?;

        for cat in user_categories {
            categories.push(cat.into());
        }

        Ok(categories)
    }
}
