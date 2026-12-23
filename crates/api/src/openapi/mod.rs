//! The user-facing OpenAPI document. Every user endpoint is listed here
//! explicitly; the admin surface is a separate document.

pub mod admin;
pub mod tags;

pub use admin::AdminApiDoc;

use crate::error::{ApiError, ErrorCode, FieldError};
use crate::health::{HealthResponse, ReadinessResponse};
use utoipa::openapi::security::{HttpAuthScheme, HttpBuilder, SecurityScheme};
use utoipa::{Modify, OpenApi};

/// Adds the `bearer_auth` security scheme so authenticated routes can reference
/// it. No route requires it yet; the identity slice will.
pub struct BearerAuthAddon;

impl Modify for BearerAuthAddon {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        if let Some(components) = openapi.components.as_mut() {
            components.add_security_scheme(
                "bearer_auth",
                SecurityScheme::Http(
                    HttpBuilder::new()
                        .scheme(HttpAuthScheme::Bearer)
                        .bearer_format("JWT")
                        .build(),
                ),
            );
        }
    }
}

/// The public API document served to the mobile app and integrators.
#[derive(OpenApi)]
#[openapi(
    info(
        title = "KudiCall User API",
        version = "1.0.0",
        description = "Public API for the KudiCall mobile application."
    ),
    paths(
        crate::user::calls::handlers::pstn_fallback::trigger_pstn_fallback_handler,
        crate::health::live_handler,
        crate::health::ready_handler,
        crate::user::auth::handlers::request_otp_handler,
        crate::user::auth::handlers::verify_otp_handler,
        crate::user::auth::handlers::refresh_handler,
        crate::user::auth::handlers::logout_handler,
        crate::user::auth::handlers::logout_all_handler,
        crate::user::auth::handlers::me_handler,
        crate::user::profile::handlers::profile_handler,
        crate::user::profile::handlers::update_profile_handler,
        crate::user::favourites::handlers::list_favourites_handler,
        crate::user::favourites::handlers::add_favourite_handler,
        crate::user::favourites::handlers::remove_favourite_handler,
        crate::user::privacy::handlers::block_user_handler,
        crate::user::privacy::handlers::unblock_user_handler,
        crate::user::privacy::handlers::list_blocks_handler,
        crate::user::privacy::handlers::get_privacy_handler,
        crate::user::privacy::handlers::update_privacy_handler,
        crate::user::pin::handlers::set_pin_handler,
        crate::user::pin::handlers::verify_pin_handler,
        crate::user::pin::handlers::request_pin_reset_handler,
        crate::user::pin::handlers::verify_pin_reset_handler,
        crate::user::pin::handlers::reset_pin_handler,
        crate::user::contacts::handlers::sync_contacts_handler,
        crate::user::contacts::handlers::check_contact_handler,
        crate::user::contacts::handlers::get_contact_settings_handler,
        crate::user::contacts::handlers::update_contact_settings_handler,
        crate::user::contact_groups::handlers::create_group_handler,
        crate::user::contact_groups::handlers::list_groups_handler,
        crate::user::contact_groups::handlers::get_group_handler,
        crate::user::contact_groups::handlers::add_group_member_handler,
        crate::user::notification::handlers::register_device_token_handler,
        crate::user::notification::handlers::list_device_tokens_handler,
        crate::user::notification::handlers::unregister_device_token_handler,
        crate::user::notification::handlers::unregister_device_by_identifier_handler,
        crate::user::notification::handlers::get_preferences_handler,
        crate::user::notification::handlers::update_preferences_handler,
        crate::user::notification::handlers::list_notifications_handler,
        crate::user::notification::handlers::mark_notification_read_handler,
        crate::user::commerce::handlers::create_store_handler,
        crate::user::commerce::handlers::list_my_clone_stores_handler,
        crate::user::commerce::handlers::list_my_master_stores_handler,
        crate::user::commerce::handlers::clone_store_handler,
        crate::user::commerce::handlers::get_store_hierarchy_handler,
        crate::user::commerce::handlers::get_store_handler,
        crate::user::commerce::handlers::update_store_hours_handler,
        crate::user::store_category::handlers::list_active_store_categories_handler,
        crate::user::store_category::handlers::list_categories_for_store_handler,
        crate::user::store_category::handlers::list_stores_for_category_handler,
        crate::user::store_category::handlers::assign_store_category_handler,
        crate::user::store_category::handlers::remove_store_category_handler,
        crate::user::store_category::handlers::favourite_category_handler,
        crate::user::store_category::handlers::unfavourite_category_handler,
        crate::user::store_category::handlers::list_favourite_categories_handler,
        crate::user::kyc::handlers::verify_bvn_handler,
        crate::user::kyc::handlers::check_kyc_status_handler,
        crate::user::commerce::handlers::add_team_member_handler,
        crate::user::commerce::handlers::remove_team_member_handler,
        crate::user::commerce::handlers::list_store_products_handler,
        crate::user::commerce::handlers::create_product_handler,
        crate::user::commerce::handlers::update_product_handler,
        crate::user::commerce::handlers::deactivate_product_handler,
        crate::user::commerce::handlers::list_store_services_handler,
        crate::user::commerce::handlers::create_service_handler,
        crate::user::commerce::quote_handlers::submit_quote_handler,
        crate::user::commerce::quote_handlers::list_my_quotes_handler,
        crate::user::commerce::handlers::get_service_handler,
        crate::user::commerce::handlers::update_service_handler,
        crate::user::commerce::handlers::delete_service_handler,
        crate::user::commerce::handlers::remove_service_images_handler,
        crate::user::commerce::handlers::search_services_by_category_handler,
        crate::user::commerce::handlers::list_service_categories_handler,
        crate::user::commerce::handlers::rate_store_handler,
        crate::user::commerce::handlers::list_store_reviews_handler,
        crate::user::commerce::handlers::get_my_store_review_handler,
        crate::user::commerce::handlers::delete_review_handler,
        crate::user::commerce::handlers::create_product_group_handler,
        crate::user::commerce::handlers::list_store_groups_handler,
        crate::user::commerce::handlers::update_product_group_handler,
        crate::user::commerce::handlers::delete_product_group_handler,
        crate::user::commerce::handlers::list_group_members_handler,
        crate::user::commerce::handlers::add_product_to_group_handler,
        crate::user::commerce::handlers::remove_product_from_group_handler,
        crate::user::commerce::handlers::add_product_image_handler,
        crate::user::commerce::handlers::remove_product_image_handler,
        crate::user::commerce::handlers::list_product_images_handler,
        crate::user::commerce::handlers::attach_product_complimentary_group_handler,
        crate::user::commerce::handlers::detach_product_complimentary_group_handler,
        crate::user::commerce::handlers::list_product_complimentary_groups_handler,
        crate::user::commerce::handlers::attach_product_extras_group_handler,
        crate::user::commerce::handlers::detach_product_extras_group_handler,
        crate::user::commerce::handlers::list_product_extras_groups_handler,
        crate::user::commerce::handlers::attach_service_complimentary_group_handler,
        crate::user::commerce::handlers::detach_service_complimentary_group_handler,
        crate::user::commerce::handlers::list_service_complimentary_groups_handler,
        crate::user::commerce::handlers::attach_service_extras_group_handler,
        crate::user::commerce::handlers::detach_service_extras_group_handler,
        crate::user::commerce::handlers::list_service_extras_groups_handler,
        crate::user::commerce::handlers::toggle_product_like_handler,
        crate::user::commerce::handlers::like_product_handler,
        crate::user::commerce::handlers::unlike_product_handler,
        crate::user::commerce::handlers::list_liked_products_handler,
        crate::user::commerce::handlers::list_product_likers_handler,
        crate::user::commerce::handlers::get_product_like_stats_handler,
        crate::user::commerce::handlers::get_products_like_status_handler,
        crate::user::commerce::handlers::create_service_package_handler,
        crate::user::commerce::handlers::list_service_packages_handler,
        crate::user::commerce::handlers::update_service_package_handler,
        crate::user::commerce::handlers::delete_service_package_handler,
        crate::user::commerce::handlers::get_store_items_handler,
        crate::user::commerce::handlers::get_cart_handler,
        crate::user::commerce::vendor_cart::get_vendor_cart_handler,
        crate::user::commerce::vendor_cart::clear_cart_handler,
        crate::user::commerce::quote_dismissal::dismiss_quote_handler,
        crate::user::commerce::handlers::add_to_cart_handler,
        crate::user::commerce::handlers::set_cart_item_quantity_handler,
        crate::user::commerce::handlers::remove_from_cart_handler,
        crate::user::commerce::handlers::checkout_handler,
        crate::user::commerce::handlers::get_order_handler,
        crate::user::commerce::handlers::list_my_orders_handler,
        crate::user::commerce::handlers::list_store_orders_handler,
        crate::user::commerce::handlers::confirm_delivery_handler,
        crate::user::commerce::handlers::cancel_order_handler,
        crate::user::geo::handlers::create_address_handler,
        crate::user::geo::handlers::list_addresses_handler,
        crate::user::geo::handlers::update_address_handler,
        crate::user::geo::handlers::delete_address_handler,
        crate::user::geo::handlers::set_default_address_handler,
        crate::user::geo::reference::region_reference_handler,
        crate::user::user_category::handlers::create_user_category_handler,
        crate::user::user_category::handlers::list_user_categories_handler,
        crate::user::user_category::handlers::list_assignable_categories_handler,
        crate::user::user_category::handlers::get_user_category_handler,
        crate::user::user_category::handlers::update_user_category_handler,
        crate::user::user_category::handlers::delete_user_category_handler,
        crate::user::messaging::handlers::create_conversation_handler,
        crate::user::messaging::handlers::list_conversations_handler,
        crate::user::messaging::handlers::list_groups_handler,
        crate::user::messaging::handlers::get_conversation_livekit_token_handler,
        crate::user::messaging::handlers::list_broadcast_recipients_handler,
        crate::user::messaging::handlers::send_broadcast_handler,
        crate::user::messaging::handlers::get_conversation_handler,
        crate::user::messaging::handlers::add_participant_handler,
        crate::user::messaging::handlers::send_message_handler,
        crate::user::messaging::product_cards::share_product_handler,
        crate::user::messaging::product_cards::share_cart_product_handler,
        crate::user::messaging::product_cards::sync_cart_product_handler,
        crate::user::calls::calculator::share_calculator_handler,
        crate::user::messaging::handlers::request_money_handler,
        crate::user::messaging::handlers::transfer_money_handler,
        crate::user::messaging::handlers::list_messages_handler,
        crate::user::messaging::handlers::send_audio_message_handler,
        crate::user::messaging::handlers::send_file_message_handler,
        crate::user::messaging::handlers::send_image_message_handler,
        crate::user::messaging::handlers::reply_message_handler,
        crate::user::messaging::handlers::forward_message_handler,
        crate::user::messaging::handlers::mark_read_handler,
        crate::user::messaging::handlers::publish_typing_handler,
        crate::user::messaging::handlers::add_reaction_handler,
        crate::user::messaging::handlers::remove_reaction_handler,
        crate::user::messaging::handlers::list_reactions_handler,
        crate::user::messaging::handlers::edit_message_handler,
        crate::user::messaging::handlers::delete_message_handler,
        crate::user::messaging::handlers::assign_conversation_handler,
        crate::user::messaging::handlers::transfer_conversation_handler,
        crate::user::messaging::handlers::unassign_conversation_handler,
        crate::user::messaging::handlers::resolve_conversation_handler,
        crate::user::messaging::handlers::get_unassigned_chats_handler,
        crate::user::messaging::handlers::get_my_assigned_chats_handler,
        crate::user::messaging::handlers::get_team_workload_handler,
        crate::user::messaging::handlers::update_chat_availability_handler,
        crate::user::messaging::handlers::start_location_sharing_handler,
        crate::user::messaging::handlers::stop_location_sharing_handler,
        crate::user::messaging::handlers::pause_location_sharing_handler,
        crate::user::messaging::handlers::resume_location_sharing_handler,
        crate::user::messaging::handlers::get_active_location_sessions_handler,
        crate::user::messaging::handlers::send_location_update_handler,
        crate::user::messaging::handlers::get_location_history_handler,
        crate::user::messaging::handlers::send_instant_product_offer_handler,
        crate::user::messaging::handlers::get_instant_product_offer_handler,
        crate::user::messaging::handlers::respond_to_instant_product_offer_handler,
        crate::user::messaging::handlers::convert_instant_product_offer_handler,
        crate::user::messaging::handlers::mark_instant_product_offer_converted_handler,
        crate::user::messaging::handlers::send_instant_service_offer_handler,
        crate::user::messaging::handlers::get_instant_service_offer_handler,
        crate::user::messaging::handlers::respond_to_instant_service_offer_handler,
        crate::user::messaging::handlers::start_chat_request_handler,
        crate::user::messaging::handlers::list_my_chat_requests_handler,
        crate::user::messaging::handlers::list_incoming_chat_requests_handler,
        crate::user::messaging::handlers::list_store_chat_requests_handler,
        crate::user::messaging::handlers::accept_chat_request_handler,
        crate::user::messaging::handlers::decline_chat_request_handler,
        crate::user::messaging::handlers::get_chat_request_messages_handler,
        crate::user::messaging::handlers::add_chat_request_message_handler,
        crate::user::calls::handlers::lifecycle::initiate_call_handler,
        crate::user::calls::handlers::lifecycle::accept_call_handler,
        crate::user::calls::handlers::lifecycle::decline_call_handler,
        crate::user::calls::handlers::lifecycle::end_call_handler,
        crate::user::calls::handlers::lifecycle::mark_reviewing_handler,
        crate::user::calls::handlers::lifecycle::update_questionnaire_handler,
        crate::user::calls::handlers::lifecycle::get_call_history_handler,
        crate::user::calls::handlers::lifecycle::get_call_session_handler,
        crate::user::calls::handlers::participants::join_call_handler,
        crate::user::calls::handlers::participants::leave_call_handler,
        crate::user::calls::handlers::participants::list_call_participants_handler,
        crate::user::calls::handlers::instant_product::send_call_instant_product_handler,
        crate::user::calls::handlers::instant_product::get_instant_product_handler,
        crate::user::calls::handlers::instant_product::respond_to_instant_product_handler,
        crate::user::calls::handlers::routing::preview_batch_candidates_handler,
        crate::user::calls::handlers::routing::get_batch_state_handler,
        crate::user::calls::handlers::routing::start_batch_dispatch_handler,
        crate::user::calls::handlers::routing::accept_dispatch_attempt_handler,
        crate::user::calls::handlers::routing::decline_dispatch_attempt_handler,
        crate::user::calls::handlers::routing::mark_dispatch_attempt_reviewing_handler,
        crate::user::calls::handlers::queue::cancel_queued_call_handler,
        crate::user::calls::handlers::queue::get_queue_position_handler,
        crate::user::wallet::handlers::transfer_handler,
        crate::user::wallet::handlers::fund_handler,
        crate::user::wallet::handlers::balance_handler,
        crate::user::wallet::handlers::withdraw_handler,
        crate::user::wallet::handlers::fund_stellar_handler,
        crate::user::wallet::handlers::withdraw_stellar_handler,
        crate::webhook::monnify::monnify_webhook_handler,
        crate::webhook::paystack::paystack_webhook_handler,
        crate::user::catalog::discovery_handlers::browse_keywords_handler,
        crate::webhook::livekit::livekit_webhook_handler,
        crate::user::catalog::handlers::list_keywords_handler,
        crate::user::catalog::handlers::favourite_keyword_handler,
        crate::user::catalog::handlers::unfavourite_keyword_handler,
        crate::user::catalog::handlers::list_favourite_keywords_handler,
        crate::user::catalog::discovery_handlers::toggle_keyword_favourite_handler,
        crate::user::catalog::discovery_handlers::keyword_favourite_status_handler,
        crate::user::catalog::discovery_handlers::suggest_keyword_handler,
        crate::user::catalog::discovery_handlers::keyword_detail_handler,
        crate::user::catalog::discovery_handlers::keyword_products_handler,
        crate::user::catalog::discovery_handlers::keyword_services_handler,
        crate::user::catalog::discovery_handlers::keyword_reviews_handler,
        crate::user::catalog::discovery_handlers::track_keyword_click_handler,
        crate::user::catalog::discovery_handlers::search_keyword_stores_handler,
        crate::user::catalog::discovery_handlers::search_keyword_products_handler,
        crate::user::catalog::discovery_handlers::popular_keywords_handler,
        crate::user::catalog::discovery_handlers::user_favourite_keywords_handler,
        crate::user::catalog::discovery_handlers::user_favourite_categories_handler,
        crate::user::catalog::discovery_handlers::search_products_handler,
        crate::user::catalog::discovery_handlers::search_products_by_image_handler,
        crate::user::catalog::discovery_handlers::enhanced_product_search_handler,
        crate::user::catalog::discovery_handlers::label_recommendations_handler,
        crate::user::catalog::discovery_handlers::nearby_recommendations_handler,
        crate::user::catalog::discovery_handlers::under_price_recommendations_handler,
        crate::user::catalog::discovery_handlers::new_arrival_recommendations_handler,
        crate::user::catalog::discovery_handlers::trending_recommendations_handler,
        crate::user::catalog::discovery_handlers::flash_sale_recommendations_handler,
        crate::user::catalog::discovery_handlers::fast_selling_recommendations_handler,
        crate::user::catalog::discovery_handlers::spotlight_recommendations_handler,
        crate::user::catalog::discovery_handlers::personalized_recommendations_handler,
        crate::user::catalog::discovery_handlers::buy_again_recommendations_handler,
        crate::user::media::handlers::create_media_handler,
        crate::user::media::handlers::confirm_media_handler,
        crate::user::media::handlers::get_media_handler,
        crate::user::media::handlers::delete_media_handler,
        crate::ws::session::ws_route,
    ),
    components(schemas(
        HealthResponse,
        ReadinessResponse,
        ApiError,
        crate::ws::message::WsClientMessage,
        crate::ws::message::WsOutgoingMessage,
        crate::ws::message::WsQuestionnaire,
        ErrorCode,
        FieldError,
        crate::user::auth::dto::RequestOtpRequest,
        crate::user::auth::dto::RequestOtpResponse,
        crate::user::auth::dto::VerifyOtpRequest,
        crate::user::auth::dto::VerifyOtpResponse,
        crate::user::auth::dto::UserDto,
        crate::user::auth::dto::RefreshRequest,
        crate::user::auth::dto::TokenPairResponse,
        crate::user::auth::dto::LogoutRequest,
        crate::user::auth::dto::LogoutResponse,
        crate::user::auth::dto::MeResponse,
        crate::user::profile::dto::ProfileResponse,
        crate::user::profile::dto::UpdateProfileRequest,
        crate::user::favourites::dto::FavouritesListResponse,
        crate::user::favourites::dto::FavouritesData,
        crate::user::favourites::dto::FavouriteResponse,
        crate::user::favourites::dto::FavouriteSubjectResponse,
        crate::user::favourites::dto::PageInfo,
        crate::user::favourites::dto::FavouriteAddedResponse,
        crate::user::favourites::dto::FavouriteRemovedResponse,
        crate::user::privacy::dto::BlockResponse,
        crate::user::privacy::dto::BlockEntry,
        crate::user::privacy::dto::BlockListResponse,
        crate::user::privacy::dto::PrivacySettingsResponse,
        crate::user::privacy::dto::UpdatePrivacySettingsRequest,
        crate::user::pin::dto::SetPinRequest,
        crate::user::pin::dto::VerifyPinRequest,
        crate::user::pin::dto::RequestPinResetResponse,
        crate::user::pin::dto::VerifyPinResetRequest,
        crate::user::pin::dto::ResetPinRequest,
        crate::user::pin::dto::PinOkResponse,
        crate::user::contacts::dto::ContactInput,
        crate::user::contacts::dto::SyncContactsRequest,
        crate::user::contacts::dto::MatchedContactResponse,
        crate::user::contacts::dto::SyncContactsResponse,
        crate::user::contacts::dto::CheckContactRequest,
        crate::user::contacts::dto::CheckContactResponse,
        crate::user::contacts::dto::ContactSettingsResponse,
        crate::user::contacts::dto::UpdateContactSettingsRequest,
        crate::user::contact_groups::dto::CreateGroupRequest,
        crate::user::contact_groups::dto::GroupResponse,
        crate::user::contact_groups::dto::ListGroupsResponse,
        crate::user::contact_groups::dto::GroupMemberResponse,
        crate::user::contact_groups::dto::GroupWithMembersResponse,
        crate::user::contact_groups::dto::AddGroupMemberRequest,
        crate::user::contact_groups::dto::AddGroupMemberResponse,
        crate::user::notification::dto::RegisterDeviceTokenRequest,
        crate::user::notification::dto::DeviceTokenResponse,
        crate::user::notification::dto::ListDeviceTokensResponse,
        crate::user::notification::dto::UnregisterDeviceTokenResponse,
        crate::user::notification::dto::NotificationPreferencesResponse,
        crate::user::notification::dto::UpdateNotificationPreferencesRequest,
        crate::user::notification::dto::NotificationResponse,
        crate::user::notification::dto::ListNotificationsResponse,
        crate::user::commerce::dto::DayHoursRequest,
        crate::user::commerce::dto::DayHoursResponse,
        crate::user::commerce::dto::CreateStoreRequest,
        crate::user::commerce::dto::StoreResponse,
        crate::user::store_category::dto::StoreCategoryResponse,
        crate::user::store_category::dto::StoreCategoryListResponse,
        crate::user::store_category::dto::StoreCategoryStoresResponse,
        crate::user::store_category::dto::StoreCategoryAssignmentAck,
        crate::user::commerce::dto::CloneStoreRequest,
        crate::user::commerce::dto::CloneStoreResponse,
        crate::user::commerce::dto::StoreHierarchyResponse,
        crate::user::kyc::dto::VerifyBvnRequest,
        crate::user::kyc::dto::VerifyBvnResponse,
        crate::user::kyc::dto::KycStatusResponse,
        crate::user::commerce::dto::UpdateStoreHoursRequest,
        crate::user::commerce::dto::AddTeamMemberRequest,
        crate::user::commerce::dto::TeamMemberResponse,
        crate::user::commerce::dto::RemoveTeamMemberResponse,
        crate::user::commerce::dto::CreateProductRequest,
        crate::user::commerce::dto::ProductResponse,
        crate::user::commerce::dto::UpdateProductRequest,
        crate::user::commerce::dto::ProductListResponse,
        crate::user::commerce::dto::CreateServiceRequest,
        crate::user::commerce::quote_dto::SubmitQuoteRequest,
        crate::user::commerce::quote_dto::ServiceQuoteResponse,
        crate::user::commerce::quote_dto::ServiceQuoteListResponse,
        crate::user::commerce::dto::UpdateServiceRequest,
        crate::user::commerce::dto::RemoveServiceImagesRequest,
        crate::user::commerce::dto::ServiceImageResponse,
        crate::user::commerce::dto::ServiceResponse,
        crate::user::commerce::dto::ServiceListResponse,
        crate::user::commerce::dto::ServiceCategoryResponse,
        crate::user::commerce::dto::ServiceCategoryListResponse,
        crate::user::commerce::dto::RateStoreRequest,
        crate::user::commerce::dto::StoreReviewResponse,
        crate::user::commerce::dto::StoreReviewListResponse,
        crate::user::commerce::dto::CreateProductGroupRequest,
        crate::user::commerce::dto::UpdateProductGroupRequest,
        crate::user::commerce::dto::ProductGroupResponse,
        crate::user::commerce::dto::ProductGroupListResponse,
        crate::user::commerce::dto::ProductGroupMembersResponse,
        crate::user::commerce::dto::ProductGroupAck,
        crate::user::commerce::dto::AddProductImageRequest,
        crate::user::commerce::dto::ProductImageResponse,
        crate::user::commerce::dto::ProductImageListResponse,
        crate::user::commerce::dto::ProductImageAck,
        crate::user::commerce::dto::CreateServicePackageRequest,
        crate::user::commerce::dto::UpdateServicePackageRequest,
        crate::user::commerce::dto::ServicePackageResponse,
        crate::user::commerce::dto::ServicePackageListResponse,
        crate::user::commerce::dto::ServicePackageAck,
        crate::user::commerce::dto::AttachComplimentaryGroupRequest,
        crate::user::commerce::dto::ProductComplimentaryGroupResponse,
        crate::user::commerce::dto::ProductComplimentaryGroupListResponse,
        crate::user::commerce::dto::ProductExtrasGroupResponse,
        crate::user::commerce::dto::ProductExtrasGroupListResponse,
        crate::user::commerce::dto::ServiceComplimentaryGroupResponse,
        crate::user::commerce::dto::ServiceComplimentaryGroupListResponse,
        crate::user::commerce::dto::ServiceExtrasGroupResponse,
        crate::user::commerce::dto::ServiceExtrasGroupListResponse,
        crate::user::commerce::dto::ServiceGroupAck,
        crate::user::commerce::dto::StoreItemsQuery,
        crate::user::commerce::dto::StoreItemProductResponse,
        crate::user::commerce::dto::StoreItemServiceResponse,
        crate::user::commerce::dto::StoreItemCategoryResponse,
        crate::user::commerce::dto::StoreItemsPaginationResponse,
        crate::user::commerce::dto::StoreItemsResponse,
        crate::user::commerce::dto::ToggleLikeResponse,
        crate::user::commerce::dto::LikedProductsResponse,
        crate::user::commerce::dto::LikedProductResponse,
        crate::user::commerce::dto::LikedPageInfo,
        crate::user::commerce::dto::ProductLikersResponse,
        crate::user::commerce::dto::ProductLikeStatsResponse,
        crate::user::commerce::dto::ProductsLikeStatusResponse,
        crate::user::commerce::dto::AddCartItemRequest,
        crate::user::commerce::dto::SetCartItemQuantityRequest,
        crate::user::commerce::dto::CartLineResponse,
        crate::user::commerce::dto::CartResponse,
        crate::user::commerce::vendor_cart::VendorCartResponse,
        crate::user::commerce::vendor_cart::VendorCartLineResponse,
        crate::user::commerce::vendor_cart::CartClearedResponse,
        crate::user::commerce::quote_dismissal::QuoteDismissedResponse,
        crate::user::commerce::dto::OrderListResponse,
        crate::user::commerce::dto::OrderSummaryResponse,
        crate::user::commerce::dto::OrderBuyerResponse,
        crate::user::commerce::dto::OrderDetailResponse,
        crate::user::commerce::dto::OrderStoreResponse,
        crate::user::commerce::dto::OrderRiderResponse,
        crate::user::commerce::dto::OrderStatusHistoryEntry,
        crate::user::commerce::dto::OrderDeliveryResponse,
        crate::user::commerce::dto::OrderLineResponse,
        crate::user::commerce::dto::OrderAdditionalItemResponse,
        crate::user::commerce::dto::OrderMoneyResponse,
        crate::user::commerce::dto::OrderPermissionsResponse,
        crate::user::commerce::dto::OrderPageInfo,
        crate::user::commerce::dto::PlacedOrderResponse,
        crate::user::commerce::dto::CheckoutResponse,
        crate::user::commerce::dto::OrderMoneyReceiptResponse,
        crate::user::geo::dto::CreateAddressRequest,
        crate::user::geo::dto::AddressResponse,
        crate::user::geo::dto::ListAddressesResponse,
        crate::user::geo::dto::UpdateAddressRequest,
        crate::user::geo::dto::DeleteAddressResponse,
        crate::user::geo::reference::RegionReferenceMode,
        crate::user::geo::reference::RegionResponse,
        crate::user::geo::reference::StateResponse,
        crate::user::user_category::dto::CreateUserCategoryRequest,
        crate::user::user_category::dto::UserCategoryResponse,
        crate::user::user_category::dto::ListUserCategoriesResponse,
        crate::user::user_category::dto::UpdateUserCategoryRequest,
        crate::user::user_category::dto::DeleteUserCategoryResponse,
        crate::user::user_category::dto::AssignableCategoryResponse,
        crate::user::user_category::dto::ListAssignableCategoriesResponse,
        crate::user::geo::reference::LgaResponse,
        crate::user::geo::reference::CityResponse,
        crate::user::geo::reference::RegionListResponse,
        crate::user::geo::reference::StateListResponse,
        crate::user::geo::reference::LgaListResponse,
        crate::user::geo::reference::CityListResponse,
        crate::user::geo::reference::RegionItemResponse,
        crate::user::geo::reference::StateItemResponse,
        crate::user::geo::reference::LgaItemResponse,
        crate::user::geo::reference::CityItemResponse,
        crate::user::geo::reference::RegionReferenceResponse,
        crate::user::messaging::dto::ConversationKindDto,
        crate::user::messaging::dto::CreateConversationRequest,
        crate::user::messaging::dto::ConversationResponse,
        crate::user::messaging::dto::ConversationWithParticipantsResponse,
        crate::user::messaging::dto::ListConversationsResponse,
        crate::user::messaging::dto::ConversationSummaryListResponse,
        crate::user::messaging::dto::ConversationSummaryResponse,
        crate::user::messaging::dto::ConversationPersonResponse,
        crate::user::messaging::dto::ConversationLastMessageResponse,
        crate::user::messaging::dto::ConversationStoreResponse,
        crate::user::messaging::dto::ConversationRoomAccessResponse,
        crate::user::messaging::dto::BroadcastRecipientsQuery,
        crate::user::messaging::dto::BroadcastRecipientResponse,
        crate::user::messaging::dto::BroadcastRecipientsResponse,
        crate::user::messaging::dto::SendBroadcastRequest,
        crate::user::messaging::dto::BroadcastDeliveryResponse,
        crate::user::messaging::dto::BroadcastReceiptResponse,
        crate::user::messaging::dto::AddParticipantRequest,
        crate::user::messaging::dto::SendMessageRequest,
        crate::user::messaging::product_cards::ProductCardRequest,
        crate::user::messaging::product_cards::SyncCartCardRequest,
        crate::user::calls::calculator::ShareCalculatorRequest,
        crate::user::messaging::dto::RequestMoneyRequest,
        crate::user::messaging::dto::RequestMoneyResponse,
        crate::user::messaging::dto::ChatTransferRequest,
        crate::user::messaging::dto::ChatTransferAccepted,
        crate::user::messaging::dto::SendAttachmentRequest,
        crate::user::messaging::dto::SendImageRequest,
        crate::user::messaging::dto::ReplyMessageRequest,
        crate::user::messaging::dto::ForwardMessageRequest,
        crate::user::messaging::dto::MarkReadRequest,
        crate::user::messaging::dto::TypingRequest,
        crate::user::messaging::dto::ReactionRequest,
        crate::user::messaging::dto::ReadStateResponse,
        crate::user::messaging::dto::ReactionSummaryResponse,
        crate::user::messaging::dto::ReactionListResponse,
        crate::user::messaging::dto::EditMessageRequest,
        crate::user::messaging::dto::MessageContentResponse,
        crate::user::messaging::dto::MessageResponse,
        crate::user::messaging::dto::ListMessagesResponse,
        crate::user::messaging::dto::ChatAssignmentResponse,
        crate::user::messaging::dto::AssignConversationRequest,
        crate::user::messaging::dto::TransferConversationRequest,
        crate::user::messaging::dto::DoneResponse,
        crate::user::messaging::dto::ConversationIdListResponse,
        crate::user::messaging::dto::TeamMemberWorkloadResponse,
        crate::user::messaging::dto::TeamWorkloadResponse,
        crate::user::messaging::dto::UpdateChatAvailabilityRequest,
        crate::user::messaging::dto::StartLocationSharingRequest,
        crate::user::messaging::dto::LocationSharingSessionResponse,
        crate::user::messaging::dto::LocationSessionListResponse,
        crate::user::messaging::dto::SendLocationUpdateRequest,
        crate::user::messaging::dto::LocationUpdateResponse,
        crate::user::messaging::dto::LocationHistoryResponse,
        crate::user::messaging::dto::SendInstantProductOfferRequest,
        crate::user::messaging::dto::InstantProductOfferResponse,
        crate::user::messaging::dto::RespondToInstantProductOfferRequest,
        crate::user::messaging::dto::ConvertedProductResponse,
        crate::user::messaging::dto::MarkInstantProductOfferConvertedRequest,
        crate::user::messaging::dto::SendInstantServiceOfferRequest,
        crate::user::messaging::dto::InstantServiceOfferResponse,
        crate::user::messaging::dto::RespondToInstantServiceOfferRequest,
        crate::user::messaging::dto::StartChatRequestRequest,
        crate::user::messaging::dto::ChatRequestResponse,
        crate::user::messaging::dto::StartChatRequestResponse,
        crate::user::messaging::dto::ListChatRequestsResponse,
        crate::user::messaging::dto::AcceptChatRequestRequest,
        crate::user::messaging::dto::AcceptChatRequestResponse,
        crate::user::messaging::dto::DeclineChatRequestRequest,
        crate::user::messaging::dto::ChatRequestMessageResponse,
        crate::user::messaging::dto::ListChatRequestMessagesResponse,
        crate::user::messaging::dto::AddChatRequestMessageRequest,
        crate::user::calls::dto::CallTypeDto,
        crate::user::calls::dto::CallStatusDto,
        crate::user::calls::dto::TerminalReasonDto,
        crate::user::calls::dto::CallIntentTypeDto,
        crate::user::calls::dto::UrgencyLevelDto,
        crate::user::calls::dto::LocationTypeDto,
        crate::user::calls::dto::FrequencyTypeDto,
        crate::user::calls::dto::QuestionnaireRequest,
        crate::user::calls::dto::QuestionnaireResponse,
        crate::user::calls::dto::CallTargetKindDto,
        crate::user::calls::dto::CallTargetRequest,
        crate::user::calls::dto::BulkRankingRequest,
        crate::user::calls::dto::InitiateCallRequest,
        crate::user::calls::dto::DeclineCallRequest,
        crate::user::calls::dto::UpdateQuestionnaireRequest,
        crate::user::calls::dto::CallResourcePath,
        crate::user::calls::dto::CallHistoryQuery,
        crate::user::calls::dto::JoinCallRequest,
        crate::user::calls::dto::BulkTargetKindDto,
        crate::user::calls::dto::BulkTargetRequest,
        crate::user::calls::dto::PreviewBatchCandidatesRequest,
        crate::user::calls::dto::StartBatchDispatchRequest,
        crate::user::calls::dto::DeclineDispatchAttemptRequest,
        crate::user::calls::dto::BatchResourcePath,
        crate::user::calls::dto::DispatchAttemptResourcePath,
        crate::user::calls::dto::QueueResourcePath,
        crate::user::calls::dto::CallTargetResponse,
        crate::user::calls::dto::BulkTargetResponse,
        crate::user::calls::dto::CallResponse,
        crate::user::calls::dto::QueueEntryResponse,
        crate::user::calls::dto::CallQueueStatusDto,
        crate::user::calls::dto::CallQueueRequestResponse,
        crate::user::calls::dto::InitiateCallResponse,
        crate::user::calls::dto::AcceptCallResponse,
        crate::user::calls::dto::EndCallResponse,
        crate::user::calls::dto::CallSessionResponse,
        crate::user::calls::dto::CallHistoryResponse,
        crate::user::calls::dto::CallParticipantResponse,
        crate::user::calls::dto::CallParticipantsResponse,
        crate::user::calls::dto::SendCallInstantProductRequest,
        crate::user::calls::dto::RespondToInstantProductRequest,
        crate::user::calls::dto::InstantProductResponseAction,
        crate::user::calls::dto::CallInstantProductOfferResponse,
        crate::user::calls::dto::VendorQueueAttemptResponse,
        crate::user::calls::dto::VendorQueueStatusDto,
        crate::user::calls::dto::RoutingSessionStatusDto,
        crate::user::calls::dto::RoutingSessionResponse,
        crate::user::calls::dto::BatchStateResponse,
        crate::user::calls::dto::PreviewBatchCandidatesResponse,
        crate::user::calls::dto::QueuePositionResponse,
        crate::user::wallet::dto::TransferRequest,
        crate::user::wallet::dto::TransferAccepted,
        crate::user::wallet::dto::FundWalletRequest,
        crate::user::wallet::dto::FundingInstructionResponse,
        crate::user::wallet::dto::BalanceResponse,
        crate::user::wallet::dto::WithdrawRequest,
        crate::user::wallet::dto::WithdrawAccepted,
        crate::user::wallet::dto::FundStellarRequest,
        crate::user::wallet::dto::StellarFundingInstructionResponse,
        crate::user::wallet::dto::WithdrawStellarRequest,
        crate::webhook::monnify::MonnifyWebhookAck,
        crate::webhook::paystack::WebhookAck,
        crate::webhook::livekit::LiveKitWebhookAck,
        crate::user::catalog::dto::KeywordResponse,
        crate::user::catalog::dto::ListKeywordsResponse,
        crate::user::catalog::dto::FavouriteStatusResponse,
        crate::user::catalog::discovery_dto::KeywordListRequest,
        crate::user::catalog::discovery_dto::DiscoveryPageRequest,
        crate::user::catalog::discovery_dto::KeywordDetailRequest,
        crate::user::catalog::discovery_dto::KeywordSearchRequest,
        crate::user::catalog::discovery_dto::SuggestKeywordRequest,
        crate::user::catalog::discovery_dto::ProductSearchRequest,
        crate::user::catalog::discovery_dto::ImageSearchRequest,
        crate::user::catalog::discovery_dto::RecommendationRequest,
        crate::user::catalog::discovery_dto::PageMetaResponse,
        crate::user::catalog::discovery_dto::StoreDiscoveryResponse,
        crate::user::catalog::discovery_dto::ProductDiscoveryResponse,
        crate::user::catalog::discovery_dto::ServiceDiscoveryResponse,
        crate::user::catalog::discovery_dto::ReviewDiscoveryResponse,
        crate::user::catalog::discovery_dto::KeywordSummaryResponse,
        crate::user::catalog::discovery_dto::KeywordGroupResponse,
        crate::user::catalog::discovery_dto::StorePageResponse,
        crate::user::catalog::discovery_dto::ProductPageResponse,
        crate::user::catalog::discovery_dto::ServicePageResponse,
        crate::user::catalog::discovery_dto::ReviewPageResponse,
        crate::user::catalog::discovery_dto::KeywordGroupsResponse,
        crate::user::catalog::discovery_dto::KeywordDetailResponse,
        crate::user::catalog::discovery_dto::StoreListResponse,
        crate::user::catalog::discovery_dto::ProductListDiscoveryResponse,
        crate::user::catalog::discovery_dto::PopularKeywordsResponse,
        crate::user::catalog::discovery_dto::DiscoveryAck,
        crate::user::catalog::discovery_dto::KeywordFavouriteResponse,
        crate::user::catalog::discovery_dto::FavouriteCategoryResponse,
        crate::user::catalog::discovery_dto::FavouriteCategoriesResponse,
        crate::user::media::dto::MediaKindDto,
        crate::user::media::dto::CreateMediaRequest,
        crate::user::media::dto::CreateMediaResponse,
        crate::user::media::dto::MediaResponse,
        crate::user::media::dto::DeleteMediaResponse,
    )),
    tags(
        (name = tags::SYSTEM, description = "Health, readiness, and operational endpoints."),
        (name = tags::AUTH, description = "Registration, login, tokens, and OTP."),
        (name = tags::PROFILE, description = "User profile: name, contact details, and preferences."),
        (name = tags::FAVOURITES, description = "Account-scoped bookmarks of users and stores: Contacts, Customers and KudiBook."),
        (name = tags::PRIVACY, description = "Blocking other users and the presence-sharing setting."),
        (name = tags::REGIONS, description = "Versioned Nigeria region, state, LGA, and city reference data."),
        (name = tags::STORE, description = "Storefronts, hours, and team membership."),
        (name = tags::KYC, description = "Identity verification (BVN) and tiering."),
        (name = tags::CONTACTS, description = "Contacts, groups, and matching."),
        (name = tags::NOTIFICATIONS, description = "Push tokens and notification settings."),
        (name = tags::CHAT, description = "Conversations, messages, and encryption keys."),
        (name = tags::CALLS, description = "Call initiation, control, routing, queues, and history."),
        (name = tags::WALLET, description = "Balance, funding, and transfers."),
        (name = tags::WEBHOOKS, description = "Provider callbacks. Not for client use."),
        (name = tags::CATALOG, description = "Keywords, favourites, products, services, and categories."),
        (name = tags::CART, description = "Cart contents and checkout preparation."),
        (name = tags::ORDERS, description = "Order lifecycle, escrow, and delivery."),
        (name = tags::MEDIA, description = "Uploads and media delivery."),
        (name = tags::REALTIME, description = "WebSocket upgrade and push events for chat, cart, wallet, order, quote, call and routing updates. The event and command shapes are the WsOutgoingMessage and WsClientMessage schemas; delivery guarantees, recipients and connection lifecycle are in docs/REALTIME.md.")
    ),
    modifiers(&BearerAuthAddon)
)]
pub struct UserApiDoc;

