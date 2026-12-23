//! HTTP composition: the actix `App` wiring (routes, Swagger UI) and the
//! `run` entrypoint. Feature slices add their routes to `configure`.

use crate::config::{Config, Environment};
use crate::db;
use actix_web::{web, App, HttpServer};
use kudicall_api::{AdminApiDoc, UserApiDoc};
use utoipa::OpenApi;
use utoipa_swagger_ui::{SwaggerUi, Url};

/// Mount all routes and docs, gating the **admin** OpenAPI document and its
/// Swagger UI entry by `environment`.
///
/// Outside [`Environment::Production`] both documents are registered — this
/// is what [`configure`] does for local/dev and for every test in this
/// module. In production, the admin document's URL is left out of the
/// Swagger UI's `.urls()` list entirely, so `/api-docs/admin.json` and the
/// admin entry in `/docs` both 404 rather than disclosing the admin surface
/// (the existence of an admin endpoint is information an
/// attacker should not get for free). The user document is unaffected.
pub fn configure_with_environment(cfg: &mut web::ServiceConfig, environment: Environment) {
    cfg.route(
        "/health/live",
        web::get().to(kudicall_api::health::live_handler),
    )
    .route(
        "/health/ready",
        web::get().to(kudicall_api::health::ready_handler),
    )
    .route("/v1/ws", web::get().to(kudicall_api::ws::ws_route))
    // Calls: register static resources before the dynamic `/{id}` route so
    // history, queue, and routed-batch requests cannot be captured as call
    // identifiers.
    .route(
        "/v1/calls/{id}/pstn-fallback",
        web::post().to(kudicall_api::user::calls::handlers::pstn_fallback::trigger_pstn_fallback_handler),
    )
    .route(
        "/v1/calls/history",
        web::get().to(kudicall_api::user::calls::handlers::lifecycle::get_call_history_handler),
    )
    .route(
        "/v1/calls/join",
        web::post().to(kudicall_api::user::calls::handlers::participants::join_call_handler),
    )
    .route(
        "/v1/calls/messages/instant-product",
        web::post().to(kudicall_api::user::calls::handlers::instant_product::send_call_instant_product_handler),
    )
    .route(
        "/v1/calls/messages/{message_id}/instant-product",
        web::get().to(kudicall_api::user::calls::handlers::instant_product::get_instant_product_handler),
    )
    .route(
        "/v1/calls/messages/{message_id}/respond",
        web::post().to(kudicall_api::user::calls::handlers::instant_product::respond_to_instant_product_handler),
    )
    .route(
        "/v1/calls/batches",
        web::post()
            .to(kudicall_api::user::calls::handlers::routing::preview_batch_candidates_handler),
    )
    .route(
        "/v1/calls/batches/{batch_id}/start",
        web::post().to(kudicall_api::user::calls::handlers::routing::start_batch_dispatch_handler),
    )
    .route(
        "/v1/calls/batches/{batch_id}",
        web::get().to(kudicall_api::user::calls::handlers::routing::get_batch_state_handler),
    )
    .route(
        "/v1/calls/dispatch-attempts/{attempt_id}/accept",
        web::post()
            .to(kudicall_api::user::calls::handlers::routing::accept_dispatch_attempt_handler),
    )
    .route(
        "/v1/calls/dispatch-attempts/{attempt_id}/decline",
        web::post()
            .to(kudicall_api::user::calls::handlers::routing::decline_dispatch_attempt_handler),
    )
    .route(
        "/v1/calls/dispatch-attempts/{attempt_id}/reviewing",
        web::post().to(
            kudicall_api::user::calls::handlers::routing::mark_dispatch_attempt_reviewing_handler,
        ),
    )
    .route(
        "/v1/calls/queue/{queue_id}",
        web::delete().to(kudicall_api::user::calls::handlers::queue::cancel_queued_call_handler),
    )
    .route(
        "/v1/calls/queue/{queue_id}",
        web::get().to(kudicall_api::user::calls::handlers::queue::get_queue_position_handler),
    )
    .route(
        "/v1/calls",
        web::post().to(kudicall_api::user::calls::handlers::lifecycle::initiate_call_handler),
    )
    .route(
        "/v1/calls/{id}/accept",
        web::post().to(kudicall_api::user::calls::handlers::lifecycle::accept_call_handler),
    )
    .route(
        "/v1/calls/{id}/decline",
        web::post().to(kudicall_api::user::calls::handlers::lifecycle::decline_call_handler),
    )
    .route(
        "/v1/calls/{id}/end",
        web::post().to(kudicall_api::user::calls::handlers::lifecycle::end_call_handler),
    )
    .route(
        "/v1/calls/{id}/leave",
        web::post().to(kudicall_api::user::calls::handlers::participants::leave_call_handler),
    )
    .route(
        "/v1/calls/{id}/participants",
        web::get()
            .to(kudicall_api::user::calls::handlers::participants::list_call_participants_handler),
    )
    .route(
        "/v1/calls/{id}/reviewing",
        web::post().to(kudicall_api::user::calls::handlers::lifecycle::mark_reviewing_handler),
    )
    .route(
        "/v1/calls/{id}/calculator",
        web::post().to(kudicall_api::user::calls::calculator::share_calculator_handler),
    )
    .route(
        "/v1/calls/{id}/questionnaire",
        web::put().to(kudicall_api::user::calls::handlers::lifecycle::update_questionnaire_handler),
    )
    .route(
        "/v1/calls/{id}",
        web::get().to(kudicall_api::user::calls::handlers::lifecycle::get_call_session_handler),
    )
    .route(
        "/v1/auth/request-otp",
        web::post().to(kudicall_api::user::auth::handlers::request_otp_handler),
    )
    .route(
        "/v1/auth/verify-otp",
        web::post().to(kudicall_api::user::auth::handlers::verify_otp_handler),
    )
    .route(
        "/v1/auth/refresh",
        web::post().to(kudicall_api::user::auth::handlers::refresh_handler),
    )
    .route(
        "/v1/auth/logout",
        web::post().to(kudicall_api::user::auth::handlers::logout_handler),
    )
    .route(
        "/v1/auth/logout-all",
        web::post().to(kudicall_api::user::auth::handlers::logout_all_handler),
    )
    .route(
        "/v1/auth/me",
        web::get().to(kudicall_api::user::auth::handlers::me_handler),
    )
    .route(
        "/v1/user/profile",
        web::get().to(kudicall_api::user::profile::handlers::profile_handler),
    )
    .route(
        "/v1/user/profile",
        web::patch().to(kudicall_api::user::profile::handlers::update_profile_handler),
    )
    .route(
        "/v1/favourites",
        web::get().to(kudicall_api::user::favourites::handlers::list_favourites_handler),
    )
    .route(
        "/v1/favourites/{subject_type}/{subject_id}",
        web::put().to(kudicall_api::user::favourites::handlers::add_favourite_handler),
    )
    .route(
        "/v1/favourites/{subject_type}/{subject_id}",
        web::delete().to(kudicall_api::user::favourites::handlers::remove_favourite_handler),
    )
    .route(
        "/v1/user/blocks",
        web::get().to(kudicall_api::user::privacy::handlers::list_blocks_handler),
    )
    .route(
        "/v1/user/blocks/{user_id}",
        web::put().to(kudicall_api::user::privacy::handlers::block_user_handler),
    )
    .route(
        "/v1/user/blocks/{user_id}",
        web::delete().to(kudicall_api::user::privacy::handlers::unblock_user_handler),
    )
    .route(
        "/v1/user/privacy",
        web::get().to(kudicall_api::user::privacy::handlers::get_privacy_handler),
    )
    .route(
        "/v1/user/privacy",
        web::put().to(kudicall_api::user::privacy::handlers::update_privacy_handler),
    )
    .route(
        "/v1/user/pin",
        web::post().to(kudicall_api::user::pin::handlers::set_pin_handler),
    )
    .route(
        "/v1/user/pin/verify",
        web::post().to(kudicall_api::user::pin::handlers::verify_pin_handler),
    )
    .route(
        "/v1/user/pin/reset/request",
        web::post().to(kudicall_api::user::pin::handlers::request_pin_reset_handler),
    )
    .route(
        "/v1/user/pin/reset/verify",
        web::post().to(kudicall_api::user::pin::handlers::verify_pin_reset_handler),
    )
    .route(
        "/v1/user/pin/reset",
        web::post().to(kudicall_api::user::pin::handlers::reset_pin_handler),
    )
    .route(
        "/v1/contacts/sync",
        web::post().to(kudicall_api::user::contacts::handlers::sync_contacts_handler),
    )
    .route(
        "/v1/contacts/check",
        web::post().to(kudicall_api::user::contacts::handlers::check_contact_handler),
    )
    .route(
        "/v1/contacts/settings",
        web::get().to(kudicall_api::user::contacts::handlers::get_contact_settings_handler),
    )
    .route(
        "/v1/contacts/settings",
        web::patch().to(kudicall_api::user::contacts::handlers::update_contact_settings_handler),
    )
    .route(
        "/v1/contact-groups",
        web::post().to(kudicall_api::user::contact_groups::handlers::create_group_handler),
    )
    .route(
        "/v1/contact-groups",
        web::get().to(kudicall_api::user::contact_groups::handlers::list_groups_handler),
    )
    .route(
        "/v1/contact-groups/{id}",
        web::get().to(kudicall_api::user::contact_groups::handlers::get_group_handler),
    )
    .route(
        "/v1/contact-groups/{id}/members",
        web::post().to(kudicall_api::user::contact_groups::handlers::add_group_member_handler),
    )
    .route(
        "/v1/notifications/devices",
        web::post().to(kudicall_api::user::notification::handlers::register_device_token_handler),
    )
    .route(
        "/v1/notifications/devices",
        web::get().to(kudicall_api::user::notification::handlers::list_device_tokens_handler),
    )
    .route(
        "/v1/notifications/devices",
        web::delete().to(
            kudicall_api::user::notification::handlers::unregister_device_by_identifier_handler,
        ),
    )
    .route(
        "/v1/notifications/devices/{id}",
        web::delete()
            .to(kudicall_api::user::notification::handlers::unregister_device_token_handler),
    )
    .route(
        "/v1/notifications/preferences",
        web::get().to(kudicall_api::user::notification::handlers::get_preferences_handler),
    )
    .route(
        "/v1/notifications/preferences",
        web::patch().to(kudicall_api::user::notification::handlers::update_preferences_handler),
    )
    .route(
        "/v1/notifications",
        web::get().to(kudicall_api::user::notification::handlers::list_notifications_handler),
    )
    .route(
        "/v1/notifications/{id}/read",
        web::patch().to(kudicall_api::user::notification::handlers::mark_notification_read_handler),
    )
    .route(
        "/v1/addresses",
        web::post().to(kudicall_api::user::geo::handlers::create_address_handler),
    )
    .route(
        "/v1/addresses",
        web::get().to(kudicall_api::user::geo::handlers::list_addresses_handler),
    )
    .route(
        "/v1/addresses/{id}",
        web::patch().to(kudicall_api::user::geo::handlers::update_address_handler),
    )
    .route(
        "/v1/addresses/{id}",
        web::delete().to(kudicall_api::user::geo::handlers::delete_address_handler),
    )
    .route(
        "/v1/addresses/{id}/default",
        web::post().to(kudicall_api::user::geo::handlers::set_default_address_handler),
    )
    // Deliberately unauthenticated: this is versioned, non-user-specific
    // Nigeria reference data used to populate client selectors.
    .route(
        "/v1/regions",
        web::get().to(kudicall_api::user::geo::reference::region_reference_handler),
    )
    .route(
        "/v1/user-categories",
        web::post().to(kudicall_api::user::user_category::handlers::create_user_category_handler),
    )
    .route(
        "/v1/user-categories",
        web::get().to(kudicall_api::user::user_category::handlers::list_user_categories_handler),
    )
    // Registered before "/v1/user-categories/{id}" — a literal segment must
    // win over the id pattern here, and actix resolves overlapping same-depth
    // routes by registration order, not by literal-vs-dynamic specificity.
    .route(
        "/v1/user-categories/assignable",
        web::get()
            .to(kudicall_api::user::user_category::handlers::list_assignable_categories_handler),
    )
    .route(
        "/v1/user-categories/{id}",
        web::get().to(kudicall_api::user::user_category::handlers::get_user_category_handler),
    )
    .route(
        "/v1/user-categories/{id}",
        web::patch().to(kudicall_api::user::user_category::handlers::update_user_category_handler),
    )
    .route(
        "/v1/user-categories/{id}",
        web::delete().to(kudicall_api::user::user_category::handlers::delete_user_category_handler),
    )
    .route(
        "/v1/stores",
        web::post().to(kudicall_api::user::commerce::handlers::create_store_handler),
    )
    .route(
        "/v1/stores/clones",
        web::get().to(kudicall_api::user::commerce::handlers::list_my_clone_stores_handler),
    )
    .route(
        "/v1/stores/masters",
        web::get().to(kudicall_api::user::commerce::handlers::list_my_master_stores_handler),
    )
    .route(
        "/v1/stores/{master_store_id}/clone",
        web::post().to(kudicall_api::user::commerce::handlers::clone_store_handler),
    )
    .route(
        "/v1/stores/{master_store_id}/hierarchy",
        web::get().to(kudicall_api::user::commerce::handlers::get_store_hierarchy_handler),
    )
    .route(
        "/v1/stores/{id}",
        web::get().to(kudicall_api::user::commerce::handlers::get_store_handler),
    )
    .route(
        "/v1/stores/{id}/hours",
        web::patch().to(kudicall_api::user::commerce::handlers::update_store_hours_handler),
    )
    .route(
        "/v1/stores/{id}/team",
        web::post().to(kudicall_api::user::commerce::handlers::add_team_member_handler),
    )
    .route(
        "/v1/stores/{id}/team/{user_id}",
        web::delete().to(kudicall_api::user::commerce::handlers::remove_team_member_handler),
    )
    .route(
        "/v1/store-categories",
        web::get()
            .to(kudicall_api::user::store_category::handlers::list_active_store_categories_handler),
    )
    .route(
        "/v1/store-categories/{category_id}/stores",
        web::get()
            .to(kudicall_api::user::store_category::handlers::list_stores_for_category_handler),
    )
    .route(
        "/v1/stores/{store_id}/categories",
        web::get()
            .to(kudicall_api::user::store_category::handlers::list_categories_for_store_handler),
    )
    .route(
        "/v1/stores/{store_id}/categories/{category_id}",
        web::post().to(kudicall_api::user::store_category::handlers::assign_store_category_handler),
    )
    .route(
        "/v1/stores/{store_id}/categories/{category_id}",
        web::delete()
            .to(kudicall_api::user::store_category::handlers::remove_store_category_handler),
    )
    .route(
        "/v1/store-categories/favourites",
        web::get()
            .to(kudicall_api::user::store_category::handlers::list_favourite_categories_handler),
    )
    .route(
        "/v1/store-categories/{id}/favourite",
        web::post().to(kudicall_api::user::store_category::handlers::favourite_category_handler),
    )
    .route(
        "/v1/store-categories/{id}/favourite",
        web::delete()
            .to(kudicall_api::user::store_category::handlers::unfavourite_category_handler),
    )
    .route(
        "/v1/stores/{id}/products",
        web::get().to(kudicall_api::user::commerce::handlers::list_store_products_handler),
    )
    .route(
        "/v1/stores/{id}/products",
        web::post().to(kudicall_api::user::commerce::handlers::create_product_handler),
    )
    .route(
        "/v1/products/{id}",
        web::patch().to(kudicall_api::user::commerce::handlers::update_product_handler),
    )
    .route(
        "/v1/products/{id}",
        web::delete().to(kudicall_api::user::commerce::handlers::deactivate_product_handler),
    )
    .route(
        "/v1/services",
        web::get().to(kudicall_api::user::commerce::handlers::list_store_services_handler),
    )
    .route(
        "/v1/services",
        web::post().to(kudicall_api::user::commerce::handlers::create_service_handler),
    )
    .route(
        "/v1/services/{service_id}/quotes",
        web::post().to(kudicall_api::user::commerce::quote_handlers::submit_quote_handler),
    )
    .route(
        "/v1/service-quotes",
        web::get().to(kudicall_api::user::commerce::quote_handlers::list_my_quotes_handler),
    )
    .route(
        "/v1/services/{service_id}",
        web::get().to(kudicall_api::user::commerce::handlers::get_service_handler),
    )
    .route(
        "/v1/services/{service_id}",
        web::put().to(kudicall_api::user::commerce::handlers::update_service_handler),
    )
    .route(
        "/v1/services/{service_id}",
        web::delete().to(kudicall_api::user::commerce::handlers::delete_service_handler),
    )
    .route(
        "/v1/services/{service_id}/images",
        web::delete().to(kudicall_api::user::commerce::handlers::remove_service_images_handler),
    )
    .route(
        "/v1/services/category/{category_id}",
        web::get().to(kudicall_api::user::commerce::handlers::search_services_by_category_handler),
    )
    .route(
        "/v1/service-categories",
        web::get().to(kudicall_api::user::commerce::handlers::list_service_categories_handler),
    )
    .route(
        "/v1/stores/{id}/reviews",
        web::post().to(kudicall_api::user::commerce::handlers::rate_store_handler),
    )
    .route(
        "/v1/stores/{id}/reviews",
        web::get().to(kudicall_api::user::commerce::handlers::list_store_reviews_handler),
    )
    .route(
        "/v1/stores/{id}/reviews/me",
        web::get().to(kudicall_api::user::commerce::handlers::get_my_store_review_handler),
    )
    .route(
        "/v1/reviews/{review_id}",
        web::delete().to(kudicall_api::user::commerce::handlers::delete_review_handler),
    )
    .route(
        "/v1/stores/{id}/groups",
        web::post().to(kudicall_api::user::commerce::handlers::create_product_group_handler),
    )
    .route(
        "/v1/stores/{id}/groups",
        web::get().to(kudicall_api::user::commerce::handlers::list_store_groups_handler),
    )
    .route(
        "/v1/groups/{group_id}",
        web::put().to(kudicall_api::user::commerce::handlers::update_product_group_handler),
    )
    .route(
        "/v1/groups/{group_id}",
        web::delete().to(kudicall_api::user::commerce::handlers::delete_product_group_handler),
    )
    .route(
        "/v1/groups/{group_id}/products",
        web::get().to(kudicall_api::user::commerce::handlers::list_group_members_handler),
    )
    .route(
        "/v1/groups/{group_id}/products/{product_id}",
        web::post().to(kudicall_api::user::commerce::handlers::add_product_to_group_handler),
    )
    .route(
        "/v1/groups/{group_id}/products/{product_id}",
        web::delete().to(kudicall_api::user::commerce::handlers::remove_product_from_group_handler),
    )
    .route(
        "/v1/products/{id}/images",
        web::post().to(kudicall_api::user::commerce::handlers::add_product_image_handler),
    )
    .route(
        "/v1/products/{id}/images/{media_id}",
        web::delete().to(kudicall_api::user::commerce::handlers::remove_product_image_handler),
    )
    .route(
        "/v1/products/{id}/images",
        web::get().to(kudicall_api::user::commerce::handlers::list_product_images_handler),
    )
    .route(
        "/v1/products/{product_id}/complimentary-groups/{group_id}",
        web::post()
            .to(kudicall_api::user::commerce::handlers::attach_product_complimentary_group_handler),
    )
    .route(
        "/v1/products/{product_id}/complimentary-groups/{group_id}",
        web::delete()
            .to(kudicall_api::user::commerce::handlers::detach_product_complimentary_group_handler),
    )
    .route(
        "/v1/products/{product_id}/complimentary-groups",
        web::get()
            .to(kudicall_api::user::commerce::handlers::list_product_complimentary_groups_handler),
    )
    .route(
        "/v1/products/{product_id}/extras-groups/{group_id}",
        web::post().to(kudicall_api::user::commerce::handlers::attach_product_extras_group_handler),
    )
    .route(
        "/v1/products/{product_id}/extras-groups/{group_id}",
        web::delete()
            .to(kudicall_api::user::commerce::handlers::detach_product_extras_group_handler),
    )
    .route(
        "/v1/products/{product_id}/extras-groups",
        web::get().to(kudicall_api::user::commerce::handlers::list_product_extras_groups_handler),
    )
    .route(
        "/v1/services/{service_id}/complimentary-groups/{group_id}",
        web::post()
            .to(kudicall_api::user::commerce::handlers::attach_service_complimentary_group_handler),
    )
    .route(
        "/v1/services/{service_id}/complimentary-groups/{group_id}",
        web::delete()
            .to(kudicall_api::user::commerce::handlers::detach_service_complimentary_group_handler),
    )
    .route(
        "/v1/services/{service_id}/complimentary-groups",
        web::get()
            .to(kudicall_api::user::commerce::handlers::list_service_complimentary_groups_handler),
    )
    .route(
        "/v1/services/{service_id}/extras-groups/{group_id}",
        web::post().to(kudicall_api::user::commerce::handlers::attach_service_extras_group_handler),
    )
    .route(
        "/v1/services/{service_id}/extras-groups/{group_id}",
        web::delete()
            .to(kudicall_api::user::commerce::handlers::detach_service_extras_group_handler),
    )
    .route(
        "/v1/services/{service_id}/extras-groups",
        web::get().to(kudicall_api::user::commerce::handlers::list_service_extras_groups_handler),
    )
    .route(
        "/v1/products/{id}/like",
        web::post().to(kudicall_api::user::commerce::handlers::toggle_product_like_handler),
    )
    .route(
        "/v1/products/{id}/like",
        web::put().to(kudicall_api::user::commerce::handlers::like_product_handler),
    )
    .route(
        "/v1/products/{id}/like",
        web::delete().to(kudicall_api::user::commerce::handlers::unlike_product_handler),
    )
    .route(
        "/v1/products/liked",
        web::get().to(kudicall_api::user::commerce::handlers::list_liked_products_handler),
    )
    .route(
        "/v1/products/like-status",
        web::get().to(kudicall_api::user::commerce::handlers::get_products_like_status_handler),
    )
    .route(
        "/v1/products/{id}/likers",
        web::get().to(kudicall_api::user::commerce::handlers::list_product_likers_handler),
    )
    .route(
        "/v1/products/{id}/like-stats",
        web::get().to(kudicall_api::user::commerce::handlers::get_product_like_stats_handler),
    )
    .route(
        "/v1/services/{id}/packages",
        web::post().to(kudicall_api::user::commerce::handlers::create_service_package_handler),
    )
    .route(
        "/v1/services/{id}/packages",
        web::get().to(kudicall_api::user::commerce::handlers::list_service_packages_handler),
    )
    .route(
        "/v1/packages/{package_id}",
        web::patch().to(kudicall_api::user::commerce::handlers::update_service_package_handler),
    )
    .route(
        "/v1/packages/{package_id}",
        web::delete().to(kudicall_api::user::commerce::handlers::delete_service_package_handler),
    )
    .route(
        "/v1/stores/{id}/items",
        web::get().to(kudicall_api::user::commerce::handlers::get_store_items_handler),
    )
    .route(
        "/v1/cart",
        web::get().to(kudicall_api::user::commerce::handlers::get_cart_handler),
    )
    .route(
        "/v1/cart",
        web::delete().to(kudicall_api::user::commerce::vendor_cart::clear_cart_handler),
    )
    .route(
        "/v1/stores/{store_id}/customers/{customer_id}/cart",
        web::get().to(kudicall_api::user::commerce::vendor_cart::get_vendor_cart_handler),
    )
    .route(
        "/v1/service-quotes/{quote_id}",
        web::delete().to(kudicall_api::user::commerce::quote_dismissal::dismiss_quote_handler),
    )
    .route(
        "/v1/cart/items",
        web::post().to(kudicall_api::user::commerce::handlers::add_to_cart_handler),
    )
    .route(
        "/v1/cart/items/{product_id}",
        web::patch().to(kudicall_api::user::commerce::handlers::set_cart_item_quantity_handler),
    )
    .route(
        "/v1/cart/items/{product_id}",
        web::delete().to(kudicall_api::user::commerce::handlers::remove_from_cart_handler),
    )
    .route(
        "/v1/orders",
        web::post().to(kudicall_api::user::commerce::handlers::checkout_handler),
    )
    .route(
        "/v1/orders",
        web::get().to(kudicall_api::user::commerce::handlers::list_my_orders_handler),
    )
    .route(
        "/v1/orders/{id}",
        web::get().to(kudicall_api::user::commerce::handlers::get_order_handler),
    )
    .route(
        "/v1/stores/{id}/orders",
        web::get().to(kudicall_api::user::commerce::handlers::list_store_orders_handler),
    )
    .route(
        "/v1/orders/{id}/confirm-delivery",
        web::post().to(kudicall_api::user::commerce::handlers::confirm_delivery_handler),
    )
    .route(
        "/v1/orders/{id}/cancel",
        web::post().to(kudicall_api::user::commerce::handlers::cancel_order_handler),
    )
    .route(
        "/v1/messaging/conversations",
        web::post().to(kudicall_api::user::messaging::handlers::create_conversation_handler),
    )
    .route(
        "/v1/messaging/conversations",
        web::get().to(kudicall_api::user::messaging::handlers::list_conversations_handler),
    )
    .route(
        "/v1/messaging/groups",
        web::get().to(kudicall_api::user::messaging::handlers::list_groups_handler),
    )
    .route(
        "/v1/messaging/conversations/{id}/livekit-token",
        web::get().to(
            kudicall_api::user::messaging::handlers::get_conversation_livekit_token_handler,
        ),
    )
    .route(
        "/v1/messaging/stores/{store_id}/broadcast-recipients",
        web::get().to(kudicall_api::user::messaging::handlers::list_broadcast_recipients_handler),
    )
    .route(
        "/v1/messaging/stores/{store_id}/broadcasts",
        web::post().to(kudicall_api::user::messaging::handlers::send_broadcast_handler),
    )
    .route(
        "/v1/messaging/conversations/{id}",
        web::get().to(kudicall_api::user::messaging::handlers::get_conversation_handler),
    )
    .route(
        "/v1/messaging/conversations/{id}/participants",
        web::post().to(kudicall_api::user::messaging::handlers::add_participant_handler),
    )
    .route(
        "/v1/messaging/conversations/{id}/shared-products",
        web::post().to(kudicall_api::user::messaging::product_cards::share_product_handler),
    )
    .route(
        "/v1/messaging/conversations/{id}/cart-products",
        web::post().to(kudicall_api::user::messaging::product_cards::share_cart_product_handler),
    )
    .route(
        "/v1/messaging/messages/{id}/cart-sync",
        web::post().to(kudicall_api::user::messaging::product_cards::sync_cart_product_handler),
    )
    .route(
        "/v1/messaging/conversations/{id}/messages",
        web::post().to(kudicall_api::user::messaging::handlers::send_message_handler),
    )
    .route(
        "/v1/messaging/conversations/{id}/money-requests",
        web::post().to(kudicall_api::user::messaging::handlers::request_money_handler),
    )
    .route(
        "/v1/messaging/conversations/{id}/transfers",
        web::post().to(kudicall_api::user::messaging::handlers::transfer_money_handler),
    )
    .route(
        "/v1/messaging/conversations/{id}/messages",
        web::get().to(kudicall_api::user::messaging::handlers::list_messages_handler),
    )
    .route(
        "/v1/messaging/conversations/{id}/messages/audio",
        web::post().to(kudicall_api::user::messaging::handlers::send_audio_message_handler),
    )
    .route(
        "/v1/messaging/conversations/{id}/messages/file",
        web::post().to(kudicall_api::user::messaging::handlers::send_file_message_handler),
    )
    .route(
        "/v1/messaging/conversations/{id}/messages/image",
        web::post().to(kudicall_api::user::messaging::handlers::send_image_message_handler),
    )
    .route(
        "/v1/messaging/conversations/{id}/messages/{message_id}/reply",
        web::post().to(kudicall_api::user::messaging::handlers::reply_message_handler),
    )
    .route(
        "/v1/messaging/messages/{message_id}/forward",
        web::post().to(kudicall_api::user::messaging::handlers::forward_message_handler),
    )
    .route(
        "/v1/messaging/conversations/{id}/read",
        web::put().to(kudicall_api::user::messaging::handlers::mark_read_handler),
    )
    .route(
        "/v1/messaging/conversations/{id}/typing",
        web::post().to(kudicall_api::user::messaging::handlers::publish_typing_handler),
    )
    .route(
        "/v1/messaging/messages/{message_id}/reactions",
        web::post().to(kudicall_api::user::messaging::handlers::add_reaction_handler),
    )
    .route(
        "/v1/messaging/messages/{message_id}/reactions",
        web::delete().to(kudicall_api::user::messaging::handlers::remove_reaction_handler),
    )
    .route(
        "/v1/messaging/messages/{message_id}/reactions",
        web::get().to(kudicall_api::user::messaging::handlers::list_reactions_handler),
    )
    .route(
        "/v1/messaging/messages/{message_id}",
        web::patch().to(kudicall_api::user::messaging::handlers::edit_message_handler),
    )
    .route(
        "/v1/messaging/messages/{message_id}",
        web::delete().to(kudicall_api::user::messaging::handlers::delete_message_handler),
    )
    .route(
        "/v1/messaging/conversations/{id}/assign",
        web::post().to(kudicall_api::user::messaging::handlers::assign_conversation_handler),
    )
    .route(
        "/v1/messaging/conversations/{id}/transfer",
        web::post().to(kudicall_api::user::messaging::handlers::transfer_conversation_handler),
    )
    .route(
        "/v1/messaging/conversations/{id}/unassign",
        web::post().to(kudicall_api::user::messaging::handlers::unassign_conversation_handler),
    )
    .route(
        "/v1/messaging/conversations/{id}/resolve",
        web::post().to(kudicall_api::user::messaging::handlers::resolve_conversation_handler),
    )
    .route(
        "/v1/messaging/team/unassigned",
        web::get().to(kudicall_api::user::messaging::handlers::get_unassigned_chats_handler),
    )
    .route(
        "/v1/messaging/team/my-chats",
        web::get().to(kudicall_api::user::messaging::handlers::get_my_assigned_chats_handler),
    )
    .route(
        "/v1/messaging/team/workload",
        web::get().to(kudicall_api::user::messaging::handlers::get_team_workload_handler),
    )
    .route(
        "/v1/messaging/team/availability",
        web::post().to(kudicall_api::user::messaging::handlers::update_chat_availability_handler),
    )
    .route(
        "/v1/messaging/location/start",
        web::post().to(kudicall_api::user::messaging::handlers::start_location_sharing_handler),
    )
    .route(
        "/v1/messaging/location/sessions",
        web::get()
            .to(kudicall_api::user::messaging::handlers::get_active_location_sessions_handler),
    )
    .route(
        "/v1/messaging/location/{session_id}/stop",
        web::post().to(kudicall_api::user::messaging::handlers::stop_location_sharing_handler),
    )
    .route(
        "/v1/messaging/location/{session_id}/pause",
        web::post().to(kudicall_api::user::messaging::handlers::pause_location_sharing_handler),
    )
    .route(
        "/v1/messaging/location/{session_id}/resume",
        web::post().to(kudicall_api::user::messaging::handlers::resume_location_sharing_handler),
    )
    .route(
        "/v1/messaging/location/{session_id}/update",
        web::post().to(kudicall_api::user::messaging::handlers::send_location_update_handler),
    )
    .route(
        "/v1/messaging/location/{session_id}/history",
        web::get().to(kudicall_api::user::messaging::handlers::get_location_history_handler),
    )
    .route(
        "/v1/messaging/instant-products",
        web::post().to(kudicall_api::user::messaging::handlers::send_instant_product_offer_handler),
    )
    .route(
        "/v1/messaging/instant-products/{offer_id}",
        web::get().to(kudicall_api::user::messaging::handlers::get_instant_product_offer_handler),
    )
    .route(
        "/v1/messaging/instant-products/{offer_id}/respond",
        web::post()
            .to(kudicall_api::user::messaging::handlers::respond_to_instant_product_offer_handler),
    )
    .route(
        "/v1/messaging/instant-products/{offer_id}/convert",
        web::post()
            .to(kudicall_api::user::messaging::handlers::convert_instant_product_offer_handler),
    )
    .route(
        "/v1/messaging/instant-products/{offer_id}/mark-converted",
        web::post().to(
            kudicall_api::user::messaging::handlers::mark_instant_product_offer_converted_handler,
        ),
    )
    .route(
        "/v1/messaging/instant-services",
        web::post().to(kudicall_api::user::messaging::handlers::send_instant_service_offer_handler),
    )
    .route(
        "/v1/messaging/instant-services/{offer_id}",
        web::get().to(kudicall_api::user::messaging::handlers::get_instant_service_offer_handler),
    )
    .route(
        "/v1/messaging/instant-services/{offer_id}/respond",
        web::post()
            .to(kudicall_api::user::messaging::handlers::respond_to_instant_service_offer_handler),
    )
    .route(
        "/v1/messaging/chat-requests",
        web::post().to(kudicall_api::user::messaging::handlers::start_chat_request_handler),
    )
    .route(
        "/v1/messaging/chat-requests/mine",
        web::get().to(kudicall_api::user::messaging::handlers::list_my_chat_requests_handler),
    )
    .route(
        "/v1/messaging/chat-requests/incoming",
        web::get().to(kudicall_api::user::messaging::handlers::list_incoming_chat_requests_handler),
    )
    .route(
        "/v1/messaging/chat-requests/stores/{store_id}",
        web::get().to(kudicall_api::user::messaging::handlers::list_store_chat_requests_handler),
    )
    .route(
        "/v1/messaging/chat-requests/{request_id}/accept",
        web::post().to(kudicall_api::user::messaging::handlers::accept_chat_request_handler),
    )
    .route(
        "/v1/messaging/chat-requests/{request_id}/decline",
        web::post().to(kudicall_api::user::messaging::handlers::decline_chat_request_handler),
    )
    .route(
        "/v1/messaging/chat-requests/{request_id}/messages",
        web::get().to(kudicall_api::user::messaging::handlers::get_chat_request_messages_handler),
    )
    .route(
        "/v1/messaging/chat-requests/{request_id}/messages",
        web::post().to(kudicall_api::user::messaging::handlers::add_chat_request_message_handler),
    )
    .route(
        "/v1/wallet/transfer",
        web::post().to(kudicall_api::user::wallet::handlers::transfer_handler),
    )
    .route(
        "/v1/wallet/fund",
        web::post().to(kudicall_api::user::wallet::handlers::fund_handler),
    )
    .route(
        "/v1/wallet/balance",
        web::get().to(kudicall_api::user::wallet::handlers::balance_handler),
    )
    .route(
        "/v1/wallet/withdraw",
        web::post().to(kudicall_api::user::wallet::handlers::withdraw_handler),
    )
    .route(
        "/v1/wallet/fund/stellar",
        web::post().to(kudicall_api::user::wallet::handlers::fund_stellar_handler),
    )
    .route(
        "/v1/wallet/withdraw/stellar",
        web::post().to(kudicall_api::user::wallet::handlers::withdraw_stellar_handler),
    )
    .route(
        "/v1/kyc/bvn/verify",
        web::post().to(kudicall_api::user::kyc::handlers::verify_bvn_handler),
    )
    .route(
        "/v1/kyc/status",
        web::get().to(kudicall_api::user::kyc::handlers::check_kyc_status_handler),
    )
    // **Deliberately unauthenticated**. Paystack holds no
    // token; the request is authenticated by the HMAC signature over its raw
    // body, verified inside the use case before the payload is parsed or
    // recorded. Rate limiting and IP allowlisting are a later slice.
    .route(
        "/v1/webhooks/paystack",
        web::post().to(kudicall_api::webhook::paystack::paystack_webhook_handler),
    )
    // Deliberately unauthenticated for the same reason as the Paystack route
    // above — Monnify holds no token, only an HMAC signature.
    .route(
        "/v1/webhooks/monnify",
        web::post().to(kudicall_api::webhook::monnify::monnify_webhook_handler),
    )
    // Deliberately unauthenticated: LiveKit authenticates this callback with
    // its body-bound signed authorization JWT.
    .route(
        "/v1/webhooks/livekit",
        web::post().to(kudicall_api::webhook::livekit::livekit_webhook_handler),
    )
    .route(
        "/v1/keywords",
        web::get().to(kudicall_api::user::catalog::discovery_handlers::browse_keywords_handler),
    )
    .route(
        "/v1/keyword/{keyword_id}/favourite",
        web::post()
            .to(kudicall_api::user::catalog::discovery_handlers::toggle_keyword_favourite_handler),
    )
    .route(
        "/v1/keyword/{keyword_id}/favourite-status",
        web::get()
            .to(kudicall_api::user::catalog::discovery_handlers::keyword_favourite_status_handler),
    )
    .route(
        "/v1/keywords/suggest",
        web::post().to(kudicall_api::user::catalog::discovery_handlers::suggest_keyword_handler),
    )
    .route(
        "/v1/keywords/search/stores",
        web::get()
            .to(kudicall_api::user::catalog::discovery_handlers::search_keyword_stores_handler),
    )
    .route(
        "/v1/keywords/search/products",
        web::get()
            .to(kudicall_api::user::catalog::discovery_handlers::search_keyword_products_handler),
    )
    .route(
        "/v1/keywords/popular",
        web::get().to(kudicall_api::user::catalog::discovery_handlers::popular_keywords_handler),
    )
    .route(
        "/v1/keywords/{keyword_id}/products",
        web::get().to(kudicall_api::user::catalog::discovery_handlers::keyword_products_handler),
    )
    .route(
        "/v1/keywords/{keyword_id}/services",
        web::get().to(kudicall_api::user::catalog::discovery_handlers::keyword_services_handler),
    )
    .route(
        "/v1/keywords/{keyword_id}/reviews",
        web::get().to(kudicall_api::user::catalog::discovery_handlers::keyword_reviews_handler),
    )
    .route(
        "/v1/keywords/{keyword_id}/track-click",
        web::post()
            .to(kudicall_api::user::catalog::discovery_handlers::track_keyword_click_handler),
    )
    .route(
        "/v1/keywords/favourites",
        web::get().to(kudicall_api::user::catalog::handlers::list_favourite_keywords_handler),
    )
    .route(
        "/v1/keywords/{keyword_id}",
        web::get().to(kudicall_api::user::catalog::discovery_handlers::keyword_detail_handler),
    )
    .route(
        "/v1/user/favourite/keywords",
        web::get()
            .to(kudicall_api::user::catalog::discovery_handlers::user_favourite_keywords_handler),
    )
    .route(
        "/v1/user/favourite/categories",
        web::get()
            .to(kudicall_api::user::catalog::discovery_handlers::user_favourite_categories_handler),
    )
    .route(
        "/v1/search/products",
        web::get().to(kudicall_api::user::catalog::discovery_handlers::search_products_handler),
    )
    .route(
        "/v1/search/products/by-image",
        web::post()
            .to(kudicall_api::user::catalog::discovery_handlers::search_products_by_image_handler),
    )
    .route(
        "/v1/search/products/enhanced",
        web::get()
            .to(kudicall_api::user::catalog::discovery_handlers::enhanced_product_search_handler),
    )
    .route(
        "/v1/recommendations/vendors/labels",
        web::get()
            .to(kudicall_api::user::catalog::discovery_handlers::label_recommendations_handler),
    )
    .route(
        "/v1/recommendations/vendors/nearby",
        web::get()
            .to(kudicall_api::user::catalog::discovery_handlers::nearby_recommendations_handler),
    )
    .route(
        "/v1/recommendations/vendors/under-price",
        web::get().to(
            kudicall_api::user::catalog::discovery_handlers::under_price_recommendations_handler,
        ),
    )
    .route(
        "/v1/recommendations/vendors/new-arrivals",
        web::get().to(
            kudicall_api::user::catalog::discovery_handlers::new_arrival_recommendations_handler,
        ),
    )
    .route(
        "/v1/recommendations/vendors/trending",
        web::get()
            .to(kudicall_api::user::catalog::discovery_handlers::trending_recommendations_handler),
    )
    .route(
        "/v1/recommendations/vendors/flash-sales",
        web::get().to(
            kudicall_api::user::catalog::discovery_handlers::flash_sale_recommendations_handler,
        ),
    )
    .route(
        "/v1/recommendations/vendors/fast-selling",
        web::get().to(
            kudicall_api::user::catalog::discovery_handlers::fast_selling_recommendations_handler,
        ),
    )
    .route(
        "/v1/recommendations/vendors/spotlight",
        web::get()
            .to(kudicall_api::user::catalog::discovery_handlers::spotlight_recommendations_handler),
    )
    .route(
        "/v1/recommendations/users/{user_id}/personalized",
        web::get().to(
            kudicall_api::user::catalog::discovery_handlers::personalized_recommendations_handler,
        ),
    )
    .route(
        "/v1/recommendations/users/{user_id}/buy-again",
        web::get()
            .to(kudicall_api::user::catalog::discovery_handlers::buy_again_recommendations_handler),
    )
    .route(
        "/v1/keywords/{id}/favourite",
        web::post().to(kudicall_api::user::catalog::handlers::favourite_keyword_handler),
    )
    .route(
        "/v1/keywords/{id}/favourite",
        web::delete().to(kudicall_api::user::catalog::handlers::unfavourite_keyword_handler),
    )
    .route(
        "/v1/media",
        web::post().to(kudicall_api::user::media::handlers::create_media_handler),
    )
    .route(
        "/v1/media/{id}/confirm",
        web::post().to(kudicall_api::user::media::handlers::confirm_media_handler),
    )
    .route(
        "/v1/media/{id}",
        web::get().to(kudicall_api::user::media::handlers::get_media_handler),
    )
    .route(
        "/v1/media/{id}",
        web::delete().to(kudicall_api::user::media::handlers::delete_media_handler),
    )
    // Admin auth (AdminApiDoc). login/verify/refresh/logout/logout-all are all
    // public — each is authenticated by the credential or token it presents
    // (the refresh token itself, exactly as /v1/auth/refresh is), never by an
    // existing session. `me` is the one gated route, behind `AdminAuthorized`.
    .route(
        "/v1/admin/auth/login",
        web::post().to(kudicall_api::admin::auth::handlers::admin_login_handler),
    )
    .route(
        "/v1/admin/auth/verify",
        web::post().to(kudicall_api::admin::auth::handlers::admin_verify_handler),
    )
    .route(
        "/v1/admin/auth/refresh",
        web::post().to(kudicall_api::admin::auth::handlers::admin_refresh_handler),
    )
    .route(
        "/v1/admin/auth/logout",
        web::post().to(kudicall_api::admin::auth::handlers::admin_logout_handler),
    )
    .route(
        "/v1/admin/auth/logout-all",
        web::post().to(kudicall_api::admin::auth::handlers::admin_logout_all_handler),
    )
    .route(
        "/v1/admin/auth/me",
        web::get().to(kudicall_api::admin::auth::handlers::admin_me_handler),
    )
    .route(
        "/v1/admin/store-categories",
        web::post()
            .to(kudicall_api::admin::store_category::handlers::create_store_category_handler),
    )
    .route(
        "/v1/admin/store-categories",
        web::get().to(kudicall_api::admin::store_category::handlers::list_store_categories_handler),
    )
    .route(
        "/v1/admin/store-categories/{id}",
        web::patch()
            .to(kudicall_api::admin::store_category::handlers::update_store_category_handler),
    )
    .route(
        "/v1/admin/store-categories/{id}",
        web::delete()
            .to(kudicall_api::admin::store_category::handlers::delete_store_category_handler),
    )
    .route(
        "/v1/admin/promotions/leaderboard",
        web::get().to(kudicall_api::admin::promotion::handlers::get_promotion_leaderboard_handler),
    );

    let mut docs = vec![(
        Url::new("User API", "/api-docs/user.json"),
        UserApiDoc::openapi(),
    )];
    if environment != Environment::Production {
        docs.push((
            Url::new("Admin API", "/api-docs/admin.json"),
            AdminApiDoc::openapi(),
        ));
    }
    cfg.service(SwaggerUi::new("/docs/{_:.*}").urls(docs));
}

/// HTTP-level metrics (P9-08). `registry` is exposed via `app_data` so a
/// later slice (O4 — outbox depth/age, reconciliation drift, payout success
/// rate, ledger imbalance count) registers its gauges/counters into the same
/// registry this scrapes, instead of standing up a second one.
fn build_metrics() -> actix_web_prom::PrometheusMetrics {
    actix_web_prom::PrometheusMetricsBuilder::new("kudicall")
        .endpoint("/metrics")
        .build()
        // SAFETY: fails only if a caller-supplied Registry already has a
        // conflicting metric name registered; we always pass a fresh one.
        .expect("a fresh PrometheusMetricsBuilder always builds")
}

/// Label a boot-time failure with the dependency that caused it.
///
/// Every boot step used to collapse into a bare `std::io::Error::other`, so a
/// crash loop showed only the inner message (e.g. "Connection refused") with
/// no hint whether Redis, Postgres or something else was unreachable. The
/// label is logged and prefixed onto the returned error. It names the
/// dependency and env var to check, never a value.
///
/// Formats with `Debug`, not `Display`: some `DomainError` variants carry a
/// detail string that their `Display` deliberately omits (e.g.
/// `PushDeliveryFailed` prints only "push delivery failed"), which left a
/// crash loop with no way to tell which credential was bad. The details
/// carried here are config-shape messages, not secret values.
fn startup_error<E: std::fmt::Debug>(step: &'static str) -> impl FnOnce(E) -> std::io::Error {
    move |e| {
        tracing::error!(step, error = ?e, "startup failed");
        std::io::Error::other(format!("startup failed at [{step}]: {e:?}"))
    }
}

/// Build the pool and run the HTTP server until shutdown.
pub async fn run(config: Config) -> std::io::Result<()> {
    // The realtime WS layer (Phase 13). One adapter, two trait objects: the
    // same Redis connection pair serves every use case's `publish` calls
    // (`Arc<dyn RealtimePublisher>`) and this replica's own fanout listener
    // (`Arc<dyn RealtimeSubscriber>`) — not two independently-connecting
    // adapters that happen to agree on a channel naming scheme.
    let realtime_adapter = std::sync::Arc::new(
        kudicall_infra::redis::realtime::RedisRealtimeAdapter::connect(&config.redis_url)
            .await
            .map_err(startup_error("redis: realtime pub/sub connect (REDIS_URL)"))?,
    );
    let realtime_publisher: std::sync::Arc<dyn kudicall_domain::realtime::RealtimePublisher> =
        realtime_adapter.clone();
    let realtime_subscriber: std::sync::Arc<dyn kudicall_domain::realtime::RealtimeSubscriber> =
        realtime_adapter.clone();
    let ws_registry = std::sync::Arc::new(kudicall_api::ws::Registry::default());
    kudicall_api::ws::spawn_fanout_listener(realtime_subscriber, ws_registry.clone());
    crate::shutdown::spawn_ws_shutdown_listener(ws_registry.clone());

    // Location-sharing coordinate trail: ephemeral, TTL-bound Redis storage,
    // never Postgres — see `LocationUpdateStore`'s doc for why.
    let location_update_store: std::sync::Arc<dyn kudicall_domain::messaging::LocationUpdateStore> =
        std::sync::Arc::new(
            kudicall_infra::redis::messaging::RedisLocationUpdateStore::connect(&config.redis_url)
                .await
                .map_err(startup_error(
                    "redis: location update store connect (REDIS_URL)",
                ))?,
        );

    let pool = db::build_pool(&config).await.map_err(startup_error(
        "postgres: pool connect / migrate (DATABASE_URL)",
    ))?;
    let metrics = build_metrics();

    // Seed the first admin before serving (idempotent; fail-fast on a bad
    // ADMIN_EMAIL/ADMIN_PASSWORD, §2.3).
    crate::wiring::bootstrap_admin(&config, &pool)
        .await
        .map_err(startup_error(
            "admin bootstrap (ADMIN_EMAIL/ADMIN_PASSWORD seed)",
        ))?;

    let crate::wiring::ContactsServices {
        sync_contacts,
        check_contact,
        get_contact_settings,
        update_contact_settings,
        create_circle,
        add_circle_member,
        list_user_circles,
        get_circle_with_members,
        phone_hash_registrar,
    } = crate::wiring::build_contacts(pool.clone());

    let crate::wiring::IdentityServices {
        request_otp,
        verify_otp,
        refresh_session,
        logout,
        logout_all,
        get_profile,
        update_profile,
        set_pin,
        verify_pin,
        request_pin_reset,
        verify_pin_reset,
        reset_pin,
        access_verifier,
    } = crate::wiring::build_identity(&config, pool.clone(), phone_hash_registrar);

    let crate::wiring::AdminServices {
        admin_login,
        admin_verify,
        admin_refresh,
        admin_logout,
        admin_logout_all,
        admin_access_verifier,
    } = crate::wiring::build_admin(&config, pool.clone());

    let crate::wiring::FavouriteServices {
        add_favourite,
        remove_favourite,
        list_favourites,
        cursor_signer,
    } = crate::wiring::build_favourites(&config.jwt_secret, pool.clone());

    let crate::wiring::NotificationsServices {
        register_device_token,
        list_device_tokens,
        unregister_device_token,
        unregister_device_by_identifier,
        get_notification_preferences,
        update_notification_preferences,
        list_notifications,
        mark_notification_read,
        create_notification,
        push_sender,
    } = crate::wiring::build_notifications(&config, pool.clone())
        .map_err(startup_error("notifications wiring (push/email providers)"))?;

    let crate::wiring::AddressServices {
        create_address,
        list_addresses,
        update_address,
        delete_address,
        set_default_address,
    } = crate::wiring::build_addresses(pool.clone());
    let region_reference = crate::wiring::build_region_reference(pool.clone());

    let crate::wiring::PromotionServices {
        record_activity,
        get_promotion_leaderboard,
    } = crate::wiring::build_promotion(pool.clone());

    let crate::wiring::CommerceServices {
        create_store,
        get_store,
        list_my_clone_stores,
        list_my_master_stores,
        clone_store,
        get_store_hierarchy,
        update_store_hours,
        add_team_member,
        remove_team_member,
        list_store_products,
        create_product,
        update_product,
        deactivate_product,
        list_store_services,
        create_service,
        submit_quote,
        list_my_quotes,
        get_service,
        update_service,
        delete_service,
        remove_service_images,
        search_services_by_category,
        list_service_categories,
        get_cart,
        get_vendor_cart,
        clear_cart,
        dismiss_quote,
        add_to_cart,
        set_cart_item_quantity,
        remove_from_cart,
        place_order,
        get_order,
        list_my_orders,
        list_store_orders,
        confirm_delivery,
        cancel_order,
        rate_store,
        delete_review,
        list_store_reviews,
        get_user_review,
        create_product_group,
        update_product_group,
        delete_product_group,
        list_store_groups,
        list_group_members,
        add_product_to_group,
        remove_product_from_group,
        add_product_image,
        remove_product_image,
        list_product_images,
        attach_product_complimentary_group,
        detach_product_complimentary_group,
        list_product_complimentary_groups,
        attach_product_extras_group,
        detach_product_extras_group,
        list_product_extras_groups,
        attach_service_complimentary_group,
        detach_service_complimentary_group,
        list_service_complimentary_groups,
        attach_service_extras_group,
        detach_service_extras_group,
        list_service_extras_groups,
        toggle_product_like,
        set_product_like,
        list_liked_products,
        list_product_likers,
        get_product_like_stats,
        get_products_like_status,
        create_service_package,
        list_service_packages,
        update_service_package,
        delete_service_package,
        get_store_items,
        create_store_category,
        update_store_category,
        delete_store_category,
        list_all_store_categories,
        list_active_store_categories,
        assign_store_category,
        remove_store_category,
        list_categories_for_store,
        list_stores_for_category,
        favourite_category,
        unfavourite_category,
        list_favourite_categories,
        create_user_category,
        list_user_categories,
        list_assignable_categories,
        get_user_category,
        update_user_category,
        delete_user_category,
    } = crate::wiring::build_commerce(
        pool.clone(),
        config.commerce_fee_rate,
        realtime_publisher.clone(),
        record_activity.clone(),
    );

    let calls_adapters =
        crate::wiring::build_calls_adapters(&config, pool.clone(), realtime_adapter.clone())
            .await
            .map_err(startup_error(
                "calls adapters wiring (Redis PSTN guard, Firebase/APNs push)",
            ))?;

    let crate::wiring::PresenceServices {
        record_presence,
        check_online_status,
        change_notifier,
    } = crate::wiring::build_presence(&config.redis_url, pool.clone(), realtime_publisher.clone())
        .await
        .map_err(startup_error("presence wiring (Redis liveness tracker)"))?;

    let crate::wiring::PrivacyServices {
        block_user,
        unblock_user,
        list_blocks,
        get_presence_settings,
        update_presence_settings,
    } = crate::wiring::build_privacy(pool.clone(), change_notifier.clone());

    let crate::wiring::MessagingServices {
        create_direct_conversation,
        create_group_conversation,
        add_participant,
        get_conversation,
        list_user_conversations,
        list_group_conversations,
        get_conversation_livekit_token,
        list_broadcast_recipients,
        send_broadcast,
        send_message,
        product_cards,
        list_messages,
        send_attachment,
        reply_to_message,
        forward_message,
        advance_read_state,
        acknowledge_delivery,
        publish_typing,
        change_reaction,
        list_reactions,
        edit_message,
        delete_message,
        assign_conversation,
        transfer_conversation,
        unassign_conversation,
        resolve_conversation,
        get_unassigned_chats,
        get_my_assigned_chats,
        get_team_workload,
        update_chat_availability,
        start_location_sharing,
        stop_location_sharing,
        pause_location_sharing,
        resume_location_sharing,
        get_active_location_sessions,
        send_location_update,
        get_location_history,
        send_instant_product_offer,
        get_instant_product_offer,
        respond_to_instant_product_offer,
        convert_instant_product_offer,
        mark_instant_product_offer_converted,
        send_instant_service_offer,
        get_instant_service_offer,
        respond_to_instant_service_offer,
        start_chat_request,
        list_my_chat_requests,
        list_incoming_chat_requests,
        list_store_chat_requests,
        accept_chat_request,
        decline_chat_request,
        get_chat_request_messages,
        add_chat_request_message,
        request_money,
    } = crate::wiring::build_messaging(
        pool.clone(),
        realtime_publisher.clone(),
        location_update_store,
        record_activity.clone(),
        calls_adapters.sfu.clone(),
    );

    let crate::wiring::WalletServices {
        withdraw_funds,
        transfer_funds,
        transfer_money,
        start_funding,
        get_balance,
        handle_paystack_webhook,
        handle_monnify_webhook,
        dispatch_outbox_payouts,
        dispatch_chat_transfer_messages,
        reconcile_paystack_transactions,
        reconcile_monnify_disbursements,
        stellar,
    } = crate::wiring::build_wallet(&config, pool.clone(), realtime_publisher.clone());

    let crate::wiring::KycServices {
        verify_bvn,
        check_kyc_status,
    } = crate::wiring::build_kyc(&config, pool.clone());

    let routing_sessions = calls_adapters.routing_sessions.clone();
    let calls_clock = calls_adapters.clock.clone();
    let crate::wiring::CallsServices {
        initiate_call_workflow,
        accept_call,
        decline_call,
        end_call,
        mark_reviewing,
        get_call_history,
        get_call_session,
        join_call,
        leave_call,
        list_call_participants,
        send_call_instant_product,
        get_call_instant_product_offer,
        respond_to_call_instant_product_offer,
        start_offline_contact_call,
        handle_livekit_webhook,
        update_questionnaire,
        share_calculator,
        cancel_queued_call,
        connect_queued_call,
        get_queue_position,
        trigger_pstn_fallback,
        preview_batch_candidates,
        get_batch_state,
        start_batch_dispatch,
        accept_dispatch_attempt,
        decline_dispatch_attempt,
        mark_dispatch_attempt_reviewing,
        handle_dispatch_timeout,
    } = crate::wiring::build_calls(
        &config,
        calls_adapters,
        realtime_publisher,
        record_activity.clone(),
    );
    // Queue connection still has no approved HTTP or scheduler trigger.
    drop(connect_queued_call);

    // Routed-attempt timeout recovery runs in-process on every replica. The
    // due-id read only enumerates candidates; each id is settled atomically by
    // HandleDispatchTimeout, so stale/raced attempts are safe across replicas.
    // Detached rather than joined: the server keeps restarting this loop for
    // as long as it serves HTTP, rather than waiting for it to finish.
    let routed_attempt_timeout_batch_size = config.routed_attempt_timeout_worker_batch_size;
    let routed_attempt_timeout_poll_interval =
        std::time::Duration::from_secs(config.routed_attempt_timeout_worker_poll_interval_secs);
    // `actix_web::rt`, not raw `tokio`: this binary runs `#[actix_web::main]`,
    // and actix's spawn/sleep schedule onto the server's existing runtime.
    actix_web::rt::spawn(async move {
        loop {
            match routing_sessions
                .list_due_attempt_ids(calls_clock.now(), routed_attempt_timeout_batch_size)
                .await
            {
                Ok(attempt_ids) => {
                    for attempt_id in attempt_ids {
                        if let Err(error) = handle_dispatch_timeout
                            .execute(
                                kudicall_app::routing::handle_dispatch_timeout::HandleDispatchTimeoutCommand {
                                    attempt_id,
                                },
                            )
                            .await
                        {
                            tracing::warn!(
                                attempt_id = %attempt_id,
                                %error,
                                "routed-attempt timeout recovery failed"
                            );
                        }
                    }
                }
                Err(error) => {
                    tracing::warn!(%error, "routed-attempt timeout recovery scan failed");
                }
            }
            actix_web::rt::time::sleep(routed_attempt_timeout_poll_interval).await;
        }
    });

    // Both outbox workers run in-process on every replica. Kind-scoped claims
    // keep payouts and chat delivery from consuming each other's batch, while
    // each delivery side remains idempotent under at-least-once redelivery.
    let outbox_batch_size = config.outbox_batch_size;
    let outbox_poll_interval = std::time::Duration::from_secs(config.outbox_poll_interval_secs);
    let chat_outbox_poll_interval = outbox_poll_interval;
    actix_web::rt::spawn(async move {
        loop {
            match dispatch_chat_transfer_messages
                .run_once(outbox_batch_size)
                .await
            {
                Ok(report) if report.claimed > 0 => {
                    tracing::info!(
                        claimed = report.claimed,
                        delivered = report.delivered,
                        retried = report.retried,
                        dead = report.dead,
                        "chat transfer outbox worker pass"
                    );
                }
                Ok(_) => {}
                Err(error) => {
                    tracing::error!(%error, "chat transfer outbox worker failed to claim");
                }
            }
            actix_web::rt::time::sleep(chat_outbox_poll_interval).await;
        }
    });

    // `actix_web::rt`, not raw `tokio`: this binary runs `#[actix_web::main]`,
    // not `#[tokio::main]`, and `actix_web::rt::spawn`/`time::sleep` are what
    // schedule correctly onto actix's own runtime without adding a second,
    // redundant `tokio` dependency.
    actix_web::rt::spawn(async move {
        loop {
            match dispatch_outbox_payouts.run_once(outbox_batch_size).await {
                Ok(report) if report.claimed > 0 => {
                    tracing::info!(
                        claimed = report.claimed,
                        accepted = report.accepted,
                        settled = report.settled,
                        compensated = report.compensated,
                        already_resolved = report.already_resolved,
                        retried = report.retried,
                        dead = report.dead,
                        "outbox worker pass"
                    );
                }
                Ok(_) => {}
                Err(error) => {
                    tracing::error!(%error, "outbox worker pass failed to claim");
                }
            }
            actix_web::rt::time::sleep(outbox_poll_interval).await;
        }
    });

    // The internal consistency job (P9-06). Three read-only queries that
    // should always return nothing — see
    // `kudicall_infra::postgres::wallet::run_consistency_check`'s own docs
    // for what each one catches and why it can, in principle, ever find
    // anything at all. Any violation pages: a job that only writes rows
    // nobody reads is the same failure as the reconciliation job this
    // predates (architecture reference §4.7), just slower to notice.
    let ledger_imbalance_count = prometheus::IntGauge::new(
        "kudicall_ledger_imbalance_count",
        "Rows returned by the hourly internal ledger consistency check, summed \
         across all three checks. Zero is healthy; any other value is a page.",
    )
    .expect("a static, well-formed metric name and help string always builds");
    metrics
        .registry
        .register(Box::new(ledger_imbalance_count.clone()))
        .expect("first and only registration of this metric name");

    let consistency_pool = pool.clone();
    let consistency_check_interval =
        std::time::Duration::from_secs(config.consistency_check_interval_secs);
    actix_web::rt::spawn(async move {
        loop {
            match kudicall_infra::postgres::wallet::run_consistency_check(&consistency_pool).await {
                Ok(report) => {
                    let violations = report.violation_count();
                    ledger_imbalance_count.set(violations as i64);
                    if violations > 0 {
                        tracing::error!(
                            unbalanced_transactions = report.unbalanced_transactions.len(),
                            drifted_snapshots = report.drifted_snapshots.len(),
                            negative_balances = report.negative_balances.len(),
                            "internal ledger consistency check found a violation"
                        );
                        sentry::capture_message(
                            &format!(
                                "ledger consistency check: {violations} violation(s) \
                                 ({} unbalanced, {} drifted, {} negative)",
                                report.unbalanced_transactions.len(),
                                report.drifted_snapshots.len(),
                                report.negative_balances.len(),
                            ),
                            sentry::Level::Error,
                        );
                    }
                }
                Err(error) => {
                    // Unable to even check is at least as bad as finding a
                    // violation — it must page too, not just log.
                    tracing::error!(%error, "internal ledger consistency check failed to run");
                    sentry::capture_message(
                        &format!("ledger consistency check failed to run: {error}"),
                        sentry::Level::Error,
                    );
                }
            }
            actix_web::rt::time::sleep(consistency_check_interval).await;
        }
    });

    // The Paystack reconciliation job (P9-01/03/04/05). Severity decides how
    // loudly this pages, per the architecture reference §4.7: critical
    // classes (money recorded that never happened, or vice versa, or the two
    // sides disagree on how much) page at Sentry's Error level; the stuck-
    // pending class alerts at Warning; a status mismatch (almost always a
    // missed webhook that a later pass or redelivery heals on its own) is
    // logged but does not page — on-call still gets the visibility without
    // waking anyone for something that resolves itself.
    let paystack_reconciliation_window =
        chrono::Duration::hours(config.paystack_reconciliation_window_hours);
    let paystack_reconciliation_interval =
        std::time::Duration::from_secs(config.paystack_reconciliation_interval_secs);
    actix_web::rt::spawn(async move {
        loop {
            match reconcile_paystack_transactions
                .execute(paystack_reconciliation_window)
                .await
            {
                Ok(outcome) if !outcome.is_healthy() => {
                    tracing::warn!(
                        critical = outcome.critical,
                        high = outcome.high,
                        medium = outcome.medium,
                        "Paystack reconciliation found a mismatch"
                    );
                    if outcome.critical > 0 {
                        sentry::capture_message(
                            &format!(
                                "Paystack reconciliation: {} critical mismatch(es)",
                                outcome.critical
                            ),
                            sentry::Level::Error,
                        );
                    }
                    if outcome.high > 0 {
                        sentry::capture_message(
                            &format!(
                                "Paystack reconciliation: {} stuck-pending mismatch(es)",
                                outcome.high
                            ),
                            sentry::Level::Warning,
                        );
                    }
                }
                Ok(_) => {}
                Err(error) => {
                    tracing::error!(%error, "Paystack reconciliation pass failed to run");
                    sentry::capture_message(
                        &format!("Paystack reconciliation pass failed to run: {error}"),
                        sentry::Level::Error,
                    );
                }
            }
            actix_web::rt::time::sleep(paystack_reconciliation_interval).await;
        }
    });

    // The Monnify reconciliation job (P9-02/03/04/05). Same severity→alert
    // mapping as the Paystack job above, driven from the ledger's own
    // withdrawal records rather than a provider list — see
    // `ReconcileMonnifyDisbursements`'s own docs for why that direction alone
    // is sound for disbursements specifically.
    let monnify_reconciliation_window =
        chrono::Duration::hours(config.monnify_reconciliation_window_hours);
    let monnify_reconciliation_interval =
        std::time::Duration::from_secs(config.monnify_reconciliation_interval_secs);
    actix_web::rt::spawn(async move {
        loop {
            match reconcile_monnify_disbursements
                .execute(monnify_reconciliation_window)
                .await
            {
                Ok(outcome) if !outcome.is_healthy() => {
                    tracing::warn!(
                        critical = outcome.critical,
                        high = outcome.high,
                        medium = outcome.medium,
                        "Monnify reconciliation found a mismatch"
                    );
                    if outcome.critical > 0 {
                        sentry::capture_message(
                            &format!(
                                "Monnify reconciliation: {} critical mismatch(es)",
                                outcome.critical
                            ),
                            sentry::Level::Error,
                        );
                    }
                    if outcome.high > 0 {
                        sentry::capture_message(
                            &format!(
                                "Monnify reconciliation: {} stuck-pending mismatch(es)",
                                outcome.high
                            ),
                            sentry::Level::Warning,
                        );
                    }
                }
                Ok(_) => {}
                Err(error) => {
                    tracing::error!(%error, "Monnify reconciliation pass failed to run");
                    sentry::capture_message(
                        &format!("Monnify reconciliation pass failed to run: {error}"),
                        sentry::Level::Error,
                    );
                }
            }
            actix_web::rt::time::sleep(monnify_reconciliation_interval).await;
        }
    });

    // The Stellar USDC rail's background work, if it is switched on. Off by default:
    // with `STELLAR_ENABLED` unset there is no `stellar` here and nothing below runs.
    //
    // What the HTTP layer needs is taken before the workers consume the rest: the use
    // case that opens a deposit, and whether withdrawals may be sent at all. Each is
    // registered below only when present, so a deployment without the rail answers
    // these routes with a clean 404 rather than a framework error about missing data.
    let stellar_funding = stellar.as_ref().map(|s| s.start_stellar_funding.clone());
    let stellar_withdrawals_enabled = stellar
        .as_ref()
        .is_some_and(|s| s.dispatch_stellar_payouts.is_some());
    if let Some(stellar) = stellar {
        crate::stellar_workers::spawn(stellar);
    }

    let crate::wiring::CatalogServices {
        list_keywords,
        favourite_keyword,
        unfavourite_keyword,
        list_favourite_keywords,
        browse_catalog,
        record_keyword_click,
        suggest_keyword,
        keyword_preferences,
        search_products,
        recommend_stores,
    } = crate::wiring::build_catalog(pool.clone());

    let crate::wiring::MediaServices {
        create_media,
        confirm_media,
        get_media,
        delete_media,
    } = crate::wiring::build_media(&config, pool.clone());

    let image_urls =
        kudicall_api::image_url::ImageUrls::new(config.cloudflare_images_delivery_url.clone());
    let environment = config.environment;
    let bind = (config.host.clone(), config.port);
    tracing::info!("starting server on {}:{}", bind.0, bind.1);

    HttpServer::new(move || {
        App::new()
            .wrap(kudicall_api::middleware::CorrelationId)
            .wrap(sentry_actix::Sentry::new())
            .wrap(metrics.clone())
            .app_data(web::Data::new(metrics.registry.clone()))
            .app_data(web::Data::new(pool.clone()))
            .app_data(web::Data::new(request_otp.clone()))
            .app_data(web::Data::new(verify_otp.clone()))
            .app_data(web::Data::new(refresh_session.clone()))
            .app_data(web::Data::new(logout.clone()))
            .app_data(web::Data::new(logout_all.clone()))
            .app_data(web::Data::new(get_profile.clone()))
            .app_data(web::Data::new(update_profile.clone()))
            .app_data(web::Data::new(set_pin.clone()))
            .app_data(web::Data::new(verify_pin.clone()))
            .app_data(web::Data::new(request_pin_reset.clone()))
            .app_data(web::Data::new(verify_pin_reset.clone()))
            .app_data(web::Data::new(reset_pin.clone()))
            .app_data(web::Data::new(access_verifier.clone()))
            .app_data(web::Data::new(sync_contacts.clone()))
            .app_data(web::Data::new(check_contact.clone()))
            .app_data(web::Data::new(get_contact_settings.clone()))
            .app_data(web::Data::new(update_contact_settings.clone()))
            .app_data(web::Data::new(create_circle.clone()))
            .app_data(web::Data::new(add_circle_member.clone()))
            .app_data(web::Data::new(list_user_circles.clone()))
            .app_data(web::Data::new(get_circle_with_members.clone()))
            .app_data(web::Data::new(admin_login.clone()))
            .app_data(web::Data::new(admin_verify.clone()))
            .app_data(web::Data::new(admin_refresh.clone()))
            .app_data(web::Data::new(admin_logout.clone()))
            .app_data(web::Data::new(admin_logout_all.clone()))
            .app_data(web::Data::new(admin_access_verifier.clone()))
            .app_data(web::Data::new(register_device_token.clone()))
            .app_data(web::Data::new(list_device_tokens.clone()))
            .app_data(web::Data::new(unregister_device_token.clone()))
            .app_data(web::Data::new(unregister_device_by_identifier.clone()))
            .app_data(web::Data::new(block_user.clone()))
            .app_data(web::Data::new(unblock_user.clone()))
            .app_data(web::Data::new(list_blocks.clone()))
            .app_data(web::Data::new(get_presence_settings.clone()))
            .app_data(web::Data::new(update_presence_settings.clone()))
            .app_data(web::Data::new(add_favourite.clone()))
            .app_data(web::Data::new(remove_favourite.clone()))
            .app_data(web::Data::new(list_favourites.clone()))
            .app_data(web::Data::new(cursor_signer.clone()))
            .app_data(web::Data::new(get_notification_preferences.clone()))
            .app_data(web::Data::new(update_notification_preferences.clone()))
            .app_data(web::Data::new(list_notifications.clone()))
            .app_data(web::Data::new(mark_notification_read.clone()))
            .app_data(web::Data::new(create_notification.clone()))
            .app_data(web::Data::new(push_sender.clone()))
            .app_data(web::Data::new(create_address.clone()))
            .app_data(web::Data::new(list_addresses.clone()))
            .app_data(web::Data::new(update_address.clone()))
            .app_data(web::Data::new(delete_address.clone()))
            .app_data(web::Data::new(set_default_address.clone()))
            .app_data(web::Data::new(create_user_category.clone()))
            .app_data(web::Data::new(list_user_categories.clone()))
            .app_data(web::Data::new(list_assignable_categories.clone()))
            .app_data(web::Data::new(get_user_category.clone()))
            .app_data(web::Data::new(update_user_category.clone()))
            .app_data(web::Data::new(delete_user_category.clone()))
            .app_data(web::Data::new(region_reference.clone()))
            .app_data(web::Data::new(create_store.clone()))
            .app_data(web::Data::new(get_store.clone()))
            .app_data(web::Data::new(list_my_clone_stores.clone()))
            .app_data(web::Data::new(list_my_master_stores.clone()))
            .app_data(web::Data::new(clone_store.clone()))
            .app_data(web::Data::new(get_store_hierarchy.clone()))
            .app_data(web::Data::new(update_store_hours.clone()))
            .app_data(web::Data::new(add_team_member.clone()))
            .app_data(web::Data::new(remove_team_member.clone()))
            .app_data(web::Data::new(list_store_products.clone()))
            .app_data(web::Data::new(create_product.clone()))
            .app_data(web::Data::new(update_product.clone()))
            .app_data(web::Data::new(deactivate_product.clone()))
            .app_data(web::Data::new(list_store_services.clone()))
            .app_data(web::Data::new(create_service.clone()))
            .app_data(web::Data::new(submit_quote.clone()))
            .app_data(web::Data::new(list_my_quotes.clone()))
            .app_data(web::Data::new(get_service.clone()))
            .app_data(web::Data::new(update_service.clone()))
            .app_data(web::Data::new(delete_service.clone()))
            .app_data(web::Data::new(remove_service_images.clone()))
            .app_data(web::Data::new(search_services_by_category.clone()))
            .app_data(web::Data::new(list_service_categories.clone()))
            .app_data(web::Data::new(rate_store.clone()))
            .app_data(web::Data::new(delete_review.clone()))
            .app_data(web::Data::new(list_store_reviews.clone()))
            .app_data(web::Data::new(get_user_review.clone()))
            .app_data(web::Data::new(create_product_group.clone()))
            .app_data(web::Data::new(update_product_group.clone()))
            .app_data(web::Data::new(delete_product_group.clone()))
            .app_data(web::Data::new(list_store_groups.clone()))
            .app_data(web::Data::new(list_group_members.clone()))
            .app_data(web::Data::new(add_product_to_group.clone()))
            .app_data(web::Data::new(remove_product_from_group.clone()))
            .app_data(web::Data::new(add_product_image.clone()))
            .app_data(web::Data::new(remove_product_image.clone()))
            .app_data(web::Data::new(list_product_images.clone()))
            .app_data(web::Data::new(attach_product_complimentary_group.clone()))
            .app_data(web::Data::new(detach_product_complimentary_group.clone()))
            .app_data(web::Data::new(list_product_complimentary_groups.clone()))
            .app_data(web::Data::new(attach_product_extras_group.clone()))
            .app_data(web::Data::new(detach_product_extras_group.clone()))
            .app_data(web::Data::new(list_product_extras_groups.clone()))
            .app_data(web::Data::new(attach_service_complimentary_group.clone()))
            .app_data(web::Data::new(detach_service_complimentary_group.clone()))
            .app_data(web::Data::new(list_service_complimentary_groups.clone()))
            .app_data(web::Data::new(attach_service_extras_group.clone()))
            .app_data(web::Data::new(detach_service_extras_group.clone()))
            .app_data(web::Data::new(list_service_extras_groups.clone()))
            .app_data(web::Data::new(toggle_product_like.clone()))
            .app_data(web::Data::new(set_product_like.clone()))
            .app_data(web::Data::new(list_liked_products.clone()))
            .app_data(web::Data::new(list_product_likers.clone()))
            .app_data(web::Data::new(get_product_like_stats.clone()))
            .app_data(web::Data::new(get_products_like_status.clone()))
            .app_data(web::Data::new(create_service_package.clone()))
            .app_data(web::Data::new(list_service_packages.clone()))
            .app_data(web::Data::new(update_service_package.clone()))
            .app_data(web::Data::new(delete_service_package.clone()))
            .app_data(web::Data::new(get_store_items.clone()))
            .app_data(web::Data::new(create_store_category.clone()))
            .app_data(web::Data::new(update_store_category.clone()))
            .app_data(web::Data::new(delete_store_category.clone()))
            .app_data(web::Data::new(list_all_store_categories.clone()))
            .app_data(web::Data::new(get_promotion_leaderboard.clone()))
            .app_data(web::Data::new(list_active_store_categories.clone()))
            .app_data(web::Data::new(assign_store_category.clone()))
            .app_data(web::Data::new(remove_store_category.clone()))
            .app_data(web::Data::new(list_categories_for_store.clone()))
            .app_data(web::Data::new(list_stores_for_category.clone()))
            .app_data(web::Data::new(favourite_category.clone()))
            .app_data(web::Data::new(unfavourite_category.clone()))
            .app_data(web::Data::new(list_favourite_categories.clone()))
            .app_data(web::Data::new(get_cart.clone()))
            .app_data(web::Data::new(get_vendor_cart.clone()))
            .app_data(web::Data::new(clear_cart.clone()))
            .app_data(web::Data::new(dismiss_quote.clone()))
            .app_data(web::Data::new(add_to_cart.clone()))
            .app_data(web::Data::new(set_cart_item_quantity.clone()))
            .app_data(web::Data::new(remove_from_cart.clone()))
            .app_data(web::Data::new(place_order.clone()))
            .app_data(web::Data::new(get_order.clone()))
            .app_data(web::Data::new(list_my_orders.clone()))
            .app_data(web::Data::new(list_store_orders.clone()))
            .app_data(web::Data::new(confirm_delivery.clone()))
            .app_data(web::Data::new(cancel_order.clone()))
            .app_data(web::Data::new(create_direct_conversation.clone()))
            .app_data(web::Data::new(create_group_conversation.clone()))
            .app_data(web::Data::new(add_participant.clone()))
            .app_data(web::Data::new(get_conversation.clone()))
            .app_data(web::Data::new(list_user_conversations.clone()))
            .app_data(web::Data::new(image_urls.clone()))
            .app_data(web::Data::new(list_group_conversations.clone()))
            .app_data(web::Data::new(get_conversation_livekit_token.clone()))
            .app_data(web::Data::new(list_broadcast_recipients.clone()))
            .app_data(web::Data::new(send_broadcast.clone()))
            .app_data(web::Data::new(request_money.clone()))
            .app_data(web::Data::new(transfer_money.clone()))
            .app_data(web::Data::new(send_message.clone()))
            .app_data(web::Data::new(product_cards.clone()))
            .app_data(web::Data::new(list_messages.clone()))
            .app_data(web::Data::new(send_attachment.clone()))
            .app_data(web::Data::new(reply_to_message.clone()))
            .app_data(web::Data::new(forward_message.clone()))
            .app_data(web::Data::new(advance_read_state.clone()))
            .app_data(web::Data::new(acknowledge_delivery.clone()))
            .app_data(web::Data::new(publish_typing.clone()))
            .app_data(web::Data::new(change_reaction.clone()))
            .app_data(web::Data::new(list_reactions.clone()))
            .app_data(web::Data::new(edit_message.clone()))
            .app_data(web::Data::new(delete_message.clone()))
            .app_data(web::Data::new(assign_conversation.clone()))
            .app_data(web::Data::new(transfer_conversation.clone()))
            .app_data(web::Data::new(unassign_conversation.clone()))
            .app_data(web::Data::new(resolve_conversation.clone()))
            .app_data(web::Data::new(get_unassigned_chats.clone()))
            .app_data(web::Data::new(get_my_assigned_chats.clone()))
            .app_data(web::Data::new(get_team_workload.clone()))
            .app_data(web::Data::new(update_chat_availability.clone()))
            .app_data(web::Data::new(start_location_sharing.clone()))
            .app_data(web::Data::new(stop_location_sharing.clone()))
            .app_data(web::Data::new(pause_location_sharing.clone()))
            .app_data(web::Data::new(resume_location_sharing.clone()))
            .app_data(web::Data::new(get_active_location_sessions.clone()))
            .app_data(web::Data::new(send_location_update.clone()))
            .app_data(web::Data::new(get_location_history.clone()))
            .app_data(web::Data::new(send_instant_product_offer.clone()))
            .app_data(web::Data::new(get_instant_product_offer.clone()))
            .app_data(web::Data::new(respond_to_instant_product_offer.clone()))
            .app_data(web::Data::new(convert_instant_product_offer.clone()))
            .app_data(web::Data::new(mark_instant_product_offer_converted.clone()))
            .app_data(web::Data::new(send_instant_service_offer.clone()))
            .app_data(web::Data::new(get_instant_service_offer.clone()))
            .app_data(web::Data::new(respond_to_instant_service_offer.clone()))
            .app_data(web::Data::new(start_chat_request.clone()))
            .app_data(web::Data::new(list_my_chat_requests.clone()))
            .app_data(web::Data::new(list_incoming_chat_requests.clone()))
            .app_data(web::Data::new(list_store_chat_requests.clone()))
            .app_data(web::Data::new(accept_chat_request.clone()))
            .app_data(web::Data::new(decline_chat_request.clone()))
            .app_data(web::Data::new(get_chat_request_messages.clone()))
            .app_data(web::Data::new(add_chat_request_message.clone()))
            .app_data(web::Data::new(withdraw_funds.clone()))
            .app_data(web::Data::new(transfer_funds.clone()))
            .app_data(web::Data::new(start_funding.clone()))
            .configure({
                let stellar_funding = stellar_funding.clone();
                move |cfg: &mut web::ServiceConfig| {
                    if let Some(funding) = stellar_funding {
                        cfg.app_data(web::Data::new(funding));
                    }
                    if stellar_withdrawals_enabled {
                        cfg.app_data(web::Data::new(
                            kudicall_api::user::wallet::handlers::StellarWithdrawalsEnabled,
                        ));
                    }
                }
            })
            .app_data(web::Data::new(get_balance.clone()))
            .app_data(web::Data::new(verify_bvn.clone()))
            .app_data(web::Data::new(check_kyc_status.clone()))
            .app_data(web::Data::new(handle_paystack_webhook.clone()))
            .app_data(web::Data::new(handle_monnify_webhook.clone()))
            .app_data(web::Data::new(initiate_call_workflow.clone()))
            .app_data(web::Data::new(trigger_pstn_fallback.clone()))
            .app_data(web::Data::new(accept_call.clone()))
            .app_data(web::Data::new(decline_call.clone()))
            .app_data(web::Data::new(end_call.clone()))
            .app_data(web::Data::new(mark_reviewing.clone()))
            .app_data(web::Data::new(update_questionnaire.clone()))
            .app_data(web::Data::new(share_calculator.clone()))
            .app_data(web::Data::new(get_call_history.clone()))
            .app_data(web::Data::new(get_call_session.clone()))
            .app_data(web::Data::new(join_call.clone()))
            .app_data(web::Data::new(leave_call.clone()))
            .app_data(web::Data::new(list_call_participants.clone()))
            .app_data(web::Data::new(send_call_instant_product.clone()))
            .app_data(web::Data::new(get_call_instant_product_offer.clone()))
            .app_data(web::Data::new(
                respond_to_call_instant_product_offer.clone(),
            ))
            .app_data(web::Data::new(start_offline_contact_call.clone()))
            .app_data(web::Data::new(record_presence.clone()))
            .app_data(web::Data::new(check_online_status.clone()))
            .app_data(web::Data::new(handle_livekit_webhook.clone()))
            .app_data(web::Data::new(cancel_queued_call.clone()))
            .app_data(web::Data::new(get_queue_position.clone()))
            .app_data(web::Data::new(preview_batch_candidates.clone()))
            .app_data(web::Data::new(get_batch_state.clone()))
            .app_data(web::Data::new(start_batch_dispatch.clone()))
            .app_data(web::Data::new(accept_dispatch_attempt.clone()))
            .app_data(web::Data::new(decline_dispatch_attempt.clone()))
            .app_data(web::Data::new(mark_dispatch_attempt_reviewing.clone()))
            .app_data(web::Data::new(list_keywords.clone()))
            .app_data(web::Data::new(favourite_keyword.clone()))
            .app_data(web::Data::new(unfavourite_keyword.clone()))
            .app_data(web::Data::new(list_favourite_keywords.clone()))
            .app_data(web::Data::new(browse_catalog.clone()))
            .app_data(web::Data::new(record_keyword_click.clone()))
            .app_data(web::Data::new(suggest_keyword.clone()))
            .app_data(web::Data::new(keyword_preferences.clone()))
            .app_data(web::Data::new(search_products.clone()))
            .app_data(web::Data::new(recommend_stores.clone()))
            .app_data(web::Data::new(create_media.clone()))
            .app_data(web::Data::new(confirm_media.clone()))
            .app_data(web::Data::new(get_media.clone()))
            .app_data(web::Data::new(delete_media.clone()))
            .app_data(web::Data::from(ws_registry.clone()))
            .configure(|cfg| configure_with_environment(cfg, environment))
    })
    .bind(bind)?
    .run()
    .await
}

/// Mount all routes and docs, with both OpenAPI documents served (the
/// "local/dev" case). Test-only: every integration test in this
/// module exercises the real wiring and is entitled to see the admin
/// surface. `run` calls [`configure_with_environment`] instead, so a
/// production boot never does.
///
/// Placed here, after every real route registration, deliberately: the
/// route-table self-check below (`registered_route_paths`) finds the end of
/// the wiring by splitting the source on the first `#[cfg(test)]` line, so a
/// `#[cfg(test)]` item above that point would truncate the table it reads.
#[cfg(test)]
pub fn configure(cfg: &mut web::ServiceConfig) {
    configure_with_environment(cfg, Environment::Development);
}

#[cfg(test)]
mod tests {
    use super::*;
    use actix_web::web::Data;
    use actix_web::{test, App};
    use async_trait::async_trait;
    use chrono::Duration;
    use kudicall_app::calls::get_call_history::GetCallHistory;
    use kudicall_app::commerce::user_category::{
        CreateUserCategory, DeleteUserCategory, GetUserCategory, ListUserCategories,
        UpdateUserCategory,
    };
    use kudicall_app::commerce::{
        CreateStoreCategory, DeleteStoreCategory, FavouriteCategory, ListActiveStoreCategories,
        ListAllStoreCategories, ListFavouriteCategories, UnfavouriteCategory, UpdateStoreCategory,
    };
    use kudicall_app::geo::create_address::CreateAddress;
    use kudicall_app::geo::delete_address::DeleteAddress;
    use kudicall_app::geo::list_addresses::ListAddresses;
    use kudicall_app::geo::reference::RegionReference;
    use kudicall_app::geo::set_default_address::SetDefaultAddress;
    use kudicall_app::geo::update_address::UpdateAddress;
    use kudicall_app::identity::get_profile::GetProfile;
    use kudicall_app::identity::logout::Logout;
    use kudicall_app::identity::policy::{OtpPolicy, SessionPolicy};
    use kudicall_app::identity::refresh_session::RefreshSession;
    use kudicall_app::identity::request_otp::RequestOtp;
    use kudicall_app::identity::update_profile::UpdateProfile;
    use kudicall_app::identity::verify_otp::VerifyOtp;
    use kudicall_app::media::testing::FakeMediaStorage;
    use kudicall_app::media::{ConfirmMedia, CreateMedia, DeleteMedia, GetMedia};
    use kudicall_app::notification::create_notification::CreateNotification;
    use kudicall_app::notification::get_notification_preferences::GetNotificationPreferences;
    use kudicall_app::notification::list_device_tokens::ListDeviceTokens;
    use kudicall_app::notification::list_notifications::ListNotifications;
    use kudicall_app::notification::mark_notification_read::MarkNotificationRead;
    use kudicall_app::notification::register_device_token::RegisterDeviceToken;
    use kudicall_app::notification::unregister_device_by_identifier::UnregisterDeviceByIdentifier;
    use kudicall_app::notification::unregister_device_token::UnregisterDeviceToken;
    use kudicall_app::notification::update_notification_preferences::UpdateNotificationPreferences;
    use kudicall_app::routing::preview_batch_candidates::PreviewBatchCandidates;
    use kudicall_common::{Clock, KeywordId, SecretString, StoreCategoryId, SystemClock};
    use kudicall_domain::calls::port::{CallRepository, RoutingCandidateSource};
    use kudicall_domain::commerce::CategoryFavouriteRepository;
    use kudicall_domain::commerce::StoreCategoryRepository;
    use kudicall_domain::commerce::UserCategoryRepository;
    use kudicall_domain::error::DomainError;
    use kudicall_domain::geo::AddressRepository;
    use kudicall_domain::identity::{
        AccessTokenVerifier, OtpCode, OtpSender, PhoneNumber, TokenIssuer, User,
    };
    use kudicall_domain::media::{MediaRepository, MediaStorage};
    use kudicall_domain::notification::{
        DeviceTokenRepository, NotificationPreferencesRepository, NotificationRepository,
    };
    use kudicall_domain::realtime::{RealtimeEvent, RealtimePublisher, RealtimeSubscriber};
    use kudicall_infra::crypto::{
        HmacOtpHasher, HmacRefreshTokenHasher, Hs256TokenIssuer, Hs256TokenVerifier,
        OsRngRefreshTokenGenerator,
    };
    use kudicall_infra::postgres::calls::PgRoutingSessionRepository;
    use kudicall_infra::postgres::commerce::PgCategoryFavouriteRepository;
    use kudicall_infra::postgres::commerce::PgStoreCategoryRepository;
    use kudicall_infra::postgres::commerce::PgUserCategoryRepository;
    use kudicall_infra::postgres::geo::{PgAddressRepository, PgRegionReferenceQueries};
    use kudicall_infra::postgres::identity::{
        PgIdentityUnitOfWork, PgOtpChallengeRepository, PgUserRepository,
    };
    use kudicall_infra::postgres::media::PgMediaRepository;
    use kudicall_infra::postgres::notification::{
        PgDeviceTokenRepository, PgNotificationPreferencesRepository, PgNotificationRepository,
    };
    use kudicall_infra::redis::realtime::RedisRealtimeAdapter;
    use sqlx::PgPool;
    use std::sync::{Arc, Mutex};

    /// Every path this file registers with `.route(...)`, read out of the
    /// source itself.
    ///
    /// Reading the source rather than keeping a second list is the point: a
    /// hand-maintained copy of the route table is exactly the thing that goes
    /// stale, and a route missing from the OpenAPI documents is a route no
    /// client knows exists.
    fn registered_routes() -> Vec<(String, String)> {
        let source = include_str!("http.rs");
        // Stop at the test module so the URIs used by tests below are not
        // mistaken for registrations.
        let wiring = source
            .split_once("\n#[cfg(test)]")
            .map(|(before, _)| before)
            .unwrap_or(source);

        let mut routes = Vec::new();
        for fragment in wiring.split(".route(").skip(1) {
            let Some(rest) = fragment.split_once('"') else {
                continue;
            };
            let Some((path, _)) = rest.1.split_once('"') else {
                continue;
            };
            let method = ["get", "post", "put", "patch", "delete"]
                .into_iter()
                .find(|method| fragment.contains(&format!("web::{method}()")))
                .expect("every .route registration names an HTTP method")
                .to_string();
            let route = (method, path.to_string());
            if !routes.contains(&route) {
                routes.push(route);
            }
        }
        routes
    }

    /// Every handler belongs to exactly one document. A route
    /// in neither is undocumented; a route in both leaks the admin surface
    /// into the spec shipped to clients.
    #[actix_web::test]
    async fn every_registered_route_appears_in_exactly_one_openapi_document() {
        let user = serde_json::to_value(UserApiDoc::openapi()).expect("serialises");
        let admin = serde_json::to_value(AdminApiDoc::openapi()).expect("serialises");

        let routes = registered_routes();
        assert!(
            routes.len() > 20,
            "the route table failed to parse: only {} operations found",
            routes.len()
        );

        for (method, path) in routes {
            let in_user = !user["paths"][&path][&method].is_null();
            let in_admin = !admin["paths"][&path][&method].is_null();
            assert!(
                in_user ^ in_admin,
                "{method} {path} is in {} document(s); it must be in exactly one",
                usize::from(in_user) + usize::from(in_admin)
            );
        }
    }

    struct EmptyCallHistoryRepository;

    #[async_trait]
    impl CallRepository for EmptyCallHistoryRepository {
        async fn create(&self, _call: &kudicall_domain::calls::Call) -> Result<(), DomainError> {
            unreachable!("route test only reads call history")
        }

        async fn create_batch(
            &self,
            _calls: &[kudicall_domain::calls::Call],
        ) -> Result<(), DomainError> {
            unreachable!("route test only reads call history")
        }

        async fn find_by_channel_id(
            &self,
            _channel_id: &str,
        ) -> Result<Vec<kudicall_domain::calls::Call>, DomainError> {
            unreachable!("route test only reads call history")
        }

        async fn find_by_id(
            &self,
            _id: kudicall_common::CallId,
        ) -> Result<Option<kudicall_domain::calls::Call>, DomainError> {
            unreachable!("route test only reads call history")
        }

        async fn resolve_channel_id(&self, _id: &str) -> Result<Option<String>, DomainError> {
            unreachable!("route test only reads call history")
        }

        async fn try_accept(
            &self,
            _channel_id: &str,
            _callee_user_id: kudicall_common::UserId,
            _now: chrono::DateTime<chrono::Utc>,
        ) -> Result<kudicall_domain::calls::port::AcceptAttemptOutcome, DomainError> {
            unreachable!("route test only reads call history")
        }

        async fn try_decline(
            &self,
            _channel_id: &str,
            _callee_user_id: kudicall_common::UserId,
            _reason: Option<String>,
            _other_reason: Option<String>,
            _now: chrono::DateTime<chrono::Utc>,
        ) -> Result<kudicall_domain::calls::port::DeclineAttemptOutcome, DomainError> {
            unreachable!("route test only reads call history")
        }

        async fn terminate_channel(
            &self,
            _channel_id: &str,
            _ended_by: kudicall_common::UserId,
            _now: chrono::DateTime<chrono::Utc>,
        ) -> Result<kudicall_domain::calls::port::TerminateChannelOutcome, DomainError> {
            unreachable!("route test only reads call history")
        }

        async fn save_bulk_dispatch_state(
            &self,
            _call_id: kudicall_common::CallId,
            _state: &kudicall_domain::calls::BulkDispatchState,
        ) -> Result<(), DomainError> {
            unreachable!("route test only reads call history")
        }

        async fn update_questionnaire(
            &self,
            _channel_id: &str,
            _caller_id: kudicall_common::UserId,
            _questionnaire: &kudicall_domain::calls::Questionnaire,
        ) -> Result<kudicall_domain::calls::port::QuestionnaireUpdateOutcome, DomainError> {
            unreachable!("route test only reads call history")
        }

        async fn list_history_for_user(
            &self,
            _user_id: kudicall_common::UserId,
            _limit: u32,
        ) -> Result<Vec<kudicall_domain::calls::Call>, DomainError> {
            Ok(Vec::new())
        }
    }

    struct EmptyRoutingCandidates;

    #[async_trait]
    impl RoutingCandidateSource for EmptyRoutingCandidates {
        async fn preview(
            &self,
            _target: kudicall_domain::calls::BulkTarget,
            _limit: u32,
        ) -> Result<Vec<kudicall_domain::calls::port::RoutingCandidate>, DomainError> {
            Ok(Vec::new())
        }
    }

    #[actix_web::test]
    async fn calls_routes_mount_static_history_and_batches_with_authentication() {
        let secret = SecretString::new("a-sufficiently-long-jwt-secret-1234");
        let clock = Arc::new(SystemClock);
        let issuer = Hs256TokenIssuer::new(&secret, Duration::minutes(15), clock.clone());
        let user = User::register(
            kudicall_common::UserId::generate(),
            PhoneNumber::parse("+2348070001235").expect("test phone is valid"),
            clock.now(),
        );
        let access = issuer.issue_access(&user).expect("signing succeeds").token;
        let access_verifier: Arc<dyn AccessTokenVerifier> =
            Arc::new(Hs256TokenVerifier::new(&secret));

        let calls: Arc<dyn CallRepository> = Arc::new(EmptyCallHistoryRepository);
        let candidates: Arc<dyn RoutingCandidateSource> = Arc::new(EmptyRoutingCandidates);
        // Preview exits before persistence for an empty candidate set, so a
        // lazy pool keeps this route test fully in-memory while satisfying the
        // production repository type expected by the use case.
        let lazy_pool = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgres://route-test:route-test@localhost/route-test")
            .expect("static test database URL is syntactically valid");
        let sessions: Arc<dyn kudicall_domain::calls::port::RoutingSessionRepository> =
            Arc::new(PgRoutingSessionRepository::new(lazy_pool));
        let get_call_history = Arc::new(GetCallHistory::new(calls));
        let preview_batch_candidates =
            Arc::new(PreviewBatchCandidates::new(candidates, sessions, clock));

        let app = test::init_service(
            App::new()
                .app_data(Data::new(access_verifier))
                .app_data(Data::new(get_call_history))
                .app_data(Data::new(preview_batch_candidates))
                .configure(configure),
        )
        .await;

        let history = test::TestRequest::get()
            .uri("/v1/calls/history?limit=20")
            .insert_header(("Authorization", format!("Bearer {access}")))
            .to_request();
        assert_eq!(test::call_service(&app, history).await.status(), 200);

        let batches = test::TestRequest::post()
            .uri("/v1/calls/batches")
            .insert_header(("Authorization", format!("Bearer {access}")))
            .set_json(serde_json::json!({
                "target": { "kind": "category", "category_id": 41 },
                "call_type": "audio"
            }))
            .to_request();
        assert_eq!(test::call_service(&app, batches).await.status(), 200);
    }

    #[actix_web::test]
    async fn app_serves_liveness() {
        let app = test::init_service(App::new().configure(configure)).await;
        let req = test::TestRequest::get().uri("/health/live").to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);
    }

    #[actix_web::test]
    async fn app_serves_metrics_after_a_request() {
        let app = test::init_service(App::new().wrap(build_metrics()).configure(configure)).await;

        // generate one data point
        let req = test::TestRequest::get().uri("/health/live").to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 200);

        let req = test::TestRequest::get().uri("/metrics").to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);
        let body = test::read_body(resp).await;
        let text = String::from_utf8(body.to_vec()).unwrap();
        assert!(text.contains("kudicall_http_requests_total"));
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn app_serves_readiness_when_the_database_is_reachable(pool: PgPool) {
        let app =
            test::init_service(App::new().app_data(Data::new(pool)).configure(configure)).await;
        let req = test::TestRequest::get().uri("/health/ready").to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn readiness_is_503_when_the_database_is_unreachable(pool: PgPool) {
        pool.close().await;
        let app =
            test::init_service(App::new().app_data(Data::new(pool)).configure(configure)).await;
        let req = test::TestRequest::get().uri("/health/ready").to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 503);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["code"], "system.not_ready");
    }

    #[actix_web::test]
    async fn public_region_reference_route_is_mounted_without_authentication() {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgres://route-test:route-test@localhost/route-test")
            .expect("static test database URL is syntactically valid");
        let reference = Arc::new(RegionReference::new(Arc::new(
            PgRegionReferenceQueries::new(pool),
        )));
        let app = test::init_service(
            App::new()
                .app_data(Data::new(reference))
                .configure(configure),
        )
        .await;
        let request = test::TestRequest::get()
            .uri("/v1/regions?mode=unsupported")
            .to_request();
        let response = test::call_service(&app, request).await;

        assert_eq!(response.status(), 400);
        let body: serde_json::Value = test::read_body_json(response).await;
        assert_eq!(body["code"], "request.malformed");
    }

    #[actix_web::test]
    async fn app_serves_openapi_json() {
        let app = test::init_service(App::new().configure(configure)).await;
        let req = test::TestRequest::get()
            .uri("/api-docs/user.json")
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);
    }

    /// A test sender that records the code instead of sending it, so the E2E can
    /// read the code request-otp would have delivered.
    struct RecordingSender {
        sent: Arc<Mutex<Vec<String>>>,
    }

    #[async_trait]
    impl OtpSender for RecordingSender {
        async fn send(&self, _phone: &PhoneNumber, code: &OtpCode) -> Result<(), DomainError> {
            self.sent.lock().unwrap().push(code.as_str().to_string());
            Ok(())
        }
    }

    struct TestServices {
        request_otp: Arc<RequestOtp>,
        verify_otp: Arc<VerifyOtp>,
        refresh_session: Arc<RefreshSession>,
        logout: Arc<Logout>,
        get_profile: Arc<GetProfile>,
        update_profile: Arc<UpdateProfile>,
        access_verifier: Arc<dyn AccessTokenVerifier>,
    }

    fn build_use_cases(pool: PgPool, sent: Arc<Mutex<Vec<String>>>) -> TestServices {
        let secret = SecretString::new("a-sufficiently-long-jwt-secret-1234");
        let clock = Arc::new(SystemClock);
        let otp_hasher = Arc::new(HmacOtpHasher::from_jwt_secret(&secret));
        let refresh_hasher = Arc::new(HmacRefreshTokenHasher::from_jwt_secret(&secret));
        let refresh_generator = Arc::new(OsRngRefreshTokenGenerator::new());
        let repo = Arc::new(PgOtpChallengeRepository::new(pool.clone()));
        let sender = Arc::new(RecordingSender { sent });
        let request_otp = Arc::new(RequestOtp::new(
            repo,
            sender,
            otp_hasher.clone(),
            clock.clone(),
            OtpPolicy::default(),
        ));
        // Built before `pool` moves into `PgIdentityUnitOfWork::new(pool)` below.
        let user_repo = Arc::new(PgUserRepository::new(pool.clone()));
        let get_profile = Arc::new(GetProfile::new(user_repo.clone()));
        let update_profile = Arc::new(UpdateProfile::new(user_repo, clock.clone()));

        let phone_hash_registrar = crate::wiring::build_contacts(pool.clone()).phone_hash_registrar;

        let uow = Arc::new(PgIdentityUnitOfWork::new(pool));
        let issuer = Arc::new(Hs256TokenIssuer::new(
            &secret,
            Duration::minutes(15),
            clock.clone(),
        ));
        let policy = SessionPolicy::default();
        let verify_otp = Arc::new(VerifyOtp::new(
            uow.clone(),
            otp_hasher,
            issuer.clone(),
            refresh_generator.clone(),
            refresh_hasher.clone(),
            clock.clone(),
            policy,
            phone_hash_registrar,
        ));
        let refresh_session = Arc::new(RefreshSession::new(
            uow.clone(),
            issuer,
            refresh_generator,
            refresh_hasher.clone(),
            clock.clone(),
            policy,
        ));
        let logout = Arc::new(Logout::new(uow, refresh_hasher, clock));
        let access_verifier: Arc<dyn AccessTokenVerifier> =
            Arc::new(Hs256TokenVerifier::new(&secret));
        TestServices {
            request_otp,
            verify_otp,
            refresh_session,
            logout,
            get_profile,
            update_profile,
            access_verifier,
        }
    }

    struct NotificationTestServices {
        register_device_token: Arc<RegisterDeviceToken>,
        list_device_tokens: Arc<ListDeviceTokens>,
        unregister_device_token: Arc<UnregisterDeviceToken>,
        unregister_device_by_identifier: Arc<UnregisterDeviceByIdentifier>,
        get_notification_preferences: Arc<GetNotificationPreferences>,
        update_notification_preferences: Arc<UpdateNotificationPreferences>,
        list_notifications: Arc<ListNotifications>,
        mark_notification_read: Arc<MarkNotificationRead>,
        create_notification: Arc<CreateNotification>,
    }

    /// Builds the notification use cases directly from `pool` — no `Config`
    /// needed, since none of these call `PushSender` (nothing in this slice
    /// sends a push yet).
    fn build_notification_use_cases(pool: PgPool) -> NotificationTestServices {
        let clock = Arc::new(SystemClock);
        let device_token_repo: Arc<dyn DeviceTokenRepository> =
            Arc::new(PgDeviceTokenRepository::new(pool.clone()));
        let preferences_repo: Arc<dyn NotificationPreferencesRepository> =
            Arc::new(PgNotificationPreferencesRepository::new(pool.clone()));
        let notification_repo: Arc<dyn NotificationRepository> =
            Arc::new(PgNotificationRepository::new(pool));
        NotificationTestServices {
            register_device_token: Arc::new(RegisterDeviceToken::new(
                device_token_repo.clone(),
                clock.clone(),
            )),
            list_device_tokens: Arc::new(ListDeviceTokens::new(device_token_repo.clone())),
            unregister_device_token: Arc::new(UnregisterDeviceToken::new(
                device_token_repo.clone(),
            )),
            unregister_device_by_identifier: Arc::new(UnregisterDeviceByIdentifier::new(
                device_token_repo,
            )),
            get_notification_preferences: Arc::new(GetNotificationPreferences::new(
                preferences_repo.clone(),
            )),
            update_notification_preferences: Arc::new(UpdateNotificationPreferences::new(
                preferences_repo.clone(),
            )),
            list_notifications: Arc::new(ListNotifications::new(notification_repo.clone())),
            mark_notification_read: Arc::new(MarkNotificationRead::new(notification_repo.clone())),
            create_notification: Arc::new(CreateNotification::new(
                notification_repo,
                preferences_repo,
                clock,
            )),
        }
    }

    struct AddressTestServices {
        create_address: Arc<CreateAddress>,
        list_addresses: Arc<ListAddresses>,
        update_address: Arc<UpdateAddress>,
        delete_address: Arc<DeleteAddress>,
        set_default_address: Arc<SetDefaultAddress>,
    }

    struct UserCategoryTestServices {
        create_user_category: Arc<CreateUserCategory>,
        list_user_categories: Arc<ListUserCategories>,
        get_user_category: Arc<GetUserCategory>,
        update_user_category: Arc<UpdateUserCategory>,
        delete_user_category: Arc<DeleteUserCategory>,
    }

    /// Builds the personal-category use cases directly from `pool` — no
    /// `Config` needed, mirroring `build_address_use_cases`.
    fn build_user_category_use_cases(pool: PgPool) -> UserCategoryTestServices {
        let clock = Arc::new(SystemClock);
        let repo: Arc<dyn UserCategoryRepository> = Arc::new(PgUserCategoryRepository::new(pool));
        UserCategoryTestServices {
            create_user_category: Arc::new(CreateUserCategory::new(repo.clone(), clock.clone())),
            list_user_categories: Arc::new(ListUserCategories::new(repo.clone())),
            get_user_category: Arc::new(GetUserCategory::new(repo.clone())),
            update_user_category: Arc::new(UpdateUserCategory::new(repo.clone(), clock)),
            delete_user_category: Arc::new(DeleteUserCategory::new(repo)),
        }
    }

    /// Builds the address-book use cases directly from `pool` — no `Config`
    /// needed, mirroring `build_notification_use_cases`.
    fn build_address_use_cases(pool: PgPool) -> AddressTestServices {
        let clock = Arc::new(SystemClock);
        let repo: Arc<dyn AddressRepository> = Arc::new(PgAddressRepository::new(pool));
        AddressTestServices {
            create_address: Arc::new(CreateAddress::new(repo.clone(), clock)),
            list_addresses: Arc::new(ListAddresses::new(repo.clone())),
            update_address: Arc::new(UpdateAddress::new(repo.clone())),
            delete_address: Arc::new(DeleteAddress::new(repo.clone())),
            set_default_address: Arc::new(SetDefaultAddress::new(repo)),
        }
    }

    struct StoreCategoryAdminTestServices {
        create_store_category: Arc<CreateStoreCategory>,
        update_store_category: Arc<UpdateStoreCategory>,
        delete_store_category: Arc<DeleteStoreCategory>,
        list_all_store_categories: Arc<ListAllStoreCategories>,
    }

    /// Builds the admin store-taxonomy use cases directly from `pool` — no
    /// `Config` needed, mirroring `build_address_use_cases`.
    fn build_store_category_admin_use_cases(pool: PgPool) -> StoreCategoryAdminTestServices {
        let clock = Arc::new(SystemClock);
        let repo: Arc<dyn StoreCategoryRepository> = Arc::new(PgStoreCategoryRepository::new(pool));
        StoreCategoryAdminTestServices {
            create_store_category: Arc::new(CreateStoreCategory::new(repo.clone(), clock.clone())),
            update_store_category: Arc::new(UpdateStoreCategory::new(repo.clone(), clock)),
            delete_store_category: Arc::new(DeleteStoreCategory::new(repo.clone())),
            list_all_store_categories: Arc::new(ListAllStoreCategories::new(repo)),
        }
    }

    struct MediaTestServices {
        create_media: Arc<CreateMedia>,
        confirm_media: Arc<ConfirmMedia>,
        get_media: Arc<GetMedia>,
        delete_media: Arc<DeleteMedia>,
    }

    /// Builds the media use cases directly from `pool`, with a
    /// `FakeMediaStorage` in place of `CloudflareMediaStorage` — no real
    /// Cloudflare/R2 credentials exist in this test environment, and hitting
    /// a real provider sandbox from a test is forbidden.
    /// Mirrors `RecordingSender` standing in for `TermiiOtpSender`.
    fn build_media_use_cases(pool: PgPool) -> MediaTestServices {
        let clock = Arc::new(SystemClock);
        let repo: Arc<dyn MediaRepository> = Arc::new(PgMediaRepository::new(pool));
        let store = Arc::new(Mutex::new(kudicall_app::media::testing::Store::default()));
        let storage: Arc<dyn MediaStorage> = Arc::new(FakeMediaStorage { store });

        MediaTestServices {
            create_media: Arc::new(CreateMedia::new(storage.clone(), repo.clone(), clock)),
            confirm_media: Arc::new(ConfirmMedia::new(storage.clone(), repo.clone())),
            get_media: Arc::new(GetMedia::new(repo.clone())),
            delete_media: Arc::new(DeleteMedia::new(storage, repo)),
        }
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_request_then_verify_registers_and_issues_a_token(pool: PgPool) {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let svc = build_use_cases(pool, sent.clone());
        let app = test::init_service(
            App::new()
                .app_data(Data::new(svc.request_otp.clone()))
                .app_data(Data::new(svc.verify_otp.clone()))
                .app_data(Data::new(svc.refresh_session.clone()))
                .app_data(Data::new(svc.logout.clone()))
                .configure(configure),
        )
        .await;

        // request-otp
        let req = test::TestRequest::post()
            .uri("/v1/auth/request-otp")
            .set_json(serde_json::json!({ "phone": "+2348011112222" }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);
        let body: serde_json::Value = test::read_body_json(resp).await;
        let challenge_id = body["challenge_id"].as_str().unwrap().to_string();

        // the code the sender captured
        let code = sent
            .lock()
            .unwrap()
            .last()
            .cloned()
            .expect("a code was sent");

        // verify-otp with the real code → 200, new user, bearer token
        let req = test::TestRequest::post()
            .uri("/v1/auth/verify-otp")
            .set_json(serde_json::json!({
                "phone": "+2348011112222",
                "code": code,
                "challenge_id": challenge_id,
            }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["is_new"], true);
        assert_eq!(body["token_type"], "Bearer");
        assert!(body["access_token"].as_str().unwrap().contains('.')); // a JWT
        assert_eq!(body["user"]["phone"], "+2348011112222");
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_q13_default_token_is_rejected(pool: PgPool) {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let svc = build_use_cases(pool, sent.clone());
        let app = test::init_service(
            App::new()
                .app_data(Data::new(svc.request_otp.clone()))
                .app_data(Data::new(svc.verify_otp.clone()))
                .app_data(Data::new(svc.refresh_session.clone()))
                .app_data(Data::new(svc.logout.clone()))
                .configure(configure),
        )
        .await;

        let req = test::TestRequest::post()
            .uri("/v1/auth/request-otp")
            .set_json(serde_json::json!({ "phone": "+2348033334444" }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);
        let body: serde_json::Value = test::read_body_json(resp).await;
        let challenge_id = body["challenge_id"].as_str().unwrap().to_string();
        let real = sent.lock().unwrap().last().cloned().unwrap();

        // pick a legacy default token that differs from the real code
        let default = ["123456", "000000", "111111"]
            .into_iter()
            .find(|d| *d != real)
            .unwrap();

        let req = test::TestRequest::post()
            .uri("/v1/auth/verify-otp")
            .set_json(serde_json::json!({
                "phone": "+2348033334444",
                "code": default,
                "challenge_id": challenge_id,
            }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        // Q-13 gone: a default token is rejected with the uniform 401
        assert_eq!(resp.status(), 401);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["code"], "auth.invalid_otp");
    }

    /// Register, then rotate the refresh token. A replay of the old one inside
    /// the grace window is served; a replay after it proves the family is dead.
    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_refresh_rotates_and_reuse_kills_the_family(pool: PgPool) {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let svc = build_use_cases(pool.clone(), sent.clone());
        let app = test::init_service(
            App::new()
                .app_data(Data::new(svc.request_otp.clone()))
                .app_data(Data::new(svc.verify_otp.clone()))
                .app_data(Data::new(svc.refresh_session.clone()))
                .app_data(Data::new(svc.logout.clone()))
                .configure(configure),
        )
        .await;

        // request-otp + verify-otp → first refresh token R0
        let req = test::TestRequest::post()
            .uri("/v1/auth/request-otp")
            .set_json(serde_json::json!({ "phone": "+2348055556666" }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let challenge_id = body["challenge_id"].as_str().unwrap().to_string();
        let code = sent.lock().unwrap().last().cloned().unwrap();

        let req = test::TestRequest::post()
            .uri("/v1/auth/verify-otp")
            .set_json(serde_json::json!({
                "phone": "+2348055556666", "code": code, "challenge_id": challenge_id,
            }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let r0 = body["refresh_token"].as_str().unwrap().to_string();
        assert!(!r0.is_empty());

        // refresh with R0 → 200, new R1 (different)
        let req = test::TestRequest::post()
            .uri("/v1/auth/refresh")
            .set_json(serde_json::json!({ "refresh_token": r0 }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);
        let body: serde_json::Value = test::read_body_json(resp).await;
        let r1 = body["refresh_token"].as_str().unwrap().to_string();
        assert_ne!(r0, r1);

        // replay R0 straight away: inside the 30s grace window this is treated as
        // a benign race (parallel refreshes, a lost response), so it is served a
        // fresh token and the session survives
        let req = test::TestRequest::post()
            .uri("/v1/auth/refresh")
            .set_json(serde_json::json!({ "refresh_token": r0 }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);
        let body: serde_json::Value = test::read_body_json(resp).await;
        let r1b = body["refresh_token"].as_str().unwrap().to_string();
        assert_ne!(r0, r1b);

        // age the consumption past the window, as if the replay came a minute later
        sqlx::query(
            "UPDATE refresh_tokens SET consumed_at = consumed_at - interval '60 seconds' \
             WHERE consumed_at IS NOT NULL",
        )
        .execute(&pool)
        .await
        .unwrap();

        // replay R0 after the window → 401 auth.invalid_refresh, family revoked
        let req = test::TestRequest::post()
            .uri("/v1/auth/refresh")
            .set_json(serde_json::json!({ "refresh_token": r0 }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 401);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["code"], "auth.invalid_refresh");

        // R1 and the token issued inside the window are dead too (whole family revoked)
        for token in [r1, r1b] {
            let req = test::TestRequest::post()
                .uri("/v1/auth/refresh")
                .set_json(serde_json::json!({ "refresh_token": token }))
                .to_request();
            assert_eq!(test::call_service(&app, req).await.status(), 401);
        }
    }

    /// Logout revokes the session so its refresh token can no longer refresh.
    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_logout_then_refresh_is_rejected(pool: PgPool) {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let svc = build_use_cases(pool, sent.clone());
        let app = test::init_service(
            App::new()
                .app_data(Data::new(svc.request_otp.clone()))
                .app_data(Data::new(svc.verify_otp.clone()))
                .app_data(Data::new(svc.refresh_session.clone()))
                .app_data(Data::new(svc.logout.clone()))
                .configure(configure),
        )
        .await;

        let req = test::TestRequest::post()
            .uri("/v1/auth/request-otp")
            .set_json(serde_json::json!({ "phone": "+2348077778888" }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let challenge_id = body["challenge_id"].as_str().unwrap().to_string();
        let code = sent.lock().unwrap().last().cloned().unwrap();

        let req = test::TestRequest::post()
            .uri("/v1/auth/verify-otp")
            .set_json(serde_json::json!({
                "phone": "+2348077778888", "code": code, "challenge_id": challenge_id,
            }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let r0 = body["refresh_token"].as_str().unwrap().to_string();

        // logout the session
        let req = test::TestRequest::post()
            .uri("/v1/auth/logout")
            .set_json(serde_json::json!({ "refresh_token": r0 }))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 200);

        // refresh with the same token now fails
        let req = test::TestRequest::post()
            .uri("/v1/auth/refresh")
            .set_json(serde_json::json!({ "refresh_token": r0 }))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 401);
    }

    /// Sign in, then carry the access token to /me and get the principal back;
    /// and prove /me rejects a missing or tampered token with 401.
    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_me_returns_the_authenticated_user(pool: PgPool) {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let svc = build_use_cases(pool, sent.clone());
        let app = test::init_service(
            App::new()
                .app_data(Data::new(svc.request_otp.clone()))
                .app_data(Data::new(svc.verify_otp.clone()))
                .app_data(Data::new(svc.access_verifier.clone()))
                .configure(configure),
        )
        .await;

        // request-otp + verify-otp → an access token
        let req = test::TestRequest::post()
            .uri("/v1/auth/request-otp")
            .set_json(serde_json::json!({ "phone": "+2348099990000" }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let challenge_id = body["challenge_id"].as_str().unwrap().to_string();
        let code = sent.lock().unwrap().last().cloned().unwrap();

        let req = test::TestRequest::post()
            .uri("/v1/auth/verify-otp")
            .set_json(serde_json::json!({
                "phone": "+2348099990000", "code": code, "challenge_id": challenge_id,
            }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let access = body["access_token"].as_str().unwrap().to_string();
        let uid = body["user"]["id"].as_str().unwrap().to_string();

        // GET /me with the token → 200 and the same principal
        let req = test::TestRequest::get()
            .uri("/v1/auth/me")
            .insert_header(("Authorization", format!("Bearer {access}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["id"], uid);
        assert_eq!(body["role"], "buyer");

        // no token → 401
        let req = test::TestRequest::get().uri("/v1/auth/me").to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 401);

        // tampered token → 401
        let mut bad = access.clone();
        bad.pop();
        bad.push(if access.ends_with('a') { 'b' } else { 'a' });
        let req = test::TestRequest::get()
            .uri("/v1/auth/me")
            .insert_header(("Authorization", format!("Bearer {bad}")))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 401);
    }

    // ── Wallet ─────────────────────────────────────────────────────────

    /// The wallet use cases, built straight from `pool` with a throwaway
    /// Paystack key and a stub provider at `paystack_base_url`. Mirrors
    /// `build_address_use_cases`.
    ///
    /// The **real** `PaystackChargeClient` is used, pointed at a `wiremock`
    /// server: a fake charge provider here would let the adapter and the wiring
    /// drift apart without any test noticing.
    fn build_wallet_use_cases(
        pool: PgPool,
        paystack_base_url: String,
        monnify_base_url: String,
    ) -> crate::wiring::WalletServices {
        let clock = Arc::new(SystemClock);
        let realtime: Arc<dyn kudicall_domain::realtime::RealtimePublisher> =
            Arc::new(kudicall_infra::redis::realtime::NoopRealtimePublisher);
        let pool_for_users = pool.clone();
        let unit_of_work: Arc<dyn kudicall_domain::wallet::port::WalletUnitOfWork> = Arc::new(
            kudicall_infra::postgres::wallet::PgWalletUnitOfWork::new(pool.clone()),
        );
        let wallets: Arc<dyn kudicall_domain::wallet::port::WalletRepository> = Arc::new(
            kudicall_infra::postgres::wallet::PgWalletRepository::new(pool.clone()),
        );
        let intents: Arc<dyn kudicall_domain::wallet::port::FundingIntentRepository> = Arc::new(
            kudicall_infra::postgres::wallet::PgFundingIntentRepository::new(pool.clone()),
        );
        let ledger: Arc<dyn kudicall_domain::wallet::port::LedgerRepository> = Arc::new(
            kudicall_infra::postgres::wallet::PgLedgerRepository::new(pool.clone()),
        );
        let outbox: Arc<dyn kudicall_domain::wallet::port::Outbox> = Arc::new(
            kudicall_infra::postgres::wallet::PgOutbox::new(pool.clone()),
        );
        let conversations: Arc<dyn kudicall_domain::messaging::ConversationRepository> = Arc::new(
            kudicall_infra::postgres::messaging::PgConversationRepository::new(pool.clone()),
        );
        let events: Arc<dyn kudicall_domain::wallet::port::WebhookEventStore> = Arc::new(
            kudicall_infra::postgres::wallet::PgWebhookEventStore::new(pool.clone()),
        );
        let payout_gateway: Arc<dyn kudicall_domain::wallet::port::PayoutWebhookGateway> =
            Arc::new(kudicall_infra::monnify::MonnifyWebhookGateway::new(
                SecretString::validated("MONNIFY_SECRET_KEY", "a-throwaway-webhook-hmac-key-12345")
                    .expect("a valid test secret"),
            ));
        let gateway: Arc<dyn kudicall_domain::wallet::port::ChargeWebhookGateway> =
            Arc::new(kudicall_infra::paystack::PaystackWebhookGateway::new(
                SecretString::validated(
                    "PAYSTACK_SECRET_KEY",
                    "a-throwaway-webhook-hmac-key-12345",
                )
                .expect("a valid test secret"),
            ));
        let charges: Arc<dyn kudicall_domain::wallet::port::ChargeProvider> =
            Arc::new(kudicall_infra::paystack::PaystackChargeClient::new(
                reqwest::Client::new(),
                kudicall_infra::paystack::PaystackConfig {
                    base_url: paystack_base_url.clone(),
                    secret_key: SecretString::validated(
                        "PAYSTACK_SECRET_KEY",
                        "a-throwaway-webhook-hmac-key-12345",
                    )
                    .expect("a valid test secret"),
                    callback_url: "kudicall://payment-callback".to_string(),
                },
            ));
        let users: Arc<dyn kudicall_domain::identity::UserRepository> =
            Arc::new(PgUserRepository::new(pool_for_users));
        let fund_wallet = Arc::new(kudicall_app::wallet::fund_wallet::FundWallet::new(
            unit_of_work.clone(),
            clock.clone(),
            realtime.clone(),
        ));
        let handle_monnify_webhook = Arc::new(
            kudicall_app::wallet::handle_monnify_webhook::HandleMonnifyWebhook::new(
                payout_gateway,
                events.clone(),
                ledger.clone(),
                outbox.clone(),
                unit_of_work.clone(),
                clock.clone(),
                realtime.clone(),
            ),
        );

        // Pointed at `monnify_base_url` — a dead address for tests that never
        // dispatch, a wiremock server's URI for the ones that do.
        let payout_provider: Arc<dyn kudicall_domain::wallet::port::PayoutProvider> =
            Arc::new(kudicall_infra::monnify::MonnifyPayoutProvider::new(
                reqwest::Client::new(),
                kudicall_infra::monnify::MonnifyConfig {
                    base_url: monnify_base_url.clone(),
                    api_key: SecretString::validated(
                        "MONNIFY_API_KEY",
                        "a-throwaway-monnify-api-key-12345",
                    )
                    .expect("a valid test secret"),
                    secret_key: SecretString::validated(
                        "MONNIFY_SECRET_KEY",
                        "a-throwaway-webhook-hmac-key-12345",
                    )
                    .expect("a valid test secret"),
                    source_account_number: "3012345678".to_string(),
                },
                clock.clone(),
            ));
        let dispatch_outbox_payouts = Arc::new(
            kudicall_app::wallet::dispatch_outbox_payouts::DispatchOutboxPayouts::new(
                outbox.clone(),
                payout_provider,
                ledger.clone(),
                unit_of_work.clone(),
                // A short base delay: tests that exercise a retry assert the
                // scheduling decision (not dispatched, attempts incremented,
                // rescheduled in the future), never actually wait for it.
                kudicall_app::wallet::outbox_backoff::OutboxBackoff::new(
                    std::num::NonZeroU32::new(1).expect("non-zero"),
                    std::num::NonZeroU32::new(60).expect("non-zero"),
                    std::num::NonZeroU32::new(3).expect("non-zero"),
                ),
                clock.clone(),
                realtime.clone(),
            ),
        );
        let dispatch_chat_transfer_messages = Arc::new(
            kudicall_app::messaging::dispatch_chat_transfer_messages::DispatchChatTransferMessages::new(
                outbox,
                Arc::new(
                    kudicall_infra::postgres::messaging::PgChatTransferDeliveryRepository::new(
                        pool.clone(),
                    ),
                ),
                kudicall_app::wallet::outbox_backoff::OutboxBackoff::new(
                    std::num::NonZeroU32::new(1).expect("non-zero"),
                    std::num::NonZeroU32::new(60).expect("non-zero"),
                    std::num::NonZeroU32::new(3).expect("non-zero"),
                ),
                clock.clone(),
                realtime.clone(),
            ),
        );

        let issues: Arc<dyn kudicall_domain::wallet::port::ReconciliationIssueRepository> =
            Arc::new(
                kudicall_infra::postgres::wallet::PgReconciliationIssueRepository::new(
                    pool.clone(),
                ),
            );
        let paystack_fetcher: Arc<dyn kudicall_domain::wallet::port::PaystackTransactionFetcher> =
            Arc::new(kudicall_infra::paystack::PaystackReconciliationClient::new(
                reqwest::Client::new(),
                kudicall_infra::paystack::PaystackReconciliationConfig {
                    base_url: paystack_base_url,
                    secret_key: SecretString::validated(
                        "PAYSTACK_SECRET_KEY",
                        "a-throwaway-webhook-hmac-key-12345",
                    )
                    .expect("a valid test secret"),
                },
            ));
        let reconcile_paystack_transactions = Arc::new(
            kudicall_app::wallet::reconcile_paystack_transactions::ReconcilePaystackTransactions::new(
                paystack_fetcher,
                ledger.clone(),
                issues.clone(),
                clock.clone(),
            ),
        );

        let monnify_fetcher: Arc<dyn kudicall_domain::wallet::port::MonnifyDisbursementFetcher> =
            Arc::new(kudicall_infra::monnify::MonnifyReconciliationClient::new(
                reqwest::Client::new(),
                kudicall_infra::monnify::MonnifyReconciliationConfig {
                    base_url: monnify_base_url,
                    api_key: SecretString::validated(
                        "MONNIFY_API_KEY",
                        "a-throwaway-monnify-api-key-12345",
                    )
                    .expect("a valid test secret"),
                    secret_key: SecretString::validated(
                        "MONNIFY_SECRET_KEY",
                        "a-throwaway-webhook-hmac-key-12345",
                    )
                    .expect("a valid test secret"),
                },
                clock.clone(),
            ));
        let reconcile_monnify_disbursements = Arc::new(
            kudicall_app::wallet::reconcile_monnify_disbursements::ReconcileMonnifyDisbursements::new(
                monnify_fetcher,
                ledger,
                issues,
                clock.clone(),
            ),
        );

        let transfer_funds = Arc::new(kudicall_app::wallet::transfer_funds::TransferFunds::new(
            unit_of_work.clone(),
            clock.clone(),
            realtime.clone(),
        ));
        let transfer_money = Arc::new(kudicall_app::messaging::transfer_money::TransferMoney::new(
            conversations,
            transfer_funds.clone(),
        ));

        crate::wiring::WalletServices {
            stellar: None,
            withdraw_funds: Arc::new(kudicall_app::wallet::withdraw_funds::WithdrawFunds::new(
                unit_of_work.clone(),
                kudicall_app::wallet::withdrawal_fee::WithdrawalFee::flat(naira("10.00"))
                    .expect("a valid flat fee"),
                clock.clone(),
                realtime.clone(),
            )),
            transfer_funds,
            transfer_money,
            start_funding: Arc::new(kudicall_app::wallet::start_funding::StartFunding::new(
                intents.clone(),
                users,
                charges,
                clock.clone(),
            )),
            get_balance: Arc::new(kudicall_app::wallet::get_balance::GetBalance::new(wallets)),
            handle_paystack_webhook: Arc::new(
                kudicall_app::wallet::handle_paystack_webhook::HandlePaystackWebhook::new(
                    gateway,
                    events,
                    intents,
                    fund_wallet,
                    clock,
                ),
            ),
            handle_monnify_webhook,
            dispatch_outbox_payouts,
            dispatch_chat_transfer_messages,
            reconcile_paystack_transactions,
            reconcile_monnify_disbursements,
        }
    }

    /// Register a user through the real OTP flow and yield their access token.
    ///
    /// A macro rather than a function: naming the type of what `init_service`
    /// returns means naming `actix_http::Request`, and this crate has no
    /// business taking a dependency on actix's transport crate to write a test
    /// helper.
    macro_rules! access_token_for {
        ($app:expr, $sent:expr, $phone:expr) => {{
            let req = test::TestRequest::post()
                .uri("/v1/auth/request-otp")
                .set_json(serde_json::json!({ "phone": $phone }))
                .to_request();
            let body: serde_json::Value =
                test::read_body_json(test::call_service(&$app, req).await).await;
            let challenge_id = body["challenge_id"].as_str().unwrap().to_string();
            let code = $sent.lock().unwrap().last().cloned().unwrap();

            let req = test::TestRequest::post()
                .uri("/v1/auth/verify-otp")
                .set_json(serde_json::json!({
                    "phone": $phone, "code": code, "challenge_id": challenge_id,
                }))
                .to_request();
            let body: serde_json::Value =
                test::read_body_json(test::call_service(&$app, req).await).await;
            body["access_token"].as_str().unwrap().to_string()
        }};
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_wallet_routes_reject_a_missing_token(pool: PgPool) {
        let wallet = build_wallet_use_cases(
            pool,
            "http://127.0.0.1:1".to_string(),
            "http://127.0.0.1:1".to_string(),
        );
        let app = test::init_service(
            App::new()
                .app_data(Data::new(wallet.transfer_funds.clone()))
                .app_data(Data::new(wallet.start_funding.clone()))
                .app_data(Data::new(wallet.get_balance.clone()))
                .app_data(Data::new(wallet.withdraw_funds.clone()))
                .configure(configure),
        )
        .await;

        for req in [
            test::TestRequest::get()
                .uri("/v1/wallet/balance?currency=NGN")
                .to_request(),
            test::TestRequest::post()
                .uri("/v1/wallet/fund")
                .to_request(),
            test::TestRequest::post()
                .uri("/v1/wallet/transfer")
                .to_request(),
            test::TestRequest::post()
                .uri("/v1/wallet/withdraw")
                .to_request(),
        ] {
            assert_eq!(test::call_service(&app, req).await.status(), 401);
        }
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_transfer_without_an_idempotency_key_is_refused(pool: PgPool) {
        // The rule the extractor exists to enforce: no money moves without a
        // key, and the refusal happens before the use case is ever reached.
        let sent = Arc::new(Mutex::new(Vec::new()));
        let svc = build_use_cases(pool.clone(), sent.clone());
        let wallet = build_wallet_use_cases(
            pool,
            "http://127.0.0.1:1".to_string(),
            "http://127.0.0.1:1".to_string(),
        );
        let app = test::init_service(
            App::new()
                .app_data(Data::new(svc.request_otp.clone()))
                .app_data(Data::new(svc.verify_otp.clone()))
                .app_data(Data::new(svc.access_verifier.clone()))
                .app_data(Data::new(wallet.transfer_funds.clone()))
                .configure(configure),
        )
        .await;
        let access = access_token_for!(app, sent, "+2348070000201");

        let req = test::TestRequest::post()
            .uri("/v1/wallet/transfer")
            .insert_header(("Authorization", format!("Bearer {access}")))
            .set_json(serde_json::json!({
                "recipient_id": kudicall_common::UserId::generate().to_string(),
                "amount": "1000.00",
                "currency": "NGN",
            }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 400);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["code"], "request.idempotency_key");
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_withdraw_without_an_idempotency_key_is_refused(pool: PgPool) {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let svc = build_use_cases(pool.clone(), sent.clone());
        let wallet = build_wallet_use_cases(
            pool,
            "http://127.0.0.1:1".to_string(),
            "http://127.0.0.1:1".to_string(),
        );
        let app = test::init_service(
            App::new()
                .app_data(Data::new(svc.request_otp.clone()))
                .app_data(Data::new(svc.verify_otp.clone()))
                .app_data(Data::new(svc.access_verifier.clone()))
                .app_data(Data::new(wallet.withdraw_funds.clone()))
                .configure(configure),
        )
        .await;
        let access = access_token_for!(app, sent, "+2348070000301");

        let req = test::TestRequest::post()
            .uri("/v1/wallet/withdraw")
            .insert_header(("Authorization", format!("Bearer {access}")))
            .set_json(serde_json::json!({
                "amount": "1000.00",
                "bank_code": "058",
                "account_number": "0123456789",
            }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 400);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["code"], "request.idempotency_key");
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_withdraw_reserves_the_amount_plus_fee_and_replays_on_retry(pool: PgPool) {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let svc = build_use_cases(pool.clone(), sent.clone());
        let wallet = build_wallet_use_cases(
            pool.clone(),
            "http://127.0.0.1:1".to_string(),
            "http://127.0.0.1:1".to_string(),
        );
        let app = test::init_service(
            App::new()
                .app_data(Data::new(svc.request_otp.clone()))
                .app_data(Data::new(svc.verify_otp.clone()))
                .app_data(Data::new(svc.access_verifier.clone()))
                .app_data(Data::new(wallet.withdraw_funds.clone()))
                .configure(configure),
        )
        .await;
        let phone = "+2348070000302";
        let access = access_token_for!(app, sent, phone);

        let user_id: kudicall_common::UserId =
            sqlx::query_scalar::<_, uuid::Uuid>("SELECT id FROM users WHERE phone_number = $1")
                .bind(phone)
                .fetch_one(&pool)
                .await
                .expect("the registered user exists")
                .into();
        seed_wallet(&pool, user_id, "10000.00").await;

        let idempotency_key = kudicall_common::IdempotencyKey::generate().to_string();
        let body = serde_json::json!({
            "amount": "1000.00",
            "bank_code": "058",
            "account_number": "0123456789",
        });

        let req = test::TestRequest::post()
            .uri("/v1/wallet/withdraw")
            .insert_header(("Authorization", format!("Bearer {access}")))
            .insert_header(("Idempotency-Key", idempotency_key.clone()))
            .set_json(&body)
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 202);
        let first: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(first["amount"], "1000.00");
        assert_eq!(
            first["fee"], "10.00",
            "the flat fee this test's fixture is built with"
        );
        assert_eq!(first["total_debited"], "1010.00");
        assert_eq!(first["currency"], "NGN");
        assert_eq!(first["available_balance"], "8990.00");

        // Retrying with the same key replays the first receipt verbatim and
        // reserves nothing a second time — the property that makes retrying
        // safe to do blindly.
        let req = test::TestRequest::post()
            .uri("/v1/wallet/withdraw")
            .insert_header(("Authorization", format!("Bearer {access}")))
            .insert_header(("Idempotency-Key", idempotency_key))
            .set_json(&body)
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 202);
        let second: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(first, second, "a replay is byte-identical to the original");

        let reservations = sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM ledger_transactions")
            .fetch_one(&pool)
            .await
            .expect("count ledger transactions");
        assert_eq!(reservations, 1, "one reservation, not two");

        let outbox_entries = sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM outbox")
            .fetch_one(&pool)
            .await
            .expect("count outbox entries");
        assert_eq!(outbox_entries, 1, "one queued payout, not two");
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_withdraw_maps_insufficient_funds_to_a_422(pool: PgPool) {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let svc = build_use_cases(pool.clone(), sent.clone());
        let wallet = build_wallet_use_cases(
            pool.clone(),
            "http://127.0.0.1:1".to_string(),
            "http://127.0.0.1:1".to_string(),
        );
        let app = test::init_service(
            App::new()
                .app_data(Data::new(svc.request_otp.clone()))
                .app_data(Data::new(svc.verify_otp.clone()))
                .app_data(Data::new(svc.access_verifier.clone()))
                .app_data(Data::new(wallet.withdraw_funds.clone()))
                .configure(configure),
        )
        .await;
        let phone = "+2348070000303";
        let access = access_token_for!(app, sent, phone);

        let user_id: kudicall_common::UserId =
            sqlx::query_scalar::<_, uuid::Uuid>("SELECT id FROM users WHERE phone_number = $1")
                .bind(phone)
                .fetch_one(&pool)
                .await
                .expect("the registered user exists")
                .into();
        // Exactly the requested amount — ADR 0006: the fee on top makes this
        // unaffordable, and the shortfall must be reported against the total.
        seed_wallet(&pool, user_id, "1000.00").await;

        let req = test::TestRequest::post()
            .uri("/v1/wallet/withdraw")
            .insert_header(("Authorization", format!("Bearer {access}")))
            .insert_header((
                "Idempotency-Key",
                kudicall_common::IdempotencyKey::generate().to_string(),
            ))
            .set_json(serde_json::json!({
                "amount": "1000.00",
                "bank_code": "058",
                "account_number": "0123456789",
            }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 422);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["code"], "wallet.insufficient_funds");
    }

    /// A Paystack stub that opens a charge for whatever reference it is sent.
    ///
    /// Echoing the request's own reference back is not decoration: the client
    /// refuses a response naming a different one, so a stub that invented its
    /// own would fail the request exactly as production should.
    async fn paystack_stub() -> wiremock::MockServer {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, Request, ResponseTemplate};

        let server = wiremock::MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/transaction/initialize"))
            .respond_with(|request: &Request| {
                let body: serde_json::Value =
                    serde_json::from_slice(&request.body).expect("the client sends JSON");
                ResponseTemplate::new(200).set_body_json(serde_json::json!({
                    "status": true,
                    "message": "Authorization URL created",
                    "data": {
                        "authorization_url": "https://checkout.paystack.com/abc123",
                        "access_code": "abc123",
                        "reference": body["reference"],
                    }
                }))
            })
            .mount(&server)
            .await;
        server
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_fund_opens_a_charge_and_moves_no_money(pool: PgPool) {
        let paystack = paystack_stub().await;
        let sent = Arc::new(Mutex::new(Vec::new()));
        let svc = build_use_cases(pool.clone(), sent.clone());
        let wallet = build_wallet_use_cases(
            pool.clone(),
            paystack.uri(),
            "http://127.0.0.1:1".to_string(),
        );
        let app = test::init_service(
            App::new()
                .app_data(Data::new(svc.request_otp.clone()))
                .app_data(Data::new(svc.verify_otp.clone()))
                .app_data(Data::new(svc.access_verifier.clone()))
                .app_data(Data::new(svc.update_profile.clone()))
                .app_data(Data::new(kudicall_api::image_url::ImageUrls::new(
                    "https://imagedelivery.net/test",
                )))
                .app_data(Data::new(wallet.start_funding.clone()))
                .app_data(Data::new(wallet.get_balance.clone()))
                .configure(configure),
        )
        .await;
        let access = access_token_for!(app, sent, "+2348070000202");

        // The provider needs somewhere to send a receipt, and a phone-first
        // account starts without one.
        let req = test::TestRequest::patch()
            .uri("/v1/user/profile")
            .insert_header(("Authorization", format!("Bearer {access}")))
            .set_json(serde_json::json!({ "email": "ada@example.com" }))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 200);

        let req = test::TestRequest::post()
            .uri("/v1/wallet/fund")
            .insert_header(("Authorization", format!("Bearer {access}")))
            .set_json(serde_json::json!({ "amount": "5000.00", "currency": "NGN" }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(
            resp.status(),
            202,
            "a charge is opened, not a payment settled"
        );
        let body: serde_json::Value = test::read_body_json(resp).await;
        let reference = body["reference"].as_str().unwrap().to_string();
        assert!(reference.starts_with("kc_"));
        assert_eq!(body["amount"], "5000.00");
        assert_eq!(body["currency"], "NGN");
        assert_eq!(
            body["authorization_url"],
            "https://checkout.paystack.com/abc123"
        );
        assert_eq!(body["access_code"], "abc123");

        // Paystack was asked to collect against *our* reference, in kobo.
        let requests = paystack
            .received_requests()
            .await
            .expect("the stub recorded its requests");
        assert_eq!(requests.len(), 1);
        let sent_body: serde_json::Value =
            serde_json::from_slice(&requests[0].body).expect("the client sends JSON");
        assert_eq!(sent_body["reference"], reference);
        assert_eq!(sent_body["amount"], 500_000);
        assert_eq!(sent_body["email"], "ada@example.com");

        // Nothing was credited: an intent is a note of what someone means to
        // pay, and the wallet does not exist until money actually arrives.
        let req = test::TestRequest::get()
            .uri("/v1/wallet/balance?currency=NGN")
            .insert_header(("Authorization", format!("Bearer {access}")))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 404);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_fund_without_a_profile_email_is_a_422(pool: PgPool) {
        // Client-fixable, and it must not reach the provider at all: no mock is
        // mounted, so any outbound call would fail the request differently.
        let paystack = wiremock::MockServer::start().await;
        let sent = Arc::new(Mutex::new(Vec::new()));
        let svc = build_use_cases(pool.clone(), sent.clone());
        let wallet = build_wallet_use_cases(pool, paystack.uri(), "http://127.0.0.1:1".to_string());
        let app = test::init_service(
            App::new()
                .app_data(Data::new(svc.request_otp.clone()))
                .app_data(Data::new(svc.verify_otp.clone()))
                .app_data(Data::new(svc.access_verifier.clone()))
                .app_data(Data::new(wallet.start_funding.clone()))
                .configure(configure),
        )
        .await;
        let access = access_token_for!(app, sent, "+2348070000204");

        let req = test::TestRequest::post()
            .uri("/v1/wallet/fund")
            .insert_header(("Authorization", format!("Bearer {access}")))
            .set_json(serde_json::json!({ "amount": "5000.00", "currency": "NGN" }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 422);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["code"], "wallet.email_required");
        assert_eq!(
            paystack.received_requests().await.unwrap_or_default().len(),
            0
        );
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_fund_refuses_a_zero_amount_as_a_validation_failure(pool: PgPool) {
        // Not a 500: the ledger would call this an invariant violation, so the
        // edge has to catch it first.
        let sent = Arc::new(Mutex::new(Vec::new()));
        let svc = build_use_cases(pool.clone(), sent.clone());
        let wallet = build_wallet_use_cases(
            pool,
            "http://127.0.0.1:1".to_string(),
            "http://127.0.0.1:1".to_string(),
        );
        let app = test::init_service(
            App::new()
                .app_data(Data::new(svc.request_otp.clone()))
                .app_data(Data::new(svc.verify_otp.clone()))
                .app_data(Data::new(svc.access_verifier.clone()))
                .app_data(Data::new(wallet.start_funding.clone()))
                .configure(configure),
        )
        .await;
        let access = access_token_for!(app, sent, "+2348070000203");

        for amount in ["0", "-100", "1.00001", "not-a-number"] {
            let req = test::TestRequest::post()
                .uri("/v1/wallet/fund")
                .insert_header(("Authorization", format!("Bearer {access}")))
                .set_json(serde_json::json!({ "amount": amount, "currency": "NGN" }))
                .to_request();
            assert_eq!(
                test::call_service(&app, req).await.status(),
                422,
                "{amount} must be a validation failure"
            );
        }
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_paystack_webhook_is_public_and_fails_closed(pool: PgPool) {
        // The route must sit outside every auth scope — Paystack holds no
        // token. What refuses an unsigned delivery is the signature check, not
        // the auth layer, and the error code is how we tell those two apart.
        let wallet = build_wallet_use_cases(
            pool,
            "http://127.0.0.1:1".to_string(),
            "http://127.0.0.1:1".to_string(),
        );
        let app = test::init_service(
            App::new()
                .app_data(Data::new(wallet.handle_paystack_webhook.clone()))
                .app_data(Data::new(wallet.handle_monnify_webhook.clone()))
                .configure(configure),
        )
        .await;

        let unsigned = test::TestRequest::post()
            .uri("/v1/webhooks/paystack")
            .set_payload(r#"{"event":"charge.success"}"#)
            .to_request();
        let resp = test::call_service(&app, unsigned).await;
        assert_eq!(resp.status(), 401);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(
            body["code"], "webhook.rejected",
            "refused by the signature check, not by an auth scope"
        );

        let forged = test::TestRequest::post()
            .uri("/v1/webhooks/paystack")
            .insert_header(("x-paystack-signature", "00".repeat(64)))
            .set_payload(r#"{"event":"charge.success"}"#)
            .to_request();
        let resp = test::call_service(&app, forged).await;
        assert_eq!(resp.status(), 401);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["code"], "webhook.rejected");
    }

    // ── Withdrawal: concurrency + wiremock end-to-end (P7-13/14) ────────
    //
    // No `POST /v1/wallet/withdraw` route exists yet (deliberately — the
    // route is Phase 8; see `WithdrawFunds`'s own module docs). These tests
    // call `WithdrawFunds`/`DispatchOutboxPayouts` directly against a real
    // Postgres pool, the same way `HandleMonnifyWebhook`'s own unit tests
    // exercise a use case with no HTTP in front of it — except here the
    // adapters are real, because contention (P7-13) and the wire shape of a
    // Monnify response (P7-14) are exactly what a fake cannot prove.

    /// A user with a wallet, funded directly by seeding the snapshot. Mirrors
    /// `infra`'s own `funded_user` fixture (private to that crate's tests, so
    /// re-derived here rather than shared).
    async fn funded_wallet(
        pool: &PgPool,
        opening: &str,
    ) -> (
        kudicall_common::UserId,
        kudicall_domain::wallet::entity::LedgerAccount,
    ) {
        let user_id = kudicall_common::UserId::generate();
        sqlx::query("INSERT INTO users (id, phone_number) VALUES ($1, $2)")
            .bind(user_id.as_uuid())
            .bind(format!(
                "+234{:010}",
                user_id.as_uuid().as_u128() % 1_000_000_000
            ))
            .execute(pool)
            .await
            .expect("insert user");

        let account = seed_wallet(pool, user_id, opening).await;
        (user_id, account)
    }

    /// Open a wallet for an **existing** user (one already inserted, e.g.
    /// through the real OTP flow via `access_token_for!`) and seed its
    /// opening balance directly, bypassing HTTP.
    async fn seed_wallet(
        pool: &PgPool,
        user_id: kudicall_common::UserId,
        opening: &str,
    ) -> kudicall_domain::wallet::entity::LedgerAccount {
        let account = kudicall_domain::wallet::entity::LedgerAccount::user_wallet(
            kudicall_common::LedgerAccountId::generate(),
            user_id,
            kudicall_common::Currency::Ngn,
        );
        let wallet = kudicall_domain::wallet::entity::Wallet::open(
            kudicall_common::WalletId::generate(),
            user_id,
            &account,
        )
        .expect("wallet opens on its account");

        {
            use kudicall_domain::wallet::port::WalletRepository;
            kudicall_infra::postgres::wallet::PgWalletRepository::new(pool.clone())
                .create(&wallet, &account)
                .await
                .expect("create wallet");
        }

        sqlx::query(
            "UPDATE ledger_balance_snapshots SET balance = $2::numeric WHERE account_id = $1",
        )
        .bind(account.id().as_uuid())
        .bind(opening)
        .execute(pool)
        .await
        .expect("seed the opening balance");

        account
    }

    /// `WithdrawFunds`, built straight from `pool` with a flat throwaway fee.
    fn withdraw_funds_for_test(
        pool: PgPool,
    ) -> Arc<kudicall_app::wallet::withdraw_funds::WithdrawFunds> {
        let clock = Arc::new(SystemClock);
        let unit_of_work: Arc<dyn kudicall_domain::wallet::port::WalletUnitOfWork> = Arc::new(
            kudicall_infra::postgres::wallet::PgWalletUnitOfWork::new(pool),
        );
        Arc::new(kudicall_app::wallet::withdraw_funds::WithdrawFunds::new(
            unit_of_work,
            kudicall_app::wallet::withdrawal_fee::WithdrawalFee::flat(naira("10.00"))
                .expect("a valid flat fee"),
            clock,
            Arc::new(kudicall_infra::redis::realtime::NoopRealtimePublisher),
        ))
    }

    fn naira(amount: &str) -> kudicall_common::Money {
        kudicall_common::Money::new(
            amount.parse().expect("test amount parses"),
            kudicall_common::Currency::Ngn,
        )
        .expect("test amount is within the scale bound")
    }

    fn withdraw_destination() -> kudicall_domain::wallet::service::withdrawal::PayoutDestination {
        kudicall_domain::wallet::service::withdrawal::PayoutDestination::new("058", "0123456789")
            .expect("a valid destination")
    }

    fn withdraw_command(
        user: kudicall_common::UserId,
        key: kudicall_common::IdempotencyKey,
    ) -> kudicall_app::wallet::withdraw_funds::WithdrawFundsCommand {
        kudicall_app::wallet::withdraw_funds::WithdrawFundsCommand {
            user,
            amount: naira("1000.00"),
            destination: withdraw_destination(),
            idempotency_key: key,
            fingerprint: kudicall_domain::wallet::port::RequestFingerprint::new(
                "withdraw-1000-to-058-0123456789",
            ),
        }
    }

    async fn transaction_status(pool: &PgPool, id: kudicall_common::LedgerTransactionId) -> String {
        sqlx::query_scalar::<_, String>(
            "SELECT status::text FROM ledger_transactions WHERE id = $1",
        )
        .bind(id.as_uuid())
        .fetch_one(pool)
        .await
        .expect("read the transaction status")
    }

    async fn balance_of_account(
        pool: &PgPool,
        account_id: kudicall_common::LedgerAccountId,
    ) -> String {
        sqlx::query_scalar::<_, String>(
            "SELECT balance::text FROM ledger_balance_snapshots WHERE account_id = $1",
        )
        .bind(account_id.as_uuid())
        .fetch_one(pool)
        .await
        .expect("read the balance")
    }

    async fn outbox_attempts(pool: &PgPool) -> i32 {
        sqlx::query_scalar::<_, i32>("SELECT attempts FROM outbox LIMIT 1")
            .fetch_one(pool)
            .await
            .expect("read the attempt count")
    }

    /// A Monnify stub that logs in unconditionally.
    async fn monnify_login_stub(server: &wiremock::MockServer) {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, ResponseTemplate};

        Mock::given(method("POST"))
            .and(path("/api/v1/auth/login"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "requestSuccessful": true,
                "responseMessage": "success",
                "responseCode": "0",
                "responseBody": { "accessToken": "test-token", "expiresIn": 3600 },
            })))
            .mount(server)
            .await;
    }

    /// A Monnify stub that accepts every disbursement (`PENDING`, the shape a
    /// real `is_async: true` dispatch actually gets back).
    async fn monnify_disbursement_accepted(server: &wiremock::MockServer) {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, ResponseTemplate};

        Mock::given(method("POST"))
            .and(path("/api/v2/disbursements/single"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "requestSuccessful": true,
                "responseMessage": "success",
                "responseCode": "0",
                "responseBody": { "reference": "MFY|test", "status": "PENDING" },
            })))
            .mount(server)
            .await;
    }

    /// A Monnify stub whose disbursement endpoint is down.
    async fn monnify_disbursement_500(server: &wiremock::MockServer) {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, ResponseTemplate};

        Mock::given(method("POST"))
            .and(path("/api/v2/disbursements/single"))
            .respond_with(ResponseTemplate::new(500))
            .mount(server)
            .await;
    }

    /// The secret `build_wallet_use_cases` configures both the webhook
    /// gateway and the outbound payout client with — signing here with the
    /// same value is what lets a hand-built webhook body verify.
    const TEST_MONNIFY_SECRET: &str = "a-throwaway-webhook-hmac-key-12345";

    fn sign_monnify(body: &[u8]) -> String {
        use hmac::{Hmac, Mac};
        use sha2::Sha512;
        let mut mac =
            Hmac::<Sha512>::new_from_slice(TEST_MONNIFY_SECRET.as_bytes()).expect("any key size");
        mac.update(body);
        mac.finalize()
            .into_bytes()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    /// A Monnify disbursement event body, transcribed from the same shape
    /// `MonnifyWebhookGateway`'s own tests use.
    fn monnify_webhook_body(event_type: &str, reference: &str) -> Vec<u8> {
        format!(
            r#"{{"eventType":"{event_type}","eventData":{{"reference":"{reference}","transactionReference":"MFY|999"}}}}"#
        )
        .into_bytes()
    }

    /// POST a Monnify webhook body, correctly signed.
    ///
    /// A macro, not a function, for the same reason `access_token_for!` is:
    /// naming what `test::init_service` returns means naming
    /// `actix_http::Request`, which this crate has no business depending on
    /// just to write a test helper.
    macro_rules! post_monnify_webhook {
        ($app:expr, $body:expr) => {{
            let body: Vec<u8> = $body;
            let signature = sign_monnify(&body);
            let req = test::TestRequest::post()
                .uri("/v1/webhooks/monnify")
                .insert_header(("monnify-signature", signature))
                .set_payload(body)
                .to_request();
            test::call_service(&$app, req).await
        }};
    }

    /// P7-13: ten concurrent withdrawal attempts with the same idempotency
    /// key must produce exactly one reservation — `FakeWalletUnitOfWork`
    /// explicitly does not model contention (see its own doc comment), so
    /// this is the one place that can actually prove the row lock works.
    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_ten_concurrent_withdrawals_with_the_same_key_produce_one_transaction_and_one_outbox_entry(
        pool: PgPool,
    ) {
        let (user_id, _wallet_account) = funded_wallet(&pool, "100000.0000").await;
        let withdraw_funds = withdraw_funds_for_test(pool.clone());
        let key = kudicall_common::IdempotencyKey::generate();

        let handles: Vec<_> = (0..10)
            .map(|_| {
                let uc = Arc::clone(&withdraw_funds);
                let command = withdraw_command(user_id, key);
                tokio::spawn(async move { uc.execute(command).await })
            })
            .collect();

        let mut accepted = 0;
        for handle in handles {
            match handle.await.expect("task did not panic") {
                Ok(kudicall_app::wallet::withdraw_funds::WithdrawalOutcome::Accepted(_)) => {
                    accepted += 1;
                }
                Ok(kudicall_app::wallet::withdraw_funds::WithdrawalOutcome::Replayed(_)) => {}
                Err(kudicall_app::error::UseCaseError::IdempotencyInFlight) => {}
                Err(other) => panic!("unexpected error from a concurrent withdrawal: {other}"),
            }
        }
        assert_eq!(accepted, 1, "exactly one call actually reserved the money");

        let tx_count = sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM ledger_transactions WHERE idempotency_key = $1",
        )
        .bind(key.as_uuid())
        .fetch_one(&pool)
        .await
        .expect("count transactions");
        assert_eq!(tx_count, 1);

        let outbox_count = sqlx::query_scalar::<_, i64>("SELECT count(*) FROM outbox")
            .fetch_one(&pool)
            .await
            .expect("count outbox rows");
        assert_eq!(outbox_count, 1);
    }

    /// P7-14 (success): dispatch accepted, then a signed webhook settles.
    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_withdrawal_settles_after_dispatch_and_a_successful_webhook(pool: PgPool) {
        let monnify = wiremock::MockServer::start().await;
        monnify_login_stub(&monnify).await;
        monnify_disbursement_accepted(&monnify).await;

        let (user_id, wallet_account) = funded_wallet(&pool, "10000.0000").await;
        let wallet = build_wallet_use_cases(
            pool.clone(),
            "http://127.0.0.1:1".to_string(),
            monnify.uri(),
        );
        let withdraw_funds = withdraw_funds_for_test(pool.clone());

        let key = kudicall_common::IdempotencyKey::generate();
        let outcome = withdraw_funds
            .execute(withdraw_command(user_id, key))
            .await
            .expect("withdrawal accepted");
        let receipt = match outcome {
            kudicall_app::wallet::withdraw_funds::WithdrawalOutcome::Accepted(r) => r,
            other => panic!("expected Accepted, got {other:?}"),
        };

        let report = wallet
            .dispatch_outbox_payouts
            .run_once(10)
            .await
            .expect("dispatch runs");
        assert_eq!(report.accepted, 1, "PENDING is accepted, not yet settled");
        assert_eq!(
            transaction_status(&pool, receipt.transaction_id).await,
            "pending",
            "settlement is the webhook's job, not the dispatch call's"
        );

        let app = test::init_service(
            App::new()
                .app_data(Data::new(wallet.handle_monnify_webhook.clone()))
                .configure(configure),
        )
        .await;
        let resp = post_monnify_webhook!(
            app,
            monnify_webhook_body("SUCCESSFUL_DISBURSEMENT", &key.as_uuid().to_string())
        );
        assert_eq!(resp.status(), 200);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["status"], "settled");

        assert_eq!(
            transaction_status(&pool, receipt.transaction_id).await,
            "posted"
        );
        // 1010 total debited (1000 + 10 fee) from the wallet's 10,000 opening.
        assert_eq!(
            balance_of_account(&pool, wallet_account.id()).await,
            "8990.0000"
        );
    }

    /// P7-14 (provider 500): a transport failure reschedules, never touches
    /// the ledger.
    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_withdrawal_dispatch_retries_after_a_provider_500(pool: PgPool) {
        let monnify = wiremock::MockServer::start().await;
        monnify_login_stub(&monnify).await;
        monnify_disbursement_500(&monnify).await;

        let (user_id, _wallet_account) = funded_wallet(&pool, "10000.0000").await;
        let wallet = build_wallet_use_cases(
            pool.clone(),
            "http://127.0.0.1:1".to_string(),
            monnify.uri(),
        );
        let withdraw_funds = withdraw_funds_for_test(pool.clone());

        let key = kudicall_common::IdempotencyKey::generate();
        let outcome = withdraw_funds
            .execute(withdraw_command(user_id, key))
            .await
            .expect("withdrawal accepted");
        let receipt = match outcome {
            kudicall_app::wallet::withdraw_funds::WithdrawalOutcome::Accepted(r) => r,
            other => panic!("expected Accepted, got {other:?}"),
        };

        let report = wallet
            .dispatch_outbox_payouts
            .run_once(10)
            .await
            .expect("dispatch runs");
        assert_eq!(
            report.retried, 1,
            "a 500 is a transport failure, not an answer"
        );
        assert_eq!(
            transaction_status(&pool, receipt.transaction_id).await,
            "pending"
        );
        assert_eq!(outbox_attempts(&pool).await, 1);
    }

    /// P7-14 (provider unreachable, standing in for a timeout): a refused
    /// connection and a timeout both surface identically to
    /// `MonnifyPayoutProvider::dispatch` — a transport `Err`, never a
    /// provider answer — so this exercises the exact branch a real timeout
    /// would, honestly labelled as what it actually simulates.
    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_withdrawal_dispatch_retries_when_the_provider_is_unreachable(pool: PgPool) {
        let (user_id, _wallet_account) = funded_wallet(&pool, "10000.0000").await;
        let wallet = build_wallet_use_cases(
            pool.clone(),
            "http://127.0.0.1:1".to_string(),
            "http://127.0.0.1:1".to_string(),
        );
        let withdraw_funds = withdraw_funds_for_test(pool.clone());

        let key = kudicall_common::IdempotencyKey::generate();
        let outcome = withdraw_funds
            .execute(withdraw_command(user_id, key))
            .await
            .expect("withdrawal accepted");
        let receipt = match outcome {
            kudicall_app::wallet::withdraw_funds::WithdrawalOutcome::Accepted(r) => r,
            other => panic!("expected Accepted, got {other:?}"),
        };

        let report = wallet
            .dispatch_outbox_payouts
            .run_once(10)
            .await
            .expect("dispatch runs");
        assert_eq!(report.retried, 1);
        assert_eq!(
            transaction_status(&pool, receipt.transaction_id).await,
            "pending"
        );
    }

    /// P7-14 (duplicate webhook): a redelivery of the same event settles
    /// nothing twice.
    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_a_redelivered_settlement_webhook_settles_only_once(pool: PgPool) {
        let monnify = wiremock::MockServer::start().await;
        monnify_login_stub(&monnify).await;
        monnify_disbursement_accepted(&monnify).await;

        let (user_id, wallet_account) = funded_wallet(&pool, "10000.0000").await;
        let wallet = build_wallet_use_cases(
            pool.clone(),
            "http://127.0.0.1:1".to_string(),
            monnify.uri(),
        );
        let withdraw_funds = withdraw_funds_for_test(pool.clone());

        let key = kudicall_common::IdempotencyKey::generate();
        withdraw_funds
            .execute(withdraw_command(user_id, key))
            .await
            .expect("withdrawal accepted");
        wallet
            .dispatch_outbox_payouts
            .run_once(10)
            .await
            .expect("dispatch runs");

        let app = test::init_service(
            App::new()
                .app_data(Data::new(wallet.handle_monnify_webhook.clone()))
                .configure(configure),
        )
        .await;
        let body = monnify_webhook_body("SUCCESSFUL_DISBURSEMENT", &key.as_uuid().to_string());

        let first = post_monnify_webhook!(app, body.clone());
        assert_eq!(first.status(), 200);
        let first_body: serde_json::Value = test::read_body_json(first).await;
        assert_eq!(first_body["status"], "settled");

        let second = post_monnify_webhook!(app, body);
        assert_eq!(second.status(), 200);
        let second_body: serde_json::Value = test::read_body_json(second).await;
        assert_eq!(second_body["status"], "duplicate");

        assert_eq!(
            balance_of_account(&pool, wallet_account.id()).await,
            "8990.0000",
            "settled exactly once, not twice"
        );
    }

    /// P7-14 (out-of-order): a webhook that beats the outbox worker to the
    /// reference still settles. `HandleMonnifyWebhook` depends only on
    /// `WithdrawFunds` having enqueued a payout, never on the worker having
    /// dispatched it — a webhook can win that race.
    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_a_webhook_that_beats_the_worker_to_the_reference_still_settles(pool: PgPool) {
        let (user_id, wallet_account) = funded_wallet(&pool, "10000.0000").await;
        let wallet = build_wallet_use_cases(
            pool.clone(),
            "http://127.0.0.1:1".to_string(),
            "http://127.0.0.1:1".to_string(),
        );
        let withdraw_funds = withdraw_funds_for_test(pool.clone());

        let key = kudicall_common::IdempotencyKey::generate();
        withdraw_funds
            .execute(withdraw_command(user_id, key))
            .await
            .expect("withdrawal accepted");
        // Deliberately never called: `wallet.dispatch_outbox_payouts.run_once`.

        let app = test::init_service(
            App::new()
                .app_data(Data::new(wallet.handle_monnify_webhook.clone()))
                .configure(configure),
        )
        .await;
        let resp = post_monnify_webhook!(
            app,
            monnify_webhook_body("SUCCESSFUL_DISBURSEMENT", &key.as_uuid().to_string())
        );
        assert_eq!(resp.status(), 200);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["status"], "settled");

        assert_eq!(
            balance_of_account(&pool, wallet_account.id()).await,
            "8990.0000"
        );
    }

    /// P7-14 (bad signature): refused before the body is looked at, nothing
    /// recorded.
    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_monnify_webhook_with_a_bad_signature_is_rejected_and_records_nothing(
        pool: PgPool,
    ) {
        let (user_id, _wallet_account) = funded_wallet(&pool, "10000.0000").await;
        let wallet = build_wallet_use_cases(
            pool.clone(),
            "http://127.0.0.1:1".to_string(),
            "http://127.0.0.1:1".to_string(),
        );
        let withdraw_funds = withdraw_funds_for_test(pool.clone());

        let key = kudicall_common::IdempotencyKey::generate();
        withdraw_funds
            .execute(withdraw_command(user_id, key))
            .await
            .expect("withdrawal accepted");

        let app = test::init_service(
            App::new()
                .app_data(Data::new(wallet.handle_monnify_webhook.clone()))
                .configure(configure),
        )
        .await;
        let body = monnify_webhook_body("SUCCESSFUL_DISBURSEMENT", &key.as_uuid().to_string());
        let req = test::TestRequest::post()
            .uri("/v1/webhooks/monnify")
            .insert_header(("monnify-signature", "00".repeat(64)))
            .set_payload(body)
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 401);

        let events = sqlx::query_scalar::<_, i64>("SELECT count(*) FROM webhook_events")
            .fetch_one(&pool)
            .await
            .expect("count webhook events");
        assert_eq!(events, 0);
    }

    /// Round-trips every profile field: PATCH a full set, then GET confirms
    /// each one persisted. Also confirms an unset profile reads back all-null.
    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_profile_update_then_get_round_trips_every_field(pool: PgPool) {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let svc = build_use_cases(pool.clone(), sent.clone());
        let app = test::init_service(
            App::new()
                .app_data(Data::new(svc.request_otp.clone()))
                .app_data(Data::new(svc.verify_otp.clone()))
                .app_data(Data::new(svc.get_profile.clone()))
                .app_data(Data::new(svc.update_profile.clone()))
                .app_data(Data::new(kudicall_api::image_url::ImageUrls::new(
                    "https://imagedelivery.net/test",
                )))
                .app_data(Data::new(svc.access_verifier.clone()))
                .configure(configure),
        )
        .await;

        // mint a real access token via the ordinary phone→OTP flow
        let req = test::TestRequest::post()
            .uri("/v1/auth/request-otp")
            .set_json(serde_json::json!({ "phone": "+2348012349999" }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let challenge_id = body["challenge_id"].as_str().unwrap().to_string();
        let code = sent.lock().unwrap().last().cloned().unwrap();

        let req = test::TestRequest::post()
            .uri("/v1/auth/verify-otp")
            .set_json(serde_json::json!({
                "phone": "+2348012349999", "code": code, "challenge_id": challenge_id,
            }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let access = body["access_token"].as_str().unwrap().to_string();

        // GET before any update — everything null except phone/id
        let req = test::TestRequest::get()
            .uri("/v1/user/profile")
            .insert_header(("Authorization", format!("Bearer {access}")))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        assert_eq!(body["first_name"], serde_json::Value::Null);
        assert_eq!(body["phone_number"], "+2348012349999");

        // PATCH a full field set
        let req = test::TestRequest::patch()
            .uri("/v1/user/profile")
            .insert_header(("Authorization", format!("Bearer {access}")))
            .set_json(serde_json::json!({
                "first_name": "Ada",
                "last_name": "Lovelace",
                "email": "ada@example.com",
                "country": "Nigeria",
                "state": "Lagos",
                "city": "Ikeja",
                "website": "https://example.com",
                "date_of_birth": "1995-06-15",
                "profile_image_id": "img_123",
            }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);

        // GET again — every field round-trips
        let req = test::TestRequest::get()
            .uri("/v1/user/profile")
            .insert_header(("Authorization", format!("Bearer {access}")))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        assert_eq!(body["first_name"], "Ada");
        assert_eq!(body["last_name"], "Lovelace");
        assert_eq!(body["email"], "ada@example.com");
        assert_eq!(body["country"], "Nigeria");
        assert_eq!(body["state"], "Lagos");
        assert_eq!(body["city"], "Ikeja");
        assert_eq!(body["website"], "https://example.com");
        assert_eq!(body["date_of_birth"], "1995-06-15");
        assert_eq!(body["profile_image_id"], "img_123");
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_profile_get_rejects_a_missing_token(pool: PgPool) {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let svc = build_use_cases(pool, sent);
        let app = test::init_service(
            App::new()
                .app_data(Data::new(svc.get_profile.clone()))
                .app_data(Data::new(svc.access_verifier.clone()))
                .configure(configure),
        )
        .await;

        let req = test::TestRequest::get()
            .uri("/v1/user/profile")
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 401);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_profile_update_rejects_a_malformed_email(pool: PgPool) {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let svc = build_use_cases(pool.clone(), sent.clone());
        let app = test::init_service(
            App::new()
                .app_data(Data::new(svc.request_otp.clone()))
                .app_data(Data::new(svc.verify_otp.clone()))
                .app_data(Data::new(svc.update_profile.clone()))
                .app_data(Data::new(kudicall_api::image_url::ImageUrls::new(
                    "https://imagedelivery.net/test",
                )))
                .app_data(Data::new(svc.access_verifier.clone()))
                .configure(configure),
        )
        .await;

        let req = test::TestRequest::post()
            .uri("/v1/auth/request-otp")
            .set_json(serde_json::json!({ "phone": "+2348012349998" }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let challenge_id = body["challenge_id"].as_str().unwrap().to_string();
        let code = sent.lock().unwrap().last().cloned().unwrap();

        let req = test::TestRequest::post()
            .uri("/v1/auth/verify-otp")
            .set_json(serde_json::json!({
                "phone": "+2348012349998", "code": code, "challenge_id": challenge_id,
            }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let access = body["access_token"].as_str().unwrap().to_string();

        let req = test::TestRequest::patch()
            .uri("/v1/user/profile")
            .insert_header(("Authorization", format!("Bearer {access}")))
            .set_json(serde_json::json!({ "email": "not-an-email" }))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 422);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_contacts_sync_matches_a_registered_discoverable_user(pool: PgPool) {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let svc = build_use_cases(pool.clone(), sent.clone());
        let contacts = crate::wiring::build_contacts(pool);
        let app = test::init_service(
            App::new()
                .app_data(Data::new(svc.request_otp.clone()))
                .app_data(Data::new(svc.verify_otp.clone()))
                .app_data(Data::new(svc.access_verifier.clone()))
                .app_data(Data::new(contacts.sync_contacts.clone()))
                .app_data(Data::new(kudicall_api::image_url::ImageUrls::new(
                    "https://imagedelivery.net/test",
                )))
                .configure(configure),
        )
        .await;

        // Register user A — the one who will be found.
        let req = test::TestRequest::post()
            .uri("/v1/auth/request-otp")
            .set_json(serde_json::json!({ "phone": "+2348090000001" }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let challenge_id = body["challenge_id"].as_str().unwrap().to_string();
        let code = sent.lock().unwrap().last().cloned().unwrap();
        let req = test::TestRequest::post()
            .uri("/v1/auth/verify-otp")
            .set_json(serde_json::json!({
                "phone": "+2348090000001", "code": code, "challenge_id": challenge_id,
            }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let user_a_id = body["user"]["id"].as_str().unwrap().to_string();

        // Register user B — the one who will sync contacts and find A.
        let req = test::TestRequest::post()
            .uri("/v1/auth/request-otp")
            .set_json(serde_json::json!({ "phone": "+2348090000002" }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let challenge_id = body["challenge_id"].as_str().unwrap().to_string();
        let code = sent.lock().unwrap().last().cloned().unwrap();
        let req = test::TestRequest::post()
            .uri("/v1/auth/verify-otp")
            .set_json(serde_json::json!({
                "phone": "+2348090000002", "code": code, "challenge_id": challenge_id,
            }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let b_access = body["access_token"].as_str().unwrap().to_string();

        // B syncs a batch that includes A's phone plus one garbage entry.
        let req = test::TestRequest::post()
            .uri("/v1/contacts/sync")
            .insert_header(("Authorization", format!("Bearer {b_access}")))
            .set_json(serde_json::json!({
                "contacts": [
                    { "phone_number": "+2348090000001", "name": "A from phone" },
                    { "phone_number": "garbage", "name": null },
                ]
            }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["total_uploaded"], 2);
        assert_eq!(body["total_matched"], 1);
        assert_eq!(body["matched"][0]["user_id"], user_a_id);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_contact_group_create_add_member_and_role_gate(pool: PgPool) {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let svc = build_use_cases(pool.clone(), sent.clone());
        let contacts = crate::wiring::build_contacts(pool);
        let app = test::init_service(
            App::new()
                .app_data(Data::new(svc.request_otp.clone()))
                .app_data(Data::new(svc.verify_otp.clone()))
                .app_data(Data::new(svc.access_verifier.clone()))
                .app_data(Data::new(contacts.create_circle.clone()))
                .app_data(Data::new(contacts.add_circle_member.clone()))
                .app_data(Data::new(contacts.get_circle_with_members.clone()))
                .configure(configure),
        )
        .await;

        // Register the creator.
        let req = test::TestRequest::post()
            .uri("/v1/auth/request-otp")
            .set_json(serde_json::json!({ "phone": "+2348090000010" }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let challenge_id = body["challenge_id"].as_str().unwrap().to_string();
        let code = sent.lock().unwrap().last().cloned().unwrap();
        let req = test::TestRequest::post()
            .uri("/v1/auth/verify-otp")
            .set_json(serde_json::json!({
                "phone": "+2348090000010", "code": code, "challenge_id": challenge_id,
            }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let creator_access = body["access_token"].as_str().unwrap().to_string();

        // Register the target — becomes a plain Member once added.
        let req = test::TestRequest::post()
            .uri("/v1/auth/request-otp")
            .set_json(serde_json::json!({ "phone": "+2348090000011" }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let challenge_id = body["challenge_id"].as_str().unwrap().to_string();
        let code = sent.lock().unwrap().last().cloned().unwrap();
        let req = test::TestRequest::post()
            .uri("/v1/auth/verify-otp")
            .set_json(serde_json::json!({
                "phone": "+2348090000011", "code": code, "challenge_id": challenge_id,
            }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let target_access = body["access_token"].as_str().unwrap().to_string();
        let target_id = body["user"]["id"].as_str().unwrap().to_string();

        // Creator creates the group.
        let req = test::TestRequest::post()
            .uri("/v1/contact-groups")
            .insert_header(("Authorization", format!("Bearer {creator_access}")))
            .set_json(serde_json::json!({ "name": "Family", "group_type": "family" }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 201);
        let body: serde_json::Value = test::read_body_json(resp).await;
        let group_id = body["id"].as_str().unwrap().to_string();

        // Creator (Admin) adds the target.
        let req = test::TestRequest::post()
            .uri(&format!("/v1/contact-groups/{group_id}/members"))
            .insert_header(("Authorization", format!("Bearer {creator_access}")))
            .set_json(serde_json::json!({ "user_id": target_id }))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 200);

        // The group now has 2 members.
        let req = test::TestRequest::get()
            .uri(&format!("/v1/contact-groups/{group_id}"))
            .insert_header(("Authorization", format!("Bearer {creator_access}")))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        assert_eq!(body["members"].as_array().unwrap().len(), 2);

        // The target (a plain Member) cannot add anyone — 403, regardless of
        // whether the named id even exists.
        let req = test::TestRequest::post()
            .uri(&format!("/v1/contact-groups/{group_id}/members"))
            .insert_header(("Authorization", format!("Bearer {target_access}")))
            .set_json(
                serde_json::json!({ "user_id": kudicall_common::UserId::generate().to_string() }),
            )
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 403);
    }

    // ---- admin auth E2E (Adm-d, extended by Adm-r-d) ------------------------

    use kudicall_app::identity::admin_login::AdminLogin;
    use kudicall_app::identity::admin_logout::AdminLogout;
    use kudicall_app::identity::admin_refresh_session::AdminRefreshSession;
    use kudicall_app::identity::admin_verify_otp::AdminVerifyOtp;
    use kudicall_app::identity::policy::AdminAuthPolicy;
    use kudicall_common::AdminId;
    use kudicall_domain::identity::{
        Admin, AdminAccessTokenVerifier, AdminRepository, AdminRole, Email, EmailOtpSender,
        PasswordHasher, PlaintextPassword,
    };
    use kudicall_infra::crypto::Argon2PasswordHasher;
    use kudicall_infra::postgres::identity::{
        PgAdminOtpChallengeRepository, PgAdminRepository, PgAdminUnitOfWork,
    };

    const ADMIN_EMAIL: &str = "admin@kudicall.com";
    const ADMIN_PW: &str = "correcthorse-admin-1";

    /// Records the emailed admin OTP so the E2E can read the code that login
    /// would have delivered (never a real provider, §10).
    struct RecordingEmailSender {
        sent: Arc<Mutex<Vec<(String, String)>>>,
    }

    #[async_trait]
    impl EmailOtpSender for RecordingEmailSender {
        async fn send(&self, email: &Email, code: &OtpCode) -> Result<(), DomainError> {
            self.sent
                .lock()
                .unwrap()
                .push((email.as_str().to_string(), code.as_str().to_string()));
            Ok(())
        }
    }

    struct AdminTestServices {
        admin_login: Arc<AdminLogin>,
        admin_verify: Arc<AdminVerifyOtp>,
        admin_refresh: Arc<AdminRefreshSession>,
        admin_logout: Arc<AdminLogout>,
        admin_access_verifier: Arc<dyn AdminAccessTokenVerifier>,
        emails: Arc<Mutex<Vec<(String, String)>>>,
    }

    /// Seed one admin and build the admin use cases against real Pg adapters +
    /// Argon2 + a recording email sender. Lockout threshold is a low 3 so the
    /// lockout test is quick. Superadmin, mirroring the real env-seeded
    /// bootstrap admin (`crate::wiring::bootstrap_admin`).
    async fn seed_admin_and_build(pool: PgPool) -> AdminTestServices {
        seed_admin_and_build_with_role(pool, AdminRole::SuperAdmin).await
    }

    /// Same as [`seed_admin_and_build`], but with a caller-chosen role — for
    /// exercising a permission that only a non-superadmin role holds (e.g.
    /// `ManageStoreCategories`, Ops-only).
    async fn seed_admin_and_build_with_role(pool: PgPool, role: AdminRole) -> AdminTestServices {
        let secret = SecretString::new("a-sufficiently-long-jwt-secret-1234");
        let clock = Arc::new(SystemClock);
        let password_hasher = Arc::new(Argon2PasswordHasher::new());

        let seed_repo = PgAdminRepository::new(pool.clone());
        let admin = Admin::register(
            AdminId::generate(),
            Email::parse(ADMIN_EMAIL).unwrap(),
            password_hasher.hash(&PlaintextPassword::parse(ADMIN_PW).unwrap()),
            role,
            chrono::Utc::now(),
        );
        seed_repo.insert(&admin).await.unwrap();

        let otp_hasher = Arc::new(HmacOtpHasher::from_jwt_secret(&secret));
        let refresh_hasher = Arc::new(HmacRefreshTokenHasher::from_jwt_secret(&secret));
        let refresh_generator = Arc::new(OsRngRefreshTokenGenerator::new());
        let admin_repo = Arc::new(PgAdminRepository::new(pool.clone()));
        let admin_challenges = Arc::new(PgAdminOtpChallengeRepository::new(pool.clone()));
        let emails = Arc::new(Mutex::new(Vec::new()));
        let email_sender = Arc::new(RecordingEmailSender {
            sent: emails.clone(),
        });
        let admin_uow = Arc::new(PgAdminUnitOfWork::new(pool));
        let issuer = Arc::new(Hs256TokenIssuer::new(
            &secret,
            Duration::minutes(15),
            clock.clone(),
        ));
        let admin_policy = AdminAuthPolicy {
            code_ttl: Duration::minutes(10),
            otp_max_attempts: 5,
            lockout_threshold: 3,
            lockout_cooldown: Duration::minutes(15),
        };
        let dummy_hash =
            password_hasher.hash(&PlaintextPassword::parse("dummy-admin-pw-0000").unwrap());
        let admin_login = Arc::new(AdminLogin::new(
            admin_repo,
            password_hasher,
            otp_hasher.clone(),
            admin_challenges,
            email_sender,
            clock.clone(),
            admin_policy,
            dummy_hash,
        ));
        // Clone the ports the rotation/logout use cases also need before they
        // are moved into `AdminVerifyOtp::new` below (Adm-r-d: refresh/logout
        // are new consumers of the same admin unit of work).
        let admin_refresh = Arc::new(AdminRefreshSession::new(
            admin_uow.clone(),
            issuer.clone(),
            refresh_generator.clone(),
            refresh_hasher.clone(),
            clock.clone(),
            SessionPolicy::default(),
        ));
        let admin_logout = Arc::new(AdminLogout::new(
            admin_uow.clone(),
            refresh_hasher.clone(),
            clock.clone(),
        ));
        let admin_verify = Arc::new(AdminVerifyOtp::new(
            admin_uow,
            otp_hasher,
            issuer,
            refresh_generator,
            refresh_hasher,
            clock,
            SessionPolicy::default(),
        ));
        let admin_access_verifier: Arc<dyn AdminAccessTokenVerifier> =
            Arc::new(Hs256TokenVerifier::new(&secret));
        AdminTestServices {
            admin_login,
            admin_verify,
            admin_refresh,
            admin_logout,
            admin_access_verifier,
            emails,
        }
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_admin_login_then_verify_issues_admin_tokens(pool: PgPool) {
        let svc = seed_admin_and_build(pool).await;
        let app = test::init_service(
            App::new()
                .app_data(Data::new(svc.admin_login.clone()))
                .app_data(Data::new(svc.admin_verify.clone()))
                .app_data(Data::new(svc.admin_access_verifier.clone()))
                .configure(configure),
        )
        .await;

        // step 1: login → 202, an OTP is emailed
        let req = test::TestRequest::post()
            .uri("/v1/admin/auth/login")
            .set_json(serde_json::json!({ "email": ADMIN_EMAIL, "password": ADMIN_PW }))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 202);
        let (to, code) = svc
            .emails
            .lock()
            .unwrap()
            .last()
            .cloned()
            .expect("an OTP email was sent");
        assert_eq!(to, ADMIN_EMAIL);

        // step 2: verify with the real code → 200 + admin tokens
        let req = test::TestRequest::post()
            .uri("/v1/admin/auth/verify")
            .set_json(serde_json::json!({ "email": ADMIN_EMAIL, "otp": code }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["token_type"], "Bearer");
        assert_eq!(body["admin"]["email"], ADMIN_EMAIL);
        let access = body["access_token"].as_str().unwrap().to_string();
        assert!(access.contains('.')); // a JWT

        // the admin token satisfies the real AdminAuthorized<ViewAdminProfile>
        // gate end to end, and /me reports the seeded superadmin's permissions...
        let req = test::TestRequest::get()
            .uri("/v1/admin/auth/me")
            .insert_header(("Authorization", format!("Bearer {access}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["role"], "superadmin");
        assert_eq!(
            body["permissions"],
            serde_json::json!([
                "manage_admins",
                "view_admin_profile",
                "view_promotion_leaderboard"
            ])
        );

        // ...and a non-admin/garbage token does not
        let req = test::TestRequest::get()
            .uri("/v1/admin/auth/me")
            .insert_header(("Authorization", "Bearer not-a-real-token"))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 401);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_ops_admin_manages_store_categories_end_to_end(pool: PgPool) {
        let admin_svc = seed_admin_and_build_with_role(pool.clone(), AdminRole::Ops).await;
        let categories = build_store_category_admin_use_cases(pool);
        let app = test::init_service(
            App::new()
                .app_data(Data::new(admin_svc.admin_login.clone()))
                .app_data(Data::new(admin_svc.admin_verify.clone()))
                .app_data(Data::new(admin_svc.admin_access_verifier.clone()))
                .app_data(Data::new(categories.create_store_category.clone()))
                .app_data(Data::new(categories.update_store_category.clone()))
                .app_data(Data::new(categories.delete_store_category.clone()))
                .app_data(Data::new(categories.list_all_store_categories.clone()))
                .configure(configure),
        )
        .await;

        let req = test::TestRequest::post()
            .uri("/v1/admin/auth/login")
            .set_json(serde_json::json!({ "email": ADMIN_EMAIL, "password": ADMIN_PW }))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 202);
        let (_, code) = admin_svc.emails.lock().unwrap().last().cloned().unwrap();
        let req = test::TestRequest::post()
            .uri("/v1/admin/auth/verify")
            .set_json(serde_json::json!({ "email": ADMIN_EMAIL, "otp": code }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let access = body["access_token"].as_str().unwrap().to_string();

        let req = test::TestRequest::post()
            .uri("/v1/admin/store-categories")
            .insert_header(("Authorization", format!("Bearer {access}")))
            .set_json(serde_json::json!({ "name": "Restaurant" }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 201);
        let body: serde_json::Value = test::read_body_json(resp).await;
        let id = body["id"].as_str().unwrap().to_string();

        let req = test::TestRequest::patch()
            .uri(&format!("/v1/admin/store-categories/{id}"))
            .insert_header(("Authorization", format!("Bearer {access}")))
            .set_json(serde_json::json!({ "is_active": false }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["is_active"], false);

        let req = test::TestRequest::delete()
            .uri(&format!("/v1/admin/store-categories/{id}"))
            .insert_header(("Authorization", format!("Bearer {access}")))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 200);

        let req = test::TestRequest::get()
            .uri("/v1/admin/store-categories")
            .insert_header(("Authorization", format!("Bearer {access}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert!(body["categories"].as_array().unwrap().is_empty());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_a_superadmin_cannot_manage_store_categories(pool: PgPool) {
        let admin_svc = seed_admin_and_build_with_role(pool.clone(), AdminRole::SuperAdmin).await;
        let categories = build_store_category_admin_use_cases(pool);
        let app = test::init_service(
            App::new()
                .app_data(Data::new(admin_svc.admin_login.clone()))
                .app_data(Data::new(admin_svc.admin_verify.clone()))
                .app_data(Data::new(admin_svc.admin_access_verifier.clone()))
                .app_data(Data::new(categories.list_all_store_categories.clone()))
                .configure(configure),
        )
        .await;

        let req = test::TestRequest::post()
            .uri("/v1/admin/auth/login")
            .set_json(serde_json::json!({ "email": ADMIN_EMAIL, "password": ADMIN_PW }))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 202);
        let (_, code) = admin_svc.emails.lock().unwrap().last().cloned().unwrap();
        let req = test::TestRequest::post()
            .uri("/v1/admin/auth/verify")
            .set_json(serde_json::json!({ "email": ADMIN_EMAIL, "otp": code }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let access = body["access_token"].as_str().unwrap().to_string();

        let req = test::TestRequest::get()
            .uri("/v1/admin/store-categories")
            .insert_header(("Authorization", format!("Bearer {access}")))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 403);
    }

    /// Rotate the admin refresh token, replay the consumed one, then replay the
    /// token that replaced it. The last assertion is the one that matters: it
    /// proves the reuse-detection revocation was **committed** to Postgres, not
    /// rolled back alongside the 401 (spec §3.9 #1). The admin twin of
    /// `e2e_refresh_rotates_and_reuse_kills_the_family`.
    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_admin_refresh_rotates_and_reuse_kills_the_family(pool: PgPool) {
        let svc = seed_admin_and_build(pool).await;
        let app = test::init_service(
            App::new()
                .app_data(Data::new(svc.admin_login.clone()))
                .app_data(Data::new(svc.admin_verify.clone()))
                .app_data(Data::new(svc.admin_refresh.clone()))
                .app_data(Data::new(svc.admin_access_verifier.clone()))
                .configure(configure),
        )
        .await;

        // login → verify → { access1, refresh1 }
        let req = test::TestRequest::post()
            .uri("/v1/admin/auth/login")
            .set_json(serde_json::json!({ "email": ADMIN_EMAIL, "password": ADMIN_PW }))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 202);
        let code = svc.emails.lock().unwrap().last().cloned().unwrap().1;

        let req = test::TestRequest::post()
            .uri("/v1/admin/auth/verify")
            .set_json(serde_json::json!({ "email": ADMIN_EMAIL, "otp": code }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let refresh1 = body["refresh_token"].as_str().unwrap().to_string();

        // refresh with refresh1 → 200, { access2, refresh2 }, refresh2 != refresh1
        let req = test::TestRequest::post()
            .uri("/v1/admin/auth/refresh")
            .set_json(serde_json::json!({ "refresh_token": refresh1 }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);
        let body: serde_json::Value = test::read_body_json(resp).await;
        let access2 = body["access_token"].as_str().unwrap().to_string();
        let refresh2 = body["refresh_token"].as_str().unwrap().to_string();
        assert_ne!(refresh1, refresh2);

        // access2 satisfies the real gated /me end to end
        let req = test::TestRequest::get()
            .uri("/v1/admin/auth/me")
            .insert_header(("Authorization", format!("Bearer {access2}")))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 200);

        // replay refresh1 (now consumed) → 401, family revoked as a side effect
        let req = test::TestRequest::post()
            .uri("/v1/admin/auth/refresh")
            .set_json(serde_json::json!({ "refresh_token": refresh1 }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 401);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["code"], "auth.invalid_refresh");

        // refresh2 — the token that REPLACED refresh1 — is dead too: the
        // revocation from the reuse detection above was committed, not rolled
        // back with the error.
        let req = test::TestRequest::post()
            .uri("/v1/admin/auth/refresh")
            .set_json(serde_json::json!({ "refresh_token": refresh2 }))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 401);
    }

    /// Logout revokes the admin session so its refresh token can no longer
    /// refresh; logout stays idempotent and reveals nothing about whether the
    /// presented token was ever real (no oracle). The admin twin of
    /// `e2e_logout_then_refresh_is_rejected`.
    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_admin_logout_then_refresh_is_rejected_and_stays_idempotent(pool: PgPool) {
        let svc = seed_admin_and_build(pool).await;
        let app = test::init_service(
            App::new()
                .app_data(Data::new(svc.admin_login.clone()))
                .app_data(Data::new(svc.admin_verify.clone()))
                .app_data(Data::new(svc.admin_refresh.clone()))
                .app_data(Data::new(svc.admin_logout.clone()))
                .configure(configure),
        )
        .await;

        // login → verify → { access, refresh }
        let req = test::TestRequest::post()
            .uri("/v1/admin/auth/login")
            .set_json(serde_json::json!({ "email": ADMIN_EMAIL, "password": ADMIN_PW }))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 202);
        let code = svc.emails.lock().unwrap().last().cloned().unwrap().1;

        let req = test::TestRequest::post()
            .uri("/v1/admin/auth/verify")
            .set_json(serde_json::json!({ "email": ADMIN_EMAIL, "otp": code }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let refresh = body["refresh_token"].as_str().unwrap().to_string();

        // logout { refresh } → 200 { success: true }
        let req = test::TestRequest::post()
            .uri("/v1/admin/auth/logout")
            .set_json(serde_json::json!({ "refresh_token": refresh }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["success"], true);

        // refresh with the now-logged-out token → 401 (the session is dead)
        let req = test::TestRequest::post()
            .uri("/v1/admin/auth/refresh")
            .set_json(serde_json::json!({ "refresh_token": refresh }))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 401);

        // logging out the same token again → still 200 (idempotent, no oracle)
        let req = test::TestRequest::post()
            .uri("/v1/admin/auth/logout")
            .set_json(serde_json::json!({ "refresh_token": refresh }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["success"], true);

        // logging out a token that never existed → 200, the same silent success
        let req = test::TestRequest::post()
            .uri("/v1/admin/auth/logout")
            .set_json(serde_json::json!({ "refresh_token": "not-a-real-token" }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["success"], true);
    }

    /// `GET /v1/admin/auth/me` rejects a caller with no bearer token, and
    /// rejects a caller carrying a valid **user** access token minted through
    /// the ordinary phone→OTP flow. A user token is not an admin token at
    /// all, so it must fail at the authentication stage (401), before any
    /// permission check ever runs (never 403).
    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_admin_me_rejects_no_token_and_a_user_token(pool: PgPool) {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let user_svc = build_use_cases(pool.clone(), sent.clone());
        let admin_svc = seed_admin_and_build(pool).await;
        let app = test::init_service(
            App::new()
                .app_data(Data::new(user_svc.request_otp.clone()))
                .app_data(Data::new(user_svc.verify_otp.clone()))
                .app_data(Data::new(admin_svc.admin_access_verifier.clone()))
                .configure(configure),
        )
        .await;

        // no Authorization header at all → 401
        let req = test::TestRequest::get()
            .uri("/v1/admin/auth/me")
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 401);

        // mint a real user access token via the ordinary phone→OTP flow
        let req = test::TestRequest::post()
            .uri("/v1/auth/request-otp")
            .set_json(serde_json::json!({ "phone": "+2348012340000" }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let challenge_id = body["challenge_id"].as_str().unwrap().to_string();
        let code = sent.lock().unwrap().last().cloned().unwrap();

        let req = test::TestRequest::post()
            .uri("/v1/auth/verify-otp")
            .set_json(serde_json::json!({
                "phone": "+2348012340000", "code": code, "challenge_id": challenge_id,
            }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let user_access = body["access_token"].as_str().unwrap().to_string();

        // a valid, unexpired, correctly-signed USER token is still not an admin
        // token → 401, not 403 (the permission check never runs)
        let req = test::TestRequest::get()
            .uri("/v1/admin/auth/me")
            .insert_header(("Authorization", format!("Bearer {user_access}")))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 401);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_admin_wrong_password_is_uniform_and_locks_out(pool: PgPool) {
        let svc = seed_admin_and_build(pool).await;
        let app = test::init_service(
            App::new()
                .app_data(Data::new(svc.admin_login.clone()))
                .app_data(Data::new(svc.admin_verify.clone()))
                .configure(configure),
        )
        .await;

        // three wrong-password attempts → each a uniform 202, none emails a code
        for _ in 0..3 {
            let req = test::TestRequest::post()
                .uri("/v1/admin/auth/login")
                .set_json(
                    serde_json::json!({ "email": ADMIN_EMAIL, "password": "wrongwrongwrong" }),
                )
                .to_request();
            assert_eq!(test::call_service(&app, req).await.status(), 202);
        }

        // now locked: even the CORRECT password gets the uniform 202 with no OTP
        let req = test::TestRequest::post()
            .uri("/v1/admin/auth/login")
            .set_json(serde_json::json!({ "email": ADMIN_EMAIL, "password": ADMIN_PW }))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 202);

        // no code was ever emailed across the whole sequence
        assert!(
            svc.emails.lock().unwrap().is_empty(),
            "a locked/wrong-password login must never issue an OTP"
        );
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_admin_default_code_is_rejected(pool: PgPool) {
        let svc = seed_admin_and_build(pool).await;
        let app = test::init_service(
            App::new()
                .app_data(Data::new(svc.admin_login.clone()))
                .app_data(Data::new(svc.admin_verify.clone()))
                .configure(configure),
        )
        .await;

        // create a real challenge
        let req = test::TestRequest::post()
            .uri("/v1/admin/auth/login")
            .set_json(serde_json::json!({ "email": ADMIN_EMAIL, "password": ADMIN_PW }))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 202);
        let real = svc.emails.lock().unwrap().last().cloned().unwrap().1;

        // a former "default" code (differing from the real one) must be rejected
        let default = ["123456", "000000", "111111"]
            .into_iter()
            .find(|d| *d != real)
            .unwrap();
        let req = test::TestRequest::post()
            .uri("/v1/admin/auth/verify")
            .set_json(serde_json::json!({ "email": ADMIN_EMAIL, "otp": default }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 401);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["code"], "auth.invalid_otp");
    }

    #[actix_web::test]
    async fn admin_and_user_openapi_docs_are_both_served() {
        let app = test::init_service(App::new().configure(configure)).await;
        for path in ["/api-docs/user.json", "/api-docs/admin.json"] {
            let req = test::TestRequest::get().uri(path).to_request();
            assert_eq!(test::call_service(&app, req).await.status(), 200, "{path}");
        }

        // The document actually served over HTTP by the real Swagger UI wiring
        // must not leak the admin surface into the user document. This is the
        // server-level twin of `kudicall-api`'s
        // `user_doc_does_not_leak_the_admin_surface` (which checks the
        // `UserApiDoc` struct directly) — this one proves the served bytes,
        // not just the struct, never mention an admin path.
        let req = test::TestRequest::get()
            .uri("/api-docs/user.json")
            .to_request();
        let body = test::read_body(test::call_service(&app, req).await).await;
        let user_json = String::from_utf8(body.to_vec()).unwrap();
        assert!(!user_json.contains("/v1/admin/"));

        // Sanity check the other direction too, so the assertion above is
        // proven to be checking the right document and not vacuously true.
        let req = test::TestRequest::get()
            .uri("/api-docs/admin.json")
            .to_request();
        let body = test::read_body(test::call_service(&app, req).await).await;
        let admin_json = String::from_utf8(body.to_vec()).unwrap();
        assert!(admin_json.contains("/v1/admin/auth/refresh"));
    }

    #[actix_web::test]
    async fn in_production_the_admin_openapi_document_is_not_served() {
        // The admin document must not be publicly disclosed
        // in production. `/api-docs/user.json` is unaffected — only the
        // admin entry is left out of the Swagger UI's `.urls()` list.
        let app = test::init_service(App::new().configure(|cfg| {
            configure_with_environment(cfg, crate::config::Environment::Production)
        }))
        .await;

        let req = test::TestRequest::get()
            .uri("/api-docs/admin.json")
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 404);

        let req = test::TestRequest::get()
            .uri("/api-docs/user.json")
            .to_request();
        assert_eq!(
            test::call_service(&app, req).await.status(),
            200,
            "the user document is unaffected by the admin gate"
        );
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_device_token_register_list_unregister(pool: PgPool) {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let svc = build_use_cases(pool.clone(), sent.clone());
        let notifications = build_notification_use_cases(pool);
        let app = test::init_service(
            App::new()
                .app_data(Data::new(svc.request_otp.clone()))
                .app_data(Data::new(svc.verify_otp.clone()))
                .app_data(Data::new(svc.access_verifier.clone()))
                .app_data(Data::new(notifications.register_device_token.clone()))
                .app_data(Data::new(notifications.list_device_tokens.clone()))
                .app_data(Data::new(notifications.unregister_device_token.clone()))
                .app_data(Data::new(
                    notifications.unregister_device_by_identifier.clone(),
                ))
                .configure(configure),
        )
        .await;

        let req = test::TestRequest::post()
            .uri("/v1/auth/request-otp")
            .set_json(serde_json::json!({ "phone": "+2348070000001" }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let challenge_id = body["challenge_id"].as_str().unwrap().to_string();
        let code = sent.lock().unwrap().last().cloned().unwrap();
        let req = test::TestRequest::post()
            .uri("/v1/auth/verify-otp")
            .set_json(serde_json::json!({
                "phone": "+2348070000001", "code": code, "challenge_id": challenge_id,
            }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let access = body["access_token"].as_str().unwrap().to_string();

        // register
        let req = test::TestRequest::post()
            .uri("/v1/notifications/devices")
            .insert_header(("Authorization", format!("Bearer {access}")))
            .set_json(serde_json::json!({
                "platform": "android",
                "token": "a-real-looking-fcm-token",
                "device_identifier": "device-abc",
            }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);
        let body: serde_json::Value = test::read_body_json(resp).await;
        let device_id = body["id"].as_str().unwrap().to_string();

        // list
        let req = test::TestRequest::get()
            .uri("/v1/notifications/devices")
            .insert_header(("Authorization", format!("Bearer {access}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["devices"].as_array().unwrap().len(), 1);
        assert_eq!(body["devices"][0]["id"], device_id);

        // unregister
        let req = test::TestRequest::delete()
            .uri(&format!("/v1/notifications/devices/{device_id}"))
            .insert_header(("Authorization", format!("Bearer {access}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["unregistered"], true);

        // a second unregister of the same id is 404
        let req = test::TestRequest::delete()
            .uri(&format!("/v1/notifications/devices/{device_id}"))
            .insert_header(("Authorization", format!("Bearer {access}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 404);

        // an iOS device holds a regular token AND a VoIP token; neither
        // registration replaces the other
        for (kind, token) in [("regular", "apns-regular"), ("voip", "pushkit-voip")] {
            let req = test::TestRequest::post()
                .uri("/v1/notifications/devices")
                .insert_header(("Authorization", format!("Bearer {access}")))
                .set_json(serde_json::json!({
                    "platform": "ios",
                    "token": token,
                    "device_identifier": "iphone-1",
                    "kind": kind,
                }))
                .to_request();
            let resp = test::call_service(&app, req).await;
            assert_eq!(resp.status(), 200, "register {kind}");
            let body: serde_json::Value = test::read_body_json(resp).await;
            assert_eq!(body["kind"], kind);
        }
        let req = test::TestRequest::get()
            .uri("/v1/notifications/devices")
            .insert_header(("Authorization", format!("Bearer {access}")))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        assert_eq!(body["devices"].as_array().unwrap().len(), 2);

        // a voip token is only valid for ios
        let req = test::TestRequest::post()
            .uri("/v1/notifications/devices")
            .insert_header(("Authorization", format!("Bearer {access}")))
            .set_json(serde_json::json!({
                "platform": "android",
                "token": "fcm-token",
                "device_identifier": "pixel-1",
                "kind": "voip",
            }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 422);

        // an unknown kind is a 422 on both register and delete
        let req = test::TestRequest::delete()
            .uri("/v1/notifications/devices?device_identifier=iphone-1&kind=pushkit")
            .insert_header(("Authorization", format!("Bearer {access}")))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 422);

        // delete by device identifier, narrowed to voip: the regular one stays
        let req = test::TestRequest::delete()
            .uri("/v1/notifications/devices?device_identifier=iphone-1&kind=voip")
            .insert_header(("Authorization", format!("Bearer {access}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);
        let req = test::TestRequest::get()
            .uri("/v1/notifications/devices")
            .insert_header(("Authorization", format!("Bearer {access}")))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        assert_eq!(body["devices"].as_array().unwrap().len(), 1);
        assert_eq!(body["devices"][0]["kind"], "regular");

        // delete by device identifier with no kind removes what is left
        let req = test::TestRequest::delete()
            .uri("/v1/notifications/devices?device_identifier=iphone-1")
            .insert_header(("Authorization", format!("Bearer {access}")))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 200);

        // nothing left for that device: 404, and a missing identifier is 422
        let req = test::TestRequest::delete()
            .uri("/v1/notifications/devices?device_identifier=iphone-1")
            .insert_header(("Authorization", format!("Bearer {access}")))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 404);
        let req = test::TestRequest::delete()
            .uri("/v1/notifications/devices")
            .insert_header(("Authorization", format!("Bearer {access}")))
            .to_request();
        assert!(test::call_service(&app, req)
            .await
            .status()
            .is_client_error());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_notification_preferences_get_patch_get_round_trips(pool: PgPool) {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let svc = build_use_cases(pool.clone(), sent.clone());
        let notifications = build_notification_use_cases(pool);
        let app = test::init_service(
            App::new()
                .app_data(Data::new(svc.request_otp.clone()))
                .app_data(Data::new(svc.verify_otp.clone()))
                .app_data(Data::new(svc.access_verifier.clone()))
                .app_data(Data::new(
                    notifications.get_notification_preferences.clone(),
                ))
                .app_data(Data::new(
                    notifications.update_notification_preferences.clone(),
                ))
                .configure(configure),
        )
        .await;

        let req = test::TestRequest::post()
            .uri("/v1/auth/request-otp")
            .set_json(serde_json::json!({ "phone": "+2348070000002" }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let challenge_id = body["challenge_id"].as_str().unwrap().to_string();
        let code = sent.lock().unwrap().last().cloned().unwrap();
        let req = test::TestRequest::post()
            .uri("/v1/auth/verify-otp")
            .set_json(serde_json::json!({
                "phone": "+2348070000002", "code": code, "challenge_id": challenge_id,
            }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let access = body["access_token"].as_str().unwrap().to_string();

        // fresh user — all true
        let req = test::TestRequest::get()
            .uri("/v1/notifications/preferences")
            .insert_header(("Authorization", format!("Bearer {access}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["wallet_transactions"], true);
        assert_eq!(body["chat_messages"], true);

        // patch one field
        let req = test::TestRequest::patch()
            .uri("/v1/notifications/preferences")
            .insert_header(("Authorization", format!("Bearer {access}")))
            .set_json(serde_json::json!({ "wallet_transactions": false }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["wallet_transactions"], false);
        assert_eq!(body["chat_messages"], true);

        // get again — the patch persisted, the rest untouched
        let req = test::TestRequest::get()
            .uri("/v1/notifications/preferences")
            .insert_header(("Authorization", format!("Bearer {access}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["wallet_transactions"], false);
        assert_eq!(body["chat_messages"], true);
        assert_eq!(body["order_status_updates"], true);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_favourites_routes_reject_a_missing_token(pool: PgPool) {
        let fav = crate::wiring::build_favourites(
            &SecretString::new("a-sufficiently-long-jwt-secret-1234"),
            pool,
        );
        let app = test::init_service(
            App::new()
                .app_data(Data::new(fav.add_favourite.clone()))
                .app_data(Data::new(fav.remove_favourite.clone()))
                .app_data(Data::new(fav.list_favourites.clone()))
                .app_data(Data::new(fav.cursor_signer.clone()))
                .configure(configure),
        )
        .await;
        let path = format!("/v1/favourites/user/{}", uuid::Uuid::new_v4());
        for req in [
            test::TestRequest::get().uri("/v1/favourites").to_request(),
            test::TestRequest::put().uri(&path).to_request(),
            test::TestRequest::delete().uri(&path).to_request(),
        ] {
            assert_eq!(test::call_service(&app, req).await.status(), 401);
        }
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_favourites_round_trip_page_and_reject_bad_input(pool: PgPool) {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let svc = build_use_cases(pool.clone(), sent.clone());
        let fav = crate::wiring::build_favourites(
            &SecretString::new("a-sufficiently-long-jwt-secret-1234"),
            pool,
        );
        let app = test::init_service(
            App::new()
                .app_data(Data::new(svc.request_otp.clone()))
                .app_data(Data::new(svc.verify_otp.clone()))
                .app_data(Data::new(svc.access_verifier.clone()))
                .app_data(Data::new(kudicall_api::image_url::ImageUrls::new(
                    "https://cdn.test/acct",
                )))
                .app_data(Data::new(fav.add_favourite.clone()))
                .app_data(Data::new(fav.remove_favourite.clone()))
                .app_data(Data::new(fav.list_favourites.clone()))
                .app_data(Data::new(fav.cursor_signer.clone()))
                .configure(configure),
        )
        .await;
        let alice = access_token_for!(app, sent, "+2348070000601");
        let bob = access_token_for!(app, sent, "+2348070000602");
        let carol = access_token_for!(app, sent, "+2348070000603");
        let id_of = |token: &str| {
            test::TestRequest::get()
                .uri("/v1/auth/me")
                .insert_header(("Authorization", format!("Bearer {token}")))
                .to_request()
        };
        let mut ids = Vec::new();
        for t in [&bob, &carol, &alice] {
            let body: serde_json::Value =
                test::read_body_json(test::call_service(&app, id_of(t)).await).await;
            ids.push(body["id"].as_str().unwrap().to_string());
        }
        let (bob_id, carol_id, alice_id) = (ids[0].clone(), ids[1].clone(), ids[2].clone());

        let put = |token: &str, ty: &str, id: &str, key: &str| {
            test::TestRequest::put()
                .uri(&format!("/v1/favourites/{ty}/{id}"))
                .insert_header(("Authorization", format!("Bearer {token}")))
                .insert_header(("Idempotency-Key", key.to_string()))
                .to_request()
        };
        let key = || uuid::Uuid::new_v4().to_string();

        // first PUT creates (201), the server derives the category
        let resp = test::call_service(&app, put(&alice, "user", &bob_id, &key())).await;
        assert_eq!(resp.status(), 201);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["favourited"], true);
        assert_eq!(body["favourite"]["subject"]["type"], "user");
        assert_eq!(body["favourite"]["subject"]["id"], bob_id);
        assert_eq!(
            body["favourite"]["categories"],
            serde_json::json!(["contacts"])
        );
        assert!(body["favourite"]["subject"]["image_url"].is_null());

        // repeating with a new key refreshes it (200) and leaves one row
        let resp = test::call_service(&app, put(&alice, "user", &bob_id, &key())).await;
        assert_eq!(resp.status(), 200);
        test::call_service(&app, put(&alice, "user", &carol_id, &key())).await;

        // missing key, bad subject type, self favourite
        let no_key = test::TestRequest::put()
            .uri(&format!("/v1/favourites/user/{bob_id}"))
            .insert_header(("Authorization", format!("Bearer {alice}")))
            .to_request();
        assert_eq!(test::call_service(&app, no_key).await.status(), 400);
        let resp = test::call_service(&app, put(&alice, "product", &bob_id, &key())).await;
        assert_eq!(resp.status(), 400);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["code"], "favourites.invalid_subject_type");
        let resp = test::call_service(&app, put(&alice, "user", &alice_id, &key())).await;
        assert_eq!(resp.status(), 422);
        // a store that does not exist
        let resp = test::call_service(
            &app,
            put(&alice, "store", &uuid::Uuid::new_v4().to_string(), &key()),
        )
        .await;
        assert_eq!(resp.status(), 404);
        // a key reused for a different subject
        let reused = key();
        assert_eq!(
            test::call_service(&app, put(&alice, "user", &bob_id, &reused))
                .await
                .status(),
            200
        );
        assert_eq!(
            test::call_service(&app, put(&alice, "user", &carol_id, &reused))
                .await
                .status(),
            409
        );

        let list = |token: &str, query: &str| {
            test::TestRequest::get()
                .uri(&format!("/v1/favourites{query}"))
                .insert_header(("Authorization", format!("Bearer {token}")))
                .to_request()
        };
        // page through two rows one at a time: no repeat, no gap
        let resp = test::call_service(&app, list(&alice, "?limit=1")).await;
        assert_eq!(resp.status(), 200);
        let page1: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(page1["data"]["items"].as_array().unwrap().len(), 1);
        assert_eq!(page1["data"]["page"]["has_more"], true);
        let cursor = page1["data"]["page"]["next_cursor"]
            .as_str()
            .unwrap()
            .to_string();
        let resp =
            test::call_service(&app, list(&alice, &format!("?limit=1&cursor={cursor}"))).await;
        assert_eq!(resp.status(), 200);
        let page2: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(page2["data"]["items"].as_array().unwrap().len(), 1);
        assert_eq!(page2["data"]["page"]["has_more"], false);
        assert!(page2["data"]["page"]["next_cursor"].is_null());
        assert_ne!(
            page1["data"]["items"][0]["favourite_id"],
            page2["data"]["items"][0]["favourite_id"]
        );

        // the cursor is bound to the account, the filters, and its signature
        for (token, query) in [
            (&bob, format!("?limit=1&cursor={cursor}")),
            (
                &alice,
                format!("?limit=1&category=contacts&cursor={cursor}"),
            ),
            (&alice, format!("?limit=1&cursor={cursor}x")),
            (&alice, "?cursor=garbage".to_string()),
        ] {
            let resp = test::call_service(&app, list(token, &query)).await;
            assert_eq!(resp.status(), 400, "for {query}");
        }
        // other bad query values
        assert_eq!(
            test::call_service(&app, list(&alice, "?limit=0"))
                .await
                .status(),
            422
        );
        assert_eq!(
            test::call_service(&app, list(&alice, "?category=all"))
                .await
                .status(),
            422
        );
        assert_eq!(
            test::call_service(&app, list(&alice, "?subject_type=product"))
                .await
                .status(),
            400
        );
        // bob has no favourites of his own
        let resp = test::call_service(&app, list(&bob, "")).await;
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert!(body["data"]["items"].as_array().unwrap().is_empty());

        // DELETE removes it everywhere and a retry succeeds
        let del = |token: &str, id: &str, key: &str| {
            test::TestRequest::delete()
                .uri(&format!("/v1/favourites/user/{id}"))
                .insert_header(("Authorization", format!("Bearer {token}")))
                .insert_header(("Idempotency-Key", key.to_string()))
                .to_request()
        };
        let dkey = key();
        for _ in 0..2 {
            let resp = test::call_service(&app, del(&alice, &bob_id, &dkey)).await;
            assert_eq!(resp.status(), 200);
            let body: serde_json::Value = test::read_body_json(resp).await;
            assert_eq!(body["favourited"], false);
        }
        let resp = test::call_service(&app, list(&alice, "")).await;
        let body: serde_json::Value = test::read_body_json(resp).await;
        let items = body["data"]["items"].as_array().unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0]["subject"]["id"], carol_id);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_privacy_routes_reject_a_missing_token(pool: PgPool) {
        let privacy = crate::wiring::build_privacy(
            pool,
            Arc::new(kudicall_app::privacy::testing::FakePresenceChangeNotifier::default()),
        );
        let app = test::init_service(
            App::new()
                .app_data(Data::new(privacy.block_user.clone()))
                .app_data(Data::new(privacy.unblock_user.clone()))
                .app_data(Data::new(privacy.list_blocks.clone()))
                .app_data(Data::new(privacy.get_presence_settings.clone()))
                .app_data(Data::new(privacy.update_presence_settings.clone()))
                .configure(configure),
        )
        .await;

        for req in [
            test::TestRequest::get().uri("/v1/user/blocks").to_request(),
            test::TestRequest::put()
                .uri(&format!("/v1/user/blocks/{}", uuid::Uuid::new_v4()))
                .to_request(),
            test::TestRequest::delete()
                .uri(&format!("/v1/user/blocks/{}", uuid::Uuid::new_v4()))
                .to_request(),
            test::TestRequest::get()
                .uri("/v1/user/privacy")
                .to_request(),
            test::TestRequest::put()
                .uri("/v1/user/privacy")
                .set_json(serde_json::json!({ "show_last_seen_and_online": false }))
                .to_request(),
        ] {
            assert_eq!(test::call_service(&app, req).await.status(), 401);
        }
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_blocking_round_trips_and_a_user_cannot_see_who_blocked_them(pool: PgPool) {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let svc = build_use_cases(pool.clone(), sent.clone());
        let privacy = crate::wiring::build_privacy(
            pool,
            Arc::new(kudicall_app::privacy::testing::FakePresenceChangeNotifier::default()),
        );
        let app = test::init_service(
            App::new()
                .app_data(Data::new(svc.request_otp.clone()))
                .app_data(Data::new(svc.verify_otp.clone()))
                .app_data(Data::new(svc.access_verifier.clone()))
                .app_data(Data::new(privacy.block_user.clone()))
                .app_data(Data::new(privacy.unblock_user.clone()))
                .app_data(Data::new(privacy.list_blocks.clone()))
                .app_data(Data::new(privacy.get_presence_settings.clone()))
                .app_data(Data::new(privacy.update_presence_settings.clone()))
                .configure(configure),
        )
        .await;
        let alice = access_token_for!(app, sent, "+2348070000501");
        let bob = access_token_for!(app, sent, "+2348070000502");
        let me = |token: &str| {
            test::TestRequest::get()
                .uri("/v1/auth/me")
                .insert_header(("Authorization", format!("Bearer {token}")))
                .to_request()
        };
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, me(&alice)).await).await;
        let alice_id = body["id"].as_str().unwrap().to_string();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, me(&bob)).await).await;
        let bob_id = body["id"].as_str().unwrap().to_string();

        // Alice blocks Bob.
        let req = test::TestRequest::put()
            .uri(&format!("/v1/user/blocks/{bob_id}"))
            .insert_header(("Authorization", format!("Bearer {alice}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);
        let first: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(first["user_id"], bob_id);
        assert_eq!(first["blocked"], true);
        let first_at = first["blocked_at"].as_str().unwrap().to_string();

        // Blocking again succeeds and keeps the first timestamp.
        let req = test::TestRequest::put()
            .uri(&format!("/v1/user/blocks/{bob_id}"))
            .insert_header(("Authorization", format!("Bearer {alice}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);
        let again: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(again["blocked_at"], first_at);

        // Alice's list has Bob. Bob's list is empty: he cannot see he was blocked.
        let list = |token: &str| {
            test::TestRequest::get()
                .uri("/v1/user/blocks")
                .insert_header(("Authorization", format!("Bearer {token}")))
                .to_request()
        };
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, list(&alice)).await).await;
        assert_eq!(body["blocks"].as_array().unwrap().len(), 1);
        assert_eq!(body["blocks"][0]["user_id"], bob_id);
        assert_eq!(body["blocks"][0]["blocked_at"], first_at);
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, list(&bob)).await).await;
        assert!(body["blocks"].as_array().unwrap().is_empty());

        // Blocking yourself is a validation error; an unknown user is a 404.
        let req = test::TestRequest::put()
            .uri(&format!("/v1/user/blocks/{alice_id}"))
            .insert_header(("Authorization", format!("Bearer {alice}")))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 422);
        let req = test::TestRequest::put()
            .uri(&format!("/v1/user/blocks/{}", uuid::Uuid::new_v4()))
            .insert_header(("Authorization", format!("Bearer {alice}")))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 404);

        // Unblocking removes it, and doing it again is still fine.
        for _ in 0..2 {
            let req = test::TestRequest::delete()
                .uri(&format!("/v1/user/blocks/{bob_id}"))
                .insert_header(("Authorization", format!("Bearer {alice}")))
                .to_request();
            let resp = test::call_service(&app, req).await;
            assert_eq!(resp.status(), 200);
            let body: serde_json::Value = test::read_body_json(resp).await;
            assert_eq!(body["blocked"], false);
            assert!(body["blocked_at"].is_null());
        }
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, list(&alice)).await).await;
        assert!(body["blocks"].as_array().unwrap().is_empty());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_presence_setting_defaults_on_and_is_private_to_each_user(pool: PgPool) {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let svc = build_use_cases(pool.clone(), sent.clone());
        let privacy = crate::wiring::build_privacy(
            pool,
            Arc::new(kudicall_app::privacy::testing::FakePresenceChangeNotifier::default()),
        );
        let app = test::init_service(
            App::new()
                .app_data(Data::new(svc.request_otp.clone()))
                .app_data(Data::new(svc.verify_otp.clone()))
                .app_data(Data::new(svc.access_verifier.clone()))
                .app_data(Data::new(privacy.block_user.clone()))
                .app_data(Data::new(privacy.unblock_user.clone()))
                .app_data(Data::new(privacy.list_blocks.clone()))
                .app_data(Data::new(privacy.get_presence_settings.clone()))
                .app_data(Data::new(privacy.update_presence_settings.clone()))
                .configure(configure),
        )
        .await;
        let alice = access_token_for!(app, sent, "+2348070000511");
        let bob = access_token_for!(app, sent, "+2348070000512");
        let get = |token: &str| {
            test::TestRequest::get()
                .uri("/v1/user/privacy")
                .insert_header(("Authorization", format!("Bearer {token}")))
                .to_request()
        };

        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, get(&alice)).await).await;
        assert_eq!(body["show_last_seen_and_online"], true);

        let put = |token: &str, value: serde_json::Value| {
            test::TestRequest::put()
                .uri("/v1/user/privacy")
                .insert_header(("Authorization", format!("Bearer {token}")))
                .set_json(value)
                .to_request()
        };
        for _ in 0..2 {
            let resp = test::call_service(
                &app,
                put(
                    &alice,
                    serde_json::json!({ "show_last_seen_and_online": false }),
                ),
            )
            .await;
            assert_eq!(resp.status(), 200);
            let body: serde_json::Value = test::read_body_json(resp).await;
            assert_eq!(body["show_last_seen_and_online"], false);
        }
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, get(&alice)).await).await;
        assert_eq!(body["show_last_seen_and_online"], false);

        // Bob is unaffected.
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, get(&bob)).await).await;
        assert_eq!(body["show_last_seen_and_online"], true);

        // A body without the field is malformed (400), and changes nothing.
        let resp = test::call_service(&app, put(&alice, serde_json::json!({}))).await;
        assert_eq!(resp.status(), 400);
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, get(&alice)).await).await;
        assert_eq!(body["show_last_seen_and_online"], false);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_notification_feed_list_and_mark_read_and_cross_user_isolation(pool: PgPool) {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let svc = build_use_cases(pool.clone(), sent.clone());
        let notifications = build_notification_use_cases(pool.clone());
        let app = test::init_service(
            App::new()
                .app_data(Data::new(svc.request_otp.clone()))
                .app_data(Data::new(svc.verify_otp.clone()))
                .app_data(Data::new(svc.access_verifier.clone()))
                .app_data(Data::new(notifications.list_notifications.clone()))
                .app_data(Data::new(notifications.mark_notification_read.clone()))
                .configure(configure),
        )
        .await;

        let phone_a = "+2348070000401";
        let access_a = access_token_for!(app, sent, phone_a);
        let user_a: kudicall_common::UserId =
            sqlx::query_scalar::<_, uuid::Uuid>("SELECT id FROM users WHERE phone_number = $1")
                .bind(phone_a)
                .fetch_one(&pool)
                .await
                .expect("user a exists")
                .into();
        let phone_b = "+2348070000402";
        let access_b = access_token_for!(app, sent, phone_b);
        let user_b: kudicall_common::UserId =
            sqlx::query_scalar::<_, uuid::Uuid>("SELECT id FROM users WHERE phone_number = $1")
                .bind(phone_b)
                .fetch_one(&pool)
                .await
                .expect("user b exists")
                .into();

        // Seed via the internal producer choke point, not HTTP — there is no
        // public "create notification" route, matching legacy.
        let outcome_a = notifications
            .create_notification
            .execute(
                kudicall_app::notification::create_notification::CreateNotificationCommand {
                    user_id: user_a,
                    category: kudicall_domain::notification::NotificationCategory::IncomingCall,
                    title: "Incoming call".to_string(),
                    message: "Someone is calling you".to_string(),
                    metadata: Default::default(),
                },
            )
            .await
            .unwrap();
        let a_notification_id = match outcome_a {
            kudicall_app::notification::create_notification::CreateNotificationOutcome::Created(n) => n.id,
            kudicall_app::notification::create_notification::CreateNotificationOutcome::Suppressed => {
                panic!("an ungated category must never be suppressed")
            }
        };
        notifications
            .create_notification
            .execute(
                kudicall_app::notification::create_notification::CreateNotificationCommand {
                    user_id: user_b,
                    category: kudicall_domain::notification::NotificationCategory::IncomingCall,
                    title: "Incoming call".to_string(),
                    message: "Someone is calling you".to_string(),
                    metadata: Default::default(),
                },
            )
            .await
            .unwrap();

        // A sees only their own notification.
        let req = test::TestRequest::get()
            .uri("/v1/notifications")
            .insert_header(("Authorization", format!("Bearer {access_a}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["items"].as_array().unwrap().len(), 1);
        assert_eq!(body["unread_total"], 1);
        assert_eq!(body["items"][0]["id"], a_notification_id.to_string());
        assert_eq!(body["items"][0]["is_read"], false);

        // B cannot mark A's notification read — not found, not silent success.
        let req = test::TestRequest::patch()
            .uri(&format!("/v1/notifications/{a_notification_id}/read"))
            .insert_header(("Authorization", format!("Bearer {access_b}")))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 404);

        // A marks their own notification read.
        let req = test::TestRequest::patch()
            .uri(&format!("/v1/notifications/{a_notification_id}/read"))
            .insert_header(("Authorization", format!("Bearer {access_a}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["is_read"], true);

        // Reflected in a fresh list: unread_total drops, is_read filter narrows.
        let req = test::TestRequest::get()
            .uri("/v1/notifications?is_read=false")
            .insert_header(("Authorization", format!("Bearer {access_a}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["items"].as_array().unwrap().len(), 0);
        assert_eq!(body["unread_total"], 0);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_notification_routes_reject_a_missing_token(pool: PgPool) {
        let notifications = build_notification_use_cases(pool);
        let app = test::init_service(
            App::new()
                .app_data(Data::new(notifications.list_device_tokens.clone()))
                .app_data(Data::new(
                    notifications.get_notification_preferences.clone(),
                ))
                .configure(configure),
        )
        .await;

        for req in [
            test::TestRequest::get()
                .uri("/v1/notifications/devices")
                .to_request(),
            test::TestRequest::get()
                .uri("/v1/notifications/preferences")
                .to_request(),
        ] {
            assert_eq!(test::call_service(&app, req).await.status(), 401);
        }
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_register_device_token_rejects_an_unknown_platform(pool: PgPool) {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let svc = build_use_cases(pool.clone(), sent.clone());
        let notifications = build_notification_use_cases(pool);
        let app = test::init_service(
            App::new()
                .app_data(Data::new(svc.request_otp.clone()))
                .app_data(Data::new(svc.verify_otp.clone()))
                .app_data(Data::new(svc.access_verifier.clone()))
                .app_data(Data::new(notifications.register_device_token.clone()))
                .configure(configure),
        )
        .await;

        let req = test::TestRequest::post()
            .uri("/v1/auth/request-otp")
            .set_json(serde_json::json!({ "phone": "+2348070000003" }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let challenge_id = body["challenge_id"].as_str().unwrap().to_string();
        let code = sent.lock().unwrap().last().cloned().unwrap();
        let req = test::TestRequest::post()
            .uri("/v1/auth/verify-otp")
            .set_json(serde_json::json!({
                "phone": "+2348070000003", "code": code, "challenge_id": challenge_id,
            }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let access = body["access_token"].as_str().unwrap().to_string();

        let req = test::TestRequest::post()
            .uri("/v1/notifications/devices")
            .insert_header(("Authorization", format!("Bearer {access}")))
            .set_json(serde_json::json!({
                "platform": "blackberry",
                "token": "a-real-looking-fcm-token",
                "device_identifier": "device-abc",
            }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 422);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["fields"][0]["field"], "platform");
    }

    async fn make_seller(pool: &PgPool, user_id: kudicall_common::UserId) {
        sqlx::query!(
            "UPDATE users SET role = 'seller' WHERE id = $1",
            user_id.as_uuid(),
        )
        .execute(pool)
        .await
        .unwrap();
    }

    fn closed_week_json() -> serde_json::Value {
        serde_json::json!([
            {"day_of_week": "monday", "open_time": null, "close_time": null},
            {"day_of_week": "tuesday", "open_time": null, "close_time": null},
            {"day_of_week": "wednesday", "open_time": null, "close_time": null},
            {"day_of_week": "thursday", "open_time": null, "close_time": null},
            {"day_of_week": "friday", "open_time": null, "close_time": null},
            {"day_of_week": "saturday", "open_time": null, "close_time": null},
            {"day_of_week": "sunday", "open_time": null, "close_time": null},
        ])
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_commerce_store_team_and_product_round_trip(pool: PgPool) {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let svc = build_use_cases(pool.clone(), sent.clone());
        let commerce = crate::wiring::build_commerce(
            pool.clone(),
            rust_decimal::Decimal::new(5, 2),
            Arc::new(kudicall_infra::redis::realtime::NoopRealtimePublisher),
            crate::wiring::build_promotion(pool.clone()).record_activity,
        );
        let app = test::init_service(
            App::new()
                .app_data(Data::new(svc.request_otp.clone()))
                .app_data(Data::new(svc.verify_otp.clone()))
                .app_data(Data::new(svc.access_verifier.clone()))
                .app_data(Data::new(commerce.create_store.clone()))
                .app_data(Data::new(commerce.get_store.clone()))
                .app_data(Data::new(commerce.list_my_clone_stores.clone()))
                .app_data(Data::new(commerce.list_my_master_stores.clone()))
                .app_data(Data::new(commerce.clone_store.clone()))
                .app_data(Data::new(commerce.get_store_hierarchy.clone()))
                .app_data(Data::new(commerce.update_store_hours.clone()))
                .app_data(Data::new(commerce.add_team_member.clone()))
                .app_data(Data::new(commerce.remove_team_member.clone()))
                .app_data(Data::new(commerce.list_store_products.clone()))
                .app_data(Data::new(commerce.create_product.clone()))
                .app_data(Data::new(commerce.update_product.clone()))
                .app_data(Data::new(commerce.deactivate_product.clone()))
                .configure(configure),
        )
        .await;

        // register the owner
        let req = test::TestRequest::post()
            .uri("/v1/auth/request-otp")
            .set_json(serde_json::json!({ "phone": "+2348070000020" }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let challenge_id = body["challenge_id"].as_str().unwrap().to_string();
        let code = sent.lock().unwrap().last().cloned().unwrap();
        let req = test::TestRequest::post()
            .uri("/v1/auth/verify-otp")
            .set_json(serde_json::json!({
                "phone": "+2348070000020", "code": code, "challenge_id": challenge_id,
            }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let owner_id = body["user"]["id"].as_str().unwrap().to_string();
        make_seller(
            &pool,
            kudicall_common::UserId::from_uuid(owner_id.parse().unwrap()),
        )
        .await;

        // re-verify to pick up the role change in a fresh access token
        // (the first token was minted with role=buyer at verify time).
        // RequestOtp enforces a 60s resend cooldown per phone (policy.rs) —
        // push the existing challenge's timestamp back so the second
        // request-otp call isn't rate-limited.
        sqlx::query!(
            "UPDATE otp_challenges SET created_at = created_at - INTERVAL '2 minutes' WHERE phone_number = $1",
            "+2348070000020",
        )
        .execute(&pool)
        .await
        .unwrap();
        let req = test::TestRequest::post()
            .uri("/v1/auth/request-otp")
            .set_json(serde_json::json!({ "phone": "+2348070000020" }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let challenge_id = body["challenge_id"].as_str().unwrap().to_string();
        let code = sent.lock().unwrap().last().cloned().unwrap();
        let req = test::TestRequest::post()
            .uri("/v1/auth/verify-otp")
            .set_json(serde_json::json!({
                "phone": "+2348070000020", "code": code, "challenge_id": challenge_id,
            }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let owner_access = body["access_token"].as_str().unwrap().to_string();

        // create a store
        let req = test::TestRequest::post()
            .uri("/v1/stores")
            .insert_header(("Authorization", format!("Bearer {owner_access}")))
            .set_json(serde_json::json!({
                "name": "Ada's Fabrics",
                "description": null,
                "store_type": "product",
                "hours": closed_week_json(),
            }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 201);
        let body: serde_json::Value = test::read_body_json(resp).await;
        let store_id = body["id"].as_str().unwrap().to_string();
        assert_eq!(body["status"], "active");
        assert_eq!(body["is_clone"], false);

        // clone creation writes a new store identity only. It creates no
        // order or ledger relationship for either store.
        let req = test::TestRequest::post()
            .uri(&format!("/v1/stores/{store_id}/clone"))
            .insert_header(("Authorization", format!("Bearer {owner_access}")))
            .set_json(serde_json::json!({
                "name": "Ada's Fabrics - Lekki",
                "description": "Lekki fulfilment branch",
            }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 201);
        let body: serde_json::Value = test::read_body_json(resp).await;
        let clone_id = body["clone_store"]["id"].as_str().unwrap();
        assert_ne!(clone_id, store_id);
        assert_eq!(body["clone_store"]["master_store_id"], store_id);
        assert_eq!(body["clone_store"]["is_clone"], true);
        assert_eq!(body["master_store"]["is_clone"], false);

        for (uri, expected_len) in [
            ("/v1/stores/clones".to_string(), 1),
            ("/v1/stores/masters".to_string(), 1),
        ] {
            let req = test::TestRequest::get()
                .uri(&uri)
                .insert_header(("Authorization", format!("Bearer {owner_access}")))
                .to_request();
            let response: serde_json::Value =
                test::read_body_json(test::call_service(&app, req).await).await;
            assert_eq!(response.as_array().unwrap().len(), expected_len);
        }

        let req = test::TestRequest::get()
            .uri(&format!("/v1/stores/{store_id}/hierarchy"))
            .insert_header(("Authorization", format!("Bearer {owner_access}")))
            .to_request();
        let hierarchy: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        assert_eq!(hierarchy["master_store"]["id"], store_id);
        assert_eq!(hierarchy["clone_stores"][0]["id"], clone_id);
        assert_eq!(hierarchy["total_clones"], 1);

        let order_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM orders")
            .fetch_one(&pool)
            .await
            .unwrap();
        let ledger_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ledger_transactions")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(order_count, 0);
        assert_eq!(ledger_count, 0);

        // create a product
        let req = test::TestRequest::post()
            .uri(&format!("/v1/stores/{store_id}/products"))
            .insert_header(("Authorization", format!("Bearer {owner_access}")))
            .set_json(serde_json::json!({
                "name": "Ankara fabric, 6 yards", "description": null, "price": "2500.00",
            }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 201);
        let body: serde_json::Value = test::read_body_json(resp).await;
        let product_id = body["id"].as_str().unwrap().to_string();
        assert_eq!(body["price"], "2500.00");

        // list products — a stranger sees only active ones (there's only one, and it's active)
        let req = test::TestRequest::get()
            .uri(&format!("/v1/stores/{store_id}/products"))
            .insert_header(("Authorization", format!("Bearer {owner_access}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["products"].as_array().unwrap().len(), 1);

        // deactivate the product
        let req = test::TestRequest::delete()
            .uri(&format!("/v1/products/{product_id}"))
            .insert_header(("Authorization", format!("Bearer {owner_access}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["is_active"], false);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_commerce_routes_reject_a_buyer(pool: PgPool) {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let svc = build_use_cases(pool.clone(), sent.clone());
        let commerce = crate::wiring::build_commerce(
            pool.clone(),
            rust_decimal::Decimal::new(5, 2),
            Arc::new(kudicall_infra::redis::realtime::NoopRealtimePublisher),
            crate::wiring::build_promotion(pool.clone()).record_activity,
        );
        let app = test::init_service(
            App::new()
                .app_data(Data::new(svc.request_otp.clone()))
                .app_data(Data::new(svc.verify_otp.clone()))
                .app_data(Data::new(svc.access_verifier.clone()))
                .app_data(Data::new(commerce.create_store.clone()))
                .configure(configure),
        )
        .await;

        let req = test::TestRequest::post()
            .uri("/v1/auth/request-otp")
            .set_json(serde_json::json!({ "phone": "+2348070000021" }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let challenge_id = body["challenge_id"].as_str().unwrap().to_string();
        let code = sent.lock().unwrap().last().cloned().unwrap();
        let req = test::TestRequest::post()
            .uri("/v1/auth/verify-otp")
            .set_json(serde_json::json!({
                "phone": "+2348070000021", "code": code, "challenge_id": challenge_id,
            }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let buyer_access = body["access_token"].as_str().unwrap().to_string();

        // a Buyer (the default role) cannot create a store
        let req = test::TestRequest::post()
            .uri("/v1/stores")
            .insert_header(("Authorization", format!("Bearer {buyer_access}")))
            .set_json(serde_json::json!({
                "name": "X", "description": null, "store_type": "product",
                "hours": closed_week_json(),
            }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 403);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_commerce_routes_reject_a_missing_token(pool: PgPool) {
        let commerce = crate::wiring::build_commerce(
            pool.clone(),
            rust_decimal::Decimal::new(5, 2),
            Arc::new(kudicall_infra::redis::realtime::NoopRealtimePublisher),
            crate::wiring::build_promotion(pool.clone()).record_activity,
        );
        let app = test::init_service(
            App::new()
                .app_data(Data::new(commerce.get_store.clone()))
                .configure(configure),
        )
        .await;

        let req = test::TestRequest::get()
            .uri(&format!("/v1/stores/{}", uuid::Uuid::new_v4()))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 401);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_address_create_default_update_delete_round_trips(pool: PgPool) {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let svc = build_use_cases(pool.clone(), sent.clone());
        let addresses = build_address_use_cases(pool);
        let app = test::init_service(
            App::new()
                .app_data(Data::new(svc.request_otp.clone()))
                .app_data(Data::new(svc.verify_otp.clone()))
                .app_data(Data::new(svc.access_verifier.clone()))
                .app_data(Data::new(addresses.create_address.clone()))
                .app_data(Data::new(addresses.list_addresses.clone()))
                .app_data(Data::new(addresses.update_address.clone()))
                .app_data(Data::new(addresses.delete_address.clone()))
                .app_data(Data::new(addresses.set_default_address.clone()))
                .configure(configure),
        )
        .await;
        let req = test::TestRequest::post()
            .uri("/v1/auth/request-otp")
            .set_json(serde_json::json!({ "phone": "+2348070000010" }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let challenge_id = body["challenge_id"].as_str().unwrap().to_string();
        let code = sent.lock().unwrap().last().cloned().unwrap();
        let req = test::TestRequest::post()
            .uri("/v1/auth/verify-otp")
            .set_json(serde_json::json!({
                "phone": "+2348070000010", "code": code, "challenge_id": challenge_id,
            }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let access = body["access_token"].as_str().unwrap().to_string();

        // create A (default) and B (not default)
        let req = test::TestRequest::post()
            .uri("/v1/addresses")
            .insert_header(("Authorization", format!("Bearer {access}")))
            .set_json(serde_json::json!({
                "full_name": "Ada Lovelace", "phone_number": "+2348012345678",
                "address_line": "12 Herbert Macaulay Way", "state": "Lagos", "city": "Ikeja",
                "is_default": true,
            }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 201);
        let body: serde_json::Value = test::read_body_json(resp).await;
        let a_id = body["id"].as_str().unwrap().to_string();

        let req = test::TestRequest::post()
            .uri("/v1/addresses")
            .insert_header(("Authorization", format!("Bearer {access}")))
            .set_json(serde_json::json!({
                "full_name": "Grace Hopper", "phone_number": "+2348012345679",
                "address_line": "1 Innovation Drive", "state": "Lagos", "city": "Yaba",
                "is_default": false,
            }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 201);
        let body: serde_json::Value = test::read_body_json(resp).await;
        let b_id = body["id"].as_str().unwrap().to_string();

        // set B default
        let req = test::TestRequest::post()
            .uri(&format!("/v1/addresses/{b_id}/default"))
            .insert_header(("Authorization", format!("Bearer {access}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["is_default"], true);

        // list — exactly one default, and it's B
        let req = test::TestRequest::get()
            .uri("/v1/addresses")
            .insert_header(("Authorization", format!("Bearer {access}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        let body: serde_json::Value = test::read_body_json(resp).await;
        let list = body["addresses"].as_array().unwrap();
        assert_eq!(list.len(), 2);
        let defaults: Vec<_> = list.iter().filter(|a| a["is_default"] == true).collect();
        assert_eq!(defaults.len(), 1);
        assert_eq!(defaults[0]["id"], b_id);

        // patch A's city
        let req = test::TestRequest::patch()
            .uri(&format!("/v1/addresses/{a_id}"))
            .insert_header(("Authorization", format!("Bearer {access}")))
            .set_json(serde_json::json!({ "city": "Abuja" }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["city"], "Abuja");
        assert_eq!(body["full_name"], "Ada Lovelace");

        // delete A
        let req = test::TestRequest::delete()
            .uri(&format!("/v1/addresses/{a_id}"))
            .insert_header(("Authorization", format!("Bearer {access}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["deleted"], true);

        // only B remains
        let req = test::TestRequest::get()
            .uri("/v1/addresses")
            .insert_header(("Authorization", format!("Bearer {access}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        let body: serde_json::Value = test::read_body_json(resp).await;
        let list = body["addresses"].as_array().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0]["id"], b_id);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_address_cross_user_isolation_is_not_found_not_forbidden(pool: PgPool) {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let svc = build_use_cases(pool.clone(), sent.clone());
        let addresses = build_address_use_cases(pool);
        let app = test::init_service(
            App::new()
                .app_data(Data::new(svc.request_otp.clone()))
                .app_data(Data::new(svc.verify_otp.clone()))
                .app_data(Data::new(svc.access_verifier.clone()))
                .app_data(Data::new(addresses.create_address.clone()))
                .app_data(Data::new(addresses.update_address.clone()))
                .app_data(Data::new(addresses.delete_address.clone()))
                .app_data(Data::new(addresses.set_default_address.clone()))
                .configure(configure),
        )
        .await;
        let req = test::TestRequest::post()
            .uri("/v1/auth/request-otp")
            .set_json(serde_json::json!({ "phone": "+2348070000011" }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let challenge_id = body["challenge_id"].as_str().unwrap().to_string();
        let code = sent.lock().unwrap().last().cloned().unwrap();
        let req = test::TestRequest::post()
            .uri("/v1/auth/verify-otp")
            .set_json(serde_json::json!({
                "phone": "+2348070000011", "code": code, "challenge_id": challenge_id,
            }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let access_a = body["access_token"].as_str().unwrap().to_string();

        let req = test::TestRequest::post()
            .uri("/v1/auth/request-otp")
            .set_json(serde_json::json!({ "phone": "+2348070000012" }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let challenge_id = body["challenge_id"].as_str().unwrap().to_string();
        let code = sent.lock().unwrap().last().cloned().unwrap();
        let req = test::TestRequest::post()
            .uri("/v1/auth/verify-otp")
            .set_json(serde_json::json!({
                "phone": "+2348070000012", "code": code, "challenge_id": challenge_id,
            }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let access_b = body["access_token"].as_str().unwrap().to_string();

        let req = test::TestRequest::post()
            .uri("/v1/addresses")
            .insert_header(("Authorization", format!("Bearer {access_a}")))
            .set_json(serde_json::json!({
                "full_name": "Ada Lovelace", "phone_number": "+2348012345678",
                "address_line": "12 Herbert Macaulay Way", "state": "Lagos", "city": "Ikeja",
            }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        let body: serde_json::Value = test::read_body_json(resp).await;
        let a_address_id = body["id"].as_str().unwrap().to_string();

        let req = test::TestRequest::patch()
            .uri(&format!("/v1/addresses/{a_address_id}"))
            .insert_header(("Authorization", format!("Bearer {access_b}")))
            .set_json(serde_json::json!({ "city": "Somewhere Else" }))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 404);

        let req = test::TestRequest::delete()
            .uri(&format!("/v1/addresses/{a_address_id}"))
            .insert_header(("Authorization", format!("Bearer {access_b}")))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 404);

        let req = test::TestRequest::post()
            .uri(&format!("/v1/addresses/{a_address_id}/default"))
            .insert_header(("Authorization", format!("Bearer {access_b}")))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 404);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_address_routes_reject_a_missing_token(pool: PgPool) {
        let addresses = build_address_use_cases(pool);
        let app = test::init_service(
            App::new()
                .app_data(Data::new(addresses.create_address.clone()))
                .app_data(Data::new(addresses.list_addresses.clone()))
                .app_data(Data::new(addresses.update_address.clone()))
                .app_data(Data::new(addresses.delete_address.clone()))
                .app_data(Data::new(addresses.set_default_address.clone()))
                .configure(configure),
        )
        .await;

        for req in [
            test::TestRequest::post().uri("/v1/addresses").to_request(),
            test::TestRequest::get().uri("/v1/addresses").to_request(),
            test::TestRequest::patch()
                .uri("/v1/addresses/00000000-0000-0000-0000-000000000000")
                .to_request(),
            test::TestRequest::delete()
                .uri("/v1/addresses/00000000-0000-0000-0000-000000000000")
                .to_request(),
            test::TestRequest::post()
                .uri("/v1/addresses/00000000-0000-0000-0000-000000000000/default")
                .to_request(),
        ] {
            assert_eq!(test::call_service(&app, req).await.status(), 401);
        }
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_user_category_create_list_update_delete(pool: PgPool) {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let svc = build_use_cases(pool.clone(), sent.clone());
        let categories = build_user_category_use_cases(pool);
        let app = test::init_service(
            App::new()
                .app_data(Data::new(svc.request_otp.clone()))
                .app_data(Data::new(svc.verify_otp.clone()))
                .app_data(Data::new(svc.access_verifier.clone()))
                .app_data(Data::new(categories.create_user_category.clone()))
                .app_data(Data::new(categories.list_user_categories.clone()))
                .app_data(Data::new(categories.update_user_category.clone()))
                .app_data(Data::new(categories.delete_user_category.clone()))
                .configure(configure),
        )
        .await;
        let req = test::TestRequest::post()
            .uri("/v1/auth/request-otp")
            .set_json(serde_json::json!({ "phone": "+2348070000020" }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let challenge_id = body["challenge_id"].as_str().unwrap().to_string();
        let code = sent.lock().unwrap().last().cloned().unwrap();
        let req = test::TestRequest::post()
            .uri("/v1/auth/verify-otp")
            .set_json(serde_json::json!({
                "phone": "+2348070000020", "code": code, "challenge_id": challenge_id,
            }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let access = body["access_token"].as_str().unwrap().to_string();

        let req = test::TestRequest::post()
            .uri("/v1/user-categories")
            .insert_header(("Authorization", format!("Bearer {access}")))
            .set_json(serde_json::json!({ "name": "Suppliers" }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 201);
        let body: serde_json::Value = test::read_body_json(resp).await;
        let id = body["id"].as_str().unwrap().to_string();
        assert_eq!(body["name"], "Suppliers");

        let req = test::TestRequest::get()
            .uri("/v1/user-categories")
            .insert_header(("Authorization", format!("Bearer {access}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        let body: serde_json::Value = test::read_body_json(resp).await;
        let list = body["categories"].as_array().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0]["id"], id);

        let req = test::TestRequest::patch()
            .uri(&format!("/v1/user-categories/{id}"))
            .insert_header(("Authorization", format!("Bearer {access}")))
            .set_json(serde_json::json!({ "name": "Regulars" }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["name"], "Regulars");

        let req = test::TestRequest::delete()
            .uri(&format!("/v1/user-categories/{id}"))
            .insert_header(("Authorization", format!("Bearer {access}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["deleted"], true);

        let req = test::TestRequest::get()
            .uri("/v1/user-categories")
            .insert_header(("Authorization", format!("Bearer {access}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert!(body["categories"].as_array().unwrap().is_empty());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_user_category_cross_user_isolation_is_not_found(pool: PgPool) {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let svc = build_use_cases(pool.clone(), sent.clone());
        let categories = build_user_category_use_cases(pool);
        let app = test::init_service(
            App::new()
                .app_data(Data::new(svc.request_otp.clone()))
                .app_data(Data::new(svc.verify_otp.clone()))
                .app_data(Data::new(svc.access_verifier.clone()))
                .app_data(Data::new(categories.create_user_category.clone()))
                .app_data(Data::new(categories.get_user_category.clone()))
                .app_data(Data::new(categories.update_user_category.clone()))
                .app_data(Data::new(categories.delete_user_category.clone()))
                .configure(configure),
        )
        .await;

        let req = test::TestRequest::post()
            .uri("/v1/auth/request-otp")
            .set_json(serde_json::json!({ "phone": "+2348070000021" }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let challenge_id = body["challenge_id"].as_str().unwrap().to_string();
        let code = sent.lock().unwrap().last().cloned().unwrap();
        let req = test::TestRequest::post()
            .uri("/v1/auth/verify-otp")
            .set_json(serde_json::json!({
                "phone": "+2348070000021", "code": code, "challenge_id": challenge_id,
            }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let access_a = body["access_token"].as_str().unwrap().to_string();

        let req = test::TestRequest::post()
            .uri("/v1/auth/request-otp")
            .set_json(serde_json::json!({ "phone": "+2348070000022" }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let challenge_id = body["challenge_id"].as_str().unwrap().to_string();
        let code = sent.lock().unwrap().last().cloned().unwrap();
        let req = test::TestRequest::post()
            .uri("/v1/auth/verify-otp")
            .set_json(serde_json::json!({
                "phone": "+2348070000022", "code": code, "challenge_id": challenge_id,
            }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let access_b = body["access_token"].as_str().unwrap().to_string();

        let req = test::TestRequest::post()
            .uri("/v1/user-categories")
            .insert_header(("Authorization", format!("Bearer {access_a}")))
            .set_json(serde_json::json!({ "name": "Suppliers" }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let a_id = body["id"].as_str().unwrap().to_string();

        let req = test::TestRequest::get()
            .uri(&format!("/v1/user-categories/{a_id}"))
            .insert_header(("Authorization", format!("Bearer {access_b}")))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 404);

        let req = test::TestRequest::patch()
            .uri(&format!("/v1/user-categories/{a_id}"))
            .insert_header(("Authorization", format!("Bearer {access_b}")))
            .set_json(serde_json::json!({ "name": "Hijacked" }))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 404);

        let req = test::TestRequest::delete()
            .uri(&format!("/v1/user-categories/{a_id}"))
            .insert_header(("Authorization", format!("Bearer {access_b}")))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 404);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_create_address_rejects_a_malformed_phone_number(pool: PgPool) {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let svc = build_use_cases(pool.clone(), sent.clone());
        let addresses = build_address_use_cases(pool);
        let app = test::init_service(
            App::new()
                .app_data(Data::new(svc.request_otp.clone()))
                .app_data(Data::new(svc.verify_otp.clone()))
                .app_data(Data::new(svc.access_verifier.clone()))
                .app_data(Data::new(addresses.create_address.clone()))
                .configure(configure),
        )
        .await;
        let req = test::TestRequest::post()
            .uri("/v1/auth/request-otp")
            .set_json(serde_json::json!({ "phone": "+2348070000013" }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let challenge_id = body["challenge_id"].as_str().unwrap().to_string();
        let code = sent.lock().unwrap().last().cloned().unwrap();
        let req = test::TestRequest::post()
            .uri("/v1/auth/verify-otp")
            .set_json(serde_json::json!({
                "phone": "+2348070000013", "code": code, "challenge_id": challenge_id,
            }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let access = body["access_token"].as_str().unwrap().to_string();

        let req = test::TestRequest::post()
            .uri("/v1/addresses")
            .insert_header(("Authorization", format!("Bearer {access}")))
            .set_json(serde_json::json!({
                "full_name": "Ada Lovelace", "phone_number": "abc",
                "address_line": "12 Herbert Macaulay Way", "state": "Lagos", "city": "Ikeja",
            }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 422);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["fields"][0]["field"], "phone_number");
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn send_text_message_returns_typed_content(pool: PgPool) {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let svc = build_use_cases(pool.clone(), sent.clone());
        let messaging = crate::wiring::build_messaging(
            pool.clone(),
            Arc::new(kudicall_infra::redis::realtime::NoopRealtimePublisher),
            Arc::new(kudicall_infra::redis::messaging::NoopLocationUpdateStore),
            crate::wiring::build_promotion(pool.clone()).record_activity,
            Arc::new(kudicall_app::messaging::testing::FakeSfuProvider::default()),
        );
        let app = test::init_service(
            App::new()
                .app_data(Data::new(svc.request_otp.clone()))
                .app_data(Data::new(svc.verify_otp.clone()))
                .app_data(Data::new(svc.access_verifier.clone()))
                .app_data(Data::new(messaging.create_direct_conversation.clone()))
                .app_data(Data::new(messaging.create_group_conversation.clone()))
                .app_data(Data::new(messaging.list_user_conversations.clone()))
                .app_data(Data::new(kudicall_api::image_url::ImageUrls::new(
                    "https://imagedelivery.net/test",
                )))
                .app_data(Data::new(messaging.send_message.clone()))
                .app_data(Data::new(messaging.list_messages.clone()))
                .app_data(Data::new(messaging.send_attachment.clone()))
                .app_data(Data::new(messaging.reply_to_message.clone()))
                .app_data(Data::new(messaging.forward_message.clone()))
                .app_data(Data::new(messaging.advance_read_state.clone()))
                .app_data(Data::new(messaging.acknowledge_delivery.clone()))
                .app_data(Data::new(messaging.publish_typing.clone()))
                .app_data(Data::new(messaging.change_reaction.clone()))
                .app_data(Data::new(messaging.list_reactions.clone()))
                .app_data(Data::new(messaging.edit_message.clone()))
                .app_data(Data::new(messaging.delete_message.clone()))
                .configure(configure),
        )
        .await;

        let req = test::TestRequest::post()
            .uri("/v1/auth/request-otp")
            .set_json(serde_json::json!({ "phone": "+2348070000020" }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let challenge_id = body["challenge_id"].as_str().unwrap().to_string();
        let code = sent.lock().unwrap().last().cloned().unwrap();
        let req = test::TestRequest::post()
            .uri("/v1/auth/verify-otp")
            .set_json(serde_json::json!({
                "phone": "+2348070000020", "code": code, "challenge_id": challenge_id,
            }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let access_a = body["access_token"].as_str().unwrap().to_string();
        let a_id = body["user"]["id"].as_str().unwrap().to_string();

        let req = test::TestRequest::post()
            .uri("/v1/auth/request-otp")
            .set_json(serde_json::json!({ "phone": "+2348070000021" }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let challenge_id = body["challenge_id"].as_str().unwrap().to_string();
        let code = sent.lock().unwrap().last().cloned().unwrap();
        let req = test::TestRequest::post()
            .uri("/v1/auth/verify-otp")
            .set_json(serde_json::json!({
                "phone": "+2348070000021", "code": code, "challenge_id": challenge_id,
            }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let access_b = body["access_token"].as_str().unwrap().to_string();
        let b_id = body["user"]["id"].as_str().unwrap().to_string();

        // A starts a direct conversation with B.
        let req = test::TestRequest::post()
            .uri("/v1/messaging/conversations")
            .insert_header(("Authorization", format!("Bearer {access_a}")))
            .set_json(serde_json::json!({ "kind": "direct", "other_user_id": b_id }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 201);
        let body: serde_json::Value = test::read_body_json(resp).await;
        let conversation_id = body["id"].as_str().unwrap().to_string();

        // A second create for the same pair returns the SAME conversation.
        let req = test::TestRequest::post()
            .uri("/v1/messaging/conversations")
            .insert_header(("Authorization", format!("Bearer {access_a}")))
            .set_json(serde_json::json!({ "kind": "direct", "other_user_id": b_id }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 201);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["id"].as_str().unwrap(), conversation_id);

        // A sends a message.
        let req = test::TestRequest::post()
            .uri(&format!(
                "/v1/messaging/conversations/{conversation_id}/messages"
            ))
            .insert_header(("Authorization", format!("Bearer {access_a}")))
            .set_json(serde_json::json!({ "body": "hello" }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 201);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["content"]["type"], "text");
        assert_eq!(body["content"]["body"], "hello");
        let source_message_id = body["id"].as_str().unwrap().to_string();

        let file_media_id = uuid::Uuid::new_v4();
        let audio_media_id = uuid::Uuid::new_v4();
        let a_uuid = uuid::Uuid::parse_str(&a_id).unwrap();
        for (media_id, content_type, url) in [
            (
                file_media_id,
                "application/pdf",
                "https://media.test/invoice.pdf",
            ),
            (audio_media_id, "audio/ogg", "https://media.test/voice.ogg"),
        ] {
            sqlx::query(
                "INSERT INTO media (id, owner_id, kind, status, content_type, provider_ref, url) \
                 VALUES ($1, $2, 'file', 'ready', $3, $4, $5)",
            )
            .bind(media_id)
            .bind(a_uuid)
            .bind(content_type)
            .bind(format!("messages/{media_id}"))
            .bind(url)
            .execute(&pool)
            .await
            .unwrap();
        }

        let req = test::TestRequest::post()
            .uri(&format!(
                "/v1/messaging/conversations/{conversation_id}/messages/file"
            ))
            .insert_header(("Authorization", format!("Bearer {access_a}")))
            .set_json(serde_json::json!({
                "media_id": file_media_id, "display_name": "invoice.pdf"
            }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 201);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["content"]["type"], "file");
        assert_eq!(body["content"]["mime_type"], "application/pdf");

        let req = test::TestRequest::post()
            .uri(&format!(
                "/v1/messaging/conversations/{conversation_id}/messages/audio"
            ))
            .insert_header(("Authorization", format!("Bearer {access_a}")))
            .set_json(serde_json::json!({
                "media_id": audio_media_id,
                "duration_ms": 1200,
                "reply_to_message_id": source_message_id,
                "waveform": [0, 64, 255, 128]
            }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 201);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["content"]["type"], "audio");
        assert_eq!(body["content"]["duration_ms"], 1200);
        assert_eq!(body["reply_to_message_id"], source_message_id);
        assert_eq!(body["is_forwarded"], false);
        assert_eq!(
            body["content"]["waveform"],
            serde_json::json!([0, 64, 255, 128])
        );
        let audio_message_id = body["id"].as_str().unwrap().to_string();

        // A forwarded voice note keeps its waveform.
        let req = test::TestRequest::post()
            .uri(&format!(
                "/v1/messaging/messages/{audio_message_id}/forward"
            ))
            .insert_header(("Authorization", format!("Bearer {access_a}")))
            .set_json(serde_json::json!({
                "destination_conversation_ids": [conversation_id]
            }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 201);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(
            body["messages"][0]["content"]["waveform"],
            serde_json::json!([0, 64, 255, 128])
        );

        // Empty and oversized waveforms are 422; a sample that is not a byte
        // never parses (400); a waveform on a file is refused (422).
        for (route, media_id, waveform, expected) in [
            ("audio", audio_media_id, serde_json::json!([]), 422),
            (
                "audio",
                audio_media_id,
                serde_json::json!(vec![1; 129]),
                422,
            ),
            ("audio", audio_media_id, serde_json::json!([300]), 400),
            ("file", file_media_id, serde_json::json!([1, 2, 3]), 422),
        ] {
            let req = test::TestRequest::post()
                .uri(&format!(
                    "/v1/messaging/conversations/{conversation_id}/messages/{route}"
                ))
                .insert_header(("Authorization", format!("Bearer {access_a}")))
                .set_json(serde_json::json!({ "media_id": media_id, "waveform": waveform }))
                .to_request();
            assert_eq!(test::call_service(&app, req).await.status(), expected);
        }

        let req = test::TestRequest::post()
            .uri(&format!(
                "/v1/messaging/conversations/{conversation_id}/messages/{source_message_id}/reply"
            ))
            .insert_header(("Authorization", format!("Bearer {access_b}")))
            .set_json(serde_json::json!({ "body": "reply" }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 201);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["reply_to_message_id"], source_message_id);

        let req = test::TestRequest::post()
            .uri(&format!(
                "/v1/messaging/messages/{source_message_id}/forward"
            ))
            .insert_header(("Authorization", format!("Bearer {access_a}")))
            .set_json(serde_json::json!({
                "destination_conversation_ids": [conversation_id]
            }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 201);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(
            body["messages"][0]["forwarded_from_message_id"],
            source_message_id
        );
        assert_eq!(body["messages"][0]["is_forwarded"], true);

        // Image messages: a ready Cloudflare Images object, sent with a caption
        // and size, then forwarded with both intact.
        let image_media_id = uuid::Uuid::new_v4();
        sqlx::query(
            "INSERT INTO media (id, owner_id, kind, status, content_type, provider_ref, url) \
             VALUES ($1, $2, 'image', 'ready', 'image/png', $3, 'https://media.test/pic.png')",
        )
        .bind(image_media_id)
        .bind(a_uuid)
        .bind(format!("images/{image_media_id}"))
        .execute(&pool)
        .await
        .unwrap();
        let req = test::TestRequest::post()
            .uri(&format!(
                "/v1/messaging/conversations/{conversation_id}/messages/image"
            ))
            .insert_header(("Authorization", format!("Bearer {access_a}")))
            .set_json(serde_json::json!({
                "media_id": image_media_id,
                "caption": "  Lagos at dusk  ",
                "width": 1080,
                "height": 1350,
                "reply_to_message_id": source_message_id
            }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 201);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["content"]["type"], "image");
        assert_eq!(body["content"]["url"], "https://media.test/pic.png");
        assert_eq!(body["content"]["caption"], "Lagos at dusk");
        assert_eq!(body["content"]["width"], 1080);
        assert_eq!(body["content"]["height"], 1350);
        assert_eq!(body["reply_to_message_id"], source_message_id);
        let image_message_id = body["id"].as_str().unwrap().to_string();

        let req = test::TestRequest::post()
            .uri(&format!(
                "/v1/messaging/messages/{image_message_id}/forward"
            ))
            .insert_header(("Authorization", format!("Bearer {access_a}")))
            .set_json(serde_json::json!({
                "destination_conversation_ids": [conversation_id]
            }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 201);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["messages"][0]["is_forwarded"], true);
        assert_eq!(body["messages"][0]["content"]["type"], "image");
        assert_eq!(body["messages"][0]["content"]["caption"], "Lagos at dusk");
        assert_eq!(body["messages"][0]["content"]["width"], 1080);

        // Half a size is a 422, and an R2 file object is not an image.
        let req = test::TestRequest::post()
            .uri(&format!(
                "/v1/messaging/conversations/{conversation_id}/messages/image"
            ))
            .insert_header(("Authorization", format!("Bearer {access_a}")))
            .set_json(serde_json::json!({ "media_id": image_media_id, "width": 100 }))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 422);
        let req = test::TestRequest::post()
            .uri(&format!(
                "/v1/messaging/conversations/{conversation_id}/messages/image"
            ))
            .insert_header(("Authorization", format!("Bearer {access_a}")))
            .set_json(serde_json::json!({ "media_id": file_media_id }))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 422);

        let req = test::TestRequest::post()
            .uri(&format!(
                "/v1/messaging/conversations/{}/messages/file",
                uuid::Uuid::new_v4()
            ))
            .insert_header(("Authorization", format!("Bearer {access_a}")))
            .set_json(serde_json::json!({ "media_id": file_media_id }))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 404);

        let req = test::TestRequest::put()
            .uri(&format!(
                "/v1/messaging/conversations/{conversation_id}/read"
            ))
            .insert_header(("Authorization", format!("Bearer {access_b}")))
            .set_json(serde_json::json!({ "through_message_id": source_message_id }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);

        let req = test::TestRequest::post()
            .uri(&format!(
                "/v1/messaging/conversations/{conversation_id}/typing"
            ))
            .insert_header(("Authorization", format!("Bearer {access_a}")))
            .set_json(serde_json::json!({ "is_typing": true }))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 200);

        for _ in 0..2 {
            let req = test::TestRequest::post()
                .uri(&format!(
                    "/v1/messaging/messages/{source_message_id}/reactions"
                ))
                .insert_header(("Authorization", format!("Bearer {access_b}")))
                .set_json(serde_json::json!({ "reaction": "👍🏽" }))
                .to_request();
            assert_eq!(test::call_service(&app, req).await.status(), 200);
        }
        let req = test::TestRequest::get()
            .uri(&format!(
                "/v1/messaging/messages/{source_message_id}/reactions"
            ))
            .insert_header(("Authorization", format!("Bearer {access_b}")))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        assert_eq!(body["reactions"][0]["count"], 1);
        assert_eq!(body["reactions"][0]["reacted_by_caller"], true);

        let req = test::TestRequest::post()
            .uri(&format!(
                "/v1/messaging/messages/{source_message_id}/reactions"
            ))
            .insert_header(("Authorization", format!("Bearer {access_b}")))
            .set_json(serde_json::json!({ "reaction": "123456789" }))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 422);

        let req = test::TestRequest::get()
            .uri(&format!(
                "/v1/messaging/messages/{}/reactions",
                uuid::Uuid::new_v4()
            ))
            .insert_header(("Authorization", format!("Bearer {access_b}")))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 404);

        // B lists messages and sees it, with the right sender.
        let req = test::TestRequest::get()
            .uri(&format!(
                "/v1/messaging/conversations/{conversation_id}/messages"
            ))
            .insert_header(("Authorization", format!("Bearer {access_b}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);
        let body: serde_json::Value = test::read_body_json(resp).await;
        let messages = body["messages"].as_array().unwrap();
        // text, file, audio, reply, forward, the image and its forward, and the
        // forwarded voice note.
        assert_eq!(messages.len(), 8);
        let original = messages
            .iter()
            .find(|message| message["id"] == source_message_id)
            .unwrap();
        assert_eq!(original["content"]["type"], "text");
        assert_eq!(original["content"]["body"], "hello");
        assert_ne!(original["sender_id"], b_id);

        // Only the sender may edit the message.
        let req = test::TestRequest::patch()
            .uri(&format!("/v1/messaging/messages/{source_message_id}"))
            .insert_header(("Authorization", format!("Bearer {access_b}")))
            .set_json(serde_json::json!({ "body": "not yours" }))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 404);

        let req = test::TestRequest::patch()
            .uri(&format!("/v1/messaging/messages/{source_message_id}"))
            .insert_header(("Authorization", format!("Bearer {access_a}")))
            .set_json(serde_json::json!({ "body": "edited hello" }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["content"]["body"], "edited hello");
        assert!(body["edited_at"].is_string());

        // Soft deletion is idempotent and the API never returns retained content.
        for _ in 0..2 {
            let req = test::TestRequest::delete()
                .uri(&format!("/v1/messaging/messages/{source_message_id}"))
                .insert_header(("Authorization", format!("Bearer {access_a}")))
                .to_request();
            assert_eq!(test::call_service(&app, req).await.status(), 200);
        }
        let req = test::TestRequest::get()
            .uri(&format!(
                "/v1/messaging/conversations/{conversation_id}/messages"
            ))
            .insert_header(("Authorization", format!("Bearer {access_b}")))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let deleted = body["messages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|message| message["id"] == source_message_id)
            .unwrap();
        assert_eq!(deleted["content"]["type"], "deleted");
        assert!(deleted["content"].get("body").is_none());
        assert!(deleted["deleted_at"].is_string());

        // A's conversation list includes it.
        let req = test::TestRequest::get()
            .uri("/v1/messaging/conversations")
            .insert_header(("Authorization", format!("Bearer {access_a}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);
        let body: serde_json::Value = test::read_body_json(resp).await;
        let conversations = body["conversations"].as_array().unwrap();
        assert!(conversations
            .iter()
            .any(|c| c["id"].as_str() == Some(conversation_id.as_str())));
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_group_conversation_and_add_participant(pool: PgPool) {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let svc = build_use_cases(pool.clone(), sent.clone());
        let messaging = crate::wiring::build_messaging(
            pool.clone(),
            Arc::new(kudicall_infra::redis::realtime::NoopRealtimePublisher),
            Arc::new(kudicall_infra::redis::messaging::NoopLocationUpdateStore),
            crate::wiring::build_promotion(pool).record_activity,
            Arc::new(kudicall_app::messaging::testing::FakeSfuProvider::default()),
        );
        let app = test::init_service(
            App::new()
                .app_data(Data::new(svc.request_otp.clone()))
                .app_data(Data::new(svc.verify_otp.clone()))
                .app_data(Data::new(svc.access_verifier.clone()))
                .app_data(Data::new(messaging.create_direct_conversation.clone()))
                .app_data(Data::new(messaging.create_group_conversation.clone()))
                .app_data(Data::new(messaging.add_participant.clone()))
                .app_data(Data::new(messaging.get_conversation.clone()))
                .app_data(Data::new(messaging.list_group_conversations.clone()))
                .app_data(Data::new(messaging.get_conversation_livekit_token.clone()))
                .app_data(Data::new(messaging.send_message.clone()))
                .app_data(Data::new(messaging.list_messages.clone()))
                .configure(configure),
        )
        .await;

        let mut access = Vec::new();
        let mut ids = Vec::new();
        for phone in ["+2348070000030", "+2348070000031", "+2348070000032"] {
            let req = test::TestRequest::post()
                .uri("/v1/auth/request-otp")
                .set_json(serde_json::json!({ "phone": phone }))
                .to_request();
            let body: serde_json::Value =
                test::read_body_json(test::call_service(&app, req).await).await;
            let challenge_id = body["challenge_id"].as_str().unwrap().to_string();
            let code = sent.lock().unwrap().last().cloned().unwrap();
            let req = test::TestRequest::post()
                .uri("/v1/auth/verify-otp")
                .set_json(serde_json::json!({
                    "phone": phone, "code": code, "challenge_id": challenge_id,
                }))
                .to_request();
            let body: serde_json::Value =
                test::read_body_json(test::call_service(&app, req).await).await;
            access.push(body["access_token"].as_str().unwrap().to_string());
            ids.push(body["user"]["id"].as_str().unwrap().to_string());
        }
        let (access_a, access_b, access_c) = (&access[0], &access[1], &access[2]);
        let (_a_id, b_id, c_id) = (&ids[0], &ids[1], &ids[2]);

        // A creates a group with B only.
        let req = test::TestRequest::post()
            .uri("/v1/messaging/conversations")
            .insert_header(("Authorization", format!("Bearer {access_a}")))
            .set_json(serde_json::json!({
                "kind": "group", "name": "Squad", "participant_ids": [b_id],
            }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 201);
        let body: serde_json::Value = test::read_body_json(resp).await;
        let conversation_id = body["id"].as_str().unwrap().to_string();

        let req = test::TestRequest::get()
            .uri("/v1/messaging/groups")
            .insert_header(("Authorization", format!("Bearer {access_a}")))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        assert_eq!(body["conversations"].as_array().unwrap().len(), 1);
        assert_eq!(body["conversations"][0]["id"], conversation_id);

        let req = test::TestRequest::get()
            .uri(&format!(
                "/v1/messaging/conversations/{conversation_id}/livekit-token"
            ))
            .insert_header(("Authorization", format!("Bearer {access_b}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["room_name"], format!("chat-{conversation_id}"));
        assert_eq!(body["server_url"], "wss://sfu.test");

        let req = test::TestRequest::get()
            .uri(&format!(
                "/v1/messaging/conversations/{conversation_id}/livekit-token"
            ))
            .insert_header(("Authorization", format!("Bearer {access_c}")))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 404);

        // A sends a message; B (already in) can read it.
        let req = test::TestRequest::post()
            .uri(&format!(
                "/v1/messaging/conversations/{conversation_id}/messages"
            ))
            .insert_header(("Authorization", format!("Bearer {access_a}")))
            .set_json(serde_json::json!({ "body": "hi team" }))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 201);

        let req = test::TestRequest::get()
            .uri(&format!(
                "/v1/messaging/conversations/{conversation_id}/messages"
            ))
            .insert_header(("Authorization", format!("Bearer {access_b}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);

        // C is not in the group yet — 404, not 403.
        let req = test::TestRequest::get()
            .uri(&format!("/v1/messaging/conversations/{conversation_id}"))
            .insert_header(("Authorization", format!("Bearer {access_c}")))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 404);

        // A adds C.
        let req = test::TestRequest::post()
            .uri(&format!(
                "/v1/messaging/conversations/{conversation_id}/participants"
            ))
            .insert_header(("Authorization", format!("Bearer {access_a}")))
            .set_json(serde_json::json!({ "user_id": c_id }))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 200);

        // C can now read the conversation's messages.
        let req = test::TestRequest::get()
            .uri(&format!(
                "/v1/messaging/conversations/{conversation_id}/messages"
            ))
            .insert_header(("Authorization", format!("Bearer {access_c}")))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 200);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_chat_money_request_validates_replays_and_projects(pool: PgPool) {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let svc = build_use_cases(pool.clone(), sent.clone());
        let messaging = crate::wiring::build_messaging(
            pool.clone(),
            Arc::new(kudicall_infra::redis::realtime::NoopRealtimePublisher),
            Arc::new(kudicall_infra::redis::messaging::NoopLocationUpdateStore),
            crate::wiring::build_promotion(pool.clone()).record_activity,
            Arc::new(kudicall_app::messaging::testing::FakeSfuProvider::default()),
        );
        let app = test::init_service(
            App::new()
                .app_data(Data::new(svc.request_otp.clone()))
                .app_data(Data::new(svc.verify_otp.clone()))
                .app_data(Data::new(svc.access_verifier.clone()))
                .app_data(Data::new(messaging.create_direct_conversation.clone()))
                .app_data(Data::new(messaging.create_group_conversation.clone()))
                .app_data(Data::new(messaging.request_money.clone()))
                .app_data(Data::new(messaging.list_messages.clone()))
                .configure(configure),
        )
        .await;

        let mut access = Vec::new();
        let mut ids = Vec::new();
        for phone in ["+2348070000040", "+2348070000041", "+2348070000042"] {
            let req = test::TestRequest::post()
                .uri("/v1/auth/request-otp")
                .set_json(serde_json::json!({ "phone": phone }))
                .to_request();
            let body: serde_json::Value =
                test::read_body_json(test::call_service(&app, req).await).await;
            let challenge_id = body["challenge_id"].as_str().unwrap().to_string();
            let code = sent.lock().unwrap().last().cloned().unwrap();
            let req = test::TestRequest::post()
                .uri("/v1/auth/verify-otp")
                .set_json(serde_json::json!({
                    "phone": phone, "code": code, "challenge_id": challenge_id,
                }))
                .to_request();
            let body: serde_json::Value =
                test::read_body_json(test::call_service(&app, req).await).await;
            access.push(body["access_token"].as_str().unwrap().to_string());
            ids.push(body["user"]["id"].as_str().unwrap().to_string());
        }

        let req = test::TestRequest::post()
            .uri("/v1/messaging/conversations")
            .insert_header(("Authorization", format!("Bearer {}", access[0])))
            .set_json(serde_json::json!({
                "kind": "direct", "other_user_id": ids[1]
            }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 201);
        let body: serde_json::Value = test::read_body_json(resp).await;
        let conversation_id = body["id"].as_str().unwrap().to_string();
        let uri = format!("/v1/messaging/conversations/{conversation_id}/money-requests");

        let req = test::TestRequest::post()
            .uri(&uri)
            .insert_header(("Authorization", format!("Bearer {}", access[0])))
            .insert_header(("Idempotency-Key", uuid::Uuid::new_v4().to_string()))
            .set_json(serde_json::json!({
                "payer_id": ids[1], "amount": 1250.50, "currency": "NGN"
            }))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 400);

        for (payer_id, expected) in [(&ids[0], 422), (&ids[2], 404)] {
            let req = test::TestRequest::post()
                .uri(&uri)
                .insert_header(("Authorization", format!("Bearer {}", access[0])))
                .insert_header(("Idempotency-Key", uuid::Uuid::new_v4().to_string()))
                .set_json(serde_json::json!({
                    "payer_id": payer_id, "amount": "1250.50", "currency": "NGN"
                }))
                .to_request();
            assert_eq!(
                test::call_service(&app, req).await.status().as_u16(),
                expected
            );
        }

        let key = uuid::Uuid::new_v4().to_string();
        let valid = serde_json::json!({
            "payer_id": ids[1], "amount": "1250.50", "currency": "NGN",
            "note": "  Lunch  "
        });
        let req = test::TestRequest::post()
            .uri(&uri)
            .insert_header(("Authorization", format!("Bearer {}", access[0])))
            .insert_header(("Idempotency-Key", key.clone()))
            .set_json(valid.clone())
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 201);
        let created: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(created["amount"], "1250.50");
        assert_eq!(created["currency"], "NGN");
        assert_eq!(created["status"], "pending");
        assert_eq!(created["note"], "Lunch");

        let req = test::TestRequest::post()
            .uri(&uri)
            .insert_header(("Authorization", format!("Bearer {}", access[0])))
            .insert_header(("Idempotency-Key", key.clone()))
            .set_json(valid)
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 201);
        assert_eq!(
            test::read_body_json::<serde_json::Value, _>(resp).await,
            created
        );

        let req = test::TestRequest::post()
            .uri(&uri)
            .insert_header(("Authorization", format!("Bearer {}", access[0])))
            .insert_header(("Idempotency-Key", key))
            .set_json(serde_json::json!({
                "payer_id": ids[1], "amount": "1250.50", "currency": "NGN",
                "note": "Dinner"
            }))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 409);

        let req = test::TestRequest::get()
            .uri(&format!(
                "/v1/messaging/conversations/{conversation_id}/messages"
            ))
            .insert_header(("Authorization", format!("Bearer {}", access[1])))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["messages"].as_array().unwrap().len(), 1);
        let content = &body["messages"][0]["content"];
        assert_eq!(content["type"], "money_request");
        assert_eq!(content["amount"], "1250.50");
        assert_eq!(content["currency"], "NGN");
        assert_eq!(content["status"], "pending");
        assert_eq!(content["note"], "Lunch");
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_chat_transfer_authorizes_replays_and_delivers_one_message(pool: PgPool) {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let svc = build_use_cases(pool.clone(), sent.clone());
        let realtime: Arc<dyn kudicall_domain::realtime::RealtimePublisher> =
            Arc::new(kudicall_infra::redis::realtime::NoopRealtimePublisher);
        let messaging = crate::wiring::build_messaging(
            pool.clone(),
            realtime.clone(),
            Arc::new(kudicall_infra::redis::messaging::NoopLocationUpdateStore),
            crate::wiring::build_promotion(pool.clone()).record_activity,
            Arc::new(kudicall_app::messaging::testing::FakeSfuProvider::default()),
        );
        let transfers = Arc::new(kudicall_app::wallet::transfer_funds::TransferFunds::new(
            Arc::new(kudicall_infra::postgres::wallet::PgWalletUnitOfWork::new(
                pool.clone(),
            )),
            Arc::new(SystemClock),
            realtime.clone(),
        ));
        let transfer_money = Arc::new(kudicall_app::messaging::transfer_money::TransferMoney::new(
            Arc::new(
                kudicall_infra::postgres::messaging::PgConversationRepository::new(pool.clone()),
            ),
            transfers,
        ));
        let app = test::init_service(
            App::new()
                .app_data(Data::new(svc.request_otp.clone()))
                .app_data(Data::new(svc.verify_otp.clone()))
                .app_data(Data::new(svc.access_verifier.clone()))
                .app_data(Data::new(messaging.create_direct_conversation.clone()))
                .app_data(Data::new(messaging.create_group_conversation.clone()))
                .app_data(Data::new(messaging.list_messages.clone()))
                .app_data(Data::new(transfer_money))
                .configure(configure),
        )
        .await;

        let mut access = Vec::new();
        let mut ids = Vec::new();
        for phone in ["+2348070000043", "+2348070000044", "+2348070000045"] {
            let req = test::TestRequest::post()
                .uri("/v1/auth/request-otp")
                .set_json(serde_json::json!({ "phone": phone }))
                .to_request();
            let body: serde_json::Value =
                test::read_body_json(test::call_service(&app, req).await).await;
            let challenge_id = body["challenge_id"].as_str().unwrap().to_string();
            let code = sent.lock().unwrap().last().cloned().unwrap();
            let req = test::TestRequest::post()
                .uri("/v1/auth/verify-otp")
                .set_json(serde_json::json!({
                    "phone": phone, "code": code, "challenge_id": challenge_id,
                }))
                .to_request();
            let body: serde_json::Value =
                test::read_body_json(test::call_service(&app, req).await).await;
            access.push(body["access_token"].as_str().unwrap().to_string());
            ids.push(body["user"]["id"].as_str().unwrap().to_string());
        }
        seed_wallet(
            &pool,
            kudicall_common::UserId::from_uuid(ids[0].parse().unwrap()),
            "1000.00",
        )
        .await;

        let req = test::TestRequest::post()
            .uri("/v1/messaging/conversations")
            .insert_header(("Authorization", format!("Bearer {}", access[0])))
            .set_json(serde_json::json!({
                "kind": "direct", "other_user_id": ids[1]
            }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 201);
        let body: serde_json::Value = test::read_body_json(resp).await;
        let conversation_id = body["id"].as_str().unwrap().to_string();
        let uri = format!("/v1/messaging/conversations/{conversation_id}/transfers");
        let key = uuid::Uuid::new_v4().to_string();
        let valid = serde_json::json!({
            "recipient_id": ids[1], "amount": "250.00", "currency": "NGN",
            "note": "  Lunch  "
        });

        let req = test::TestRequest::post()
            .uri(&uri)
            .insert_header(("Authorization", format!("Bearer {}", access[0])))
            .insert_header(("Idempotency-Key", key.clone()))
            .set_json(&valid)
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 202);
        let accepted: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(accepted["amount"], "250.00");
        assert_eq!(accepted["currency"], "NGN");
        assert_eq!(accepted["message_status"], "queued");

        let req = test::TestRequest::post()
            .uri(&uri)
            .insert_header(("Authorization", format!("Bearer {}", access[0])))
            .insert_header(("Idempotency-Key", key.clone()))
            .set_json(&valid)
            .to_request();
        let replay = test::call_service(&app, req).await;
        assert_eq!(replay.status(), 202);
        assert_eq!(
            test::read_body_json::<serde_json::Value, _>(replay).await,
            accepted
        );

        let req = test::TestRequest::post()
            .uri(&uri)
            .insert_header(("Authorization", format!("Bearer {}", access[0])))
            .insert_header(("Idempotency-Key", key))
            .set_json(serde_json::json!({
                "recipient_id": ids[1], "amount": "250.00", "currency": "NGN",
                "note": "Dinner"
            }))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 409);

        let req = test::TestRequest::post()
            .uri(&uri)
            .insert_header(("Authorization", format!("Bearer {}", access[2])))
            .insert_header(("Idempotency-Key", uuid::Uuid::new_v4().to_string()))
            .set_json(serde_json::json!({
                "recipient_id": ids[1], "amount": "10.00", "currency": "NGN"
            }))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 404);

        let req = test::TestRequest::post()
            .uri(&uri)
            .insert_header(("Authorization", format!("Bearer {}", access[0])))
            .insert_header(("Idempotency-Key", uuid::Uuid::new_v4().to_string()))
            .set_json(serde_json::json!({
                "recipient_id": ids[2], "amount": "10.00", "currency": "NGN"
            }))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 404);

        for (recipient_id, amount, expected) in [(&ids[0], "10.00", 422), (&ids[1], "5000.00", 422)]
        {
            let req = test::TestRequest::post()
                .uri(&uri)
                .insert_header(("Authorization", format!("Bearer {}", access[0])))
                .insert_header(("Idempotency-Key", uuid::Uuid::new_v4().to_string()))
                .set_json(serde_json::json!({
                    "recipient_id": recipient_id, "amount": amount, "currency": "NGN"
                }))
                .to_request();
            assert_eq!(
                test::call_service(&app, req).await.status().as_u16(),
                expected
            );
        }

        let ledger_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ledger_transactions")
            .fetch_one(&pool)
            .await
            .unwrap();
        let outbox_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM outbox")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!((ledger_count, outbox_count), (1, 1));

        let worker =
            kudicall_app::messaging::dispatch_chat_transfer_messages::DispatchChatTransferMessages::new(
                Arc::new(kudicall_infra::postgres::wallet::PgOutbox::new(pool.clone())),
                Arc::new(
                    kudicall_infra::postgres::messaging::PgChatTransferDeliveryRepository::new(
                        pool.clone(),
                    ),
                ),
                kudicall_app::wallet::outbox_backoff::OutboxBackoff::new(
                    std::num::NonZeroU32::new(1).unwrap(),
                    std::num::NonZeroU32::new(60).unwrap(),
                    std::num::NonZeroU32::new(3).unwrap(),
                ),
                Arc::new(SystemClock),
                realtime,
            );
        assert_eq!(worker.run_once(10).await.unwrap().delivered, 1);

        let req = test::TestRequest::get()
            .uri(&format!(
                "/v1/messaging/conversations/{conversation_id}/messages"
            ))
            .insert_header(("Authorization", format!("Bearer {}", access[1])))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        assert_eq!(body["messages"].as_array().unwrap().len(), 1);
        let content = &body["messages"][0]["content"];
        assert_eq!(content["type"], "money_sent");
        assert_eq!(content["transaction_id"], accepted["transaction_id"]);
        assert_eq!(content["amount"], "250.00");
        assert_eq!(content["note"], "Lunch");
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_store_broadcasts_page_replay_and_reject_ineligible(pool: PgPool) {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let svc = build_use_cases(pool.clone(), sent.clone());
        let messaging = crate::wiring::build_messaging(
            pool.clone(),
            Arc::new(kudicall_infra::redis::realtime::NoopRealtimePublisher),
            Arc::new(kudicall_infra::redis::messaging::NoopLocationUpdateStore),
            crate::wiring::build_promotion(pool.clone()).record_activity,
            Arc::new(kudicall_app::messaging::testing::FakeSfuProvider::default()),
        );
        let app = test::init_service(
            App::new()
                .app_data(Data::new(svc.request_otp.clone()))
                .app_data(Data::new(svc.verify_otp.clone()))
                .app_data(Data::new(svc.access_verifier.clone()))
                .app_data(Data::new(messaging.list_broadcast_recipients.clone()))
                .app_data(Data::new(messaging.send_broadcast.clone()))
                .configure(configure),
        )
        .await;

        let req = test::TestRequest::post()
            .uri("/v1/auth/request-otp")
            .set_json(serde_json::json!({ "phone": "+2348070000033" }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let challenge_id = body["challenge_id"].as_str().unwrap().to_string();
        let code = sent.lock().unwrap().last().cloned().unwrap();
        let req = test::TestRequest::post()
            .uri("/v1/auth/verify-otp")
            .set_json(serde_json::json!({
                "phone": "+2348070000033", "code": code, "challenge_id": challenge_id,
            }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let access = body["access_token"].as_str().unwrap().to_string();
        let actor_id: uuid::Uuid = body["user"]["id"].as_str().unwrap().parse().unwrap();

        let store_id = uuid::Uuid::new_v4();
        sqlx::query(
            "INSERT INTO stores (id, owner_user_id, name, store_type, status) \
             VALUES ($1,$2,'Broadcast Shop','product','active')",
        )
        .bind(store_id)
        .bind(actor_id)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO store_team_members (store_id, user_id, role) VALUES ($1,$2,'owner')",
        )
        .bind(store_id)
        .bind(actor_id)
        .execute(&pool)
        .await
        .unwrap();

        let mut eligible = Vec::new();
        let mut ineligible = None;
        for (index, phone) in ["+2348070000034", "+2348070000035", "+2348070000036"]
            .into_iter()
            .enumerate()
        {
            let customer_id = uuid::Uuid::new_v4();
            let conversation_id = uuid::Uuid::new_v4();
            sqlx::query("INSERT INTO users (id, phone_number) VALUES ($1,$2)")
                .bind(customer_id)
                .bind(phone)
                .execute(&pool)
                .await
                .unwrap();
            sqlx::query(
                "INSERT INTO conversations (id, kind, creator_id, store_id) \
                 VALUES ($1,'direct',$2,$3)",
            )
            .bind(conversation_id)
            .bind(actor_id)
            .bind(store_id)
            .execute(&pool)
            .await
            .unwrap();
            for participant_id in [actor_id, customer_id] {
                sqlx::query(
                    "INSERT INTO conversation_participants (conversation_id, user_id) \
                     VALUES ($1,$2)",
                )
                .bind(conversation_id)
                .bind(participant_id)
                .execute(&pool)
                .await
                .unwrap();
            }
            sqlx::query(
                "INSERT INTO messages (conversation_id, sender_id, body) VALUES ($1,$2,'hello')",
            )
            .bind(conversation_id)
            .bind(customer_id)
            .execute(&pool)
            .await
            .unwrap();
            if index < 2 {
                sqlx::query(
                    "INSERT INTO messages (conversation_id, sender_id, body) \
                     VALUES ($1,$2,'welcome')",
                )
                .bind(conversation_id)
                .bind(actor_id)
                .execute(&pool)
                .await
                .unwrap();
                eligible.push(customer_id);
            } else {
                ineligible = Some(customer_id);
            }
        }

        let req = test::TestRequest::get()
            .uri(&format!(
                "/v1/messaging/stores/{store_id}/broadcast-recipients?limit=1"
            ))
            .insert_header(("Authorization", format!("Bearer {access}")))
            .to_request();
        let first: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        assert_eq!(first["recipients"].as_array().unwrap().len(), 1);
        let cursor = first["next_before"].as_str().unwrap();
        let first_recipient = first["recipients"][0]["user_id"]
            .as_str()
            .unwrap()
            .to_string();

        let req = test::TestRequest::get()
            .uri(&format!(
                "/v1/messaging/stores/{store_id}/broadcast-recipients?limit=1&before={cursor}"
            ))
            .insert_header(("Authorization", format!("Bearer {access}")))
            .to_request();
        let second: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        assert_eq!(second["recipients"].as_array().unwrap().len(), 1);
        assert_ne!(second["recipients"][0]["user_id"], first_recipient);

        let key = uuid::Uuid::new_v4().to_string();
        let request_body = serde_json::json!({
            "recipient_ids": [first_recipient], "body": "New arrivals",
        });
        let req = test::TestRequest::post()
            .uri(&format!("/v1/messaging/stores/{store_id}/broadcasts"))
            .insert_header(("Authorization", format!("Bearer {access}")))
            .insert_header(("Idempotency-Key", key.clone()))
            .set_json(&request_body)
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);
        let receipt: serde_json::Value = test::read_body_json(resp).await;

        let req = test::TestRequest::post()
            .uri(&format!("/v1/messaging/stores/{store_id}/broadcasts"))
            .insert_header(("Authorization", format!("Bearer {access}")))
            .insert_header(("Idempotency-Key", key))
            .set_json(&request_body)
            .to_request();
        let replay: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        assert_eq!(replay, receipt);
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM messages WHERE body = $1")
            .bind("New arrivals")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(count, 1);

        let req = test::TestRequest::post()
            .uri(&format!("/v1/messaging/stores/{store_id}/broadcasts"))
            .insert_header(("Authorization", format!("Bearer {access}")))
            .insert_header(("Idempotency-Key", uuid::Uuid::new_v4().to_string()))
            .set_json(serde_json::json!({
                "recipient_ids": [ineligible.unwrap()], "body": "No cold outreach",
            }))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 404);
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM messages WHERE body = $1")
            .bind("No cold outreach")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(count, 0);
        assert_eq!(eligible.len(), 2);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_message_pagination_walks_every_page_without_overlap(pool: PgPool) {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let svc = build_use_cases(pool.clone(), sent.clone());
        let messaging = crate::wiring::build_messaging(
            pool.clone(),
            Arc::new(kudicall_infra::redis::realtime::NoopRealtimePublisher),
            Arc::new(kudicall_infra::redis::messaging::NoopLocationUpdateStore),
            crate::wiring::build_promotion(pool).record_activity,
            Arc::new(kudicall_app::messaging::testing::FakeSfuProvider::default()),
        );
        let app = test::init_service(
            App::new()
                .app_data(Data::new(svc.request_otp.clone()))
                .app_data(Data::new(svc.verify_otp.clone()))
                .app_data(Data::new(svc.access_verifier.clone()))
                .app_data(Data::new(messaging.create_direct_conversation.clone()))
                .app_data(Data::new(messaging.create_group_conversation.clone()))
                .app_data(Data::new(messaging.send_message.clone()))
                .app_data(Data::new(messaging.list_messages.clone()))
                .configure(configure),
        )
        .await;

        let req = test::TestRequest::post()
            .uri("/v1/auth/request-otp")
            .set_json(serde_json::json!({ "phone": "+2348070000040" }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let challenge_id = body["challenge_id"].as_str().unwrap().to_string();
        let code = sent.lock().unwrap().last().cloned().unwrap();
        let req = test::TestRequest::post()
            .uri("/v1/auth/verify-otp")
            .set_json(serde_json::json!({
                "phone": "+2348070000040", "code": code, "challenge_id": challenge_id,
            }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let access_a = body["access_token"].as_str().unwrap().to_string();

        let req = test::TestRequest::post()
            .uri("/v1/auth/request-otp")
            .set_json(serde_json::json!({ "phone": "+2348070000041" }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let challenge_id = body["challenge_id"].as_str().unwrap().to_string();
        let code = sent.lock().unwrap().last().cloned().unwrap();
        let req = test::TestRequest::post()
            .uri("/v1/auth/verify-otp")
            .set_json(serde_json::json!({
                "phone": "+2348070000041", "code": code, "challenge_id": challenge_id,
            }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let b_id = body["user"]["id"].as_str().unwrap().to_string();

        let req = test::TestRequest::post()
            .uri("/v1/messaging/conversations")
            .insert_header(("Authorization", format!("Bearer {access_a}")))
            .set_json(serde_json::json!({ "kind": "direct", "other_user_id": b_id }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let conversation_id = body["id"].as_str().unwrap().to_string();

        for i in 0..15 {
            let req = test::TestRequest::post()
                .uri(&format!(
                    "/v1/messaging/conversations/{conversation_id}/messages"
                ))
                .insert_header(("Authorization", format!("Bearer {access_a}")))
                .set_json(serde_json::json!({ "body": format!("message {i}") }))
                .to_request();
            assert_eq!(test::call_service(&app, req).await.status(), 201);
        }

        let req = test::TestRequest::get()
            .uri(&format!(
                "/v1/messaging/conversations/{conversation_id}/messages?limit=10"
            ))
            .insert_header(("Authorization", format!("Bearer {access_a}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);
        let body: serde_json::Value = test::read_body_json(resp).await;
        let page1 = body["messages"].as_array().unwrap().clone();
        assert_eq!(page1.len(), 10);
        let cursor = page1.last().unwrap()["id"].as_str().unwrap().to_string();

        let req = test::TestRequest::get()
            .uri(&format!(
                "/v1/messaging/conversations/{conversation_id}/messages?limit=10&before={cursor}"
            ))
            .insert_header(("Authorization", format!("Bearer {access_a}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);
        let body: serde_json::Value = test::read_body_json(resp).await;
        let page2 = body["messages"].as_array().unwrap().clone();
        assert_eq!(page2.len(), 5);

        let mut all_ids: Vec<&str> = page1
            .iter()
            .chain(page2.iter())
            .map(|m| m["id"].as_str().unwrap())
            .collect();
        let before_dedup = all_ids.len();
        all_ids.sort_unstable();
        all_ids.dedup();
        assert_eq!(all_ids.len(), before_dedup);
        assert_eq!(all_ids.len(), 15);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_messaging_validation_failures_are_422(pool: PgPool) {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let svc = build_use_cases(pool.clone(), sent.clone());
        let messaging = crate::wiring::build_messaging(
            pool.clone(),
            Arc::new(kudicall_infra::redis::realtime::NoopRealtimePublisher),
            Arc::new(kudicall_infra::redis::messaging::NoopLocationUpdateStore),
            crate::wiring::build_promotion(pool).record_activity,
            Arc::new(kudicall_app::messaging::testing::FakeSfuProvider::default()),
        );
        let app = test::init_service(
            App::new()
                .app_data(Data::new(svc.request_otp.clone()))
                .app_data(Data::new(svc.verify_otp.clone()))
                .app_data(Data::new(svc.access_verifier.clone()))
                .app_data(Data::new(messaging.create_direct_conversation.clone()))
                .app_data(Data::new(messaging.create_group_conversation.clone()))
                .app_data(Data::new(messaging.send_message.clone()))
                .configure(configure),
        )
        .await;

        let req = test::TestRequest::post()
            .uri("/v1/auth/request-otp")
            .set_json(serde_json::json!({ "phone": "+2348070000050" }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let challenge_id = body["challenge_id"].as_str().unwrap().to_string();
        let code = sent.lock().unwrap().last().cloned().unwrap();
        let req = test::TestRequest::post()
            .uri("/v1/auth/verify-otp")
            .set_json(serde_json::json!({
                "phone": "+2348070000050", "code": code, "challenge_id": challenge_id,
            }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let access_a = body["access_token"].as_str().unwrap().to_string();

        let req = test::TestRequest::post()
            .uri("/v1/auth/request-otp")
            .set_json(serde_json::json!({ "phone": "+2348070000051" }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let challenge_id = body["challenge_id"].as_str().unwrap().to_string();
        let code = sent.lock().unwrap().last().cloned().unwrap();
        let req = test::TestRequest::post()
            .uri("/v1/auth/verify-otp")
            .set_json(serde_json::json!({
                "phone": "+2348070000051", "code": code, "challenge_id": challenge_id,
            }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let b_id = body["user"]["id"].as_str().unwrap().to_string();

        // Missing `other_user_id` for a direct conversation.
        let req = test::TestRequest::post()
            .uri("/v1/messaging/conversations")
            .insert_header(("Authorization", format!("Bearer {access_a}")))
            .set_json(serde_json::json!({ "kind": "direct" }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 422);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["fields"][0]["field"], "other_user_id");

        // An empty message body.
        let req = test::TestRequest::post()
            .uri("/v1/messaging/conversations")
            .insert_header(("Authorization", format!("Bearer {access_a}")))
            .set_json(serde_json::json!({ "kind": "direct", "other_user_id": b_id }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let conversation_id = body["id"].as_str().unwrap().to_string();

        let req = test::TestRequest::post()
            .uri(&format!(
                "/v1/messaging/conversations/{conversation_id}/messages"
            ))
            .insert_header(("Authorization", format!("Bearer {access_a}")))
            .set_json(serde_json::json!({ "body": "" }))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 422);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_messaging_routes_reject_a_missing_token(pool: PgPool) {
        let messaging = crate::wiring::build_messaging(
            pool.clone(),
            Arc::new(kudicall_infra::redis::realtime::NoopRealtimePublisher),
            Arc::new(kudicall_infra::redis::messaging::NoopLocationUpdateStore),
            crate::wiring::build_promotion(pool).record_activity,
            Arc::new(kudicall_app::messaging::testing::FakeSfuProvider::default()),
        );
        let app = test::init_service(
            App::new()
                .app_data(Data::new(messaging.create_direct_conversation.clone()))
                .app_data(Data::new(messaging.create_group_conversation.clone()))
                .app_data(Data::new(messaging.list_user_conversations.clone()))
                .app_data(Data::new(kudicall_api::image_url::ImageUrls::new(
                    "https://imagedelivery.net/test",
                )))
                .app_data(Data::new(messaging.get_conversation.clone()))
                .app_data(Data::new(messaging.add_participant.clone()))
                .app_data(Data::new(messaging.send_message.clone()))
                .app_data(Data::new(messaging.list_messages.clone()))
                .configure(configure),
        )
        .await;

        for req in [
            test::TestRequest::post()
                .uri("/v1/messaging/conversations")
                .to_request(),
            test::TestRequest::get()
                .uri("/v1/messaging/conversations")
                .to_request(),
            test::TestRequest::get()
                .uri("/v1/messaging/conversations/00000000-0000-0000-0000-000000000000")
                .to_request(),
            test::TestRequest::post()
                .uri(
                    "/v1/messaging/conversations/00000000-0000-0000-0000-000000000000/participants",
                )
                .to_request(),
            test::TestRequest::post()
                .uri("/v1/messaging/conversations/00000000-0000-0000-0000-000000000000/messages")
                .to_request(),
            test::TestRequest::get()
                .uri("/v1/messaging/conversations/00000000-0000-0000-0000-000000000000/messages")
                .to_request(),
        ] {
            assert_eq!(test::call_service(&app, req).await.status(), 401);
        }
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_catalog_list_favourite_unfavourite_round_trips(pool: PgPool) {
        let active = KeywordId::generate();
        let inactive = KeywordId::generate();
        sqlx::query!(
            "INSERT INTO keywords (id, name, is_active) VALUES ($1, 'Jollof Rice', true)",
            active.as_uuid(),
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query!(
            "INSERT INTO keywords (id, name, is_active) VALUES ($1, 'Retired', false)",
            inactive.as_uuid(),
        )
        .execute(&pool)
        .await
        .unwrap();

        let sent = Arc::new(Mutex::new(Vec::new()));
        let svc = build_use_cases(pool.clone(), sent.clone());
        let catalog = crate::wiring::build_catalog(pool);
        let app = test::init_service(
            App::new()
                .app_data(Data::new(svc.request_otp.clone()))
                .app_data(Data::new(svc.verify_otp.clone()))
                .app_data(Data::new(svc.access_verifier.clone()))
                .app_data(Data::new(catalog.list_keywords.clone()))
                .app_data(Data::new(catalog.favourite_keyword.clone()))
                .app_data(Data::new(catalog.unfavourite_keyword.clone()))
                .app_data(Data::new(catalog.list_favourite_keywords.clone()))
                .app_data(Data::new(catalog.browse_catalog.clone()))
                .app_data(Data::new(catalog.record_keyword_click.clone()))
                .app_data(Data::new(catalog.suggest_keyword.clone()))
                .app_data(Data::new(catalog.keyword_preferences.clone()))
                .app_data(Data::new(catalog.search_products.clone()))
                .app_data(Data::new(catalog.recommend_stores.clone()))
                .configure(configure),
        )
        .await;

        let req = test::TestRequest::post()
            .uri("/v1/auth/request-otp")
            .set_json(serde_json::json!({ "phone": "+2348070000040" }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let challenge_id = body["challenge_id"].as_str().unwrap().to_string();
        let code = sent.lock().unwrap().last().cloned().unwrap();
        let req = test::TestRequest::post()
            .uri("/v1/auth/verify-otp")
            .set_json(serde_json::json!({
                "phone": "+2348070000040", "code": code, "challenge_id": challenge_id,
            }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let access = body["access_token"].as_str().unwrap().to_string();

        // list — only the active keyword
        let req = test::TestRequest::get()
            .uri("/v1/keywords")
            .insert_header(("Authorization", format!("Bearer {access}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["groups"].as_array().unwrap().len(), 1);
        assert_eq!(body["groups"][0]["keywords"].as_array().unwrap().len(), 1);

        // favourite the active one
        let req = test::TestRequest::post()
            .uri(&format!("/v1/keywords/{active}/favourite"))
            .insert_header(("Authorization", format!("Bearer {access}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["favourited"], true);

        // favourite again — still 200, not an error
        let req = test::TestRequest::post()
            .uri(&format!("/v1/keywords/{active}/favourite"))
            .insert_header(("Authorization", format!("Bearer {access}")))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 200);

        // list favourites — one result
        let req = test::TestRequest::get()
            .uri("/v1/keywords/favourites")
            .insert_header(("Authorization", format!("Bearer {access}")))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        assert_eq!(body["keywords"].as_array().unwrap().len(), 1);

        // favourite an unknown id — 404
        let req = test::TestRequest::post()
            .uri("/v1/keywords/00000000-0000-0000-0000-000000000000/favourite")
            .insert_header(("Authorization", format!("Bearer {access}")))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 404);

        // unfavourite
        let req = test::TestRequest::delete()
            .uri(&format!("/v1/keywords/{active}/favourite"))
            .insert_header(("Authorization", format!("Bearer {access}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["favourited"], false);

        // list favourites — empty again
        let req = test::TestRequest::get()
            .uri("/v1/keywords/favourites")
            .insert_header(("Authorization", format!("Bearer {access}")))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        assert!(body["keywords"].as_array().unwrap().is_empty());
    }

    struct StoreCategoryFavouriteTestServices {
        list_active_store_categories: Arc<ListActiveStoreCategories>,
        favourite_category: Arc<FavouriteCategory>,
        unfavourite_category: Arc<UnfavouriteCategory>,
        list_favourite_categories: Arc<ListFavouriteCategories>,
    }

    fn build_store_category_favourite_use_cases(
        pool: PgPool,
    ) -> StoreCategoryFavouriteTestServices {
        let categories: Arc<dyn StoreCategoryRepository> =
            Arc::new(PgStoreCategoryRepository::new(pool.clone()));
        let favourites: Arc<dyn CategoryFavouriteRepository> =
            Arc::new(PgCategoryFavouriteRepository::new(pool));
        StoreCategoryFavouriteTestServices {
            list_active_store_categories: Arc::new(ListActiveStoreCategories::new(
                categories.clone(),
            )),
            favourite_category: Arc::new(FavouriteCategory::new(categories, favourites.clone())),
            unfavourite_category: Arc::new(UnfavouriteCategory::new(favourites.clone())),
            list_favourite_categories: Arc::new(ListFavouriteCategories::new(favourites)),
        }
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_store_category_favourite_unfavourite_round_trips(pool: PgPool) {
        let active = StoreCategoryId::generate();
        let inactive = StoreCategoryId::generate();
        sqlx::query!(
            "INSERT INTO store_categories (id, name, is_active) VALUES ($1, 'Restaurant', true)",
            active.as_uuid(),
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query!(
            "INSERT INTO store_categories (id, name, is_active) VALUES ($1, 'Retired', false)",
            inactive.as_uuid(),
        )
        .execute(&pool)
        .await
        .unwrap();

        let sent = Arc::new(Mutex::new(Vec::new()));
        let svc = build_use_cases(pool.clone(), sent.clone());
        let categories = build_store_category_favourite_use_cases(pool);
        let app = test::init_service(
            App::new()
                .app_data(Data::new(svc.request_otp.clone()))
                .app_data(Data::new(svc.verify_otp.clone()))
                .app_data(Data::new(svc.access_verifier.clone()))
                .app_data(Data::new(categories.list_active_store_categories.clone()))
                .app_data(Data::new(categories.favourite_category.clone()))
                .app_data(Data::new(categories.unfavourite_category.clone()))
                .app_data(Data::new(categories.list_favourite_categories.clone()))
                .configure(configure),
        )
        .await;

        let req = test::TestRequest::post()
            .uri("/v1/auth/request-otp")
            .set_json(serde_json::json!({ "phone": "+2348070000041" }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let challenge_id = body["challenge_id"].as_str().unwrap().to_string();
        let code = sent.lock().unwrap().last().cloned().unwrap();
        let req = test::TestRequest::post()
            .uri("/v1/auth/verify-otp")
            .set_json(serde_json::json!({
                "phone": "+2348070000041", "code": code, "challenge_id": challenge_id,
            }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let access = body["access_token"].as_str().unwrap().to_string();

        // list — only the active category
        let req = test::TestRequest::get()
            .uri("/v1/store-categories")
            .insert_header(("Authorization", format!("Bearer {access}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["categories"].as_array().unwrap().len(), 1);

        // favourite the active one
        let req = test::TestRequest::post()
            .uri(&format!("/v1/store-categories/{active}/favourite"))
            .insert_header(("Authorization", format!("Bearer {access}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["favourited"], true);

        // favourite again — still 200, not an error
        let req = test::TestRequest::post()
            .uri(&format!("/v1/store-categories/{active}/favourite"))
            .insert_header(("Authorization", format!("Bearer {access}")))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 200);

        // list favourites — one result
        let req = test::TestRequest::get()
            .uri("/v1/store-categories/favourites")
            .insert_header(("Authorization", format!("Bearer {access}")))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        assert_eq!(body["categories"].as_array().unwrap().len(), 1);

        // favouriting the inactive category — 404
        let req = test::TestRequest::post()
            .uri(&format!("/v1/store-categories/{inactive}/favourite"))
            .insert_header(("Authorization", format!("Bearer {access}")))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 404);

        // favourite an unknown id — 404
        let req = test::TestRequest::post()
            .uri("/v1/store-categories/00000000-0000-0000-0000-000000000000/favourite")
            .insert_header(("Authorization", format!("Bearer {access}")))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 404);

        // unfavourite
        let req = test::TestRequest::delete()
            .uri(&format!("/v1/store-categories/{active}/favourite"))
            .insert_header(("Authorization", format!("Bearer {access}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["favourited"], false);

        // list favourites — empty again
        let req = test::TestRequest::get()
            .uri("/v1/store-categories/favourites")
            .insert_header(("Authorization", format!("Bearer {access}")))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        assert!(body["categories"].as_array().unwrap().is_empty());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_catalog_routes_reject_a_missing_token(pool: PgPool) {
        let catalog = crate::wiring::build_catalog(pool);
        let app = test::init_service(
            App::new()
                .app_data(Data::new(catalog.list_keywords.clone()))
                .app_data(Data::new(catalog.favourite_keyword.clone()))
                .app_data(Data::new(catalog.unfavourite_keyword.clone()))
                .app_data(Data::new(catalog.list_favourite_keywords.clone()))
                .app_data(Data::new(catalog.browse_catalog.clone()))
                .app_data(Data::new(catalog.record_keyword_click.clone()))
                .app_data(Data::new(catalog.suggest_keyword.clone()))
                .app_data(Data::new(catalog.keyword_preferences.clone()))
                .app_data(Data::new(catalog.search_products.clone()))
                .app_data(Data::new(catalog.recommend_stores.clone()))
                .configure(configure),
        )
        .await;

        assert_eq!(
            test::call_service(
                &app,
                test::TestRequest::get().uri("/v1/keywords").to_request()
            )
            .await
            .status(),
            200
        );

        for req in [
            test::TestRequest::get()
                .uri("/v1/keywords/favourites")
                .to_request(),
            test::TestRequest::get()
                .uri("/v1/keyword/00000000-0000-0000-0000-000000000000/favourite-status")
                .to_request(),
            test::TestRequest::post()
                .uri("/v1/keyword/00000000-0000-0000-0000-000000000000/favourite")
                .to_request(),
            test::TestRequest::post()
                .uri("/v1/keywords/00000000-0000-0000-0000-000000000000/favourite")
                .to_request(),
            test::TestRequest::delete()
                .uri("/v1/keywords/00000000-0000-0000-0000-000000000000/favourite")
                .to_request(),
        ] {
            assert_eq!(test::call_service(&app, req).await.status(), 401);
        }
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_media_create_confirm_get_delete_round_trips(pool: PgPool) {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let svc = build_use_cases(pool.clone(), sent.clone());
        let media = build_media_use_cases(pool);
        let app = test::init_service(
            App::new()
                .app_data(Data::new(svc.request_otp.clone()))
                .app_data(Data::new(svc.verify_otp.clone()))
                .app_data(Data::new(svc.access_verifier.clone()))
                .app_data(Data::new(media.create_media.clone()))
                .app_data(Data::new(media.confirm_media.clone()))
                .app_data(Data::new(media.get_media.clone()))
                .app_data(Data::new(media.delete_media.clone()))
                .configure(configure),
        )
        .await;

        let req = test::TestRequest::post()
            .uri("/v1/auth/request-otp")
            .set_json(serde_json::json!({ "phone": "+2348070000020" }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let challenge_id = body["challenge_id"].as_str().unwrap().to_string();
        let code = sent.lock().unwrap().last().cloned().unwrap();
        let req = test::TestRequest::post()
            .uri("/v1/auth/verify-otp")
            .set_json(serde_json::json!({
                "phone": "+2348070000020", "code": code, "challenge_id": challenge_id,
            }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let access = body["access_token"].as_str().unwrap().to_string();

        // create
        let req = test::TestRequest::post()
            .uri("/v1/media")
            .insert_header(("Authorization", format!("Bearer {access}")))
            .set_json(serde_json::json!({ "kind": "image", "content_type": "image/png" }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 201);
        let body: serde_json::Value = test::read_body_json(resp).await;
        let media_id = body["media_id"].as_str().unwrap().to_string();
        assert!(!body["upload_url"].as_str().unwrap().is_empty());

        // confirm
        let req = test::TestRequest::post()
            .uri(&format!("/v1/media/{media_id}/confirm"))
            .insert_header(("Authorization", format!("Bearer {access}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["status"], "ready");
        assert!(body["url"].as_str().is_some());

        // get
        let req = test::TestRequest::get()
            .uri(&format!("/v1/media/{media_id}"))
            .insert_header(("Authorization", format!("Bearer {access}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["kind"], "image");
        assert_eq!(body["status"], "ready");

        // delete
        let req = test::TestRequest::delete()
            .uri(&format!("/v1/media/{media_id}"))
            .insert_header(("Authorization", format!("Bearer {access}")))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["deleted"], true);

        // get after delete — 404
        let req = test::TestRequest::get()
            .uri(&format!("/v1/media/{media_id}"))
            .insert_header(("Authorization", format!("Bearer {access}")))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 404);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_media_confirm_and_get_reject_another_users_media(pool: PgPool) {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let svc = build_use_cases(pool.clone(), sent.clone());
        let media = build_media_use_cases(pool);
        let app = test::init_service(
            App::new()
                .app_data(Data::new(svc.request_otp.clone()))
                .app_data(Data::new(svc.verify_otp.clone()))
                .app_data(Data::new(svc.access_verifier.clone()))
                .app_data(Data::new(media.create_media.clone()))
                .app_data(Data::new(media.confirm_media.clone()))
                .app_data(Data::new(media.get_media.clone()))
                .configure(configure),
        )
        .await;

        let mut access = Vec::new();
        for phone in ["+2348070000021", "+2348070000022"] {
            let req = test::TestRequest::post()
                .uri("/v1/auth/request-otp")
                .set_json(serde_json::json!({ "phone": phone }))
                .to_request();
            let body: serde_json::Value =
                test::read_body_json(test::call_service(&app, req).await).await;
            let challenge_id = body["challenge_id"].as_str().unwrap().to_string();
            let code = sent.lock().unwrap().last().cloned().unwrap();
            let req = test::TestRequest::post()
                .uri("/v1/auth/verify-otp")
                .set_json(serde_json::json!({
                    "phone": phone, "code": code, "challenge_id": challenge_id,
                }))
                .to_request();
            let body: serde_json::Value =
                test::read_body_json(test::call_service(&app, req).await).await;
            access.push(body["access_token"].as_str().unwrap().to_string());
        }
        let (owner_access, attacker_access) = (&access[0], &access[1]);

        let req = test::TestRequest::post()
            .uri("/v1/media")
            .insert_header(("Authorization", format!("Bearer {owner_access}")))
            .set_json(serde_json::json!({ "kind": "image", "content_type": "image/png" }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let media_id = body["media_id"].as_str().unwrap().to_string();

        let req = test::TestRequest::get()
            .uri(&format!("/v1/media/{media_id}"))
            .insert_header(("Authorization", format!("Bearer {attacker_access}")))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 404);

        let req = test::TestRequest::post()
            .uri(&format!("/v1/media/{media_id}/confirm"))
            .insert_header(("Authorization", format!("Bearer {attacker_access}")))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 404);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_media_create_rejects_an_unsupported_image_content_type(pool: PgPool) {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let svc = build_use_cases(pool.clone(), sent.clone());
        let media = build_media_use_cases(pool);
        let app = test::init_service(
            App::new()
                .app_data(Data::new(svc.request_otp.clone()))
                .app_data(Data::new(svc.verify_otp.clone()))
                .app_data(Data::new(svc.access_verifier.clone()))
                .app_data(Data::new(media.create_media.clone()))
                .configure(configure),
        )
        .await;

        let req = test::TestRequest::post()
            .uri("/v1/auth/request-otp")
            .set_json(serde_json::json!({ "phone": "+2348070000023" }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let challenge_id = body["challenge_id"].as_str().unwrap().to_string();
        let code = sent.lock().unwrap().last().cloned().unwrap();
        let req = test::TestRequest::post()
            .uri("/v1/auth/verify-otp")
            .set_json(serde_json::json!({
                "phone": "+2348070000023", "code": code, "challenge_id": challenge_id,
            }))
            .to_request();
        let body: serde_json::Value =
            test::read_body_json(test::call_service(&app, req).await).await;
        let access = body["access_token"].as_str().unwrap().to_string();

        let req = test::TestRequest::post()
            .uri("/v1/media")
            .insert_header(("Authorization", format!("Bearer {access}")))
            .set_json(serde_json::json!({ "kind": "image", "content_type": "text/plain" }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 422);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn e2e_media_routes_reject_a_missing_token(pool: PgPool) {
        let media = build_media_use_cases(pool);
        let app = test::init_service(
            App::new()
                .app_data(Data::new(media.create_media.clone()))
                .app_data(Data::new(media.confirm_media.clone()))
                .app_data(Data::new(media.get_media.clone()))
                .app_data(Data::new(media.delete_media.clone()))
                .configure(configure),
        )
        .await;

        for req in [
            test::TestRequest::post().uri("/v1/media").to_request(),
            test::TestRequest::post()
                .uri("/v1/media/00000000-0000-0000-0000-000000000000/confirm")
                .to_request(),
            test::TestRequest::get()
                .uri("/v1/media/00000000-0000-0000-0000-000000000000")
                .to_request(),
            test::TestRequest::delete()
                .uri("/v1/media/00000000-0000-0000-0000-000000000000")
                .to_request(),
        ] {
            assert_eq!(test::call_service(&app, req).await.status(), 401);
        }
    }

    // ── Phase 13 two-replica realtime test (spec §3.6) ──────────────────

    /// Boots two independently-connecting `RedisRealtimeAdapter`s — one
    /// backing a real, ephemeral-port `HttpServer` serving `/v1/ws`
    /// ("replica A"), one standing in for "replica B"'s own `Arc<dyn
    /// RealtimePublisher>` (the same object any of B's wired use cases
    /// would call). A real WS client connects to A; the event is published
    /// through B. Delivery therefore proves the full cross-replica path —
    /// B's `PUBLISH` → Redis → A's `RedisRealtimeAdapter::recv` fanout loop
    /// → A's local `Registry` → A's actix-ws session — with no in-process
    /// shortcut anywhere in that chain. No Postgres needed: the access
    /// token is signed directly against an in-memory `User`, since the WS
    /// route's `AccessTokenVerifier::verify` only checks the JWT signature,
    /// never looks the user up.
    #[actix_web::test]
    async fn two_replicas_deliver_a_realtime_event_across_pods() {
        let redis_url =
            std::env::var("REDIS_URL").unwrap_or_else(|_| "redis://localhost:6379".to_string());

        let secret = SecretString::new("a-sufficiently-long-jwt-secret-1234");
        let clock = Arc::new(SystemClock);
        let issuer = Hs256TokenIssuer::new(&secret, Duration::minutes(15), clock.clone());
        let user = User::register(
            kudicall_common::UserId::generate(),
            PhoneNumber::parse("+2348070001234").unwrap(),
            clock.now(),
        );
        let access = issuer.issue_access(&user).expect("signing succeeds").token;
        let access_verifier: Arc<dyn AccessTokenVerifier> =
            Arc::new(Hs256TokenVerifier::new(&secret));

        // Replica A: real Redis connection, real local registry, real
        // ephemeral-port HTTP server.
        let adapter_a = Arc::new(
            RedisRealtimeAdapter::connect(&redis_url)
                .await
                .expect("REDIS_URL must be reachable — see `make redis-up`"),
        );
        let registry_a = Arc::new(kudicall_api::ws::Registry::default());
        let subscriber_a: Arc<dyn RealtimeSubscriber> = adapter_a;
        kudicall_api::ws::spawn_fanout_listener(subscriber_a, registry_a.clone());

        let verifier_for_a = access_verifier.clone();
        let bound = HttpServer::new(move || {
            App::new()
                .app_data(Data::new(verifier_for_a.clone()))
                .app_data(Data::from(registry_a.clone()))
                .route("/v1/ws", web::get().to(kudicall_api::ws::ws_route))
        })
        .bind("127.0.0.1:0")
        .expect("bind an ephemeral port for replica A");
        let addr = bound.addrs()[0];
        actix_web::rt::spawn(bound.run());

        // Replica B: its own independently-connecting adapter, used only as
        // the publisher any of B's use cases would be wired to.
        let adapter_b = Arc::new(
            RedisRealtimeAdapter::connect(&redis_url)
                .await
                .expect("REDIS_URL must be reachable"),
        );
        let publisher_b: Arc<dyn RealtimePublisher> = adapter_b;

        let (_response, mut connection) = awc::Client::new()
            .ws(format!("ws://{addr}/v1/ws?token={access}"))
            .connect()
            .await
            .expect("replica A's WS handshake succeeds");

        // The subscribe side's own `PSUBSCRIBE` needs a moment to register
        // with the Redis server before a concurrent publish is guaranteed
        // to reach it — same reasoning as the adapter's own pub/sub tests.
        actix_web::rt::time::sleep(std::time::Duration::from_millis(200)).await;

        let cart_id = kudicall_common::CartId::generate();
        publisher_b
            .publish(user.id, RealtimeEvent::CartUpdated { cart_id })
            .await
            .expect("publish through replica B succeeds");

        // The connection's own 30s heartbeat fires its first ping
        // immediately (`tokio::time::interval`'s well-known "first tick is
        // instant" behavior), so the very next frame is not guaranteed to
        // be the event — skip anything that is not the text frame we're
        // waiting for, bounded by one overall timeout.
        let bytes = actix_web::rt::time::timeout(std::time::Duration::from_secs(5), async {
            loop {
                let frame = futures_util::StreamExt::next(&mut connection)
                    .await
                    .expect("the connection is still open")
                    .expect("a valid WS frame");
                if let awc::ws::Frame::Text(bytes) = frame {
                    return bytes;
                }
            }
        })
        .await
        .expect("the text frame arrives within the timeout");

        let payload: serde_json::Value = serde_json::from_slice(&bytes).expect("valid JSON");
        assert_eq!(payload["type"], "CartUpdated");
        assert_eq!(payload["cart_id"], cart_id.to_string());
    }

    /// A real WebSocket client against a real `ws_route` on an ephemeral port,
    /// with the in-memory presence fakes behind it. Proves the session loop
    /// itself: a connection registers presence, a heartbeat is acknowledged, a
    /// lookup is answered for the socket's own user, and closing the socket
    /// takes the user offline.
    #[actix_web::test]
    async fn websocket_presence_lifecycle_is_wired_through_the_session_loop() {
        use kudicall_app::presence::check_online_status::CheckOnlineStatus;
        use kudicall_app::presence::publish_presence::PublishPresence;
        use kudicall_app::presence::record_activity::RecordActivity as RecordPresence;
        use kudicall_app::presence::testing::{
            new_store, FakeLastSeenRepository, FakePresenceRelations, FakePresenceTracker,
            FakePresenceWatchers,
        };
        use kudicall_app::presence::view::PresenceView;

        let secret = SecretString::new("a-sufficiently-long-jwt-secret-1234");
        let clock = Arc::new(SystemClock);
        let issuer = Hs256TokenIssuer::new(&secret, Duration::minutes(15), clock.clone());
        let token = |phone: &str| {
            let user = User::register(
                kudicall_common::UserId::generate(),
                PhoneNumber::parse(phone).unwrap(),
                clock.now(),
            );
            let access = issuer.issue_access(&user).expect("signing succeeds").token;
            (user.id, access)
        };
        let (viewer, viewer_token) = token("+2348070002001");
        let (target, target_token) = token("+2348070002002");
        let verifier: Arc<dyn AccessTokenVerifier> = Arc::new(Hs256TokenVerifier::new(&secret));

        let store = new_store();
        let tracker = Arc::new(FakePresenceTracker {
            store: store.clone(),
        });
        let last_seen = Arc::new(FakeLastSeenRepository {
            store: store.clone(),
        });
        let watchers = Arc::new(FakePresenceWatchers {
            store: store.clone(),
        });
        let view = Arc::new(PresenceView::new(
            Arc::new(FakePresenceRelations {
                store: store.clone(),
            }),
            tracker.clone(),
            last_seen.clone(),
            clock.clone(),
        ));
        // The real Redis adapter and fanout listener, so a pushed change reaches
        // the viewer's socket through the same path production uses.
        let redis_url =
            std::env::var("REDIS_URL").unwrap_or_else(|_| "redis://localhost:6379".to_string());
        let adapter = Arc::new(
            RedisRealtimeAdapter::connect(&redis_url)
                .await
                .expect("REDIS_URL must be reachable — see `make redis-up`"),
        );
        let registry = Arc::new(kudicall_api::ws::Registry::default());
        let subscriber: Arc<dyn RealtimeSubscriber> = adapter.clone();
        kudicall_api::ws::spawn_fanout_listener(subscriber, registry.clone());
        let publish = Arc::new(PublishPresence::new(
            view.clone(),
            watchers.clone(),
            adapter,
        ));
        let record = Arc::new(RecordPresence::new(
            tracker,
            last_seen,
            publish.clone(),
            clock.clone(),
        ));
        let check = Arc::new(CheckOnlineStatus::new(view, watchers));

        let bound = HttpServer::new(move || {
            App::new()
                .app_data(Data::new(verifier.clone()))
                .app_data(Data::from(registry.clone()))
                .app_data(Data::new(record.clone()))
                .app_data(Data::new(check.clone()))
                .route("/v1/ws", web::get().to(kudicall_api::ws::ws_route))
        })
        .bind("127.0.0.1:0")
        .expect("bind an ephemeral port");
        let addr = bound.addrs()[0];
        actix_web::rt::spawn(bound.run());
        // The subscribe side's PSUBSCRIBE needs a moment to register before a
        // publish is guaranteed to reach it.
        actix_web::rt::time::sleep(std::time::Duration::from_millis(200)).await;

        async fn next_json<S>(connection: &mut S) -> serde_json::Value
        where
            S: futures_util::Stream<Item = Result<awc::ws::Frame, awc::error::WsProtocolError>>
                + Unpin,
        {
            actix_web::rt::time::timeout(std::time::Duration::from_secs(5), async {
                loop {
                    let frame = futures_util::StreamExt::next(connection)
                        .await
                        .expect("the connection is still open")
                        .expect("a valid WS frame");
                    if let awc::ws::Frame::Text(bytes) = frame {
                        return serde_json::from_slice(&bytes).expect("valid JSON");
                    }
                }
            })
            .await
            .expect("a text frame arrives within the timeout")
        }

        async fn eventually(mut condition: impl FnMut() -> bool) {
            for _ in 0..100 {
                if condition() {
                    return;
                }
                actix_web::rt::time::sleep(std::time::Duration::from_millis(50)).await;
            }
            panic!("the condition was not met within 5 seconds");
        }

        // the target connects: presence registers it
        let (_, mut target_ws) = awc::Client::new()
            .ws(format!("ws://{addr}/v1/ws?token={target_token}"))
            .connect()
            .await
            .expect("the target's handshake succeeds");
        eventually(|| {
            store
                .lock()
                .unwrap()
                .sessions
                .keys()
                .any(|(user, _)| *user == target)
        })
        .await;

        // the viewer connects; a heartbeat is acknowledged
        let (_, mut viewer_ws) = awc::Client::new()
            .ws(format!("ws://{addr}/v1/ws?token={viewer_token}"))
            .connect()
            .await
            .expect("the viewer's handshake succeeds");
        futures_util::SinkExt::send(
            &mut viewer_ws,
            awc::ws::Message::Text(r#"{"type":"heartbeat"}"#.into()),
        )
        .await
        .unwrap();
        assert_eq!(
            next_json(&mut viewer_ws).await,
            serde_json::json!({"type": "HeartbeatAck"})
        );

        // no shared conversation yet: refused, with no detail about the target
        let lookup = format!(r#"{{"check_online_status":{{"user_id":"{target}"}}}}"#);
        futures_util::SinkExt::send(
            &mut viewer_ws,
            awc::ws::Message::Text(lookup.clone().into()),
        )
        .await
        .unwrap();
        let refused = next_json(&mut viewer_ws).await;
        assert_eq!(refused["code"], "presence.not_permitted");

        // once they share a conversation, the target is reported online
        store.lock().unwrap().share_conversation(viewer, target);
        futures_util::SinkExt::send(
            &mut viewer_ws,
            awc::ws::Message::Text(lookup.clone().into()),
        )
        .await
        .unwrap();
        let online = next_json(&mut viewer_ws).await;
        assert_eq!(online["type"], "UserOnlineStatus");
        assert_eq!(online["data"]["is_online"], true);
        assert_eq!(online["data"]["visibility"], "visible");

        // closing the target's last socket takes them offline: the viewer, who
        // looked them up, is pushed the change without asking again
        futures_util::SinkExt::send(&mut target_ws, awc::ws::Message::Close(None))
            .await
            .unwrap();
        drop(target_ws);
        let pushed_offline = next_json(&mut viewer_ws).await;
        assert_eq!(pushed_offline["type"], "UserOnlineStatus");
        assert_eq!(pushed_offline["data"]["user_id"], target.to_string());
        assert_eq!(pushed_offline["data"]["is_online"], false);
        assert_eq!(pushed_offline["data"]["visibility"], "visible");
        assert!(pushed_offline["data"]["last_seen_at"].is_string());
        eventually(|| {
            !store
                .lock()
                .unwrap()
                .sessions
                .keys()
                .any(|(user, _)| *user == target)
        })
        .await;

        // a fresh lookup agrees with the push
        futures_util::SinkExt::send(&mut viewer_ws, awc::ws::Message::Text(lookup.into()))
            .await
            .unwrap();
        let offline = next_json(&mut viewer_ws).await;
        assert_eq!(offline["data"]["is_online"], false);
        assert!(offline["data"]["last_seen_at"].is_string());

        // the target coming back is pushed as online
        let (_, _target_again) = awc::Client::new()
            .ws(format!("ws://{addr}/v1/ws?token={target_token}"))
            .connect()
            .await
            .expect("the target reconnects");
        let pushed_online = next_json(&mut viewer_ws).await;
        assert_eq!(pushed_online["data"]["is_online"], true);

        // the target turns sharing off: the viewer's cached activity is cleared
        // at once, with explicit nulls and no hint why
        store.lock().unwrap().sharing_off.insert(target);
        kudicall_domain::presence::PresenceChangeNotifier::visibility_changed(&*publish, target)
            .await
            .unwrap();
        let revoked = next_json(&mut viewer_ws).await;
        assert_eq!(revoked["type"], "UserOnlineStatus");
        assert_eq!(revoked["data"]["user_id"], target.to_string());
        assert_eq!(revoked["data"]["visibility"], "hidden");
        let data = revoked["data"].as_object().unwrap();
        assert!(data["is_online"].is_null() && data["last_seen_at"].is_null());
    }

    include!("http/g4_tests.rs");
}

#[cfg(test)]
#[path = "http_pstn_tests.rs"]
mod pstn_tests;

#[cfg(test)]
#[path = "http_pin_tests.rs"]
mod pin_tests;

#[cfg(test)]
#[path = "http_quote_tests.rs"]
mod quote_tests;

#[cfg(test)]
#[path = "http_vendor_cart_tests.rs"]
mod vendor_cart_tests;

#[cfg(test)]
#[path = "http_stellar_tests.rs"]
mod stellar_tests;
