use crate::config::Config;
use crate::errors::AppError;
use crate::models::cart::{
    AddServiceToCartRequest, AddToCartRequest, Cart, CartItemResponse, CartResponse,
    CartSummaryResponse, ServiceQuote, ServiceQuoteResponse, SetServiceQuoteRequest,
    UpdateCartItemRequest,
};
use crate::models::product::Product;
use crate::services::cloudflare_service::CloudflareService;
use bigdecimal::{BigDecimal, ToPrimitive};
use chrono::{DateTime, Duration, Utc};
use num_traits::FromPrimitive;
use sqlx::PgPool;
use uuid::Uuid;

pub struct CartService;

#[derive(sqlx::FromRow)]
struct CartDataRow {
    cart_id: i32,
    store_id: Uuid,
    store_name: String,
    cart_created_at: DateTime<Utc>,
    cart_updated_at: DateTime<Utc>,
    item_id: Option<i32>,
    product_id: Option<i32>,
    service_id: Option<i32>,
    quantity: Option<i32>,
    unit_price: Option<BigDecimal>,
    product_name: Option<String>,
    service_name: Option<String>,
    product_image_id: Option<String>,
    is_service: Option<bool>,
    awaiting_quote: Option<bool>,
}

impl CartService {
    pub async fn add_to_cart(
        db: &PgPool,
        user_id: Uuid,
        store_id: Uuid,
        req: AddToCartRequest,
        config: &Config,
    ) -> Result<CartItemResponse, AppError> {
        let cloudflare_service = CloudflareService::new(config.clone());

        let mut tx = db.begin().await?;

        let product = sqlx::query_as!(
            Product,
            "SELECT id, store_id as \"store_id: Uuid\", 
            product_name, price, category_id, status, quantity,
            description, created_at, updated_at, needs_typesense_sync, last_synced_at,
            approval_status, approval_reason, approved_by, approved_at
             FROM products WHERE id = $1 AND store_id = $2 AND status = 'Available'",
            req.product_id,
            store_id
        )
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| AppError::NotFoundError("Product not found or unavailable".to_string()))?;

        let cart = sqlx::query_as!(
            Cart,
            r#"
            INSERT INTO carts (user_id, store_id)
            VALUES ($1, $2)
            ON CONFLICT (user_id, store_id)
            DO UPDATE SET updated_at = NOW()
            RETURNING *
            "#,
            user_id,
            store_id
        )
        .fetch_one(&mut *tx)
        .await?;

        let cart_item = sqlx::query!(
            r#"
            INSERT INTO cart_items (cart_id, product_id, quantity, price, is_service, awaiting_quote)
            VALUES ($1, $2, $3, $4, false, false)
            ON CONFLICT (cart_id, product_id)
            DO UPDATE SET 
                quantity = cart_items.quantity + EXCLUDED.quantity,
                updated_at = NOW()
            RETURNING id, cart_id, product_id, service_id, quantity, price, created_at, updated_at, 
                      is_service, awaiting_quote, quoted_price
            "#,
            cart.id,
            req.product_id,
            req.quantity,
            BigDecimal::from_f64(product.price).unwrap_or_default()
        )
        .fetch_one(&mut *tx)
        .await?;

        // Query for product image
        let product_image_id = sqlx::query_scalar!(
            "SELECT image_id FROM product_images WHERE product_id = $1 AND display_order = 0",
            req.product_id
        )
        .fetch_optional(&mut *tx)
        .await?;

        tx.commit().await?;

        let total_price = cart_item.price.clone() * BigDecimal::from(cart_item.quantity);

        // Get product image URL if available
        let product_image_url = product_image_id
            .as_ref()
            .map(|id| cloudflare_service.get_image_url(id));