#[cfg(test)]
mod tests {
    use super::*;
    use utoipa::OpenApi;

    #[test]
    fn user_doc_builds_and_lists_health() {
        let doc = UserApiDoc::openapi();
        let json = doc.to_json().unwrap();
        assert!(json.contains("/health/live"));
        assert!(json.contains("/health/ready"));
        assert!(json.contains("/v1/auth/request-otp"));
        assert!(json.contains("/v1/auth/verify-otp"));
        assert!(json.contains("/v1/auth/refresh"));
        assert!(json.contains("/v1/auth/logout"));
        assert!(json.contains("/v1/auth/logout-all"));
        assert!(json.contains("/v1/auth/me"));
        assert!(json.contains("/v1/contacts/sync"));
        assert!(json.contains("TokenPairResponse"));
        assert!(json.contains("MeResponse"));
        assert!(json.contains("HealthResponse"));
        assert!(json.contains("ApiError"));
    }

    #[test]
    fn user_doc_lists_all_service_routes_and_admin_doc_does_not() {
        let user = UserApiDoc::openapi().to_json().unwrap();
        let admin = AdminApiDoc::openapi().to_json().unwrap();
        for path in [
            "/v1/services",
            "/v1/services/{service_id}",
            "/v1/services/{service_id}/images",
            "/v1/services/category/{category_id}",
            "/v1/service-categories",
        ] {
            assert!(user.contains(path), "missing user path {path}");
            assert!(
                !admin.contains(path),
                "service path leaked into admin doc: {path}"
            );
        }
    }

