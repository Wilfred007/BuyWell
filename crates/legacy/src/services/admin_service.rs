use crate::{
    config::Config, errors::AppError, handlers::admin_handler::UserStatistics,
    models::store::kyc::KycStatus,
};
use chrono::Utc;
use log::info;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{FromRow, Pool, Postgres};
use uuid::Uuid;

pub struct AdminService {
    db: Pool<Postgres>,
    config: Config,
}

#[derive(Debug, Serialize)]
pub struct UserTotalStats {
    pub timeframe: String,
    pub total_users: i64,
    pub users: i64,
    pub vendors: i64,
}

#[derive(Debug, Serialize)]
pub struct ActiveUserStats {
    pub timeframe: String,
    pub active_users: ActiveUserData,
}

#[derive(Debug, Serialize)]
pub struct ActiveUserData {
    pub count: i64,
    pub percentage: i64,
}

#[derive(Serialize, Deserialize)]
pub struct UpdateUserRequest {
    pub first_name: Option<String>,
    pub last_name: Option<String>,
    pub email: Option<String>,
    pub country: Option<String>,
    pub state: Option<String>,
    pub city: Option<String>,
    pub website: Option<String>,
    pub profile_image_id: Option<String>,
    pub date_of_birth: Option<String>,
}

#[derive(Serialize, FromRow)]
pub struct AdminVendorResponse {
    pub id: Uuid,
    pub store_name: String,
    pub store_description: String,
    pub store_logo_url: Option<String>,
    pub store_type: String,
    pub premium: bool,
    pub strikes: i32,
    pub products: i32,
    pub wallet_balance: f64,
    pub sales: i32,
    pub status: String,
    pub is_verified: bool,
}

#[derive(Serialize, FromRow)]
pub struct AdminUserResponse {
    pub id: Uuid,
    pub username: String,
    pub usertype: String,
    pub strike: i32,
    pub wallet_balance: f64,
    pub purchases: i32,
    pub sales: i32,
    pub status: String,
}

#[derive(Debug, Serialize)]
pub struct AdminUserOverview {
    pub id: Uuid,
    pub is_active: bool,
    pub full_name: String,
    pub phone_number: Option<String>,
    pub email: Option<String>,
    pub user_type: String,
    pub country: Option<String>,
    pub state: Option<String>,
    pub city: Option<String>,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub wallet_balance: f64,
    pub total_purchases_count: i64,
    pub total_purchases_amount: f64,
    pub total_sales_count: i64,
    pub total_sales_amount: f64,
}

#[derive(Debug, Serialize)]
pub struct AdminVendorOverview {
    pub store_id: Uuid,
    pub is_active: bool,
    pub store_name: String,
    pub description: String,
    pub store_type: String,
    pub location: Option<serde_json::Value>,
    pub address: Option<String>,
    pub created_by: Option<String>,
    pub owner_id: Uuid,
    pub branches_count: i64,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub total_sales_count: i64,
    pub total_sales_amount: f64,
    pub fulfilled_orders: i64,
    pub active_orders: i64,
    pub average_daily_orders_30d: f64,
    pub disputes_resolved: i64,
    pub disputes_open: i64,
    pub amount_in_escrow: f64,
}

#[derive(Debug, Serialize, Clone)]
pub struct CallStatistics {
    pub active_calls: i64,
    pub total_calls: i64,
    pub successful_calls: i64,
    pub missed_calls: i64,
    pub declined_calls: i64,
    pub spam_calls: i64,
    pub timestamp: chrono::DateTime<chrono::Utc>,
}

#[derive(Debug, Serialize)]
pub struct CallTimeSeriesPoint {
    pub timestamp: chrono::DateTime<chrono::Utc>,
    pub total_calls: i64,
    pub successful_calls: i64,
    pub missed_calls: i64,
    pub declined_calls: i64,
    pub spam_calls: i64,
}

#[derive(Debug, Serialize)]
pub struct CallStatisticsByTime {
    pub time_range: String,
    pub statistics: CallStatistics,
    pub time_series: Vec<CallTimeSeriesPoint>,
}

impl AdminService {
    pub fn new(db: Pool<Postgres>, config: Config) -> Self {
        Self { db, config }
    }