        Ok(CartItemResponse {
            id: cart_item.id,
            product_id: Some(cart_item.product_id.unwrap()),
            service_id: None,
            product_name: Some(product.product_name),
            service_name: None,
            product_image_id: product_image_url,
            quantity: cart_item.quantity,
            unit_price: cart_item.price.clone(),
            total_price,
            store_id,
            is_service: false,
            awaiting_quote: false,
        })
    }

    pub async fn get_user_cart(
        db: &PgPool,
        user_id: Uuid,
        config: &Config,
    ) -> Result<CartSummaryResponse, AppError> {
        let cloudflare_service = CloudflareService::new(config.clone());

        let cart_data = sqlx::query_as!(
            CartDataRow,
            r#"
            SELECT 
                c.id as cart_id,
                c.store_id,
                s.name as store_name,
                c.created_at as cart_created_at,
                c.updated_at as cart_updated_at,
                ci.id as item_id,
                ci.product_id,
                ci.service_id,
                ci.quantity,
                ci.price as unit_price,
                p.product_name as "product_name?",
                srv.service_name as "service_name?",
                pi.image_id as "product_image_id?",
                ci.is_service,
                ci.awaiting_quote
            FROM carts c
            JOIN stores s ON c.store_id = s.id
            LEFT JOIN cart_items ci ON c.id = ci.cart_id
            LEFT JOIN products p ON ci.product_id = p.id
            LEFT JOIN services srv ON ci.service_id = srv.id
            LEFT JOIN product_images pi ON p.id = pi.product_id AND pi.display_order = 0
            WHERE c.user_id = $1
            ORDER BY c.store_id, ci.id
            "#,
            user_id
        )
        .fetch_all(db)
        .await?;

        let mut carts = Vec::new();
        let mut current_cart: Option<CartResponse> = None;
        let mut grand_total = BigDecimal::from(0);

        for row in cart_data {
            if current_cart.is_none() || current_cart.as_ref().unwrap().id != row.cart_id {
                if let Some(cart) = current_cart.take() {
                    carts.push(cart);
                }

                current_cart = Some(CartResponse {
                    id: row.cart_id,
                    store_id: row.store_id,
                    store_name: row.store_name,
                    items: Vec::new(),
                    total_items: 0,
                    total_amount: BigDecimal::from(0),
                    created_at: row.cart_created_at,
                    updated_at: row.cart_updated_at,
                });
            }

            if let (
                Some(item_id),
                Some(quantity),
                Some(unit_price),
            ) = (
                row.item_id,
                row.quantity,
                row.unit_price,
            ) {
                let total_price = unit_price.clone() * BigDecimal::from(quantity);
                let is_service = row.is_service.unwrap_or(false);
                let awaiting_quote = row.awaiting_quote.unwrap_or(false);

                // Convert image ID to full Cloudflare URL
                let product_image_url = row
                    .product_image_id
                    .as_ref()
                    .map(|id| cloudflare_service.get_image_url(id));

                if let Some(ref mut cart) = current_cart {
                    cart.items.push(CartItemResponse {
                        id: item_id,
                        product_id: row.product_id,
                        service_id: row.service_id,
                        product_name: row.product_name,
                        service_name: row.service_name,
                        product_image_id: product_image_url,
                        quantity,
                        unit_price,
                        total_price: total_price.clone(),
                        store_id: row.store_id,
                        is_service,
                        awaiting_quote,
                    });
                    cart.total_items += quantity;
                    cart.total_amount += total_price.clone();
                    grand_total += total_price;
                }
            }
        }

        if let Some(cart) = current_cart {
            carts.push(cart);
        }

        Ok(CartSummaryResponse {
            total_carts: carts.len() as i32,
            grand_total,
            carts,
        })
    }

    /// Get customer's cart for a specific store (for vendor to view)
    pub async fn get_customer_cart_for_vendor(
        db: &PgPool,
        vendor_id: Uuid,
        store_id: Uuid,
        customer_id: Uuid,
        config: &Config,
    ) -> Result<CartResponse, AppError> {
        // Verify vendor owns the store
        let store_owner = sqlx::query_scalar!(
            "SELECT owner_id FROM stores WHERE id = $1",
            store_id
        )
        .fetch_optional(db)
        .await?
        .ok_or(AppError::NotFoundError("Store not found".to_string()))?;

        if store_owner != vendor_id {
            return Err(AppError::AuthorizationError(
                "You are not the owner of this store".to_string(),
            ));
        }

        let cloudflare_service = CloudflareService::new(config.clone());

        // Get cart for this customer and store
        let cart_data = sqlx::query_as!(
            CartDataRow,
            r#"
            SELECT 
                c.id as cart_id,
                c.store_id,
                s.name as store_name,
                c.created_at as cart_created_at,
                c.updated_at as cart_updated_at,
                ci.id as item_id,
                ci.product_id,
                ci.service_id,
                ci.quantity,
                ci.price as unit_price,
                p.product_name as "product_name?",
                srv.service_name as "service_name?",
                pi.image_id as "product_image_id?",
                ci.is_service,
                ci.awaiting_quote
            FROM carts c
            JOIN stores s ON c.store_id = s.id
            LEFT JOIN cart_items ci ON c.id = ci.cart_id
            LEFT JOIN products p ON ci.product_id = p.id
            LEFT JOIN services srv ON ci.service_id = srv.id
            LEFT JOIN product_images pi ON p.id = pi.product_id AND pi.display_order = 0
            WHERE c.user_id = $1 AND c.store_id = $2
            ORDER BY ci.id
            "#,
            customer_id,
            store_id
        )
        .fetch_all(db)
        .await?;

        if cart_data.is_empty() {
            return Err(AppError::NotFoundError(
                "Customer has no cart for this store".to_string(),
            ));
        }

        let first_row = &cart_data[0];
        let mut cart = CartResponse {
            id: first_row.cart_id,
            store_id: first_row.store_id,
            store_name: first_row.store_name.clone(),
            items: Vec::new(),
            total_items: 0,
            total_amount: BigDecimal::from(0),
            created_at: first_row.cart_created_at,
            updated_at: first_row.cart_updated_at,
        };

        for row in cart_data {
            if let (Some(item_id), Some(quantity), Some(unit_price)) =
                (row.item_id, row.quantity, row.unit_price)
            {
                let total_price = unit_price.clone() * BigDecimal::from(quantity);
                let is_service = row.is_service.unwrap_or(false);
                let awaiting_quote = row.awaiting_quote.unwrap_or(false);

                let product_image_url = row
                    .product_image_id
                    .as_ref()
                    .map(|id| cloudflare_service.get_image_url(id));

                cart.items.push(CartItemResponse {
                    id: item_id,
                    product_id: row.product_id,
                    service_id: row.service_id,
                    product_name: row.product_name,
                    service_name: row.service_name,
                    product_image_id: product_image_url,
                    quantity,
                    unit_price,
                    total_price: total_price.clone(),
                    store_id: row.store_id,
                    is_service,
                    awaiting_quote,
                });
                cart.total_items += quantity;
                cart.total_amount += total_price;
            }
        }

        Ok(cart)
    }

    pub async fn update_cart_item(
        db: &PgPool,
        user_id: Uuid,
        item_id: i32,
        req: UpdateCartItemRequest,
    ) -> Result<CartItemResponse, AppError> {
        let mut tx = db.begin().await?;

        let updated_item = sqlx::query!(
            r#"
            UPDATE cart_items 
            SET quantity = $1, updated_at = NOW()
            FROM carts c
            WHERE cart_items.id = $2 
                AND cart_items.cart_id = c.id 
                AND c.user_id = $3
            RETURNING cart_items.id, cart_items.cart_id, cart_items.product_id, 
                     cart_items.quantity, cart_items.price, c.store_id
            "#,
            req.quantity,
            item_id,
            user_id
        )
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| AppError::NotFoundError("Cart item not found".to_string()))?;

        let product = sqlx::query_as!(
            Product,
            "SELECT id, store_id as \"store_id: Uuid\", 
            product_name, price, category_id, status, quantity, description, 
            last_synced_at, needs_typesense_sync, 
            created_at, updated_at,
            approval_status, approval_reason, approved_by, approved_at
            FROM products WHERE id = $1",
            updated_item.product_id
        )
        .fetch_one(&mut *tx)
        .await?;

        tx.commit().await?;

        let unit_price = updated_item.price.clone();
        let total_price = unit_price.clone() * BigDecimal::from(updated_item.quantity);

        Ok(CartItemResponse {
            id: updated_item.id,
            product_id: Some(updated_item.product_id.unwrap()),
            service_id: None,
            product_name: Some(product.product_name),
            service_name: None,
            product_image_id: None,
            quantity: updated_item.quantity,
            unit_price,
            total_price,
            store_id: updated_item.store_id,
            is_service: false,
            awaiting_quote: false,
        })
    }

    pub async fn remove_cart_item(
        db: &PgPool,
        user_id: Uuid,
        item_id: i32,
    ) -> Result<(), AppError> {
        let result = sqlx::query!(
            r#"
            DELETE FROM cart_items 
            USING carts c
            WHERE cart_items.id = $1 
                AND cart_items.cart_id = c.id 
                AND c.user_id = $2
            "#,
            item_id,
            user_id
        )
        .execute(db)
        .await?;

        if result.rows_affected() == 0 {
            return Err(AppError::NotFoundError("Cart item not found".to_string()));
        }

        Ok(())
    }

    pub async fn clear_cart(
        db: &PgPool,
        user_id: Uuid,
        store_id: Option<Uuid>,
    ) -> Result<(), AppError> {
        if let Some(store_id) = store_id {
            sqlx::query!(
                "DELETE FROM cart_items USING carts c WHERE cart_items.cart_id = c.id AND c.user_id = $1 AND c.store_id = $2",
                user_id,
                store_id
            )
            .execute(db)
            .await?;
        } else {
            sqlx::query!(
                "DELETE FROM cart_items USING carts c WHERE cart_items.cart_id = c.id AND c.user_id = $1",
                user_id
            )
            .execute(db)
            .await?;
        }

        Ok(())
    }

    pub async fn checkout_cart(
        db: &PgPool,
        user_id: Uuid,
        store_id: Uuid,
    ) -> Result<String, AppError> {
        let mut tx = db.begin().await?;

        // First, get the store owner_id
        let store_owner = sqlx::query_scalar!(
            "SELECT owner_id FROM stores WHERE id = $1 AND status = 'active'",
            store_id
        )
        .fetch_optional(&mut *tx)
        .await?;

        let seller_id = match store_owner {
            Some(owner_id) => owner_id,
            None => {
                return Err(AppError::BadRequestError(
                    "Store not found or inactive".to_string(),
                ))
            }
        };

        let cart_items = sqlx::query!(
            r#"
        SELECT ci.*, p.product_name, p.status, s.service_name, 
               sq.quoted_price as validated_quote
        FROM cart_items ci
        JOIN carts c ON ci.cart_id = c.id
        LEFT JOIN products p ON ci.product_id = p.id
        LEFT JOIN services s ON ci.service_id = s.id
        LEFT JOIN service_quotes sq ON ci.id = sq.cart_item_id AND sq.customer_id = $1 AND sq.store_id = $2
        WHERE c.user_id = $1 AND c.store_id = $2
        "#,
            user_id,
            store_id
        )
        .fetch_all(&mut *tx)
        .await?;

        if cart_items.is_empty() {
            return Err(AppError::BadRequestError("Cart is empty".to_string()));
        }

        let mut total = BigDecimal::from(0);

        for item in &cart_items {
            // Check if service is awaiting quote
            if item.is_service.unwrap_or(false) && item.awaiting_quote.unwrap_or(false) {
                return Err(AppError::BadRequestError(
                    "Cannot checkout: Some services are awaiting vendor quotes".to_string(),
                ));
            }

            // For services, ALWAYS use the validated quote from service_quotes table
            let item_price = if item.is_service.unwrap_or(false) {
                // For services, use validated_quote from service_quotes
                item.validated_quote.clone()
            } else {
                // For products, check availability
                if &item.status != "Available" {
                    return Err(AppError::BadRequestError(format!(
                        "Product '{}' is no longer available",
                        &item.product_name
                    )));
                }
                item.price.clone()
            };

            total += item_price * BigDecimal::from(item.quantity);
        }

        let total_f64 = total.to_f64().unwrap_or(0.0);

        let payment_request_id = sqlx::query_scalar!(
            r#"
        INSERT INTO payment_requests (buyer_id, seller_id, amount, status, metadata)
        VALUES ($1, $2, $3, 'pending', $4)
        RETURNING id
        "#,
            user_id,
            seller_id, // Use seller_id (store owner) instead of store_id
            total_f64,
            serde_json::json!({
                "description": format!("Cart checkout for store {}", store_id),
                "currency": "NGN",
                "store_id": store_id  // Keep store_id in metadata for reference
            })
        )
        .fetch_one(&mut *tx)
        .await?;

        sqlx::query!(
        "DELETE FROM cart_items USING carts c WHERE cart_items.cart_id = c.id AND c.user_id = $1 AND c.store_id = $2",
        user_id,
        store_id
    )
    .execute(&mut *tx)
    .await?;

        tx.commit().await?;

        Ok(payment_request_id.to_string())
    }

    /// Add a service to cart (for negotiable/hourly services)
    pub async fn add_service_to_cart(
        db: &PgPool,
        user_id: Uuid,
        store_id: Uuid,
        req: AddServiceToCartRequest,
        config: &crate::config::Config,
    ) -> Result<CartItemResponse, AppError> {
        let cloudflare_service = CloudflareService::new(config.clone());

        let mut tx = db.begin().await?;

        // Validate service exists and belongs to store
        let service = sqlx::query!(
            r#"
            SELECT id, service_name, pricing_type, status
            FROM services 
            WHERE id = $1 AND store_id = $2 AND status = 'Available'
            "#,
            req.service_id,
            store_id
        )
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| AppError::NotFoundError("Service not found or unavailable".to_string()))?;

        // Check if pricing type requires quote (hourly or range)
        let requires_quote = service.pricing_type == "hourly" || service.pricing_type == "range";

        // Create or get cart
        let cart = sqlx::query_as!(
            Cart,
            r#"
            INSERT INTO carts (user_id, store_id)
            VALUES ($1, $2)
            ON CONFLICT (user_id, store_id)
            DO UPDATE SET updated_at = NOW()
            RETURNING *
            "#,
            user_id,
            store_id
        )
        .fetch_one(&mut *tx)
        .await?;

        // Add service to cart with price = 0 if awaiting quote
        let cart_item = sqlx::query!(
            r#"
            INSERT INTO cart_items (cart_id, service_id, quantity, price, is_service, awaiting_quote)
            VALUES ($1, $2, $3, $4, true, $5)
            RETURNING id, cart_id, product_id, service_id, quantity, price, created_at, updated_at,
                      is_service, awaiting_quote, quoted_price
            "#,
            cart.id,
            req.service_id,
            req.quantity,
            BigDecimal::from(0),
            requires_quote
        )
        .fetch_one(&mut *tx)
        .await?;

        // Get service image if available
        let service_image_id = sqlx::query_scalar!(
            "SELECT image_id FROM service_images WHERE service_id = $1 ORDER BY image_order LIMIT 1",
            req.service_id
        )
        .fetch_optional(&mut *tx)
        .await?;

        tx.commit().await?;

        let service_image_url = service_image_id
            .as_ref()
            .map(|id| cloudflare_service.get_image_url(id));

        Ok(CartItemResponse {
            id: cart_item.id,
            product_id: None,
            service_id: Some(req.service_id),
            product_name: None,
            service_name: Some(service.service_name),
            product_image_id: service_image_url,
            quantity: cart_item.quantity,
            unit_price: cart_item.price.clone(),
            total_price: cart_item.price.clone() * BigDecimal::from(cart_item.quantity),
            store_id,
            is_service: true,
            awaiting_quote: requires_quote,
        })
    }

    /// Set a quote for a service in cart (called via WebSocket or REST)
    pub async fn set_service_quote(
        db: &PgPool,
        req: SetServiceQuoteRequest,
        vendor_user_id: Uuid,
    ) -> Result<ServiceQuoteResponse, AppError> {
        let mut tx = db.begin().await?;

        let store_id = Uuid::parse_str(&req.store_id)
            .map_err(|_| AppError::ValidationError("Invalid store_id format".to_string()))?;
        let customer_id = Uuid::parse_str(&req.customer_id)
            .map_err(|_| AppError::ValidationError("Invalid customer_id format".to_string()))?;
        let vendor_id = Uuid::parse_str(&req.vendor_id)
            .map_err(|_| AppError::ValidationError("Invalid vendor_id format".to_string()))?;

        // 1. Validate vendor owns the store
        let store_owner = sqlx::query_scalar!(
            "SELECT owner_id FROM stores WHERE id = $1",
            store_id
        )
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(AppError::NotFoundError("Store not found".to_string()))?;

        if store_owner != vendor_user_id {
            return Err(AppError::AuthorizationError(
                "You are not the owner of this store".to_string(),
            ));
        }

        // 2. Validate item_id belongs to customer and is awaiting quote
        let cart_item = sqlx::query!(
            r#"
            SELECT ci.id, ci.service_id, ci.awaiting_quote, c.user_id, s.service_name
            FROM cart_items ci
            JOIN carts c ON ci.cart_id = c.id
            JOIN services s ON ci.service_id = s.id
            WHERE ci.id = $1 AND ci.is_service = true
            "#,
            req.item_id
        )
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(AppError::NotFoundError("Cart item not found".to_string()))?;

        if cart_item.user_id != customer_id {
            return Err(AppError::ValidationError(
                "Cart item does not belong to specified customer".to_string(),
            ));
        }

        if cart_item.service_id != Some(req.service_id) {
            return Err(AppError::ValidationError(
                "Service ID mismatch".to_string(),
            ));
        }

        // 3. Save/update quote (upsert using cart_item_id + customer_id + store_id as composite unique key)
        let expires_at = (Utc::now() + Duration::hours(24)).naive_utc();
        let quoted_price = BigDecimal::from_f64(req.final_price)
            .ok_or(AppError::ValidationError("Invalid price value".to_string()))?;

        // Note: final_price is an alias for quoted_price (both columns exist for API compatibility)
        let quote = sqlx::query_as!(
            ServiceQuote,
            r#"
            INSERT INTO service_quotes 
            (cart_item_id, service_id, customer_id, vendor_id, store_id, quoted_price, final_price, vendor_message, expires_at)
            VALUES ($1, $2, $3, $4, $5, $6, $6, $7, $8)
            ON CONFLICT (cart_item_id, customer_id, store_id) 
            DO UPDATE SET 
                quoted_price = EXCLUDED.quoted_price,
                final_price = EXCLUDED.final_price,
                vendor_message = EXCLUDED.vendor_message,
                updated_at = NOW(),
                expires_at = EXCLUDED.expires_at,
                status = 'pending'
            RETURNING *
            "#,
            req.item_id,
            req.service_id,
            customer_id,
            vendor_id,
            store_id,
            quoted_price,
            req.vendor_message,
            expires_at
        )
        .fetch_one(&mut *tx)
        .await?;

        // 4. Update cart_item with quoted price
        sqlx::query!(
            r#"
            UPDATE cart_items 
            SET quoted_price = $1, awaiting_quote = false, price = $1, updated_at = NOW()
            WHERE id = $2
            "#,
            quoted_price,
            req.item_id
        )
        .execute(&mut *tx)
        .await?;

        tx.commit().await?;

        Ok(ServiceQuoteResponse {
            item_id: quote.cart_item_id,
            service_id: quote.service_id,
            service_name: cart_item.service_name,
            quoted_price: quote.quoted_price.to_f64().unwrap_or(0.0),
            vendor_message: quote.vendor_message,
            status: quote.status.unwrap_or_else(|| "pending".to_string()),
            expires_at: quote.expires_at.map(|dt| DateTime::<Utc>::from_naive_utc_and_offset(dt, Utc).to_rfc3339()),
            set_at: quote.created_at.map(|dt| DateTime::<Utc>::from_naive_utc_and_offset(dt, Utc).to_rfc3339()).unwrap_or_else(|| Utc::now().to_rfc3339()),
        })
    }

    /// Get a service quote by item_id (REST fallback for offline recovery)
    pub async fn get_service_quote(
        db: &PgPool,
        item_id: i32,
        user_id: Uuid,
    ) -> Result<ServiceQuoteResponse, AppError> {
        let quote = sqlx::query!(
            r#"
            SELECT sq.*, s.service_name
            FROM service_quotes sq
            JOIN cart_items ci ON sq.cart_item_id = ci.id
            JOIN carts c ON ci.cart_id = c.id
            JOIN services s ON sq.service_id = s.id
            WHERE sq.cart_item_id = $1 AND c.user_id = $2
            "#,
            item_id,
            user_id
        )
        .fetch_optional(db)
        .await?
        .ok_or(AppError::NotFoundError("Quote not found".to_string()))?;

        Ok(ServiceQuoteResponse {
            item_id: quote.cart_item_id,
            service_id: quote.service_id,
            service_name: quote.service_name,
            quoted_price: quote.quoted_price.to_f64().unwrap_or(0.0),
            vendor_message: quote.vendor_message,
            status: quote.status.unwrap_or_else(|| "pending".to_string()),
            expires_at: quote.expires_at.map(|dt| DateTime::<Utc>::from_naive_utc_and_offset(dt, Utc).to_rfc3339()),
            set_at: quote.created_at.map(|dt| DateTime::<Utc>::from_naive_utc_and_offset(dt, Utc).to_rfc3339()).unwrap_or_else(|| Utc::now().to_rfc3339()),
        })
    }
}