    #[test]
    fn user_doc_does_not_leak_the_admin_surface() {
        // The user spec must not disclose the admin surface (§7.1).
        let json = UserApiDoc::openapi().to_json().unwrap();
        assert!(!json.contains("/v1/admin/"));
    }

    #[test]
    fn user_doc_lists_the_favourites_endpoints() {
        let json = UserApiDoc::openapi().to_json().unwrap();
        assert!(json.contains("/v1/favourites"));
        assert!(json.contains("/v1/favourites/{subject_type}/{subject_id}"));
        assert!(json.contains("FavouritesListResponse"));
        assert!(json.contains("\"Favourites\""));
    }

    #[test]
    #[ignore = "scratch: dumps the user spec to $DUMP_OPENAPI_TO"]
    fn dump_user_spec() {
        let path = std::env::var("DUMP_OPENAPI_TO").expect("DUMP_OPENAPI_TO must be set");
        std::fs::write(path, UserApiDoc::openapi().to_pretty_json().unwrap()).unwrap();
    }

    #[test]
    fn user_doc_lists_the_profile_endpoints() {
        let json = UserApiDoc::openapi().to_json().unwrap();
        assert!(json.contains("/v1/user/profile"));
    }

    #[test]
    fn user_doc_lists_the_contact_group_endpoints() {
        let json = UserApiDoc::openapi().to_json().unwrap();
        assert!(json.contains("/v1/contact-groups"));
        assert!(json.contains("/v1/contact-groups/{id}/members"));
    }