    pub async fn get_user_overview(&self, user_id: Uuid) -> Result<AdminUserOverview, AppError> {
        log::info!("Fetching user overview for user_id: {}", user_id);

        // Fetch base user info
        let user_row = sqlx::query!(
            r#"
            SELECT id,
                   status,
                   COALESCE(first_name,'') as first_name,
                   COALESCE(last_name,'') as last_name,
                   COALESCE(phone_number,'') as phone_number,
                   COALESCE(email,'') as email,
                   COALESCE(role::text,'') as role,
                   COALESCE(country,'') as country,
                   COALESCE(state,'') as state,
                   COALESCE(city,'') as city,
                   created_at
            FROM users WHERE id = $1
            "#,
            user_id
        )
        .fetch_optional(&self.db)
        .await?;

        let user_row = user_row.ok_or_else(|| {
            log::warn!("User not found for user_id: {}", user_id);
            AppError::NotFoundError("User not found".to_string())
        })?;

        let is_active = user_row.status.eq_ignore_ascii_case("active");
        let f = user_row.first_name.as_deref().unwrap_or("");
        let l = user_row.last_name.as_deref().unwrap_or("");
        let name = format!("{} {}", f, l).trim().to_string();
        let full_name = if name.is_empty() {
            user_row
                .phone_number
                .clone()
                .unwrap_or("Unknown".to_string())
        } else {
            name
        };

        // Wallet balance
        let wallet_balance = sqlx::query_scalar::<_, Option<f64>>(
            "SELECT balance FROM wallets WHERE user_id = $1 LIMIT 1",
        )
        .bind(user_id)
        .fetch_optional(&self.db)
        .await?
        .flatten()
        .unwrap_or(0.0);

        // Purchases (as buyer) from payment_requests
        let total_purchases_amount = sqlx::query_scalar::<_, Option<f64>>(
            "SELECT COALESCE(SUM(amount),0) FROM payment_requests WHERE buyer_id = $1 AND status = 'approved'"
        )
        .bind(user_id)
        .fetch_one(&self.db)
        .await?
        .unwrap_or(0.0);

        let total_purchases_count = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM payment_requests WHERE buyer_id = $1 AND status = 'approved'",
        )
        .bind(user_id)
        .fetch_one(&self.db)
        .await?;

        // Sales (as seller)
        let total_sales_amount = sqlx::query_scalar::<_, Option<f64>>(
            "SELECT COALESCE(SUM(amount),0) FROM payment_requests WHERE seller_id = $1 AND status = 'approved'"
        )
        .bind(user_id)
        .fetch_one(&self.db)
        .await?
        .unwrap_or(0.0);

