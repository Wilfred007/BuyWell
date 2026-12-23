use crate::models::interaction::{InteractionType, ProductInteractionType};
use crate::services::user_interaction_service::UserInteractionService;
use actix_web::{
    dev::{forward_ready, Service, ServiceRequest, ServiceResponse, Transform},
    Error, HttpMessage, Result,
};
use futures_util::future::LocalBoxFuture;
use regex::Regex;
use std::collections::HashMap;
use std::{
    future::{ready, Ready},
    sync::Arc,
};
use tracing::{error, info, warn};
use uuid::Uuid;

pub struct InteractionTracking {
    interaction_service: Arc<UserInteractionService>,
}

impl InteractionTracking {
    pub fn new(interaction_service: Arc<UserInteractionService>) -> Self {
        Self {
            interaction_service,
        }
    }
}

impl<S, B> Transform<S, ServiceRequest> for InteractionTracking
where
    S: Service<ServiceRequest, Response = ServiceResponse<B>, Error = Error> + 'static,
    S::Future: 'static,
    B: 'static,
{
    type Response = ServiceResponse<B>;
    type Error = Error;
    type InitError = ();
    type Transform = InteractionTrackingMiddleware<S>;
    type Future = Ready<Result<Self::Transform, Self::InitError>>;

    fn new_transform(&self, service: S) -> Self::Future {
        ready(Ok(InteractionTrackingMiddleware {
            service: Arc::new(service),
            interaction_service: self.interaction_service.clone(),
        }))
    }
}

pub struct InteractionTrackingMiddleware<S> {
    service: Arc<S>,
    interaction_service: Arc<UserInteractionService>,
}

impl<S, B> Service<ServiceRequest> for InteractionTrackingMiddleware<S>
where
    S: Service<ServiceRequest, Response = ServiceResponse<B>, Error = Error> + 'static,
    S::Future: 'static,
    B: 'static,
{
    type Response = ServiceResponse<B>;
    type Error = Error;
    type Future = LocalBoxFuture<'static, Result<Self::Response, Self::Error>>;

    forward_ready!(service);

    fn call(&self, req: ServiceRequest) -> Self::Future {
        let service = self.service.clone();
        let interaction_service = self.interaction_service.clone();

        Box::pin(async move {
            // Extract interaction data before processing the request
            let interaction_data = extract_interaction_data(&req);

            // Process the request
            let res = service.call(req).await?;

            // Track interaction after successful response (status 200-299)
            if res.status().is_success() {
                if let Some(data) = interaction_data {
                    tokio::spawn(async move {
                        if let Err(e) = track_interaction(interaction_service, data).await {
                            error!("Failed to track interaction: {}", e);
                        }
                    });
                }
            }

            Ok(res)
        })
    }
}

#[derive(Debug, Clone)]
struct InteractionData {
    user_id: Option<Uuid>,
    store_id: Option<Uuid>,
    product_id: Option<i32>,
    interaction_type: Option<InteractionType>,
    product_interaction_type: Option<ProductInteractionType>,
    search_query: Option<String>,
    user_agent: Option<String>,
    ip_address: Option<String>,
}