    #[test]
    fn user_doc_lists_the_notification_endpoints_and_not_the_admin_doc() {
        let user_json = UserApiDoc::openapi().to_json().unwrap();
        assert!(user_json.contains("/v1/notifications/devices"));
        assert!(user_json.contains("/v1/notifications/preferences"));
        assert!(user_json.contains("DeviceTokenResponse"));
        assert!(user_json.contains("NotificationPreferencesResponse"));

        let admin_json = AdminApiDoc::openapi().to_json().unwrap();
        assert!(!admin_json.contains("/v1/notifications/"));
        assert!(!admin_json.contains("DeviceTokenResponse"));
    }

    #[test]
    fn user_doc_lists_the_address_endpoints_and_not_the_admin_doc() {
        let user_json = UserApiDoc::openapi().to_json().unwrap();
        assert!(user_json.contains("/v1/addresses"));
        assert!(user_json.contains("/v1/addresses/{id}"));
        assert!(user_json.contains("/v1/addresses/{id}/default"));
        assert!(user_json.contains("AddressResponse"));
        assert!(user_json.contains("CreateAddressRequest"));

        let admin_json = AdminApiDoc::openapi().to_json().unwrap();
        assert!(!admin_json.contains("/v1/addresses"));
        assert!(!admin_json.contains("AddressResponse"));
    }

