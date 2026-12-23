// Service layer implementations
// This module will contain business logic services
// that are used by the handlers

pub mod admin_service;
pub mod auth_service;
pub mod bloom_filter_service;
pub mod broadcast_channel_service;
pub mod call;
pub mod call_queue_service;
pub mod call_routing_service;
pub mod call_service;
pub mod call_settings_service;
pub mod chat_service;
pub mod cloudflare_service;
pub mod contact_group_service;
pub mod contact_matching_service;
pub mod conversation_consolidation_service;
pub mod direct_call_service;
pub mod encryption_service;
pub mod group_chat_service;
pub mod instant_product_service;
pub mod instant_service_service;
pub mod items_service;
pub mod jwt_service;
pub mod kyc_service;
pub mod loyalty_service;
pub mod location_sharing_service;
pub mod otp_tracking_service;
pub mod paystack;
pub mod phone_normalization_service;
pub mod product_like_service;
pub mod product_service;
pub mod pstn_fallback_service;
pub mod service_service;
pub mod store_hours_service; // Added as per instruction
pub mod store_service;
pub mod contribution_service;

pub mod address_service;
pub mod apns_service;
pub mod audit_service;
pub mod background_image_processor;
pub mod cart_service;
#[cfg(feature = "clip")]
pub mod clip_service;
pub mod firebase_service;
pub mod gemini_service;
pub mod group_service;
pub mod image_processing_service;
pub mod monnify;
pub mod notification_service;
pub mod notification_settings_service;
pub mod pending_checkout_service;
pub mod qdrant_service;
pub mod region_service;
pub mod store_clone_service;
pub mod typesense_service;
pub mod user_category_service;
pub mod wallet_event_service;
pub mod wallet_service;

// New team management services
pub mod chat_assignment_service;
pub mod permission_service;
pub mod team_invitation_service;
pub mod team_management_service;

// User interaction and keyword services
pub mod automatic_label_service;
pub mod escrow_service;
pub mod keyword_chat_service;
pub mod keyword_management_service;
pub mod label_service;
pub mod order_edit_proposal_service;
pub mod order_service;
pub mod recommendation_service;
pub mod scheduler;
pub mod user_interaction_service;
pub mod vendor_analytics_service;

pub use admin_service::AdminService;
pub use apns_service::ApnsService;
pub use audit_service::AuditService;
pub use auth_service::AuthService;
pub use bloom_filter_service::BloomFilterService;
pub use broadcast_channel_service::BroadcastChannelService;
#[cfg(feature = "clip")]
pub use clip_service::ClipService;
pub use cloudflare_service::CloudflareService;
pub use contact_group_service::ContactGroupService;
pub use contact_matching_service::ContactMatchingService;
pub use direct_call_service::DirectCallService;
pub use firebase_service::FirebaseService;
pub use gemini_service::GeminiService;
pub use group_chat_service::GroupChatService;
pub use jwt_service::JwtService;
pub use kyc_service::KycService;
pub use monnify::MonnifyService;
pub use notification_service::NotificationService;
pub use notification_settings_service::NotificationSettingsService;
pub use otp_tracking_service::OtpTrackingService;
pub use phone_normalization_service::PhoneNormalizationService;
pub use product_like_service::ProductLikeService;
pub use product_service::ProductService;
pub use pstn_fallback_service::PstnFallbackService;
pub use service_service::ServiceService;
pub use store_service::StoreService;
pub use typesense_service::TypesenseService;
pub use wallet_event_service::WalletEventService;

// Export new services
pub use automatic_label_service::AutomaticLabelService;
pub use chat_assignment_service::ChatAssignmentService;
pub use keyword_chat_service::KeywordChatService;
pub use keyword_management_service::KeywordManagementService;
pub use label_service::LabelService;
pub use permission_service::PermissionService;
pub use qdrant_service::QdrantService;
pub use recommendation_service::RecommendationService;
pub use scheduler::SchedulerService;
pub use team_invitation_service::TeamInvitationService;
pub use team_management_service::TeamManagementService;
pub use user_category_service::UserCategoryService;
pub use user_interaction_service::UserInteractionService;
pub use vendor_analytics_service::VendorAnalyticsService;
pub use contribution_service::ContributionService;
pub use instant_service_service::InstantServiceService;
