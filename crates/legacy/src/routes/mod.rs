//! API route definitions

// This module contains route configurations for the API
// Each submodule defines routes for a specific domain area

use crate::handlers;

pub mod admin_label_route;
pub mod admin_route;
pub mod auth;
pub mod call_route;
pub mod call_settings_route;
pub mod chat_route;
pub mod contact_group_route;
pub mod contact_route;
pub mod group_route;
pub mod contribution_route;
pub mod health;
pub mod items_route;
pub mod kyc_route;
pub mod payment_route;
pub mod product_route;
pub mod product_search_route;
pub mod protected;
pub mod quote_route;
pub mod service_route;
pub mod store_route;
pub mod store_stats_route;
pub mod token;
pub mod upload_route;
pub mod user_route;
pub mod vendor_analytics_route;
pub mod wallet_route;
pub mod ws_route;

pub mod address_route;
pub mod cart_route;
pub mod permission_route;
pub mod team_route;

pub mod audit_route;
pub mod food_detection_route;
pub mod keyword_route;
pub mod notification_route;
pub mod notification_settings_route;
pub mod order_route;
pub mod otp_analytics_route;
pub mod recommendation_routes;
pub mod region_route;
pub mod user_category_route;

// Import and re-export route configuration functions
use actix_web::web;

/// Configure all application routes
pub fn configure(cfg: &mut web::ServiceConfig) {
    // Get config for authenticated routes
    let config = crate::config::Config::from_env();

    // Create a scope for all API routes with /api prefix
    cfg.service(
        web::scope("/v1")
            // Configure health routes under /api
            .configure(health::configure)
            // Configure authentication routes under /api
            .configure(auth::configure)
            // Configure protected routes under /api
            .configure(protected::configure)
            // Configure token routes under /api
            .configure(token::configure)
            // Configure user routes under /api
            .configure(user_route::configure)
            // Configure chat routes under /api
            .configure(chat_route::configure)
            // Configure KYC routes under /api
            .configure(kyc_route::configure)
            .configure(vendor_analytics_route::configure)
            .configure(store_route::configure)
            // Configure call settings routes under /api
            .configure(call_settings_route::configure)
            // Configure call routes under /api
            .configure(call_route::configure)
            // Configure admin dashboard routes under /api
            .configure(admin_route::configure)
            // Configure store statistics routes under /api
            .configure(|c| store_stats_route::configure(c, config.clone()))
            // Configure product routes under /api (includes product like routes)
            .configure(|c| product_route::configure(c, config.clone()))
            // Configure product search routes under /api
            .configure(product_search_route::configure)
            // Configure service routes under /api
            .configure(service_route::configure_service_routes)
            // Configure quote routes under /api
            .configure(|c| quote_route::configure_quote_routes(c, config.clone()))
            // Configure items routes under /api
            .configure(items_route::configure)
            // Configure upload routes under /api
            .configure(upload_route::configure)
            // Configure WebSocket routes under /api
            .configure(ws_route::configure_ws)
            .configure(group_route::configure)
            // Configure wallet routes under /api
            .configure(|c| wallet_route::configure(c, config.clone()))
            // Configure payment webhook routes under /api
            .configure(payment_route::configure)
            .configure(team_route::configure)
            .configure(permission_route::configure)
            .configure(audit_route::configure)
            .configure(notification_route::configure)
            .configure(notification_settings_route::configure)
            .configure(order_route::configure)
            .configure(food_detection_route::configure_food_detection_routes)
            .configure(otp_analytics_route::configure_otp_analytics_routes)
            .configure(user_category_route::configure)
            .configure(recommendation_routes::configure_recommendation_routes)
            .configure(admin_label_route::configure_admin_label_routes)
            .configure(keyword_route::configure)
            .configure(|c| cart_route::configure_cart_routes(c, config.clone()))
            .configure(|c| address_route::configure_address_routes(c, config.clone()))
            .configure(region_route::configure_region_routes)
            .configure(contact_group_route::configure)
            .configure(contact_route::configure)
            .configure(|c| contribution_route::configure(c, config.clone())),
    );
}