    #[test]
    fn user_doc_lists_region_reference_data_and_admin_doc_does_not() {
        let user = serde_json::to_value(UserApiDoc::openapi()).expect("serialises");
        assert!(user["paths"].get("/v1/regions").is_some());
        assert!(user["components"]["schemas"]
            .get("RegionReferenceResponse")
            .is_some());
        assert!(user["tags"]
            .as_array()
            .unwrap()
            .iter()
            .any(|tag| tag["name"] == tags::REGIONS));

        let admin = serde_json::to_value(AdminApiDoc::openapi()).expect("serialises");
        assert!(admin["paths"].get("/v1/regions").is_none());
        assert!(admin["components"]["schemas"]
            .get("RegionReferenceResponse")
            .is_none());
    }

    #[test]
    fn user_doc_lists_the_messaging_endpoints_and_not_the_admin_doc() {
        let user = serde_json::to_value(UserApiDoc::openapi()).expect("serialises");
        for (method, path) in [
            ("post", "/v1/messaging/conversations"),
            ("get", "/v1/messaging/groups"),
            ("post", "/v1/messaging/conversations/{id}/money-requests"),
            ("post", "/v1/messaging/conversations/{id}/transfers"),
            (
                "get",
                "/v1/messaging/stores/{store_id}/broadcast-recipients",
            ),
            ("post", "/v1/messaging/stores/{store_id}/broadcasts"),
            ("put", "/v1/messaging/conversations/{id}/read"),
            ("get", "/v1/messaging/conversations/{id}/livekit-token"),
            ("post", "/v1/messaging/conversations/{id}/messages/audio"),
            ("post", "/v1/messaging/conversations/{id}/messages/file"),
            (
                "post",
                "/v1/messaging/conversations/{id}/messages/{message_id}/reply",
            ),
            ("post", "/v1/messaging/messages/{message_id}/forward"),
            ("post", "/v1/messaging/conversations/{id}/typing"),
            ("post", "/v1/messaging/messages/{message_id}/reactions"),
            ("delete", "/v1/messaging/messages/{message_id}/reactions"),
            ("get", "/v1/messaging/messages/{message_id}/reactions"),
            ("patch", "/v1/messaging/messages/{message_id}"),
            ("delete", "/v1/messaging/messages/{message_id}"),
        ] {
            assert!(
                !user["paths"][path][method].is_null(),
                "missing M3 operation {method} {path}"
            );
        }
        let user_json = serde_json::to_string(&user).unwrap();
        assert!(user_json.contains("ConversationResponse"));
        assert!(user_json.contains("MessageContentResponse"));
        assert!(user_json.contains("MessageResponse"));
        assert!(user_json.contains("ChatTransferAccepted"));

        let admin_json = AdminApiDoc::openapi().to_json().unwrap();
        assert!(!admin_json.contains("/v1/messaging/"));
        assert!(!admin_json.contains("ConversationResponse"));
    }

