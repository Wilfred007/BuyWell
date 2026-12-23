use crate::{config::Config, errors::AppError};
use log::{debug, error};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::{Pool, Postgres};
use std::collections::HashMap;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GranularPermissions {
    pub store_profile: Option<StoreProfilePermissions>,
    pub products: Option<ProductPermissions>,
    pub orders: Option<OrderPermissions>,
    pub requests: Option<RequestPermissions>,
    pub team: Option<TeamPermissions>,
    pub admin: Option<AdminPermissions>,
    pub chat: Option<ChatPermissions>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoreProfilePermissions {
    pub can_view: bool,
    pub can_edit: bool,
    pub can_manage_settings: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProductPermissions {
    pub can_view: bool,
    pub can_create: bool,
    pub can_edit: bool,
    pub can_delete: bool,
    pub can_manage_inventory: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrderPermissions {
    pub can_view: bool,
    pub can_process: bool,
    pub can_cancel: bool,
    pub can_refund: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RequestPermissions {
    pub can_view: bool,
    pub can_approve: bool,
    pub can_reject: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TeamPermissions {
    pub can_view_members: bool,
    pub can_invite_members: bool,
    pub can_remove_members: bool,
    pub can_edit_permissions: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdminPermissions {
    pub can_view_audit_logs: bool,
    pub can_manage_store_settings: bool,
    pub can_delete_store: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatPermissions {
    pub can_view: bool,
    pub can_reply: bool,
    pub can_assign: bool,
    #[serde(default)]
    pub can_edit: bool,
    #[serde(default)]
    pub can_delete: bool,
}

// Unified Simple Permissions struct
#[derive(Debug, Serialize, Deserialize)]
pub struct SimplePermissions {
    pub store_profile: bool,
    pub products: bool,
    pub orders: bool,
    pub requests: bool,
    pub team: bool,
    pub admin: bool,
    pub chat: bool,
}

impl SimplePermissions {
    pub fn expand(&self) -> GranularPermissions {
        GranularPermissions {
            store_profile: if self.store_profile {
                Some(StoreProfilePermissions {
                    can_view: true,
                    can_edit: true,
                    can_manage_settings: true,
                })
            } else {
                None
            },
            products: if self.products {
                Some(ProductPermissions {
                    can_view: true,
                    can_create: true,
                    can_edit: true,
                    can_delete: true,
                    can_manage_inventory: true,
                })
            } else {
                None
            },
            orders: if self.orders {
                Some(OrderPermissions {
                    can_view: true,
                    can_process: true,
                    can_cancel: true,
                    can_refund: true,
                })
            } else {
                None
            },
            requests: if self.requests {
                Some(RequestPermissions {
                    can_view: true,
                    can_approve: true,
                    can_reject: true,
                })
            } else {
                None
            },
            team: if self.team {
                Some(TeamPermissions {
                    can_view_members: true,
                    can_invite_members: true,
                    can_remove_members: true,
                    can_edit_permissions: true,
                })
            } else {
                None
            },
            admin: if self.admin {
                Some(AdminPermissions {
                    can_view_audit_logs: true,
                    can_manage_store_settings: true,
                    can_delete_store: true,
                })
            } else {
                None
            },
            chat: if self.chat {
                Some(ChatPermissions {
                    can_view: true,
                    can_reply: true,
                    can_assign: true,
                    can_edit: true,
                    can_delete: true,
                })
            } else {
                None
            },
        }
    }
}

impl GranularPermissions {
    /// Convert granular permissions to simple permissions
    /// Returns true for a category if any permission in that category is enabled
    pub fn collapse(&self) -> SimplePermissions {
        SimplePermissions {
            store_profile: self.store_profile.is_some(),
            products: self.products.is_some(),
            orders: self.orders.is_some(),
            requests: self.requests.is_some(),
            team: self.team.is_some(),
            admin: self.admin.is_some(),
            chat: self.chat.is_some(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct PermissionService {
    db: Pool<Postgres>,
    config: Config,
    // Cache for frequently accessed permissions
    permission_cache: std::sync::Arc<
        tokio::sync::RwLock<HashMap<String, (GranularPermissions, std::time::Instant)>>,
    >,
}

impl PermissionService {
    pub fn new(db: Pool<Postgres>, config: Config) -> Self {
        Self {
            db,
            config,
            permission_cache: std::sync::Arc::new(tokio::sync::RwLock::new(HashMap::new())),
        }
    }

    /// Get user permissions for a specific store with caching
    pub async fn get_user_permissions(
        &self,
        user_id: Uuid,
        store_id: Uuid,
    ) -> Result<Option<GranularPermissions>, AppError> {
        let cache_key = format!("{}:{}", user_id, store_id);

        // Check cache first (5-minute TTL)
        {
            let cache = self.permission_cache.read().await;
            if let Some((permissions, timestamp)) = cache.get(&cache_key) {
                if timestamp.elapsed().as_secs() < 300 {
                    // 5 minutes
                    debug!("Cache hit for permissions: {}", cache_key);
                    return Ok(Some(permissions.clone()));
                }
            }
        }

        // Check if user is store owner first (fastest path)
        let is_owner = sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM stores WHERE id = $1 AND owner_id = $2)",
        )
        .bind(store_id)
        .bind(user_id)
        .fetch_one(&self.db)
        .await
        .map_err(|e| AppError::DatabaseError(format!("Failed to check store ownership: {}", e)))?;

        if is_owner {
            let owner_permissions = self.get_owner_permissions();
            self.cache_permissions(&cache_key, &owner_permissions).await;
            return Ok(Some(owner_permissions));
        }

        // Check team member permissions
        let permissions_json = sqlx::query_scalar::<_, Option<Value>>(
            "SELECT permissions FROM store_team_members WHERE store_id = $1 AND user_id = $2",
        )
        .bind(store_id)
        .bind(user_id)
        .fetch_optional(&self.db)
        .await
        .map_err(|e| {
            AppError::DatabaseError(format!("Failed to fetch team member permissions: {}", e))
        })?;

        if let Some(Some(permissions_value)) = permissions_json {
            match serde_json::from_value::<GranularPermissions>(permissions_value) {
                Ok(permissions) => {
                    self.cache_permissions(&cache_key, &permissions).await;
                    Ok(Some(permissions))
                }
                Err(e) => {
                    error!(
                        "Failed to deserialize permissions for user {} in store {}: {}",
                        user_id, store_id, e
                    );
                    Err(AppError::SerializationError(format!(
                        "Invalid permission format: {}",
                        e
                    )))
                }
            }
        } else {
            Ok(None)
        }
    }

    /// Validate if user has specific permission
    pub async fn has_permission(
        &self,
        user_id: Uuid,
        store_id: Uuid,
        permission_path: &str,
    ) -> Result<bool, AppError> {
        let permissions = self.get_user_permissions(user_id, store_id).await?;

        match permissions {
            Some(perms) => Ok(self.check_permission_path(&perms, permission_path)),
            None => Ok(false),
        }
    }

    /// Update user permissions (invalidates cache)
    pub async fn update_user_permissions(
        &self,
        user_id: Uuid,
        store_id: Uuid,
        permissions: &GranularPermissions,
        updated_by: Uuid,
    ) -> Result<(), AppError> {
        let permissions_json = serde_json::to_value(permissions).map_err(|e| {
            AppError::SerializationError(format!("Failed to serialize permissions: {}", e))
        })?;

        sqlx::query(
            "UPDATE store_team_members SET permissions = $1, updated_at = NOW() 
             WHERE store_id = $2 AND user_id = $3",
        )
        .bind(permissions_json)
        .bind(store_id)
        .bind(user_id)
        .execute(&self.db)
        .await
        .map_err(|e| AppError::DatabaseError(format!("Failed to update permissions: {}", e)))?;

        // Invalidate cache
        let cache_key = format!("{}:{}", user_id, store_id);
        self.permission_cache.write().await.remove(&cache_key);

        // Log the permission change for audit
        self.log_permission_change(store_id, user_id, updated_by, "permissions_updated")
            .await?;

        Ok(())
    }

    /// Get default permissions for different invitation types
    pub fn get_default_permissions(&self, permission_level: &str) -> GranularPermissions {
        match permission_level {
            "manager" => GranularPermissions {
                store_profile: Some(StoreProfilePermissions {
                    can_view: true,
                    can_edit: true,
                    can_manage_settings: false,
                }),
                products: Some(ProductPermissions {
                    can_view: true,
                    can_create: true,
                    can_edit: true,
                    can_delete: false,
                    can_manage_inventory: true,
                }),
                orders: Some(OrderPermissions {
                    can_view: true,
                    can_process: true,
                    can_cancel: true,
                    can_refund: false,
                }),
                requests: Some(RequestPermissions {
                    can_view: true,
                    can_approve: false,
                    can_reject: false,
                }),
                team: Some(TeamPermissions {
                    can_view_members: true,
                    can_invite_members: false,
                    can_remove_members: false,
                    can_edit_permissions: false,
                }),
                admin: Some(AdminPermissions {
                    can_view_audit_logs: false,
                    can_manage_store_settings: false,
                    can_delete_store: false,
                }),
                chat: Some(ChatPermissions {
                    can_view: true,
                    can_reply: true,
                    can_assign: false,
                    can_edit: true,
                    can_delete: false,
                }),
            },
            "staff" => GranularPermissions {
                store_profile: Some(StoreProfilePermissions {
                    can_view: true,
                    can_edit: false,
                    can_manage_settings: false,
                }),
                products: Some(ProductPermissions {
                    can_view: true,
                    can_create: false,
                    can_edit: false,
                    can_delete: false,
                    can_manage_inventory: false,
                }),
                orders: Some(OrderPermissions {
                    can_view: true,
                    can_process: true,
                    can_cancel: false,
                    can_refund: false,
                }),
                requests: Some(RequestPermissions {
                    can_view: true,
                    can_approve: false,
                    can_reject: false,
                }),
                team: Some(TeamPermissions {
                    can_view_members: false,
                    can_invite_members: false,
                    can_remove_members: false,
                    can_edit_permissions: false,
                }),
                admin: Some(AdminPermissions {
                    can_view_audit_logs: false,
                    can_manage_store_settings: false,
                    can_delete_store: false,
                }),
                chat: Some(ChatPermissions {
                    can_view: true,
                    can_reply: true,
                    can_assign: false,
                    can_edit: false,
                    can_delete: false,
                }),
            },
            _ => self.get_minimal_permissions(),
        }
    }

    /// Get owner permissions (all permissions enabled)
    pub fn get_owner_permissions(&self) -> GranularPermissions {
        GranularPermissions {
            store_profile: Some(StoreProfilePermissions {
                can_view: true,
                can_edit: true,
                can_manage_settings: true,
            }),
            products: Some(ProductPermissions {
                can_view: true,
                can_create: true,
                can_edit: true,
                can_delete: true,
                can_manage_inventory: true,
            }),
            orders: Some(OrderPermissions {
                can_view: true,
                can_process: true,
                can_cancel: true,
                can_refund: true,
            }),
            requests: Some(RequestPermissions {
                can_view: true,
                can_approve: true,
                can_reject: true,
            }),
            team: Some(TeamPermissions {
                can_view_members: true,
                can_invite_members: true,
                can_remove_members: true,
                can_edit_permissions: true,
            }),
            admin: Some(AdminPermissions {
                can_view_audit_logs: true,
                can_manage_store_settings: true,
                can_delete_store: true,
            }),
            chat: Some(ChatPermissions {
                can_view: true,
                can_reply: true,
                can_assign: true,
                can_edit: true,
                can_delete: true,
            }),
        }
    }

    /// Get minimal permissions (view-only)
    fn get_minimal_permissions(&self) -> GranularPermissions {
        GranularPermissions {
            store_profile: Some(StoreProfilePermissions {
                can_view: true,
                can_edit: false,
                can_manage_settings: false,
            }),
            products: Some(ProductPermissions {
                can_view: true,
                can_create: false,
                can_edit: false,
                can_delete: false,
                can_manage_inventory: false,
            }),
            orders: Some(OrderPermissions {
                can_view: false,
                can_process: false,
                can_cancel: false,
                can_refund: false,
            }),
            requests: Some(RequestPermissions {
                can_view: false,
                can_approve: false,
                can_reject: false,
            }),
            team: Some(TeamPermissions {
                can_view_members: false,
                can_invite_members: false,
                can_remove_members: false,
                can_edit_permissions: false,
            }),
            admin: Some(AdminPermissions {
                can_view_audit_logs: false,
                can_manage_store_settings: false,
                can_delete_store: false,
            }),
            chat: Some(ChatPermissions {
                can_view: false,
                can_reply: false,
                can_assign: false,
                can_edit: false,
                can_delete: false,
            }),
        }
    }

    /// Check specific permission path (e.g., "products.can_edit")
    fn check_permission_path(&self, permissions: &GranularPermissions, path: &str) -> bool {
        let parts: Vec<&str> = path.split('.').collect();
        if parts.len() != 2 {
            return false;
        }

        match (parts[0], parts[1]) {
            ("store_profile", "can_view") => permissions
                .store_profile
                .as_ref()
                .map_or(false, |p| p.can_view),
            ("store_profile", "can_edit") => permissions
                .store_profile
                .as_ref()
                .map_or(false, |p| p.can_edit),
            ("store_profile", "can_manage_settings") => permissions
                .store_profile
                .as_ref()
                .map_or(false, |p| p.can_manage_settings),
            ("products", "can_view") => permissions.products.as_ref().map_or(false, |p| p.can_view),
            ("products", "can_create") => permissions
                .products
                .as_ref()
                .map_or(false, |p| p.can_create),
            ("products", "can_edit") => permissions.products.as_ref().map_or(false, |p| p.can_edit),
            ("products", "can_delete") => permissions
                .products
                .as_ref()
                .map_or(false, |p| p.can_delete),
            ("products", "can_manage_inventory") => permissions
                .products
                .as_ref()
                .map_or(false, |p| p.can_manage_inventory),
            ("orders", "can_view") => permissions.orders.as_ref().map_or(false, |p| p.can_view),
            ("orders", "can_process") => {
                permissions.orders.as_ref().map_or(false, |p| p.can_process)
            }
            ("orders", "can_cancel") => permissions.orders.as_ref().map_or(false, |p| p.can_cancel),
            ("orders", "can_refund") => permissions.orders.as_ref().map_or(false, |p| p.can_refund),
            ("requests", "can_view") => permissions.requests.as_ref().map_or(false, |p| p.can_view),
            ("requests", "can_approve") => permissions
                .requests
                .as_ref()
                .map_or(false, |p| p.can_approve),
            ("requests", "can_reject") => permissions
                .requests
                .as_ref()
                .map_or(false, |p| p.can_reject),
            ("team", "can_view_members") => permissions
                .team
                .as_ref()
                .map_or(false, |p| p.can_view_members),
            ("team", "can_invite_members") => permissions
                .team
                .as_ref()
                .map_or(false, |p| p.can_invite_members),
            ("team", "can_remove_members") => permissions
                .team
                .as_ref()
                .map_or(false, |p| p.can_remove_members),
            ("team", "can_edit_permissions") => permissions
                .team
                .as_ref()
                .map_or(false, |p| p.can_edit_permissions),
            ("admin", "can_view_audit_logs") => permissions
                .admin
                .as_ref()
                .map_or(false, |p| p.can_view_audit_logs),
            ("admin", "can_manage_store_settings") => permissions
                .admin
                .as_ref()
                .map_or(false, |p| p.can_manage_store_settings),
            ("admin", "can_delete_store") => permissions
                .admin
                .as_ref()
                .map_or(false, |p| p.can_delete_store),
            ("chat", "can_view") => permissions.chat.as_ref().map_or(false, |p| p.can_view),
            ("chat", "can_reply") => permissions.chat.as_ref().map_or(false, |p| p.can_reply),
            ("chat", "can_assign") => permissions.chat.as_ref().map_or(false, |p| p.can_assign),
            ("chat", "can_edit") => permissions.chat.as_ref().map_or(false, |p| p.can_edit),
            ("chat", "can_delete") => permissions.chat.as_ref().map_or(false, |p| p.can_delete),
            _ => false,
        }
    }

    /// Cache permissions with timestamp
    async fn cache_permissions(&self, cache_key: &str, permissions: &GranularPermissions) {
        let mut cache = self.permission_cache.write().await;
        cache.insert(
            cache_key.to_string(),
            (permissions.clone(), std::time::Instant::now()),
        );

        // Clean old entries if cache is getting large
        if cache.len() > 1000 {
            let _now = std::time::Instant::now();
            cache.retain(|_, (_, timestamp)| timestamp.elapsed().as_secs() < 300);
        }
    }

    /// Log permission changes for audit trail
    async fn log_permission_change(
        &self,
        store_id: Uuid,
        target_user_id: Uuid,
        changed_by: Uuid,
        action: &str,
    ) -> Result<(), AppError> {
        sqlx::query(
            "INSERT INTO store_audit_logs (store_id, user_id, action, entity_type, entity_id, metadata, created_at) 
             VALUES ($1, $2, $3, $4, $5, $6, NOW())",
        )
        .bind(store_id)
        .bind(changed_by)
        .bind(action)
        .bind("team_member")
        .bind(target_user_id)
        .bind(json!({
            "target_user_id": target_user_id,
            "action": action
        }))
        .execute(&self.db)
        .await
        .map_err(|e| AppError::DatabaseError(format!("Failed to log permission change: {}", e)))?;

        Ok(())
    }

    /// Clear all cached permissions (useful for testing or manual cache invalidation)
    pub async fn clear_permission_cache(&self) {
        self.permission_cache.write().await.clear();
    }
}