fn extract_interaction_data(req: &ServiceRequest) -> Option<InteractionData> {
    let path = req.path();
    let method = req.method().as_str();
    let query_string = req.query_string();

    // Parse query parameters
    let query_params = parse_query_params(query_string);

    // Extract user ID from request extensions (set by auth middleware)
    let user_id = req.extensions().get::<Uuid>().copied();

    // Extract user agent and IP
    let user_agent = req
        .headers()
        .get("user-agent")
        .and_then(|h| h.to_str().ok())
        .map(|s| s.to_string());

    let ip_address = req
        .connection_info()
        .realip_remote_addr()
        .map(|s| s.to_string());

    // Define regex patterns for route matching
    let store_view_regex = Regex::new(r"^/v1/stores/([0-9a-f-]{36})/?$").unwrap();
    let product_view_regex = Regex::new(r"^/v1/products/([0-9a-f-]{36})/?$").unwrap();
    let store_products_regex = Regex::new(r"^/v1/stores/([0-9a-f-]{36})/products/?$").unwrap();
    let product_purchase_regex = Regex::new(r"^/v1/orders/?$").unwrap();
    let search_regex = Regex::new(r"^/v1/search/?$").unwrap();

    match (method, path) {
        // Store view tracking
        ("GET", path) if store_view_regex.is_match(path) => {
            if let Some(captures) = store_view_regex.captures(path) {
                if let Some(store_id_str) = captures.get(1) {
                    if let Ok(store_id) = Uuid::parse_str(store_id_str.as_str()) {
                        return Some(InteractionData {
                            user_id,
                            store_id: Some(store_id),
                            product_id: None,
                            interaction_type: Some(InteractionType::View),
                            product_interaction_type: None,
                            search_query: None,
                            user_agent,
                            ip_address,
                        });
                    }
                }
            }
        }

        // Product view tracking
        ("GET", path) if product_view_regex.is_match(path) => {
            if let Some(captures) = product_view_regex.captures(path) {
                if let Some(product_id_str) = captures.get(1) {
                    if let Ok(product_id) = product_id_str.as_str().parse::<i32>() {
                        return Some(InteractionData {
                            user_id,
                            store_id: None, // Will be resolved from product
                            product_id: Some(product_id),
                            interaction_type: None,
                            product_interaction_type: Some(ProductInteractionType::View),
                            search_query: None,
                            user_agent,
                            ip_address,
                        });
                    }
                }
            }
        }

        // Store products browsing
        ("GET", path) if store_products_regex.is_match(path) => {
            if let Some(captures) = store_products_regex.captures(path) {
                if let Some(store_id_str) = captures.get(1) {
                    if let Ok(store_id) = Uuid::parse_str(store_id_str.as_str()) {
                        return Some(InteractionData {
                            user_id,
                            store_id: Some(store_id),
                            product_id: None,
                            interaction_type: Some(InteractionType::Browse),
                            product_interaction_type: None,
                            search_query: None,
                            user_agent,
                            ip_address,
                        });
                    }
                }
            }
        }

        // Search tracking
        ("GET", path) if search_regex.is_match(path) => {
            let search_query = query_params
                .get("q")
                .or_else(|| query_params.get("query"))
                .or_else(|| query_params.get("search"))
                .cloned();

            if search_query.is_some() {
                return Some(InteractionData {
                    user_id,
                    store_id: None,
                    product_id: None,
                    interaction_type: Some(InteractionType::Search),
                    product_interaction_type: None,
                    search_query,
                    user_agent,
                    ip_address,
                });
            }
        }

        // Order/Purchase tracking
        ("POST", path) if product_purchase_regex.is_match(path) => {
            // For purchases, we'll need to extract product/store info from request body
            // This is a simplified version - in practice, you'd parse the request body
            return Some(InteractionData {
                user_id,
                store_id: None,   // Will be resolved from order data
                product_id: None, // Will be resolved from order data
                interaction_type: Some(InteractionType::Purchase),
                product_interaction_type: Some(ProductInteractionType::Purchase),
                search_query: None,
                user_agent,
                ip_address,
            });
        }

        _ => {}
    }

    None
}

fn parse_query_params(query_string: &str) -> HashMap<String, String> {
    let mut params = HashMap::new();

    if query_string.is_empty() {
        return params;
    }

    for pair in query_string.split('&') {
        if let Some((key, value)) = pair.split_once('=') {
            params.insert(
                urlencoding::decode(key).unwrap_or_default().to_string(),
                urlencoding::decode(value).unwrap_or_default().to_string(),
            );
        }
    }

    params
}

async fn track_interaction(
    interaction_service: Arc<UserInteractionService>,
    data: InteractionData,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    // Only track interactions if we have a user_id
    let user_id = match data.user_id {
        Some(id) => id,
        None => {
            warn!("Skipping interaction tracking - no user_id available");
            return Ok(());
        }
    };

    // Handle store interactions
    if let (Some(store_id), Some(interaction_type)) = (data.store_id, data.interaction_type) {
        interaction_service
            .track_store_interaction(
                user_id,
                store_id,
                interaction_type,
                None, // interaction_value
                None, // session_id
                None, // user_location
            )
            .await?;
    }

    // Handle product interactions
    if let (Some(product_id), Some(product_interaction_type)) =
        (data.product_id, data.product_interaction_type)
    {
        interaction_service
            .track_product_interaction(user_id, product_id, product_interaction_type)
            .await?;
    }

    info!("Successfully tracked interaction for user_id={}", user_id);

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_query_params() {
        let query = "q=test&category=electronics&page=1";
        let params = parse_query_params(query);

        assert_eq!(params.get("q"), Some(&"test".to_string()));
        assert_eq!(params.get("category"), Some(&"electronics".to_string()));
        assert_eq!(params.get("page"), Some(&"1".to_string()));
    }

    #[test]
    fn test_extract_store_view() {
        // This would require setting up a test ServiceRequest
        // Implementation depends on your testing setup
    }
}