    #[test]
    fn user_doc_lists_the_calls_endpoints_and_not_the_admin_doc() {
        let user_json = UserApiDoc::openapi().to_json().unwrap();
        assert!(user_json.contains("/v1/calls"));
        assert!(user_json.contains("/v1/calls/{id}/accept"));
        assert!(user_json.contains("/v1/calls/history"));
        assert!(user_json.contains("/v1/calls/batches/{batch_id}/start"));
        assert!(user_json.contains("/v1/calls/dispatch-attempts/{attempt_id}/accept"));
        assert!(user_json.contains("/v1/calls/queue/{queue_id}"));
        assert!(user_json.contains("InitiateCallResponse"));
        assert!(user_json.contains("RoutingSessionResponse"));
        assert!(user_json.contains("QueuePositionResponse"));

        let admin_json = AdminApiDoc::openapi().to_json().unwrap();
        assert!(!admin_json.contains("/v1/calls"));
        assert!(!admin_json.contains("InitiateCallResponse"));
        assert!(!admin_json.contains("RoutingSessionResponse"));
    }

    #[test]
    fn user_doc_registers_every_calls_schema_and_resolves_their_references() {
        let document = serde_json::to_value(UserApiDoc::openapi()).expect("serialises");
        let schemas = document["components"]["schemas"]
            .as_object()
            .expect("components.schemas is an object");

        for schema in [
            "CallTypeDto",
            "CallStatusDto",
            "TerminalReasonDto",
            "CallIntentTypeDto",
            "UrgencyLevelDto",
            "LocationTypeDto",
            "FrequencyTypeDto",
            "QuestionnaireRequest",
            "QuestionnaireResponse",
            "CallTargetKindDto",
            "CallTargetRequest",
            "BulkRankingRequest",
            "InitiateCallRequest",
            "DeclineCallRequest",
            "UpdateQuestionnaireRequest",
            "CallResourcePath",
            "CallHistoryQuery",
            "BulkTargetKindDto",
            "BulkTargetRequest",
            "PreviewBatchCandidatesRequest",
            "StartBatchDispatchRequest",
            "DeclineDispatchAttemptRequest",
            "BatchResourcePath",
            "DispatchAttemptResourcePath",
            "QueueResourcePath",
            "CallTargetResponse",
            "BulkTargetResponse",
            "CallResponse",
            "QueueEntryResponse",
            "CallQueueStatusDto",
            "CallQueueRequestResponse",
            "InitiateCallResponse",
            "AcceptCallResponse",
            "EndCallResponse",
            "CallSessionResponse",
            "CallHistoryResponse",
            "VendorQueueAttemptResponse",
            "VendorQueueStatusDto",
            "RoutingSessionStatusDto",
            "RoutingSessionResponse",
            "BatchStateResponse",
            "PreviewBatchCandidatesResponse",
            "QueuePositionResponse",
        ] {
            assert!(
                schemas.contains_key(schema),
                "missing calls schema {schema}"
            );
        }

        fn assert_refs_resolve(
            value: &serde_json::Value,
            schemas: &serde_json::Map<String, serde_json::Value>,
        ) {
            match value {
                serde_json::Value::Object(object) => {
                    if let Some(reference) = object.get("$ref").and_then(serde_json::Value::as_str)
                    {
                        if let Some(schema) = reference.strip_prefix("#/components/schemas/") {
                            assert!(
                                schemas.contains_key(schema),
                                "unresolved schema reference {reference}"
                            );
                        }
                    }
                    for nested in object.values() {
                        assert_refs_resolve(nested, schemas);
                    }
                }
                serde_json::Value::Array(array) => {
                    for nested in array {
                        assert_refs_resolve(nested, schemas);
                    }
                }
                _ => {}
            }
        }

        assert_refs_resolve(&document, schemas);
    }