        let total_sales_count = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM payment_requests WHERE seller_id = $1 AND status = 'approved'",
        )
        .bind(user_id)
        .fetch_one(&self.db)
        .await?;

        Ok(AdminUserOverview {
            id: user_row.id,
            is_active,
            full_name,
            phone_number: user_row.phone_number,
            email: user_row.email,
            user_type: match user_row.role.as_deref().unwrap_or("") {
                "Seller" => "vendor".to_string(),
                "Buyer" => "user".to_string(),
                other => other.to_string(),
            },
            country: user_row.country,
            state: user_row.state,
            city: user_row.city,
            created_at: user_row.created_at,
            wallet_balance,
            total_purchases_count,
            total_purchases_amount,
            total_sales_count,
            total_sales_amount,
        })
    }

    pub async fn get_vendor_overview(
        &self,
        store_id: Uuid,
    ) -> Result<AdminVendorOverview, AppError> {
        // Base store
        let store = sqlx::query!(
            r#"
            SELECT id, status, name, description, store_type::text as store_type,
                   location, address, owner_id, created_at
            FROM stores WHERE id = $1
            "#,
            store_id
        )
        .fetch_optional(&self.db)
        .await?
        .ok_or_else(|| AppError::NotFoundError("Store not found".to_string()))?;

        let is_active = store.status.eq_ignore_ascii_case("active");

        // Owner full name
        let owner = sqlx::query!(
            r#"SELECT COALESCE(CONCAT(COALESCE(first_name,''),' ',COALESCE(last_name,'')), '') as fullname FROM users WHERE id = $1"#,
            store.owner_id
        )
        .fetch_optional(&self.db)
        .await?;
        let created_by = owner.and_then(|r| {
            let n = r.fullname.unwrap_or_default().trim().to_string();
            if n.is_empty() {
                None
            } else {
                Some(n)
            }
        });

        // Branches: count clones that reference this as master
        let branches_count =
            sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM stores WHERE master_store_id = $1")
                .bind(store_id)
                .fetch_one(&self.db)
                .await?;

        // Sales and orders via payment_requests (seller_id = store owner)
        let total_sales_amount = sqlx::query_scalar::<_, Option<f64>>(
            "SELECT COALESCE(SUM(amount),0) FROM payment_requests WHERE seller_id = $1 AND status = 'approved'"
        )
        .bind(store.owner_id)
        .fetch_one(&self.db)
        .await?
        .unwrap_or(0.0);

        let total_sales_count = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM payment_requests WHERE seller_id = $1 AND status = 'approved'",
        )
        .bind(store.owner_id)
        .fetch_one(&self.db)
        .await?;

        let fulfilled_orders = total_sales_count;

        let active_orders = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM payment_requests WHERE seller_id = $1 AND status = 'pending'",
        )
        .bind(store.owner_id)
        .fetch_one(&self.db)
        .await?;

        // Average daily orders over last 30 days
        let orders_last_30d = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM payment_requests WHERE seller_id = $1 AND status = 'approved' AND created_at >= NOW() - INTERVAL '30 days'"
        )
        .bind(store.owner_id)
        .fetch_one(&self.db)
        .await?;
        let average_daily_orders_30d = (orders_last_30d as f64) / 30.0;

        // Disputes not implemented: default 0
        let disputes_resolved = 0_i64;
        let disputes_open = 0_i64;

        // Escrow amount = pending payment requests amount
        let amount_in_escrow = sqlx::query_scalar::<_, Option<f64>>(
            "SELECT COALESCE(SUM(amount),0) FROM payment_requests WHERE seller_id = $1 AND status = 'pending'"
        )
        .bind(store.owner_id)
        .fetch_one(&self.db)
        .await?
        .unwrap_or(0.0);

        Ok(AdminVendorOverview {
            store_id: store.id,
            is_active,
            store_name: store.name,
            description: store.description,
            store_type: store.store_type.unwrap_or_default(),
            location: store.location,
            address: store.address,
            created_by,
            owner_id: store.owner_id,
            branches_count,
            created_at: store.created_at,
            total_sales_count,
            total_sales_amount,
            fulfilled_orders,
            active_orders,
            average_daily_orders_30d,
            disputes_resolved,
            disputes_open,
            amount_in_escrow,
        })
    }

    /// Get user statistics for admin dashboard
    pub async fn get_user_statistics(&self) -> Result<UserStatistics, AppError> {
        info!("Fetching user statistics");

        let total_users =
            sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM users WHERE status = 'active'")
                .fetch_one(&self.db)
                .await?;

        let buyers = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM users WHERE status = 'active' AND role = 'Buyer'",
        )
        .fetch_one(&self.db)
        .await?;

        let sellers = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM users WHERE status = 'active' AND role = 'Seller'",
        )
        .fetch_one(&self.db)
        .await?;

        Ok(UserStatistics {
            total_users,
            buyers,
            sellers,
        })
    }

    /// Get user total statistics for admin with timeframe percentages
    pub async fn get_user_total_stats(&self, timeframe: &str) -> Result<UserTotalStats, AppError> {
        info!("Fetching user total stats for timeframe: {}", timeframe);

        let interval = match timeframe.to_lowercase().as_str() {
            "daily" => "1 day",
            "weekly" => "1 week",
            "monthly" => "1 month",
            _ => {
                return Err(AppError::BadRequestError(
                    "Invalid timeframe. Must be daily, weekly, or monthly.".to_string(),
                ))
            }
        };

        let total_users =
            sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM users WHERE status = 'active'")
                .fetch_one(&self.db)
                .await?;

        let total_in_period = sqlx::query_scalar::<_, i64>(
            &format!("SELECT COUNT(*) FROM users WHERE status = 'active' AND created_at >= NOW() - INTERVAL '{}'", interval)
        )
        .fetch_one(&self.db)
        .await?;

        let buyers_count = sqlx::query_scalar::<_, i64>(
            &format!("SELECT COUNT(*) FROM users WHERE status = 'active' AND role = 'Buyer' AND created_at >= NOW() - INTERVAL '{}'", interval)
        )
        .fetch_one(&self.db)
        .await?;

        let sellers_count = sqlx::query_scalar::<_, i64>(
            &format!("SELECT COUNT(*) FROM users WHERE status = 'active' AND role = 'Seller' AND created_at >= NOW() - INTERVAL '{}'", interval)
        )
        .fetch_one(&self.db)
        .await?;

        let users_perc = if total_in_period > 0 {
            ((buyers_count as f64 / total_in_period as f64) * 100.0).round() as i64
        } else {
            0
        };

        let vendors_perc = if total_in_period > 0 {
            ((sellers_count as f64 / total_in_period as f64) * 100.0).round() as i64
        } else {
            0
        };

        Ok(UserTotalStats {
            timeframe: timeframe.to_string(),
            total_users,
            users: users_perc,
            vendors: vendors_perc,
        })
    }

    /// Get active user statistics based on login activity for a timeframe
    pub async fn get_active_user_stats(
        &self,
        timeframe: &str,
    ) -> Result<ActiveUserStats, AppError> {
        info!("Fetching active user stats for timeframe: {}", timeframe);

        let interval = match timeframe.to_lowercase().as_str() {
            "daily" => "1 day",
            "weekly" => "1 week",
            "monthly" => "1 month",
            _ => {
                return Err(AppError::BadRequestError(
                    "Invalid timeframe. Must be daily, weekly, or monthly.".to_string(),
                ))
            }
        };

        let total_users =
            sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM users WHERE status = 'active'")
                .fetch_one(&self.db)
                .await?;

        let active_users_count = sqlx::query_scalar::<_, i64>(
            &format!(
                "SELECT COUNT(DISTINCT user_id) FROM user_login_logs WHERE login_at >= NOW() - INTERVAL '{}'",
                interval
            )
        )
        .fetch_one(&self.db)
        .await?;

        let percentage = if total_users > 0 {
            ((active_users_count as f64 / total_users as f64) * 100.0).round() as i64
        } else {
            0
        };

        Ok(ActiveUserStats {
            timeframe: timeframe.to_string(),
            active_users: ActiveUserData {
                count: active_users_count,
                percentage,
            },
        })
    }

    pub async fn get_admin_users(
        &self,
        page: i64,
        limit: i64,
        search: Option<String>,
        user_type: Option<String>,
        status: Option<String>,
        country: Option<String>,
    ) -> Result<(Vec<AdminUserResponse>, i64), AppError> {
        let offset = (page - 1) * limit;
        let mut query = String::from(
            r#"
            SELECT 
                u.id,
                COALESCE(CONCAT(u.first_name, ' ', u.last_name), u.phone_number) as username,
                CASE 
                    WHEN u.role = 'Buyer' THEN 'user'
                    WHEN u.role = 'Seller' THEN 'vendor'
                    ELSE u.role::TEXT
                END as usertype,
                0 as strike,
                COALESCE(w.balance, 0.0) as wallet_balance,
                0 as purchases,
                0 as sales,
                u.status
            FROM users u
            LEFT JOIN wallets w ON u.id = w.user_id
            WHERE 1=1
            "#,
        );
        let mut count_query = String::from(
            r#"
            SELECT COUNT(*) 
            FROM users u
            WHERE 1=1
            "#,
        );
        let mut bindings: Vec<String> = vec![];
        let mut binding_index = 1;

        // Apply search filter
        if let Some(search_term) = search {
            query.push_str(&format!(
                " AND LOWER(COALESCE(CONCAT(u.first_name, ' ', u.last_name), u.phone_number)) ILIKE ${}",
                binding_index
            ));
            count_query.push_str(&format!(
                " AND LOWER(COALESCE(CONCAT(u.first_name, ' ', u.last_name), u.phone_number)) ILIKE ${}",
                binding_index
            ));
            bindings.push(format!("%{}%", search_term.to_lowercase()));
            binding_index += 1;
        }

        // Apply user_type filter
        if let Some(user_type) = user_type {
            match user_type.to_lowercase().as_str() {
                "user" => {
                    query.push_str(" AND u.role = 'Buyer'");
                    count_query.push_str(" AND u.role = 'Buyer'");
                }
                "vendor" => {
                    // Only show vendors that have valid stores (not orphaned)
                    query.push_str(" AND u.role = 'Seller' AND EXISTS (SELECT 1 FROM stores s WHERE s.owner_id = u.id)");
                    count_query.push_str(" AND u.role = 'Seller' AND EXISTS (SELECT 1 FROM stores s WHERE s.owner_id = u.id)");
                }
                "all" => {}
                _ => {
                    return Err(AppError::BadRequestError(
                        "Invalid user_type: must be 'all', 'user', or 'vendor'".to_string(),
                    ))
                }
            }
        } else {
            // Exclude vendors by default when no user_type filter is provided
            query.push_str(" AND u.role != 'Seller'");
            count_query.push_str(" AND u.role != 'Seller'");
        }

        // Apply status filter
        if let Some(status) = status {
            match status.to_lowercase().as_str() {
                "active" | "inactive" | "suspended" => {
                    query.push_str(&format!(" AND u.status = ${}", binding_index));
                    count_query.push_str(&format!(" AND u.status = ${}", binding_index));
                    bindings.push(status);
                    binding_index += 1;
                }
                _ => {
                    return Err(AppError::BadRequestError(
                        "Invalid status: must be 'active', 'inactive', or 'suspended'".to_string(),
                    ))
                }
            }
        }

        // Apply country filter
        if let Some(country) = country {
            query.push_str(&format!(" AND u.country = ${}", binding_index));
            count_query.push_str(&format!(" AND u.country = ${}", binding_index));
            bindings.push(country);
            binding_index += 1;
        }

        // Append ORDER BY and LIMIT after WHERE clause
        query.push_str(&format!(
            " ORDER BY u.created_at DESC LIMIT ${} OFFSET ${}",
            binding_index,
            binding_index + 1
        ));

        let mut sql_query = sqlx::query_as::<_, AdminUserResponse>(&query);
        for binding in &bindings {
            sql_query = sql_query.bind(binding);
        }
        sql_query = sql_query.bind(limit).bind(offset);

        let users = sql_query.fetch_all(&self.db).await.map_err(|e| {
            log::error!("Failed to retrieve users: {}", e);
            AppError::DatabaseError(format!("Failed to retrieve users: {}", e))
        })?;

        let mut count_sql_query = sqlx::query_scalar::<_, i64>(&count_query);
        for binding in &bindings {
            count_sql_query = count_sql_query.bind(binding);
        }

        let total_count = count_sql_query.fetch_one(&self.db).await.map_err(|e| {
            log::error!("Failed to count users: {}", e);
            AppError::DatabaseError(format!("Failed to count users: {}", e))
        })?;

        info!(
            "Retrieved {} users for admin endpoint (page: {}, limit: {})",
            users.len(),
            page,
            limit
        );
        Ok((users, total_count))
    }

    pub async fn get_admin_vendors(
        &self,
        page: i64,
        limit: i64,
        search: Option<String>,
        status: Option<String>,
        store_type: Option<String>,
        verification: Option<String>,
    ) -> Result<(Vec<AdminVendorResponse>, i64), AppError> {
        info!("Received page: {}, limit: {}", page, limit);
        let offset = (page - 1) * limit;
        let mut query = String::from(
            r#"
            SELECT 
                s.id,
                s.name as store_name,
                s.description as store_description,
                CASE 
                    WHEN s.logo_image_id IS NOT NULL 
                    THEN CONCAT($1, '/', s.logo_image_id, '/public')
                    ELSE NULL
                END as store_logo_url,
                s.store_type::TEXT as store_type,
                FALSE as premium,
                0 as strikes,
                COALESCE((
                    SELECT CAST(COUNT(*) AS INTEGER)
                    FROM products p 
                    WHERE p.store_id = s.id AND p.status = 'active'
                ), 0) as products,
                COALESCE(w.balance, 0.0) as wallet_balance,
                0 as sales,
                s.status,
                u.kyc_identifier_hash IS NOT NULL as is_verified
            FROM stores s
            JOIN users u ON s.owner_id = u.id
            LEFT JOIN wallets w ON u.id = w.user_id
            WHERE u.role = 'Seller'
            "#,
        );
        let mut count_query = String::from(
            r#"
            SELECT COUNT(*) 
            FROM stores s
            JOIN users u ON s.owner_id = u.id
            WHERE u.role = 'Seller'
            "#,
        );
        let mut filter_bindings: Vec<String> = Vec::new();

        // Apply search filter
        if let Some(search_term) = search {
            let placeholder_query = filter_bindings.len() + 2;
            let placeholder_count = filter_bindings.len() + 1;
            query.push_str(&format!(" AND LOWER(s.name) ILIKE ${}", placeholder_query));
            count_query.push_str(&format!(" AND LOWER(s.name) ILIKE ${}", placeholder_count));
            filter_bindings.push(format!("%{}%", search_term.to_lowercase()));
        }

        // Apply status filter
        if let Some(status) = status {
            match status.to_lowercase().as_str() {
                "active" | "inactive" | "suspended" => {
                    let placeholder_query = filter_bindings.len() + 2;
                    let placeholder_count = filter_bindings.len() + 1;
                    query.push_str(&format!(" AND s.status = ${}", placeholder_query));
                    count_query.push_str(&format!(" AND s.status = ${}", placeholder_count));
                    filter_bindings.push(status);
                }
                _ => {
                    return Err(AppError::BadRequestError(
                        "Invalid status: must be 'active', 'inactive', or 'suspended'".to_string(),
                    ))
                }
            }
        }

        // Apply store_type filter
        if let Some(store_type) = store_type {
            match store_type.to_lowercase().as_str() {
                "product" | "services" => {
                    let placeholder_query = filter_bindings.len() + 2;
                    let placeholder_count = filter_bindings.len() + 1;
                    query.push_str(&format!(" AND s.store_type = ${}", placeholder_query));
                    count_query.push_str(&format!(" AND s.store_type = ${}", placeholder_count));
                    filter_bindings.push(store_type);
                }
                _ => {
                    return Err(AppError::BadRequestError(
                        "Invalid store_type: must be 'product' or 'services'".to_string(),
                    ))
                }
            }
        }

        // Apply verification filter
        if let Some(verification) = verification {
            match verification.to_lowercase().as_str() {
                "verified" => {
                    query.push_str(" AND u.kyc_identifier_hash IS NOT NULL");
                    count_query.push_str(" AND u.kyc_identifier_hash IS NOT NULL");
                }
                "unverified" => {
                    query.push_str(" AND u.kyc_identifier_hash IS NULL");
                    count_query.push_str(" AND u.kyc_identifier_hash IS NULL");
                }
                "all" => {}
                _ => {
                    return Err(AppError::BadRequestError(
                        "Invalid verification: must be 'all', 'verified', or 'unverified'"
                            .to_string(),
                    ))
                }
            }
        }

        let limit_placeholder = filter_bindings.len() + 2;
        let offset_placeholder = filter_bindings.len() + 3;
        query.push_str(&format!(
            " ORDER BY s.created_at DESC LIMIT ${} OFFSET ${}",
            limit_placeholder, offset_placeholder
        ));

        info!(
            "Executing query: {}, bindings: {:?}",
            query, filter_bindings
        );
        let mut sql_query = sqlx::query_as::<_, AdminVendorResponse>(&query);
        sql_query = sql_query.bind(self.config.cloudflare.delivery_url.clone());
        for binding in &filter_bindings {
            sql_query = sql_query.bind(binding);
        }
        sql_query = sql_query.bind(limit).bind(offset);

        let vendors = sql_query.fetch_all(&self.db).await.map_err(|e| {
            log::error!("Failed to retrieve vendors: {}", e);
            AppError::DatabaseError(format!("Failed to retrieve vendors: {}", e))
        })?;

        info!("Retrieved {} vendors", vendors.len());
        let mut count_sql_query = sqlx::query_scalar::<_, i64>(&count_query);
        for binding in &filter_bindings {
            count_sql_query = count_sql_query.bind(binding);
        }

        let total_count = count_sql_query.fetch_one(&self.db).await.map_err(|e| {
            log::error!("Failed to count vendors: {}", e);
            AppError::DatabaseError(format!("Failed to count vendors: {}", e))
        })?;

        info!(
            "Retrieved {} vendors for admin endpoint (page: {}, limit: {}, total_count: {})",
            vendors.len(),
            page,
            limit,
            total_count
        );
        Ok((vendors, total_count))
    }

    pub async fn delete_user(&self, user_id: Uuid) -> Result<(), AppError> {
        let result = sqlx::query(
            r#"
            UPDATE users 
            SET status = 'deleted', updated_at = NOW(), suspension_reason = NULL
            WHERE id = $1 AND status != 'deleted'
            "#,
        )
        .bind(user_id)
        .execute(&self.db)
        .await
        .map_err(|e| {
            log::error!("Failed to delete user {}: {}", user_id, e);
            AppError::DatabaseError(format!("Failed to delete user: {}", e))
        })?;

        if result.rows_affected() == 0 {
            return Err(AppError::NotFoundError(format!(
                "User {} not found or already deleted",
                user_id
            )));
        }

        info!("User {} deleted successfully", user_id);
        Ok(())
    }

    pub async fn suspend_user(&self, user_id: Uuid, reason: &str) -> Result<(), AppError> {
        let result = sqlx::query(
            r#"
            UPDATE users 
            SET status = 'suspended', updated_at = NOW(), suspension_reason = $2
            WHERE id = $1 AND status = 'active'
            "#,
        )
        .bind(user_id)
        .bind(reason)
        .execute(&self.db)
        .await
        .map_err(|e| {
            log::error!("Failed to suspend user {}: {}", user_id, e);
            AppError::DatabaseError(format!("Failed to suspend user: {}", e))
        })?;

        if result.rows_affected() == 0 {
            return Err(AppError::NotFoundError(format!(
                "User {} not found or not active",
                user_id
            )));
        }

        info!(
            "User {} suspended successfully with reason: {}",
            user_id, reason
        );
        Ok(())
    }

    pub async fn reactivate_user(&self, user_id: Uuid) -> Result<(), AppError> {
        let result = sqlx::query(
            r#"
            UPDATE users 
            SET status = 'active', updated_at = NOW(), suspension_reason = NULL
            WHERE id = $1 AND status = 'suspended'
            "#,
        )
        .bind(user_id)
        .execute(&self.db)
        .await
        .map_err(|e| {
            log::error!("Failed to reactivate user {}: {}", user_id, e);
            AppError::DatabaseError(format!("Failed to reactivate user: {}", e))
        })?;

        if result.rows_affected() == 0 {
            return Err(AppError::NotFoundError(format!(
                "User {} not found or not suspended",
                user_id
            )));
        }

        info!("User {} reactivated successfully", user_id);
        Ok(())
    }

    pub async fn verify_user(&self, user_id: Uuid, admin_id: Uuid) -> Result<(), AppError> {
        let mut tx =
            self.db.begin().await.map_err(|e| {
                AppError::DatabaseError(format!("Failed to start transaction: {}", e))
            })?;

        let verification_marker = format!("admin_manual_verification::{}", Uuid::new_v4());

        let update_user_result = sqlx::query(
            r#"
            UPDATE users 
            SET kyc_identifier_hash = $1, updated_at = NOW()
            WHERE id = $2
            "#,
        )
        .bind(&verification_marker)
        .bind(user_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| {
            log::error!("Failed to verify user {}: {}", user_id, e);
            AppError::DatabaseError(format!("Failed to verify user: {}", e))
        })?;

        if update_user_result.rows_affected() == 0 {
            tx.rollback().await.ok();
            return Err(AppError::NotFoundError(format!(
                "User {} not found",
                user_id
            )));
        }

        let metadata = json!({
            "verified_by": "admin",
            "admin_id": admin_id,
            "verified_at": Utc::now(),
            "source": "manual_admin_verification"
        });

        let existing_verification: Option<Uuid> = sqlx::query_scalar(
            "SELECT id FROM kyc_verifications WHERE user_id = $1 AND identifier_type = $2",
        )
        .bind(user_id)
        .bind("ADMIN_MANUAL")
        .fetch_optional(&mut *tx)
        .await?;

        if let Some(record) = existing_verification {
            sqlx::query(
                r#"
                UPDATE kyc_verifications
                SET identifier_hash = $1,
                    status = $2,
                    verification_data = $3,
                    verified_at = $4,
                    updated_at = NOW()
                WHERE id = $5
                "#,
            )
            .bind(&verification_marker)
            .bind(KycStatus::Verified)
            .bind(metadata.clone())
            .bind(Some(Utc::now()))
            .bind(record)
            .execute(&mut *tx)
            .await?;
        } else {
            sqlx::query(
                r#"
                INSERT INTO kyc_verifications
                    (user_id, identifier_type, identifier_hash, status, verification_data, verified_at)
                VALUES ($1, $2, $3, $4, $5, $6)
                "#,
            )
            .bind(user_id)
            .bind("ADMIN_MANUAL")
            .bind(&verification_marker)
            .bind(KycStatus::Verified)
            .bind(metadata.clone())
            .bind(Some(Utc::now()))
            .execute(&mut *tx)
            .await?;
        }

        tx.commit().await.map_err(|e| {
            AppError::DatabaseError(format!("Failed to commit verification transaction: {}", e))
        })?;

        info!("User {} manually verified by admin {}", user_id, admin_id);
        Ok(())
    }

    pub async fn unverify_user(&self, user_id: Uuid, admin_id: Uuid) -> Result<(), AppError> {
        let mut tx =
            self.db.begin().await.map_err(|e| {
                AppError::DatabaseError(format!("Failed to start transaction: {}", e))
            })?;

        let update_user_result = sqlx::query(
            r#"
            UPDATE users 
            SET kyc_identifier_hash = NULL, updated_at = NOW()
            WHERE id = $1
            "#,
        )
        .bind(user_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| {
            log::error!("Failed to unverify user {}: {}", user_id, e);
            AppError::DatabaseError(format!("Failed to unverify user: {}", e))
        })?;

        if update_user_result.rows_affected() == 0 {
            tx.rollback().await.ok();
            return Err(AppError::NotFoundError(format!(
                "User {} not found",
                user_id
            )));
        }

        let metadata = json!({
            "verified_by": "admin",
            "admin_id": admin_id,
            "action": "unverify",
            "timestamp": Utc::now(),
            "source": "manual_admin_verification"
        });

        let existing_verification: Option<Uuid> = sqlx::query_scalar(
            "SELECT id FROM kyc_verifications WHERE user_id = $1 AND identifier_type = $2",
        )
        .bind(user_id)
        .bind("ADMIN_MANUAL")
        .fetch_optional(&mut *tx)
        .await?;

        if let Some(record) = existing_verification {
            sqlx::query(
                r#"
                UPDATE kyc_verifications
                SET status = $1,
                    verification_data = $2,
                    verified_at = NULL,
                    updated_at = NOW()
                WHERE id = $3
                "#,
            )
            .bind(KycStatus::Pending)
            .bind(metadata.clone())
            .bind(record)
            .execute(&mut *tx)
            .await?;
        }

        tx.commit().await.map_err(|e| {
            AppError::DatabaseError(format!(
                "Failed to commit unverification transaction: {}",
                e
            ))
        })?;

        info!("User {} manually unverified by admin {}", user_id, admin_id);
        Ok(())
    }

    pub async fn delete_store(&self, store_id: Uuid) -> Result<(), AppError> {
        let result = sqlx::query(
            r#"
            UPDATE stores 
            SET status = 'deleted', updated_at = NOW(), suspension_reason = NULL
            WHERE id = $1 AND status != 'deleted'
            "#,
        )
        .bind(store_id)
        .execute(&self.db)
        .await
        .map_err(|e| {
            log::error!("Failed to delete store {}: {}", store_id, e);
            AppError::DatabaseError(format!("Failed to delete store: {}", e))
        })?;

        if result.rows_affected() == 0 {
            return Err(AppError::NotFoundError(format!(
                "Store {} not found or already deleted",
                store_id
            )));
        }

        info!("Store {} deleted successfully", store_id);
        Ok(())
    }

    pub async fn suspend_store(&self, store_id: Uuid, reason: &str) -> Result<(), AppError> {
        let result = sqlx::query(
            r#"
            UPDATE stores 
            SET status = 'suspended', updated_at = NOW(), suspension_reason = $2
            WHERE id = $1 AND status = 'active'
            "#,
        )
        .bind(store_id)
        .bind(reason)
        .execute(&self.db)
        .await
        .map_err(|e| {
            log::error!("Failed to suspend store {}: {}", store_id, e);
            AppError::DatabaseError(format!("Failed to suspend store: {}", e))
        })?;

        if result.rows_affected() == 0 {
            return Err(AppError::NotFoundError(format!(
                "Store {} not found or not active",
                store_id
            )));
        }

        info!(
            "Store {} suspended successfully with reason: {}",
            store_id, reason
        );
        Ok(())
    }

    pub async fn reactivate_store(&self, store_id: Uuid) -> Result<(), AppError> {
        let result = sqlx::query(
            r#"
            UPDATE stores 
            SET status = 'active', updated_at = NOW(), suspension_reason = NULL
            WHERE id = $1 AND status = 'suspended'
            "#,
        )
        .bind(store_id)
        .execute(&self.db)
        .await
        .map_err(|e| {
            log::error!("Failed to reactivate store {}: {}", store_id, e);
            AppError::DatabaseError(format!("Failed to reactivate store: {}", e))
        })?;

        if result.rows_affected() == 0 {
            return Err(AppError::NotFoundError(format!(
                "Store {} not found or not suspended",
                store_id
            )));
        }

        info!("Store {} reactivated successfully", store_id);
        Ok(())
    }

    pub async fn get_call_statistics(
        &self,
        time_range_hours: Option<i64>,
    ) -> Result<CallStatistics, AppError> {
        // Get active calls (accepted calls that haven't ended, or in call_sessions with status 'active')
        let active_calls = if let Some(hours) = time_range_hours {
            sqlx::query_scalar!(
                r#"
                SELECT COUNT(DISTINCT c.id) as "count!"
                FROM calls c
                LEFT JOIN call_sessions cs ON c.channel_id = cs.call_id
                WHERE ((c.status = 'accepted' AND (cs.status = 'active' OR cs.status IS NULL))
                   OR (c.status = 'pending' AND c.created_at > NOW() - INTERVAL '5 minutes'))
                  AND c.created_at >= NOW() - INTERVAL '1 hour' * $1
                "#,
                hours as i32
            )
            .fetch_one(&self.db)
            .await?
        } else {
            sqlx::query_scalar!(
                r#"
                SELECT COUNT(DISTINCT c.id) as "count!"
                FROM calls c
                LEFT JOIN call_sessions cs ON c.channel_id = cs.call_id
                WHERE (c.status = 'accepted' AND (cs.status = 'active' OR cs.status IS NULL))
                   OR (c.status = 'pending' AND c.created_at > NOW() - INTERVAL '5 minutes')
                "#
            )
            .fetch_one(&self.db)
            .await?
        };

        // Total calls
        let total_calls = if let Some(hours) = time_range_hours {
            sqlx::query_scalar!(
                r#"
                SELECT COUNT(*) as "count!"
                FROM calls c
                WHERE c.created_at >= NOW() - INTERVAL '1 hour' * $1
                "#,
                hours as i32
            )
            .fetch_one(&self.db)
            .await?
        } else {
            sqlx::query_scalar!(
                r#"
                SELECT COUNT(*) as "count!"
                FROM calls c
                "#
            )
            .fetch_one(&self.db)
            .await?
        };

        // Successful calls (accepted calls that ended successfully)
        let successful_calls = if let Some(hours) = time_range_hours {
            sqlx::query_scalar!(
                r#"
                SELECT COUNT(DISTINCT c.id) as "count!"
                FROM calls c
                LEFT JOIN call_sessions cs ON c.channel_id = cs.call_id
                WHERE c.status = 'accepted' 
                  AND (cs.status = 'ended' OR c.status = 'ended')
                  AND c.created_at >= NOW() - INTERVAL '1 hour' * $1
                "#,
                hours as i32
            )
            .fetch_one(&self.db)
            .await?
        } else {
            sqlx::query_scalar!(
                r#"
                SELECT COUNT(DISTINCT c.id) as "count!"
                FROM calls c
                LEFT JOIN call_sessions cs ON c.channel_id = cs.call_id
                WHERE c.status = 'accepted' 
                  AND (cs.status = 'ended' OR c.status = 'ended')
                "#
            )
            .fetch_one(&self.db)
            .await?
        };

        // Missed calls (pending calls that expired or were never answered)
        // Calls with status 'pending' older than 5 minutes
        let missed_calls = if let Some(hours) = time_range_hours {
            sqlx::query_scalar!(
                r#"
                SELECT COUNT(*) as "count!"
                FROM calls c
                WHERE c.status = 'pending' 
                  AND c.created_at < NOW() - INTERVAL '5 minutes'
                  AND c.created_at >= NOW() - INTERVAL '1 hour' * $1
                "#,
                hours as i32
            )
            .fetch_one(&self.db)
            .await?
        } else {
            sqlx::query_scalar!(
                r#"
                SELECT COUNT(*) as "count!"
                FROM calls c
                WHERE c.status = 'pending' 
                  AND c.created_at < NOW() - INTERVAL '5 minutes'
                "#
            )
            .fetch_one(&self.db)
            .await?
        };

        // Declined calls
        let declined_calls = if let Some(hours) = time_range_hours {
            sqlx::query_scalar!(
                r#"
                SELECT COUNT(*) as "count!"
                FROM calls c
                WHERE c.status = 'declined'
                  AND c.created_at >= NOW() - INTERVAL '1 hour' * $1
                "#,
                hours as i32
            )
            .fetch_one(&self.db)
            .await?
        } else {
            sqlx::query_scalar!(
                r#"
                SELECT COUNT(*) as "count!"
                FROM calls c
                WHERE c.status = 'declined'
                "#
            )
            .fetch_one(&self.db)
            .await?
        };

        // Spam calls (if status exists, otherwise 0)
        let spam_calls = if let Some(hours) = time_range_hours {
            sqlx::query_scalar!(
                r#"
                SELECT COUNT(*) as "count!"
                FROM calls c
                WHERE c.status = 'spam'
                  AND c.created_at >= NOW() - INTERVAL '1 hour' * $1
                "#,
                hours as i32
            )
            .fetch_optional(&self.db)
            .await?
            .unwrap_or(0)
        } else {
            sqlx::query_scalar!(
                r#"
                SELECT COUNT(*) as "count!"
                FROM calls c
                WHERE c.status = 'spam'
                "#
            )
            .fetch_optional(&self.db)
            .await?
            .unwrap_or(0)
        };

        Ok(CallStatistics {
            active_calls,
            total_calls,
            successful_calls,
            missed_calls,
            declined_calls,
            spam_calls,
            timestamp: chrono::Utc::now(),
        })
    }

    pub async fn get_call_statistics_by_time(
        &self,
        time_range_hours: i64,
        _interval_minutes: i64,
    ) -> Result<CallStatisticsByTime, AppError> {
        // Get overall statistics
        let statistics = self.get_call_statistics(Some(time_range_hours)).await?;

        // Get time series data for charts
        // Using hourly intervals for simplicity
        let time_series = sqlx::query!(
            r#"
            SELECT 
                date_trunc('hour', created_at) as timestamp,
                COUNT(*)::bigint as total_calls,
                COUNT(*) FILTER (WHERE status = 'accepted')::bigint as successful_calls,
                COUNT(*) FILTER (WHERE status = 'pending' AND created_at < NOW() - INTERVAL '5 minutes')::bigint as missed_calls,
                COUNT(*) FILTER (WHERE status = 'declined')::bigint as declined_calls,
                COUNT(*) FILTER (WHERE status = 'spam')::bigint as spam_calls
            FROM calls
            WHERE created_at >= NOW() - INTERVAL '1 hour' * $1
            GROUP BY date_trunc('hour', created_at)
            ORDER BY timestamp
            "#,
            time_range_hours as i32
        )
        .fetch_all(&self.db)
        .await?;

        let time_series_points: Vec<CallTimeSeriesPoint> = time_series
            .into_iter()
            .filter_map(|row| {
                // date_trunc should always return a value, but handle None case safely
                row.timestamp.map(|ts| CallTimeSeriesPoint {
                    timestamp: ts,
                    total_calls: row.total_calls.unwrap_or(0) as i64,
                    successful_calls: row.successful_calls.unwrap_or(0) as i64,
                    missed_calls: row.missed_calls.unwrap_or(0) as i64,
                    declined_calls: row.declined_calls.unwrap_or(0) as i64,
                    spam_calls: row.spam_calls.unwrap_or(0) as i64,
                })
            })
            .collect();

        Ok(CallStatisticsByTime {
            time_range: format!("{}h", time_range_hours),
            statistics,
            time_series: time_series_points,
        })
    }
}