    /// Every tag an operation names must be declared by the document that
    /// carries it.
    ///
    /// A typo'd tag is silent: it creates a second, undeclared group, and the
    /// endpoint vanishes from where a reader expects to find it. Nothing about
    /// the build breaks, which is why this has to be a test.
    fn assert_every_operation_tag_is_declared(document: serde_json::Value, name: &str) {
        let declared: Vec<String> = document["tags"]
            .as_array()
            .map(|tags| {
                tags.iter()
                    .filter_map(|tag| tag["name"].as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        assert!(!declared.is_empty(), "{name} declares no tags at all");

        let paths = document["paths"].as_object().expect("paths is an object");
        let mut checked = 0;
        for (path, item) in paths {
            let operations = item.as_object().expect("a path item is an object");
            for (method, operation) in operations {
                for tag in operation["tags"].as_array().into_iter().flatten() {
                    let tag = tag.as_str().expect("a tag is a string");
                    assert!(
                        declared.iter().any(|d| d == tag),
                        "{name}: {method} {path} uses the tag {tag:?}, which the document does not declare"
                    );
                    checked += 1;
                }
            }
        }
        assert!(checked > 0, "{name} has no tagged operations to check");
    }

    #[test]
    fn every_tag_used_by_the_user_document_is_declared_by_it() {
        assert_every_operation_tag_is_declared(
            serde_json::to_value(UserApiDoc::openapi()).expect("serialises"),
            "UserApiDoc",
        );
    }

    #[test]
    fn every_tag_used_by_the_admin_document_is_declared_by_it() {
        assert_every_operation_tag_is_declared(
            serde_json::to_value(AdminApiDoc::openapi()).expect("serialises"),
            "AdminApiDoc",
        );
    }

    #[test]
    fn user_doc_lists_the_wallet_endpoints_and_not_the_admin_doc() {
        let user_json = UserApiDoc::openapi().to_json().unwrap();
        assert!(user_json.contains("/v1/wallet/transfer"));
        assert!(user_json.contains("/v1/wallet/fund"));
        assert!(user_json.contains("/v1/wallet/balance"));
        assert!(user_json.contains("/v1/wallet/withdraw"));
        assert!(user_json.contains("TransferAccepted"));
        assert!(user_json.contains("BalanceResponse"));
        assert!(user_json.contains("WithdrawAccepted"));

        let admin_json = AdminApiDoc::openapi().to_json().unwrap();
        assert!(!admin_json.contains("/v1/wallet/"));
        assert!(!admin_json.contains("TransferAccepted"));
    }

    #[test]
    fn the_paystack_webhook_is_documented_without_a_security_requirement() {
        // It is genuinely public — Paystack holds no token — and the document
        // must say so rather than implying a bearer token nobody can send.
        let json = serde_json::to_value(UserApiDoc::openapi()).expect("the document serialises");
        let post = &json["paths"]["/v1/webhooks/paystack"]["post"];
        assert!(!post.is_null(), "the webhook is registered");
        assert!(post.get("security").is_none());

        // Contrast: a wallet route does carry one.
        assert!(json["paths"]["/v1/wallet/balance"]["get"]
            .get("security")
            .is_some());
    }

    #[test]
    fn money_amounts_are_documented_as_strings_never_numbers() {
        // A JSON number is an IEEE-754 double in most clients, which cannot
        // hold 0.1. The spec must not invite one.
        let doc = UserApiDoc::openapi();
        let json = serde_json::to_value(&doc).expect("the document serialises");
        let schemas = &json["components"]["schemas"];

        for (schema, field) in [
            ("TransferRequest", "amount"),
            ("TransferAccepted", "amount"),
            ("TransferAccepted", "sender_balance"),
            ("FundWalletRequest", "amount"),
            ("FundingInstructionResponse", "amount"),
            ("BalanceResponse", "posted"),
            ("BalanceResponse", "available"),
            ("WithdrawRequest", "amount"),
            ("WithdrawAccepted", "amount"),
            ("WithdrawAccepted", "fee"),
            ("WithdrawAccepted", "total_debited"),
            ("WithdrawAccepted", "available_balance"),
            ("FundStellarRequest", "amount"),
            ("StellarFundingInstructionResponse", "amount"),
            ("WithdrawStellarRequest", "amount"),
            // Up to 2^63: a JSON number would lose digits in a JavaScript client.
            ("StellarFundingInstructionResponse", "memo"),
        ] {
            assert_eq!(
                schemas[schema]["properties"][field]["type"], "string",
                "{schema}.{field} must be documented as a string"
            );
        }
    }

    #[test]
    fn user_doc_lists_the_catalog_endpoints_and_not_the_admin_doc() {
        let user_doc = UserApiDoc::openapi();
        let client_paths = [
            "/v1/keyword/{keyword_id}/favourite",
            "/v1/keyword/{keyword_id}/favourite-status",
            "/v1/keywords",
            "/v1/keywords/suggest",
            "/v1/keywords/{keyword_id}",
            "/v1/keywords/{keyword_id}/products",
            "/v1/keywords/{keyword_id}/services",
            "/v1/keywords/{keyword_id}/reviews",
            "/v1/keywords/{keyword_id}/track-click",
            "/v1/keywords/search/stores",
            "/v1/keywords/search/products",
            "/v1/keywords/popular",
            "/v1/user/favourite/keywords",
            "/v1/user/favourite/categories",
            "/v1/search/products",
            "/v1/search/products/by-image",
            "/v1/search/products/enhanced",
            "/v1/recommendations/vendors/labels",
            "/v1/recommendations/vendors/nearby",
            "/v1/recommendations/vendors/under-price",
            "/v1/recommendations/vendors/new-arrivals",
            "/v1/recommendations/vendors/trending",
            "/v1/recommendations/vendors/flash-sales",
            "/v1/recommendations/vendors/fast-selling",
            "/v1/recommendations/vendors/spotlight",
            "/v1/recommendations/users/{user_id}/personalized",
            "/v1/recommendations/users/{user_id}/buy-again",
        ];
        assert_eq!(client_paths.len(), 27);
        for path in client_paths {
            assert!(
                user_doc.paths.paths.contains_key(path),
                "missing user path {path}"
            );
        }
        let user_json = user_doc.to_json().unwrap();
        assert!(user_json.contains("KeywordResponse"));

        let admin_json = AdminApiDoc::openapi().to_json().unwrap();
        assert!(!admin_json.contains("/v1/keywords"));
        assert!(!admin_json.contains("/v1/admin-keywords"));
        assert!(!admin_json.contains("/v1/admin-products"));
        assert!(!admin_json.contains("/v1/admin-stores"));
        assert!(!admin_json.contains("KeywordResponse"));
    }

    #[test]
    fn user_doc_lists_the_media_endpoints_and_not_the_admin_doc() {
        let user_json = UserApiDoc::openapi().to_json().unwrap();
        assert!(user_json.contains("/v1/media"));
        assert!(user_json.contains("/v1/media/{id}/confirm"));
        assert!(user_json.contains("MediaResponse"));
        assert!(user_json.contains("CreateMediaResponse"));

        let admin_json = AdminApiDoc::openapi().to_json().unwrap();
        assert!(!admin_json.contains("/v1/media"));
        assert!(!admin_json.contains("MediaResponse"));
    }
}
