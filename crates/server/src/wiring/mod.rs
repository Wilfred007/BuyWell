//! Dependency wiring: build the identity use cases from config + pool by
//! constructing the infra adapters and injecting them as `Arc<dyn Trait>`. This
//! is the one place that names both the domain ports and their infra impls.

use std::num::NonZeroU32;
use std::sync::Arc;

use chrono::{Duration, Utc};
use kudicall_app::calls::accept_call::AcceptCall;
use kudicall_app::calls::cancel_queued_call::CancelQueuedCall;
use kudicall_app::calls::connect_queued_call::ConnectQueuedCall;
use kudicall_app::calls::decline_call::DeclineCall;
use kudicall_app::calls::end_call::EndCall;
use kudicall_app::calls::enqueue_call_if_needed::EnqueueCallIfNeeded;
use kudicall_app::calls::get_call_history::GetCallHistory;
use kudicall_app::calls::get_call_session::GetCallSession;
use kudicall_app::calls::get_queue_position::GetQueuePosition;
use kudicall_app::calls::handle_livekit_webhook::HandleLiveKitWebhook;
use kudicall_app::calls::initiate_call::InitiateCall;
use kudicall_app::calls::initiate_call_workflow::InitiateCallWorkflow;
use kudicall_app::calls::join_call::JoinCall;
use kudicall_app::calls::leave_call::LeaveCall;
use kudicall_app::calls::list_call_participants::ListCallParticipants;
use kudicall_app::calls::mark_reviewing::MarkReviewing;
use kudicall_app::calls::run_bulk_dispatch::RunBulkDispatch;
use kudicall_app::calls::start_offline_contact_call::StartOfflineContactCall;
use kudicall_app::calls::trigger_pstn_fallback::TriggerPstnFallback;
use kudicall_app::calls::update_questionnaire::UpdateQuestionnaire;
use kudicall_app::catalog::{
    BrowseCatalog, FavouriteKeyword, KeywordPreferences, ListFavouriteKeywords, ListKeywords,
    RecommendStores, RecordKeywordClick, SearchProducts, SuggestKeyword, UnfavouriteKeyword,
};
use kudicall_app::commerce::add_team_member::AddTeamMember;
use kudicall_app::commerce::add_to_cart::AddToCart;
use kudicall_app::commerce::cancel_order::CancelOrder;
use kudicall_app::commerce::clear_cart::ClearCart;
use kudicall_app::commerce::confirm_delivery::ConfirmDelivery;
use kudicall_app::commerce::create_product::CreateProduct;
use kudicall_app::commerce::create_service::CreateService;
use kudicall_app::commerce::create_store::CreateStore;
use kudicall_app::commerce::deactivate_product::DeactivateProduct;
use kudicall_app::commerce::delete_review::DeleteReview;
use kudicall_app::commerce::delete_service::DeleteService;
use kudicall_app::commerce::dismiss_quote::DismissQuote;
use kudicall_app::commerce::fee_rate::CommerceFeeRate;
use kudicall_app::commerce::get_cart::GetCart;
use kudicall_app::commerce::get_order::GetOrder;
use kudicall_app::commerce::get_service::{GetService, ListServiceCategories};
use kudicall_app::commerce::get_store::GetStore;
use kudicall_app::commerce::get_store_items::GetStoreItems;
use kudicall_app::commerce::get_store_reviews::{GetUserReview, ListStoreReviews};
use kudicall_app::commerce::get_vendor_cart::GetVendorCart;
use kudicall_app::commerce::list_my_orders::ListMyOrders;
use kudicall_app::commerce::list_my_quotes::ListMyQuotes;
use kudicall_app::commerce::list_store_orders::ListStoreOrders;
use kudicall_app::commerce::list_store_products::ListStoreProducts;
use kudicall_app::commerce::list_store_services::ListStoreServices;
use kudicall_app::commerce::place_order::PlaceOrder;
use kudicall_app::commerce::product_group::{
    AddProductToGroup, CreateProductGroup, DeleteProductGroup, ListGroupMembers, ListStoreGroups,
    RemoveProductFromGroup, UpdateProductGroup,
};
use kudicall_app::commerce::product_image::{
    AddProductImage, ListProductImages, RemoveProductImage,
};
use kudicall_app::commerce::product_like::{
    GetProductLikeStats, GetProductsLikeStatus, ListLikedProducts, ListProductLikers,
    SetProductLike, ToggleProductLike,
};
use kudicall_app::commerce::rate_store::RateStore;
use kudicall_app::commerce::remove_from_cart::RemoveFromCart;
use kudicall_app::commerce::remove_service_images::RemoveServiceImages;
use kudicall_app::commerce::remove_team_member::RemoveTeamMember;
use kudicall_app::commerce::search_services_by_category::SearchServicesByCategory;
use kudicall_app::commerce::service_package::{
    CreateServicePackage, DeleteServicePackage, ListServicePackages, UpdateServicePackage,
};
use kudicall_app::commerce::set_cart_item_quantity::SetCartItemQuantity;
use kudicall_app::commerce::store_clones::{
    CloneStore, GetStoreHierarchy, ListMyCloneStores, ListMyMasterStores,
};
use kudicall_app::commerce::submit_quote::SubmitQuote;
use kudicall_app::commerce::update_product::UpdateProduct;
use kudicall_app::commerce::update_service::UpdateService;
use kudicall_app::commerce::update_store_hours::UpdateStoreHours;
use kudicall_app::commerce::user_category::{
    CreateUserCategory, DeleteUserCategory, GetUserCategory, ListAssignableCategories,
    ListUserCategories, UpdateUserCategory,
};
use kudicall_app::commerce::vendor_cart_updates::CartVendorUpdates;
use kudicall_app::commerce::{
    AssignStoreCategory, AttachProductComplimentaryGroup, AttachProductExtrasGroup,
    AttachServiceComplimentaryGroup, AttachServiceExtrasGroup, CreateStoreCategory,
    DeleteStoreCategory, DetachProductComplimentaryGroup, DetachProductExtrasGroup,
    DetachServiceComplimentaryGroup, DetachServiceExtrasGroup, FavouriteCategory,
    ListActiveStoreCategories, ListAllStoreCategories, ListCategoriesForStore,
    ListFavouriteCategories, ListProductComplimentaryGroups, ListProductExtrasGroups,
    ListServiceComplimentaryGroups, ListServiceExtrasGroups, ListStoresForCategory,
    RemoveStoreCategory, UnfavouriteCategory, UpdateStoreCategory,
};
use kudicall_app::contacts::add_circle_member::AddCircleMember;
use kudicall_app::contacts::check_contact::CheckContact;
use kudicall_app::contacts::create_circle::CreateCircle;
use kudicall_app::contacts::get_circle_with_members::GetCircleWithMembers;
use kudicall_app::contacts::get_contact_settings::GetContactSettings;
use kudicall_app::contacts::list_user_circles::ListUserCircles;
use kudicall_app::contacts::sync_contacts::SyncContacts;
use kudicall_app::contacts::update_contact_settings::UpdateContactSettings;
use kudicall_app::favourites::add_favourite::AddFavourite;
use kudicall_app::favourites::list_favourites::ListFavourites;
use kudicall_app::favourites::remove_favourite::RemoveFavourite;
use kudicall_app::geo::create_address::CreateAddress;
use kudicall_app::geo::delete_address::DeleteAddress;
use kudicall_app::geo::list_addresses::ListAddresses;
use kudicall_app::geo::reference::RegionReference;
use kudicall_app::geo::set_default_address::SetDefaultAddress;
use kudicall_app::geo::update_address::UpdateAddress;
use kudicall_app::identity::admin_login::AdminLogin;
use kudicall_app::identity::admin_logout::{AdminLogout, AdminLogoutAll};
use kudicall_app::identity::admin_refresh_session::AdminRefreshSession;
use kudicall_app::identity::admin_verify_otp::AdminVerifyOtp;
use kudicall_app::identity::get_profile::GetProfile;
use kudicall_app::identity::logout::{Logout, LogoutAll};
use kudicall_app::identity::pin::{RequestPinReset, ResetPin, SetPin, VerifyPin, VerifyPinReset};
use kudicall_app::identity::policy::{AdminAuthPolicy, OtpPolicy, PinPolicy, SessionPolicy};
use kudicall_app::identity::refresh_session::RefreshSession;
use kudicall_app::identity::request_otp::RequestOtp;
use kudicall_app::identity::update_profile::UpdateProfile;
use kudicall_app::identity::verify_otp::VerifyOtp;
use kudicall_app::kyc::{CheckKycStatus, VerifyBvn};
use kudicall_app::media::{ConfirmMedia, CreateMedia, DeleteMedia, GetMedia};
use kudicall_app::messaging::accept_chat_request::AcceptChatRequest;
use kudicall_app::messaging::acknowledge_delivery::AcknowledgeDelivery;
use kudicall_app::messaging::add_chat_request_message::AddChatRequestMessage;
use kudicall_app::messaging::add_participant::AddParticipant;
use kudicall_app::messaging::advance_read_state::AdvanceReadState;
use kudicall_app::messaging::assign_conversation::AssignConversation;
use kudicall_app::messaging::change_reaction::ChangeReaction;
use kudicall_app::messaging::convert_instant_product_offer::ConvertInstantProductOffer;
use kudicall_app::messaging::create_direct_conversation::CreateDirectConversation;
use kudicall_app::messaging::create_group_conversation::CreateGroupConversation;
use kudicall_app::messaging::decline_chat_request::DeclineChatRequest;
use kudicall_app::messaging::delete_message::DeleteMessage;
use kudicall_app::messaging::dispatch_chat_transfer_messages::DispatchChatTransferMessages;
use kudicall_app::messaging::edit_message::EditMessage;
use kudicall_app::messaging::forward_message::ForwardMessage;
use kudicall_app::messaging::get_active_location_sessions::GetActiveLocationSessions;
use kudicall_app::messaging::get_chat_request_messages::GetChatRequestMessages;
use kudicall_app::messaging::get_conversation::GetConversation;
use kudicall_app::messaging::get_conversation_livekit_token::GetConversationLivekitToken;
use kudicall_app::messaging::get_instant_product_offer::GetInstantProductOffer;
use kudicall_app::messaging::get_instant_service_offer::GetInstantServiceOffer;
use kudicall_app::messaging::get_location_history::GetLocationHistory;
use kudicall_app::messaging::get_my_assigned_chats::GetMyAssignedChats;
use kudicall_app::messaging::get_team_workload::GetTeamWorkload;
use kudicall_app::messaging::get_unassigned_chats::GetUnassignedChats;
use kudicall_app::messaging::instant_product::{
    GetCallInstantProductOffer, RespondToCallInstantProductOffer, SendCallInstantProduct,
};
use kudicall_app::messaging::list_broadcast_recipients::ListBroadcastRecipients;
use kudicall_app::messaging::list_group_conversations::ListGroupConversations;
use kudicall_app::messaging::list_incoming_chat_requests::ListIncomingChatRequests;
use kudicall_app::messaging::list_messages::ListMessages;
use kudicall_app::messaging::list_my_chat_requests::ListMyChatRequests;
use kudicall_app::messaging::list_reactions::ListReactions;
use kudicall_app::messaging::list_store_chat_requests::ListStoreChatRequests;
use kudicall_app::messaging::list_user_conversations::ListUserConversations;
use kudicall_app::messaging::mark_instant_product_offer_converted::MarkInstantProductOfferConverted;
use kudicall_app::messaging::pause_location_sharing::PauseLocationSharing;
use kudicall_app::messaging::publish_typing::PublishTyping;
use kudicall_app::messaging::reply_to_message::ReplyToMessage;
use kudicall_app::messaging::request_money::RequestMoney;
use kudicall_app::messaging::resolve_conversation::ResolveConversation;
use kudicall_app::messaging::respond_to_instant_product_offer::RespondToInstantProductOffer;
use kudicall_app::messaging::respond_to_instant_service_offer::RespondToInstantServiceOffer;
use kudicall_app::messaging::resume_location_sharing::ResumeLocationSharing;
use kudicall_app::messaging::send_attachment::SendAttachment;
use kudicall_app::messaging::send_broadcast::SendBroadcast;
use kudicall_app::messaging::send_instant_product_offer::SendInstantProductOffer;
use kudicall_app::messaging::send_instant_service_offer::SendInstantServiceOffer;
use kudicall_app::messaging::send_location_update::SendLocationUpdate;
use kudicall_app::messaging::send_message::SendMessage;
use kudicall_app::messaging::start_chat_request::StartChatRequest;
use kudicall_app::messaging::start_location_sharing::StartLocationSharing;
use kudicall_app::messaging::stop_location_sharing::StopLocationSharing;
use kudicall_app::messaging::transfer_conversation::TransferConversation;
use kudicall_app::messaging::transfer_money::TransferMoney;
use kudicall_app::messaging::unassign_conversation::UnassignConversation;
use kudicall_app::messaging::update_chat_availability::UpdateChatAvailability;
use kudicall_app::notification::create_notification::CreateNotification;
use kudicall_app::notification::get_notification_preferences::GetNotificationPreferences;
use kudicall_app::notification::list_device_tokens::ListDeviceTokens;
use kudicall_app::notification::list_notifications::ListNotifications;
use kudicall_app::notification::mark_notification_read::MarkNotificationRead;
use kudicall_app::notification::register_device_token::RegisterDeviceToken;
use kudicall_app::notification::unregister_device_by_identifier::UnregisterDeviceByIdentifier;
use kudicall_app::notification::unregister_device_token::UnregisterDeviceToken;
use kudicall_app::notification::update_notification_preferences::UpdateNotificationPreferences;
use kudicall_app::presence::check_online_status::CheckOnlineStatus;
use kudicall_app::presence::publish_presence::PublishPresence;
use kudicall_app::presence::record_activity::RecordActivity as RecordPresence;
use kudicall_app::presence::view::PresenceView;
use kudicall_app::privacy::block_user::BlockUser;
use kudicall_app::privacy::get_presence_settings::GetPresenceSettings;
use kudicall_app::privacy::list_blocks::ListBlocks;
use kudicall_app::privacy::unblock_user::UnblockUser;
use kudicall_app::privacy::update_presence_settings::UpdatePresenceSettings;
use kudicall_app::promotion::{GetPromotionLeaderboard, RecordActivityEvent};
use kudicall_app::routing::accept_dispatch_attempt::AcceptDispatchAttempt;
use kudicall_app::routing::decline_dispatch_attempt::DeclineDispatchAttempt;
use kudicall_app::routing::get_batch_state::GetBatchState;
use kudicall_app::routing::handle_dispatch_timeout::HandleDispatchTimeout;
use kudicall_app::routing::mark_dispatch_attempt_reviewing::MarkDispatchAttemptReviewing;
use kudicall_app::routing::preview_batch_candidates::PreviewBatchCandidates;
use kudicall_app::routing::start_batch_dispatch::StartBatchDispatch;
use kudicall_app::wallet::credit_stellar_deposit::CreditStellarDeposit;
use kudicall_app::wallet::dispatch_outbox_payouts::DispatchOutboxPayouts;
use kudicall_app::wallet::dispatch_stellar_payouts::DispatchStellarPayouts;
use kudicall_app::wallet::fund_wallet::FundWallet;
use kudicall_app::wallet::get_balance::GetBalance;
use kudicall_app::wallet::handle_monnify_webhook::HandleMonnifyWebhook;
use kudicall_app::wallet::handle_paystack_webhook::HandlePaystackWebhook;
use kudicall_app::wallet::outbox_backoff::OutboxBackoff;
use kudicall_app::wallet::poll_stellar_deposits::PollStellarDeposits;
use kudicall_app::wallet::reconcile_monnify_disbursements::ReconcileMonnifyDisbursements;
use kudicall_app::wallet::reconcile_paystack_transactions::ReconcilePaystackTransactions;
use kudicall_app::wallet::reconcile_stellar_payments::ReconcileStellarPayments;
use kudicall_app::wallet::start_funding::StartFunding;
use kudicall_app::wallet::start_stellar_funding::{RandomMemoSource, StartStellarFunding};
use kudicall_app::wallet::transfer_funds::TransferFunds;
use kudicall_app::wallet::withdraw_funds::WithdrawFunds;
use kudicall_app::wallet::withdrawal_fee::WithdrawalFee;
use kudicall_common::{Clock, Currency, Money, SecretString, SystemClock};
use kudicall_domain::calls::port::{
    BulkCandidateRanker, BulkDispatchSignalRegistry, CallParticipantRepository,
    CallQueueRepository, CallRepository, LiveKitWebhookVerifier, OfflineCallInviteSender,
    OfflineContactCallRepository, PstnDispatchGuard, RoutingCandidateSource, RoutingEventPublisher,
    RoutingSessionRepository, SfuProvider, StoreCallSettingsProvider,
};
use kudicall_domain::catalog::{
    CatalogDiscoveryPort, KeywordFavouriteRepository, KeywordRepository,
};
use kudicall_domain::commerce::VendorCartRepository;
use kudicall_domain::commerce::{
    CartRepository, CategoryFavouriteRepository, CommerceUnitOfWork, OrderRepository,
    OrderUnitOfWork, ProductGroupAttachmentRepository, ProductGroupRepository,
    ProductImageRepository, ProductLikeRepository, ProductRepository,
    ServiceGroupAttachmentRepository, ServicePackageRepository, ServiceQuoteRepository,
    ServiceRepository, StoreCategoryRepository, StoreRepository, StoreReviewRepository,
    StoreTeamMemberRepository, UserCategoryRepository,
};
use kudicall_domain::contacts::{
    ContactCircleRepository, ContactDiscoveryRepository, PhoneHashRegistrar,
};
use kudicall_domain::error::DomainError;
use kudicall_domain::favourites::FavouriteRepository;
use kudicall_domain::geo::{AddressRepository, RegionReferenceQueries};
use kudicall_domain::identity::{
    AccessTokenVerifier, AdminAccessTokenVerifier, Email, PasswordHasher, PlaintextPassword,
    UserRepository,
};
use kudicall_domain::media::{MediaRepository, MediaStorage};
use kudicall_domain::messaging::{
    CallInstantProductOfferRepository, ChatAssignmentRepository, ChatBroadcastRepository,
    ChatRequestRepository, ConversationRepository, InstantProductOfferRepository,
    InstantServiceOfferRepository, MessageEngagementRepository, MessageRepository,
    ReceiptRepository, TeamMemberStatusRepository,
};
use kudicall_domain::notification::{
    DeviceTokenRepository, NotificationPreferencesRepository, NotificationRepository, PushSender,
};
use kudicall_domain::presence::{
    LastSeenRepository, PresenceChangeNotifier, PresenceRelations, PresenceTracker,
    PresenceWatchers,
};
use kudicall_domain::privacy::{BlockRepository, PresenceSettingsRepository};
use kudicall_domain::promotion::ActivityEventRepository;
use kudicall_domain::realtime::RealtimePublisher;
use kudicall_domain::wallet::port::{
    ChargeProvider, ChargeWebhookGateway, FundingIntentRepository, LedgerRepository,
    MonnifyDisbursementFetcher, Outbox, PayoutProvider, PayoutWebhookGateway,
    PaystackTransactionFetcher, ReconciliationIssueRepository, WalletRepository, WalletUnitOfWork,
    WebhookEventStore,
};
use kudicall_domain::wallet::service::stellar_deposit::StellarDepositPolicy;
use kudicall_infra::bootstrap::seed_first_admin;
use kudicall_infra::calls::InMemoryBulkDispatchSignalRegistry;
use kudicall_infra::cloudflare::CloudflareMediaStorage;
use kudicall_infra::crypto::{
    Argon2KycIdentifierHasher, Argon2PasswordHasher, Argon2PinHasher, HmacOtpHasher,
    HmacRefreshTokenHasher, Hs256TokenIssuer, Hs256TokenVerifier, OsRngRefreshTokenGenerator,
};
use kudicall_infra::livekit::{
    LiveKitClient, LiveKitSfuProvider, LiveKitSignedWebhookVerifier, RoomTokenIssuer,
    RoomTokenIssuerConfig,
};
use kudicall_infra::monnify::{
    MonnifyConfig, MonnifyPayoutProvider, MonnifyReconciliationClient, MonnifyReconciliationConfig,
    MonnifyWebhookGateway,
};
use kudicall_infra::paystack::{
    PaystackBvnConfig, PaystackBvnVerifier, PaystackChargeClient, PaystackConfig,
    PaystackReconciliationClient, PaystackReconciliationConfig, PaystackWebhookGateway,
};
use kudicall_infra::postgres::advisory_lock::{keys as lock_keys, PgAdvisoryLock};
use kudicall_infra::postgres::calls::{
    PgCallParticipantRepository, PgCallQueueRepository, PgCallRepository, PgCandidateRepository,
    PgOfflineContactCallRepository, PgRoutingSessionRepository, PgStoreCallSettingsProvider,
};
use kudicall_infra::postgres::catalog::{
    PgCatalogDiscoveryAdapter, PgKeywordFavouriteRepository, PgKeywordRepository,
};
use kudicall_infra::postgres::commerce::quote_dismissal_repository::PgQuoteDismissalRepository;
use kudicall_infra::postgres::commerce::PgVendorCartRepository;
use kudicall_infra::postgres::commerce::{
    PgCartRepository, PgCategoryFavouriteRepository, PgCommerceUnitOfWork, PgOrderRepository,
    PgOrderUnitOfWork, PgProductGroupAttachmentRepository, PgProductGroupRepository,
    PgProductImageRepository, PgProductLikeRepository, PgProductRepository,
    PgServiceGroupAttachmentRepository, PgServicePackageRepository, PgServiceQuoteRepository,
    PgServiceRepository, PgStoreCategoryRepository, PgStoreRepository, PgStoreReviewRepository,
    PgStoreTeamMemberRepository, PgUserCategoryRepository,
};
use kudicall_infra::postgres::contacts::{PgContactCircleRepository, PgContactDiscoveryRepository};
use kudicall_infra::postgres::favourites::PgFavouriteRepository;
use kudicall_infra::postgres::geo::{PgAddressRepository, PgRegionReferenceQueries};
use kudicall_infra::postgres::identity::{
    PgAdminOtpChallengeRepository, PgAdminRepository, PgAdminUnitOfWork, PgIdentityUnitOfWork,
    PgOtpChallengeRepository, PgPinUnitOfWork, PgUserRepository,
};
use kudicall_infra::postgres::kyc::PgKycRepository;
use kudicall_infra::postgres::media::PgMediaRepository;
use kudicall_infra::postgres::messaging::{
    PgCallInstantProductOfferRepository, PgChatAssignmentRepository, PgChatBroadcastRepository,
    PgChatMoneyRepository, PgChatRequestRepository, PgChatTransferDeliveryRepository,
    PgConversationRepository, PgInstantProductOfferRepository, PgInstantServiceOfferRepository,
    PgLocationSharingRepository, PgMessageEngagementRepository, PgMessageRepository,
    PgReceiptRepository, PgTeamMemberStatusRepository,
};
use kudicall_infra::postgres::notification::{
    PgDeviceTokenRepository, PgNotificationPreferencesRepository, PgNotificationRepository,
};
use kudicall_infra::postgres::presence::{PgLastSeenRepository, PgPresenceRelations};
use kudicall_infra::postgres::privacy::{PgBlockRepository, PgPresenceSettingsRepository};
use kudicall_infra::postgres::promotion::PgActivityEventRepository;
use kudicall_infra::postgres::wallet::{
    PgFundingIntentRepository, PgLedgerRepository, PgOutbox, PgReconciliationIssueRepository,
    PgWalletRepository, PgWalletUnitOfWork, PgWebhookEventStore,
};
use kudicall_infra::postgres::wallet::{
    PgStellarFundingIntents, PgStellarObservedPaymentStore, PgStellarPayoutEnvelopeStore,
    PgStellarWatcherCursorStore,
};
use kudicall_infra::push::{
    ApnsCredentials, ApnsVoipSender, FcmPushSender, FirebaseServiceAccount, PlatformPushSender,
};
use kudicall_infra::redis::calls::{RedisPstnDispatchGuard, RedisRoutingEventPublisher};
use kudicall_infra::redis::presence::{RedisPresenceTracker, RedisPresenceWatchers};
use kudicall_infra::redis::realtime::RedisRealtimeAdapter;
use kudicall_infra::stellar::{
    HorizonClient, HorizonConfig, HorizonPayoutSender, SecretKeySigner, StellarPayoutConfig,
};
use kudicall_infra::termii::{TermiiEmailOtpSender, TermiiOtpSender};
use sqlx::PgPool;

use crate::config::Config;

/// The identity use cases the HTTP layer serves, built with real adapters.
pub struct IdentityServices {
    /// `POST /v1/auth/request-otp`.
    pub request_otp: Arc<RequestOtp>,
    /// `POST /v1/auth/verify-otp`.
    pub verify_otp: Arc<VerifyOtp>,
    /// `POST /v1/auth/refresh`.
    pub refresh_session: Arc<RefreshSession>,
    /// `POST /v1/auth/logout`.
    pub logout: Arc<Logout>,
    /// `POST /v1/auth/logout-all`.
    pub logout_all: Arc<LogoutAll>,
    /// `GET /v1/user/profile`.
    pub get_profile: Arc<GetProfile>,
    /// `PATCH /v1/user/profile`.
    pub update_profile: Arc<UpdateProfile>,
    /// `POST /v1/user/pin`.
    pub set_pin: Arc<SetPin>,
    /// `POST /v1/user/pin/verify`.
    pub verify_pin: Arc<VerifyPin>,
    /// `POST /v1/user/pin/reset/request`.
    pub request_pin_reset: Arc<RequestPinReset>,
    /// `POST /v1/user/pin/reset/verify`.
    pub verify_pin_reset: Arc<VerifyPinReset>,
    /// `POST /v1/user/pin/reset`.
    pub reset_pin: Arc<ResetPin>,
    /// Verifies bearer access tokens for the auth extractors.
    pub access_verifier: Arc<dyn AccessTokenVerifier>,
}

/// The contacts use cases the HTTP layer serves, built with real adapters.
pub struct ContactsServices {
    /// `POST /v1/contacts/sync`.
    pub sync_contacts: Arc<SyncContacts>,
    /// `POST /v1/contacts/check`.
    pub check_contact: Arc<CheckContact>,
    /// `GET /v1/contacts/settings`.
    pub get_contact_settings: Arc<GetContactSettings>,
    /// `PATCH /v1/contacts/settings`.
    pub update_contact_settings: Arc<UpdateContactSettings>,
    /// `POST /v1/contact-groups`.
    pub create_circle: Arc<CreateCircle>,
    /// `POST /v1/contact-groups/{id}/members`.
    pub add_circle_member: Arc<AddCircleMember>,
    /// `GET /v1/contact-groups`.
    pub list_user_circles: Arc<ListUserCircles>,
    /// `GET /v1/contact-groups/{id}`.
    pub get_circle_with_members: Arc<GetCircleWithMembers>,
    /// Handed to `build_identity` so `VerifyOtp` can register a verified
    /// phone — the same Postgres adapter backs both this struct's discovery
    /// use cases and identity's registrar call (one table, one adapter).
    pub phone_hash_registrar: Arc<dyn PhoneHashRegistrar>,
}

/// Build all contacts use cases with real adapters. Called before
/// `build_identity` so its `phone_hash_registrar` can be threaded in.
pub fn build_contacts(pool: PgPool) -> ContactsServices {
    let clock = Arc::new(SystemClock);
    let user_repo = Arc::new(PgUserRepository::new(pool.clone()));

    let discovery_repo = Arc::new(PgContactDiscoveryRepository::new(pool.clone()));
    let phone_hash_registrar: Arc<dyn PhoneHashRegistrar> = discovery_repo.clone();
    let discovery_repo: Arc<dyn ContactDiscoveryRepository> = discovery_repo;

    let circle_repo: Arc<dyn ContactCircleRepository> =
        Arc::new(PgContactCircleRepository::new(pool));

    ContactsServices {
        sync_contacts: Arc::new(SyncContacts::new(discovery_repo.clone())),
        check_contact: Arc::new(CheckContact::new(discovery_repo.clone())),
        get_contact_settings: Arc::new(GetContactSettings::new(discovery_repo.clone())),
        update_contact_settings: Arc::new(UpdateContactSettings::new(discovery_repo)),
        create_circle: Arc::new(CreateCircle::new(circle_repo.clone(), clock.clone())),
        add_circle_member: Arc::new(AddCircleMember::new(circle_repo.clone(), user_repo, clock)),
        list_user_circles: Arc::new(ListUserCircles::new(circle_repo.clone())),
        get_circle_with_members: Arc::new(GetCircleWithMembers::new(circle_repo)),
        phone_hash_registrar,
    }
}

/// Build all identity use cases with real adapters.
pub fn build_identity(
    config: &Config,
    pool: PgPool,
    phone_hash_registrar: Arc<dyn PhoneHashRegistrar>,
) -> IdentityServices {
    let clock = Arc::new(SystemClock);
    let otp_hasher = Arc::new(HmacOtpHasher::from_jwt_secret(&config.jwt_secret));
    let refresh_hasher = Arc::new(HmacRefreshTokenHasher::from_jwt_secret(&config.jwt_secret));
    let refresh_generator = Arc::new(OsRngRefreshTokenGenerator::new());

    let sender = Arc::new(TermiiOtpSender::new(
        reqwest::Client::new(),
        config.termii_base_url.clone(),
        config.termii_api_key.expose_secret().to_string(),
        config.termii_sender_id.clone(),
        config.termii_channel.clone(),
    ));
    let repo = Arc::new(PgOtpChallengeRepository::new(pool.clone()));
    let otp_policy = OtpPolicy {
        code_ttl: Duration::minutes(config.otp_expiry_minutes),
        max_attempts: config.otp_max_attempts,
        resend_cooldown: Duration::seconds(config.otp_resend_cooldown_secs),
        resend_cap_per_hour: config.otp_resend_cap_per_hour,
    };
    let request_otp = Arc::new(RequestOtp::new(
        repo.clone(),
        sender.clone(),
        otp_hasher.clone(),
        clock.clone(),
        otp_policy,
    ));

    // Built before `pool` moves into `PgIdentityUnitOfWork::new(pool)` below.
    let user_repo = Arc::new(PgUserRepository::new(pool.clone()));
    let get_profile = Arc::new(GetProfile::new(user_repo.clone()));
    let update_profile = Arc::new(UpdateProfile::new(user_repo.clone(), clock.clone()));

    // Transaction PIN. Lockout and reset-window values are the policy defaults
    // (5 wrong tries, 15 minute lock, 5 minute reset window), not env-tunable.
    let pin_uow = Arc::new(PgPinUnitOfWork::new(pool.clone()));
    let pin_hasher = Arc::new(Argon2PinHasher::new());
    let pin_policy = PinPolicy::default();
    let set_pin = Arc::new(SetPin::new(pin_uow.clone(), pin_hasher.clone()));
    let verify_pin = Arc::new(VerifyPin::new(
        pin_uow.clone(),
        pin_hasher.clone(),
        clock.clone(),
        pin_policy,
    ));
    let request_pin_reset = Arc::new(RequestPinReset::new(
        user_repo.clone(),
        pin_uow.clone(),
        repo,
        sender,
        otp_hasher.clone(),
        clock.clone(),
        otp_policy,
    ));
    let verify_pin_reset = Arc::new(VerifyPinReset::new(
        user_repo,
        pin_uow.clone(),
        otp_hasher.clone(),
        clock.clone(),
        pin_policy,
    ));
    let reset_pin = Arc::new(ResetPin::new(pin_uow, pin_hasher, clock.clone()));

    let uow = Arc::new(PgIdentityUnitOfWork::new(pool));
    let issuer = Arc::new(Hs256TokenIssuer::new(
        &config.jwt_secret,
        Duration::minutes(config.access_token_ttl_minutes),
        clock.clone(),
    ));
    let session_policy = SessionPolicy {
        refresh_ttl: Duration::days(config.refresh_token_ttl_days),
        absolute_ttl: Duration::days(config.session_absolute_ttl_days),
        ..SessionPolicy::default()
    };

    let verify_otp = Arc::new(VerifyOtp::new(
        uow.clone(),
        otp_hasher,
        issuer.clone(),
        refresh_generator.clone(),
        refresh_hasher.clone(),
        clock.clone(),
        session_policy,
        phone_hash_registrar,
    ));
    let refresh_session = Arc::new(RefreshSession::new(
        uow.clone(),
        issuer,
        refresh_generator,
        refresh_hasher.clone(),
        clock.clone(),
        session_policy,
    ));
    let logout = Arc::new(Logout::new(
        uow.clone(),
        refresh_hasher.clone(),
        clock.clone(),
    ));
    let logout_all = Arc::new(LogoutAll::new(uow, refresh_hasher, clock));

    let access_verifier: Arc<dyn AccessTokenVerifier> =
        Arc::new(Hs256TokenVerifier::new(&config.jwt_secret));

    IdentityServices {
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
    }
}

/// The admin auth use cases the HTTP layer serves, built with real adapters.
pub struct AdminServices {
    /// `POST /v1/admin/auth/login`.
    pub admin_login: Arc<AdminLogin>,
    /// `POST /v1/admin/auth/verify`.
    pub admin_verify: Arc<AdminVerifyOtp>,
    /// `POST /v1/admin/auth/refresh`.
    pub admin_refresh: Arc<AdminRefreshSession>,
    /// `POST /v1/admin/auth/logout`.
    pub admin_logout: Arc<AdminLogout>,
    /// `POST /v1/admin/auth/logout-all`.
    pub admin_logout_all: Arc<AdminLogoutAll>,
    /// Verifies bearer admin access tokens for the admin auth extractor/gate.
    pub admin_access_verifier: Arc<dyn AdminAccessTokenVerifier>,
}

/// A fixed dummy password hashed once per boot for the no-such-admin
/// constant-work path. Its value is irrelevant (only hit when no admin matches);
/// the per-hash random salt still makes each boot's dummy hash unique.
const DUMMY_ADMIN_PASSWORD: &str = "kudicall-dummy-admin-verify-pw";

/// Build the admin auth use cases with real adapters. Reuses the shared,
/// subject-agnostic crypto (OTP hasher, refresh generator/hasher, token issuer)
/// and adds the admin-only adapters (Argon2 hasher, Termii email sender, the
/// admin repos + unit-of-work).
pub fn build_admin(config: &Config, pool: PgPool) -> AdminServices {
    let clock = Arc::new(SystemClock);
    let otp_hasher = Arc::new(HmacOtpHasher::from_jwt_secret(&config.jwt_secret));
    let refresh_hasher = Arc::new(HmacRefreshTokenHasher::from_jwt_secret(&config.jwt_secret));
    let refresh_generator = Arc::new(OsRngRefreshTokenGenerator::new());
    let password_hasher = Arc::new(Argon2PasswordHasher::new());

    let admin_repo = Arc::new(PgAdminRepository::new(pool.clone()));
    let admin_challenges = Arc::new(PgAdminOtpChallengeRepository::new(pool.clone()));
    let email_sender = Arc::new(TermiiEmailOtpSender::new(
        reqwest::Client::new(),
        config.termii_base_url.clone(),
        config.termii_api_key.expose_secret().to_string(),
        config.termii_email_config_id.clone(),
    ));
    let admin_uow = Arc::new(PgAdminUnitOfWork::new(pool));
    let issuer = Arc::new(Hs256TokenIssuer::new(
        &config.jwt_secret,
        Duration::minutes(config.access_token_ttl_minutes),
        clock.clone(),
    ));

    let admin_policy = AdminAuthPolicy {
        code_ttl: Duration::minutes(config.admin_otp_expiry_minutes),
        otp_max_attempts: config.admin_otp_max_attempts,
        lockout_threshold: config.admin_lockout_threshold,
        lockout_cooldown: Duration::minutes(config.admin_lockout_cooldown_minutes),
    };
    let session_policy = SessionPolicy {
        refresh_ttl: Duration::days(config.refresh_token_ttl_days),
        absolute_ttl: Duration::days(config.session_absolute_ttl_days),
        ..SessionPolicy::default()
    };

    // SAFETY: the dummy password is a fixed 30-char literal, always within the
    // PlaintextPassword 12..=128 bound.
    let dummy_hash = password_hasher.hash(
        &PlaintextPassword::parse(DUMMY_ADMIN_PASSWORD).expect("dummy password is valid length"),
    );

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
    let admin_refresh = Arc::new(AdminRefreshSession::new(
        admin_uow.clone(),
        issuer.clone(),
        refresh_generator.clone(),
        refresh_hasher.clone(),
        clock.clone(),
        session_policy,
    ));
    let admin_logout = Arc::new(AdminLogout::new(
        admin_uow.clone(),
        refresh_hasher.clone(),
        clock.clone(),
    ));
    let admin_logout_all = Arc::new(AdminLogoutAll::new(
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
        session_policy,
    ));
    let admin_access_verifier: Arc<dyn AdminAccessTokenVerifier> =
        Arc::new(Hs256TokenVerifier::new(&config.jwt_secret));

    AdminServices {
        admin_login,
        admin_verify,
        admin_refresh,
        admin_logout,
        admin_logout_all,
        admin_access_verifier,
    }
}

/// Seed the first admin from config at boot (idempotent). Fails fast if
/// `ADMIN_EMAIL` is not a valid email or `ADMIN_PASSWORD` is outside the 12..=128
/// length bound — a misconfigured admin must not silently be skipped.
///
/// # Errors
/// [`DomainError`] if the email/password are malformed or the seed write fails.
pub async fn bootstrap_admin(config: &Config, pool: &PgPool) -> Result<(), DomainError> {
    let repo = PgAdminRepository::new(pool.clone());
    let hasher = Argon2PasswordHasher::new();
    let email = Email::parse(&config.admin_email)
        .map_err(|_| DomainError::Storage("ADMIN_EMAIL is not a valid email".to_string()))?;
    let password =
        PlaintextPassword::parse(config.admin_password.expose_secret()).map_err(|_| {
            DomainError::Storage("ADMIN_PASSWORD must be 12..=128 characters".to_string())
        })?;
    let created = seed_first_admin(&repo, &hasher, email, password, Utc::now()).await?;
    if created {
        tracing::info!("seeded the first admin from ADMIN_EMAIL");
    }
    Ok(())
}

/// The notification use cases the HTTP layer serves, built with real
/// adapters. `push_sender` has no caller yet in this slice (see
/// `kudicall_domain::notification`'s doc comment) — it is exposed here so a
/// later phase (calls, chat, wallet) can inject it without further wiring
/// changes.
pub struct NotificationsServices {
    /// `POST /v1/notifications/devices`.
    pub register_device_token: Arc<RegisterDeviceToken>,
    /// `GET /v1/notifications/devices`.
    pub list_device_tokens: Arc<ListDeviceTokens>,
    /// `DELETE /v1/notifications/devices/{id}`.
    pub unregister_device_token: Arc<UnregisterDeviceToken>,
    /// `DELETE /v1/notifications/devices`.
    pub unregister_device_by_identifier: Arc<UnregisterDeviceByIdentifier>,
    /// `GET /v1/notifications/preferences`.
    pub get_notification_preferences: Arc<GetNotificationPreferences>,
    /// `PATCH /v1/notifications/preferences`.
    pub update_notification_preferences: Arc<UpdateNotificationPreferences>,
    /// `GET /v1/notifications`.
    pub list_notifications: Arc<ListNotifications>,
    /// `PATCH /v1/notifications/{id}/read`.
    pub mark_notification_read: Arc<MarkNotificationRead>,
    /// The single choke point every future producer creates a notification
    /// through. Not yet called by any use case (no domain currently produces
    /// notifications) — exposed here, same as `push_sender`, so a later
    /// phase can inject it without further wiring changes.
    pub create_notification: Arc<CreateNotification>,
    /// The FCM push sender. Not yet called by any use case.
    pub push_sender: Arc<dyn PushSender>,
}

/// `build_notifications` fails only if `FIREBASE_SERVICE_ACCOUNT_JSON_BASE64`
/// is not valid base64-encoded service-account JSON — `Config::build` only
/// validates it as an opaque secret string, so this is where a malformed
/// value is actually caught.
#[derive(Debug, thiserror::Error)]
pub enum BuildNotificationsError {
    /// The decoded/parsed reason is safe to log — never the raw env value.
    #[error("invalid FIREBASE_SERVICE_ACCOUNT_JSON_BASE64: {0}")]
    InvalidServiceAccount(String),
}

/// The privacy use cases: blocking users and the presence-sharing setting.
pub struct PrivacyServices {
    /// `PUT /v1/user/blocks/{user_id}`.
    pub block_user: Arc<BlockUser>,
    /// `DELETE /v1/user/blocks/{user_id}`.
    pub unblock_user: Arc<UnblockUser>,
    /// `GET /v1/user/blocks`.
    pub list_blocks: Arc<ListBlocks>,
    /// `GET /v1/user/privacy`.
    pub get_presence_settings: Arc<GetPresenceSettings>,
    /// `PUT /v1/user/privacy`.
    pub update_presence_settings: Arc<UpdatePresenceSettings>,
}

/// Builds the privacy use cases over Postgres. Nothing here calls an external
/// provider. `presence` is told after a setting or block change so watchers
/// see it straight away.
pub fn build_privacy(pool: PgPool, presence: Arc<dyn PresenceChangeNotifier>) -> PrivacyServices {
    let clock = Arc::new(SystemClock);
    let blocks: Arc<dyn BlockRepository> = Arc::new(PgBlockRepository::new(pool.clone()));
    let settings: Arc<dyn PresenceSettingsRepository> =
        Arc::new(PgPresenceSettingsRepository::new(pool.clone()));
    let users: Arc<dyn UserRepository> = Arc::new(PgUserRepository::new(pool));
    PrivacyServices {
        block_user: Arc::new(BlockUser::new(
            blocks.clone(),
            users,
            presence.clone(),
            clock.clone(),
        )),
        unblock_user: Arc::new(UnblockUser::new(blocks.clone(), presence.clone())),
        list_blocks: Arc::new(ListBlocks::new(blocks)),
        get_presence_settings: Arc::new(GetPresenceSettings::new(settings.clone())),
        update_presence_settings: Arc::new(UpdatePresenceSettings::new(settings, clock, presence)),
    }
}

/// The favourites use cases and the cursor signer.
pub struct FavouriteServices {
    /// `PUT /v1/favourites/{subject_type}/{subject_id}`.
    pub add_favourite: Arc<AddFavourite>,
    /// `DELETE /v1/favourites/{subject_type}/{subject_id}`.
    pub remove_favourite: Arc<RemoveFavourite>,
    /// `GET /v1/favourites`.
    pub list_favourites: Arc<ListFavourites>,
    /// Signs and checks the list cursor; keyed from the JWT secret.
    pub cursor_signer: kudicall_api::user::favourites::cursor::FavouriteCursorSigner,
}

/// Builds the favourites use cases over Postgres. Nothing here calls an
/// external provider. The cursor key is derived from the JWT secret, so no new
/// secret is configured.
pub fn build_favourites(jwt_secret: &SecretString, pool: PgPool) -> FavouriteServices {
    let clock = Arc::new(SystemClock);
    let favourites: Arc<dyn FavouriteRepository> = Arc::new(PgFavouriteRepository::new(pool));
    FavouriteServices {
        add_favourite: Arc::new(AddFavourite::new(favourites.clone(), clock)),
        remove_favourite: Arc::new(RemoveFavourite::new(
            favourites.clone(),
            Arc::new(SystemClock),
        )),
        list_favourites: Arc::new(ListFavourites::new(favourites)),
        cursor_signer: kudicall_api::user::favourites::cursor::FavouriteCursorSigner::from_secret(
            jwt_secret.expose_secret().as_bytes(),
        ),
    }
}

/// The presence use cases the WebSocket layer needs.
pub struct PresenceServices {
    /// Keeps a user's liveness and last seen current as sockets open, show
    /// activity and close.
    pub record_presence: Arc<RecordPresence>,
    /// Answers `check_online_status` lookups.
    pub check_online_status: Arc<CheckOnlineStatus>,
    /// Pushes presence updates caused by a privacy setting or a block change.
    pub change_notifier: Arc<dyn PresenceChangeNotifier>,
}

/// Builds the presence use cases: Redis for who is connected right now and who
/// is watching whom, Postgres for last seen and the relationship checks, and the
/// realtime publisher for pushing changes to watchers.
///
/// # Errors
///
/// [`DomainError::Storage`] if Redis cannot be reached.
pub async fn build_presence(
    redis_url: &str,
    pool: PgPool,
    realtime: Arc<dyn RealtimePublisher>,
) -> Result<PresenceServices, DomainError> {
    let clock = Arc::new(SystemClock);
    let tracker: Arc<dyn PresenceTracker> =
        Arc::new(RedisPresenceTracker::connect(redis_url).await?);
    let watchers: Arc<dyn PresenceWatchers> =
        Arc::new(RedisPresenceWatchers::connect(redis_url).await?);
    let last_seen: Arc<dyn LastSeenRepository> = Arc::new(PgLastSeenRepository::new(pool.clone()));
    let relations: Arc<dyn PresenceRelations> = Arc::new(PgPresenceRelations::new(pool));
    let view = Arc::new(PresenceView::new(
        relations,
        tracker.clone(),
        last_seen.clone(),
        clock.clone(),
    ));
    let publish = Arc::new(PublishPresence::new(
        view.clone(),
        watchers.clone(),
        realtime,
    ));
    Ok(PresenceServices {
        record_presence: Arc::new(RecordPresence::new(
            tracker,
            last_seen,
            publish.clone(),
            clock,
        )),
        check_online_status: Arc::new(CheckOnlineStatus::new(view, watchers)),
        change_notifier: publish,
    })
}

/// Build all notification use cases with real adapters, including the FCM
/// push sender.
pub fn build_notifications(
    config: &Config,
    pool: PgPool,
) -> Result<NotificationsServices, BuildNotificationsError> {
    let device_token_repo: Arc<dyn DeviceTokenRepository> =
        Arc::new(PgDeviceTokenRepository::new(pool.clone()));
    let preferences_repo: Arc<dyn NotificationPreferencesRepository> =
        Arc::new(PgNotificationPreferencesRepository::new(pool.clone()));
    let notification_repo: Arc<dyn NotificationRepository> =
        Arc::new(PgNotificationRepository::new(pool));
    let clock = Arc::new(SystemClock);

    let service_account = FirebaseServiceAccount::parse_base64(
        config.firebase_service_account_json_base64.expose_secret(),
    )
    .map_err(BuildNotificationsError::InvalidServiceAccount)?;
    let push_sender: Arc<dyn PushSender> = Arc::new(FcmPushSender::new(
        reqwest::Client::new(),
        service_account,
        "https://fcm.googleapis.com".to_string(),
    ));

    Ok(NotificationsServices {
        register_device_token: Arc::new(RegisterDeviceToken::new(
            device_token_repo.clone(),
            clock.clone(),
        )),
        list_device_tokens: Arc::new(ListDeviceTokens::new(device_token_repo.clone())),
        unregister_device_token: Arc::new(UnregisterDeviceToken::new(device_token_repo.clone())),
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
        push_sender,
    })
}

/// The address-book use cases the HTTP layer serves, built with real
/// adapters.
pub struct AddressServices {
    /// `POST /v1/addresses`.
    pub create_address: Arc<CreateAddress>,
    /// `GET /v1/addresses`.
    pub list_addresses: Arc<ListAddresses>,
    /// `PATCH /v1/addresses/{id}`.
    pub update_address: Arc<UpdateAddress>,
    /// `DELETE /v1/addresses/{id}`.
    pub delete_address: Arc<DeleteAddress>,
    /// `POST /v1/addresses/{id}/default`.
    pub set_default_address: Arc<SetDefaultAddress>,
}

/// Build all address-book use cases with real adapters. No `Config` needed —
/// unlike `build_notifications`, nothing here calls an external provider.
pub fn build_addresses(pool: PgPool) -> AddressServices {
    let clock = Arc::new(SystemClock);
    let repo: Arc<dyn AddressRepository> = Arc::new(PgAddressRepository::new(pool));

    AddressServices {
        create_address: Arc::new(CreateAddress::new(repo.clone(), clock)),
        list_addresses: Arc::new(ListAddresses::new(repo.clone())),
        update_address: Arc::new(UpdateAddress::new(repo.clone())),
        delete_address: Arc::new(DeleteAddress::new(repo.clone())),
        set_default_address: Arc::new(SetDefaultAddress::new(repo)),
    }
}

/// Build the public Nigeria reference-data use case over its Postgres read
/// projection. No runtime config or cache client is needed: responses are
/// bounded pages and publish their HTTP cache policy at the API edge.
pub fn build_region_reference(pool: PgPool) -> Arc<RegionReference> {
    let queries: Arc<dyn RegionReferenceQueries> = Arc::new(PgRegionReferenceQueries::new(pool));
    Arc::new(RegionReference::new(queries))
}

/// The commerce use cases the HTTP layer serves, built with real adapters.
pub struct CommerceServices {
    /// `POST /v1/stores`.
    pub create_store: Arc<CreateStore>,
    /// `GET /v1/stores/{id}`.
    pub get_store: Arc<GetStore>,
    /// `GET /v1/stores/clones`.
    pub list_my_clone_stores: Arc<ListMyCloneStores>,
    /// `GET /v1/stores/masters`.
    pub list_my_master_stores: Arc<ListMyMasterStores>,
    /// `POST /v1/stores/{master_store_id}/clone`.
    pub clone_store: Arc<CloneStore>,
    /// `GET /v1/stores/{master_store_id}/hierarchy`.
    pub get_store_hierarchy: Arc<GetStoreHierarchy>,
    /// `PATCH /v1/stores/{id}/hours`.
    pub update_store_hours: Arc<UpdateStoreHours>,
    /// `POST /v1/stores/{id}/team`.
    pub add_team_member: Arc<AddTeamMember>,
    /// `DELETE /v1/stores/{id}/team/{user_id}`.
    pub remove_team_member: Arc<RemoveTeamMember>,
    /// `GET /v1/stores/{id}/products`.
    pub list_store_products: Arc<ListStoreProducts>,
    /// `POST /v1/stores/{id}/products`.
    pub create_product: Arc<CreateProduct>,
    /// `PATCH /v1/products/{id}`.
    pub update_product: Arc<UpdateProduct>,
    /// `DELETE /v1/products/{id}`.
    pub deactivate_product: Arc<DeactivateProduct>,
    /// `GET /v1/services`.
    pub list_store_services: Arc<ListStoreServices>,
    /// `POST /v1/services`.
    pub create_service: Arc<CreateService>,
    /// `POST /v1/services/{service_id}/quotes`.
    pub submit_quote: Arc<SubmitQuote>,
    /// `GET /v1/service-quotes`.
    pub list_my_quotes: Arc<ListMyQuotes>,
    /// `GET /v1/services/{service_id}`.
    pub get_service: Arc<GetService>,
    /// `PUT /v1/services/{service_id}`.
    pub update_service: Arc<UpdateService>,
    /// `DELETE /v1/services/{service_id}`.
    pub delete_service: Arc<DeleteService>,
    /// `DELETE /v1/services/{service_id}/images`.
    pub remove_service_images: Arc<RemoveServiceImages>,
    /// `GET /v1/services/category/{category_id}`.
    pub search_services_by_category: Arc<SearchServicesByCategory>,
    /// `GET /v1/service-categories`.
    pub list_service_categories: Arc<ListServiceCategories>,
    /// `GET /v1/cart`.
    pub get_cart: Arc<GetCart>,
    /// Canonical customer cart sync for an authorized store manager.
    pub get_vendor_cart: Arc<GetVendorCart>,
    /// Clear the buyer's product selections.
    pub clear_cart: Arc<ClearCart>,
    /// Expire only the authenticated customer's selected quote.
    pub dismiss_quote: Arc<DismissQuote>,
    /// `POST /v1/cart/items`.
    pub add_to_cart: Arc<AddToCart>,
    /// `PATCH /v1/cart/items/{product_id}`.
    pub set_cart_item_quantity: Arc<SetCartItemQuantity>,
    /// `DELETE /v1/cart/items/{product_id}`.
    pub remove_from_cart: Arc<RemoveFromCart>,
    /// `POST /v1/orders`.
    pub place_order: Arc<PlaceOrder>,
    /// `GET /v1/orders/{id}`.
    pub get_order: Arc<GetOrder>,
    /// `GET /v1/orders`.
    pub list_my_orders: Arc<ListMyOrders>,
    /// `GET /v1/stores/{id}/orders`.
    pub list_store_orders: Arc<ListStoreOrders>,
    /// `POST /v1/orders/{id}/confirm-delivery`.
    pub confirm_delivery: Arc<ConfirmDelivery>,
    /// `POST /v1/orders/{id}/cancel`.
    pub cancel_order: Arc<CancelOrder>,
    /// `POST /v1/stores/{id}/reviews`.
    pub rate_store: Arc<RateStore>,
    /// `DELETE /v1/reviews/{review_id}`.
    pub delete_review: Arc<DeleteReview>,
    /// `GET /v1/stores/{id}/reviews`.
    pub list_store_reviews: Arc<ListStoreReviews>,
    /// `GET /v1/stores/{id}/reviews/me`.
    pub get_user_review: Arc<GetUserReview>,
    /// `POST /v1/stores/{id}/groups`.
    pub create_product_group: Arc<CreateProductGroup>,
    /// `PUT /v1/groups/{group_id}`.
    pub update_product_group: Arc<UpdateProductGroup>,
    /// `DELETE /v1/groups/{group_id}`.
    pub delete_product_group: Arc<DeleteProductGroup>,
    /// `GET /v1/stores/{id}/groups`.
    pub list_store_groups: Arc<ListStoreGroups>,
    /// `GET /v1/groups/{group_id}/products`.
    pub list_group_members: Arc<ListGroupMembers>,
    /// `POST /v1/groups/{group_id}/products/{product_id}`.
    pub add_product_to_group: Arc<AddProductToGroup>,
    /// `DELETE /v1/groups/{group_id}/products/{product_id}`.
    pub remove_product_from_group: Arc<RemoveProductFromGroup>,
    /// `POST /v1/products/{id}/images`.
    pub add_product_image: Arc<AddProductImage>,
    /// `DELETE /v1/products/{id}/images/{media_id}`.
    pub remove_product_image: Arc<RemoveProductImage>,
    /// `GET /v1/products/{id}/images`.
    pub list_product_images: Arc<ListProductImages>,
    /// `POST /v1/products/{product_id}/complimentary-groups/{group_id}`.
    pub attach_product_complimentary_group: Arc<AttachProductComplimentaryGroup>,
    /// `DELETE /v1/products/{product_id}/complimentary-groups/{group_id}`.
    pub detach_product_complimentary_group: Arc<DetachProductComplimentaryGroup>,
    /// `GET /v1/products/{product_id}/complimentary-groups`.
    pub list_product_complimentary_groups: Arc<ListProductComplimentaryGroups>,
    /// `POST /v1/products/{product_id}/extras-groups/{group_id}`.
    pub attach_product_extras_group: Arc<AttachProductExtrasGroup>,
    /// `DELETE /v1/products/{product_id}/extras-groups/{group_id}`.
    pub detach_product_extras_group: Arc<DetachProductExtrasGroup>,
    /// `GET /v1/products/{product_id}/extras-groups`.
    pub list_product_extras_groups: Arc<ListProductExtrasGroups>,
    /// `POST /v1/services/{service_id}/complimentary-groups/{group_id}`.
    pub attach_service_complimentary_group: Arc<AttachServiceComplimentaryGroup>,
    /// `DELETE /v1/services/{service_id}/complimentary-groups/{group_id}`.
    pub detach_service_complimentary_group: Arc<DetachServiceComplimentaryGroup>,
    /// `GET /v1/services/{service_id}/complimentary-groups`.
    pub list_service_complimentary_groups: Arc<ListServiceComplimentaryGroups>,
    /// `POST /v1/services/{service_id}/extras-groups/{group_id}`.
    pub attach_service_extras_group: Arc<AttachServiceExtrasGroup>,
    /// `DELETE /v1/services/{service_id}/extras-groups/{group_id}`.
    pub detach_service_extras_group: Arc<DetachServiceExtrasGroup>,
    /// `GET /v1/services/{service_id}/extras-groups`.
    pub list_service_extras_groups: Arc<ListServiceExtrasGroups>,
    /// `POST /v1/products/{id}/like`.
    pub toggle_product_like: Arc<ToggleProductLike>,
    /// `PUT`/`DELETE /v1/products/{id}/like`.
    pub set_product_like: Arc<SetProductLike>,
    /// `GET /v1/products/liked`.
    pub list_liked_products: Arc<ListLikedProducts>,
    /// `GET /v1/products/{id}/likers`.
    pub list_product_likers: Arc<ListProductLikers>,
    /// `GET /v1/products/{id}/like-stats`.
    pub get_product_like_stats: Arc<GetProductLikeStats>,
    /// `GET /v1/products/like-status`.
    pub get_products_like_status: Arc<GetProductsLikeStatus>,
    /// `POST /v1/services/{id}/packages`.
    pub create_service_package: Arc<CreateServicePackage>,
    /// `GET /v1/services/{id}/packages`.
    pub list_service_packages: Arc<ListServicePackages>,
    /// `PATCH /v1/packages/{package_id}`.
    pub update_service_package: Arc<UpdateServicePackage>,
    /// `DELETE /v1/packages/{package_id}`.
    pub delete_service_package: Arc<DeleteServicePackage>,
    /// `GET /v1/stores/{id}/items`.
    pub get_store_items: Arc<GetStoreItems>,
    /// `POST /v1/admin/store-categories`.
    pub create_store_category: Arc<CreateStoreCategory>,
    /// `PATCH /v1/admin/store-categories/{id}`.
    pub update_store_category: Arc<UpdateStoreCategory>,
    /// `DELETE /v1/admin/store-categories/{id}`.
    pub delete_store_category: Arc<DeleteStoreCategory>,
    /// `GET /v1/admin/store-categories`.
    pub list_all_store_categories: Arc<ListAllStoreCategories>,
    /// `GET /v1/store-categories`.
    pub list_active_store_categories: Arc<ListActiveStoreCategories>,
    /// `POST /v1/stores/{store_id}/categories/{category_id}`.
    pub assign_store_category: Arc<AssignStoreCategory>,
    /// `DELETE /v1/stores/{store_id}/categories/{category_id}`.
    pub remove_store_category: Arc<RemoveStoreCategory>,
    /// `GET /v1/stores/{store_id}/categories`.
    pub list_categories_for_store: Arc<ListCategoriesForStore>,
    /// `GET /v1/store-categories/{category_id}/stores`.
    pub list_stores_for_category: Arc<ListStoresForCategory>,
    /// `POST /v1/store-categories/{id}/favourite`.
    pub favourite_category: Arc<FavouriteCategory>,
    /// `DELETE /v1/store-categories/{id}/favourite`.
    pub unfavourite_category: Arc<UnfavouriteCategory>,
    /// `GET /v1/store-categories/favourites`.
    pub list_favourite_categories: Arc<ListFavouriteCategories>,
    /// `POST /v1/user-categories`.
    pub create_user_category: Arc<CreateUserCategory>,
    /// `GET /v1/user-categories`.
    pub list_user_categories: Arc<ListUserCategories>,
    /// `GET /v1/user-categories/assignable`.
    pub list_assignable_categories: Arc<ListAssignableCategories>,
    /// `GET /v1/user-categories/{id}`.
    pub get_user_category: Arc<GetUserCategory>,
    /// `PATCH /v1/user-categories/{id}`.
    pub update_user_category: Arc<UpdateUserCategory>,
    /// `DELETE /v1/user-categories/{id}`.
    pub delete_user_category: Arc<DeleteUserCategory>,
}

/// The promotion activity-tracking services, shared across every bounded
/// context whose use cases record a qualifying action.
pub struct PromotionServices {
    /// Passed into other contexts' use cases via `with_activity_tracking`.
    pub record_activity: Arc<RecordActivityEvent>,
    /// `GET /v1/admin/promotions/leaderboard`.
    pub get_promotion_leaderboard: Arc<GetPromotionLeaderboard>,
}

/// Build the promotion activity log and leaderboard over one shared
/// repository, so every recorder and the leaderboard read agree on the
/// same rows.
pub fn build_promotion(pool: PgPool) -> PromotionServices {
    let clock = Arc::new(SystemClock);
    let activity: Arc<dyn ActivityEventRepository> = Arc::new(PgActivityEventRepository::new(pool));
    PromotionServices {
        record_activity: Arc::new(RecordActivityEvent::new(activity.clone(), clock)),
        get_promotion_leaderboard: Arc::new(GetPromotionLeaderboard::new(activity)),
    }
}

/// Build all commerce use cases with real adapters. `commerce_fee_rate`
/// comes from `Config` (fails the boot if unset); nothing
/// else here calls an external provider.
pub fn build_commerce(
    pool: PgPool,
    commerce_fee_rate: rust_decimal::Decimal,
    realtime: Arc<dyn kudicall_domain::realtime::RealtimePublisher>,
    activity: Arc<RecordActivityEvent>,
) -> CommerceServices {
    let clock = Arc::new(SystemClock);
    let carts: Arc<dyn CartRepository> = Arc::new(PgCartRepository::new(pool.clone()));
    let orders: Arc<dyn OrderRepository> = Arc::new(PgOrderRepository::new(pool.clone()));
    let order_uow: Arc<dyn OrderUnitOfWork> = Arc::new(PgOrderUnitOfWork::new(pool.clone()));
    let fee_rate = CommerceFeeRate::new(commerce_fee_rate)
        .expect("COMMERCE_FEE_RATE already validated at Config parse time");
    let stores: Arc<dyn StoreRepository> = Arc::new(PgStoreRepository::new(pool.clone()));
    let members: Arc<dyn StoreTeamMemberRepository> =
        Arc::new(PgStoreTeamMemberRepository::new(pool.clone()));
    let products: Arc<dyn ProductRepository> = Arc::new(PgProductRepository::new(pool.clone()));
    let vendor_carts: Arc<dyn VendorCartRepository> =
        Arc::new(PgVendorCartRepository::new(pool.clone()));
    let vendor_updates = Arc::new(CartVendorUpdates::new(
        products.clone(),
        vendor_carts.clone(),
        realtime.clone(),
    ));
    let quote_dismissals = Arc::new(PgQuoteDismissalRepository::new(pool.clone()));
    let services: Arc<dyn ServiceRepository> = Arc::new(PgServiceRepository::new(pool.clone()));
    let media: Arc<dyn MediaRepository> = Arc::new(PgMediaRepository::new(pool.clone()));
    let reviews: Arc<dyn StoreReviewRepository> =
        Arc::new(PgStoreReviewRepository::new(pool.clone()));
    let groups: Arc<dyn ProductGroupRepository> =
        Arc::new(PgProductGroupRepository::new(pool.clone()));
    let product_group_attachments: Arc<dyn ProductGroupAttachmentRepository> =
        Arc::new(PgProductGroupAttachmentRepository::new(pool.clone()));
    let product_images: Arc<dyn ProductImageRepository> =
        Arc::new(PgProductImageRepository::new(pool.clone()));
    let service_group_attachments: Arc<dyn ServiceGroupAttachmentRepository> =
        Arc::new(PgServiceGroupAttachmentRepository::new(pool.clone()));
    let likes: Arc<dyn ProductLikeRepository> =
        Arc::new(PgProductLikeRepository::new(pool.clone()));
    let store_categories: Arc<dyn StoreCategoryRepository> =
        Arc::new(PgStoreCategoryRepository::new(pool.clone()));
    let user_categories: Arc<dyn UserCategoryRepository> =
        Arc::new(PgUserCategoryRepository::new(pool.clone()));
    let category_favourites: Arc<dyn CategoryFavouriteRepository> =
        Arc::new(PgCategoryFavouriteRepository::new(pool.clone()));
    let service_packages: Arc<dyn ServicePackageRepository> =
        Arc::new(PgServicePackageRepository::new(pool.clone()));
    let quotes: Arc<dyn ServiceQuoteRepository> =
        Arc::new(PgServiceQuoteRepository::new(pool.clone()));
    let quote_users = Arc::new(PgUserRepository::new(pool.clone()));
    let quote_conversations = Arc::new(PgConversationRepository::new(pool.clone()));
    let quote_messages = Arc::new(PgMessageRepository::new(pool.clone()));
    let uow: Arc<dyn CommerceUnitOfWork> = Arc::new(PgCommerceUnitOfWork::new(pool));

    CommerceServices {
        create_store: Arc::new(
            CreateStore::new(uow.clone(), clock.clone()).with_activity_tracking(activity.clone()),
        ),
        get_store: Arc::new(GetStore::new(stores.clone())),
        list_my_clone_stores: Arc::new(ListMyCloneStores::new(stores.clone())),
        list_my_master_stores: Arc::new(ListMyMasterStores::new(stores.clone())),
        clone_store: Arc::new(CloneStore::new(uow.clone(), clock.clone())),
        get_store_hierarchy: Arc::new(GetStoreHierarchy::new(stores.clone())),
        update_store_hours: Arc::new(UpdateStoreHours::new(members.clone(), uow.clone())),
        add_team_member: Arc::new(AddTeamMember::new(
            members.clone(),
            uow.clone(),
            clock.clone(),
        )),
        remove_team_member: Arc::new(RemoveTeamMember::new(members.clone(), uow)),
        list_store_products: Arc::new(ListStoreProducts::new(members.clone(), products.clone())),
        create_product: Arc::new(
            CreateProduct::new(
                stores.clone(),
                members.clone(),
                products.clone(),
                clock.clone(),
            )
            .with_activity_tracking(activity.clone()),
        ),
        update_product: Arc::new(UpdateProduct::new(
            stores.clone(),
            members.clone(),
            products.clone(),
            clock.clone(),
        )),
        deactivate_product: Arc::new(DeactivateProduct::new(
            members.clone(),
            products.clone(),
            clock.clone(),
        )),
        list_store_services: Arc::new(ListStoreServices::new(members.clone(), services.clone())),
        create_service: Arc::new(
            CreateService::new(
                stores.clone(),
                members.clone(),
                services.clone(),
                media.clone(),
                clock.clone(),
            )
            .with_activity_tracking(activity.clone()),
        ),
        submit_quote: Arc::new(
            SubmitQuote::new(
                services.clone(),
                members.clone(),
                quotes.clone(),
                quote_users,
                quote_conversations,
                quote_messages,
                clock.clone(),
                realtime.clone(),
            )
            .with_vendor_updates(vendor_updates.clone()),
        ),
        list_my_quotes: Arc::new(ListMyQuotes::new(quotes, clock.clone())),
        get_service: Arc::new(GetService::new(services.clone())),
        update_service: Arc::new(UpdateService::new(
            stores.clone(),
            members.clone(),
            services.clone(),
            media.clone(),
            clock.clone(),
        )),
        delete_service: Arc::new(DeleteService::new(
            members.clone(),
            services.clone(),
            clock.clone(),
        )),
        remove_service_images: Arc::new(RemoveServiceImages::new(
            members.clone(),
            services.clone(),
            clock.clone(),
        )),
        search_services_by_category: Arc::new(SearchServicesByCategory::new(services.clone())),
        list_service_categories: Arc::new(ListServiceCategories::new(services.clone())),
        rate_store: Arc::new(
            RateStore::new(stores.clone(), reviews.clone(), clock.clone())
                .with_activity_tracking(activity.clone()),
        ),
        delete_review: Arc::new(DeleteReview::new(reviews.clone())),
        list_store_reviews: Arc::new(ListStoreReviews::new(reviews.clone())),
        get_user_review: Arc::new(GetUserReview::new(reviews)),
        create_product_group: Arc::new(CreateProductGroup::new(
            members.clone(),
            groups.clone(),
            clock.clone(),
        )),
        update_product_group: Arc::new(UpdateProductGroup::new(
            members.clone(),
            groups.clone(),
            clock.clone(),
        )),
        delete_product_group: Arc::new(DeleteProductGroup::new(members.clone(), groups.clone())),
        list_store_groups: Arc::new(ListStoreGroups::new(groups.clone())),
        list_group_members: Arc::new(ListGroupMembers::new(groups.clone(), products.clone())),
        add_product_to_group: Arc::new(AddProductToGroup::new(
            members.clone(),
            groups.clone(),
            products.clone(),
        )),
        remove_product_from_group: Arc::new(RemoveProductFromGroup::new(
            members.clone(),
            groups.clone(),
            products.clone(),
        )),
        add_product_image: Arc::new(AddProductImage::new(
            members.clone(),
            products.clone(),
            media.clone(),
            product_images.clone(),
            clock.clone(),
        )),
        remove_product_image: Arc::new(RemoveProductImage::new(
            members.clone(),
            products.clone(),
            product_images.clone(),
        )),
        list_product_images: Arc::new(ListProductImages::new(product_images.clone())),
        attach_product_complimentary_group: Arc::new(AttachProductComplimentaryGroup::new(
            members.clone(),
            groups.clone(),
            products.clone(),
            product_group_attachments.clone(),
            clock.clone(),
        )),
        detach_product_complimentary_group: Arc::new(DetachProductComplimentaryGroup::new(
            members.clone(),
            groups.clone(),
            products.clone(),
            product_group_attachments.clone(),
        )),
        list_product_complimentary_groups: Arc::new(ListProductComplimentaryGroups::new(
            product_group_attachments.clone(),
        )),
        attach_product_extras_group: Arc::new(AttachProductExtrasGroup::new(
            members.clone(),
            groups.clone(),
            products.clone(),
            product_group_attachments.clone(),
        )),
        detach_product_extras_group: Arc::new(DetachProductExtrasGroup::new(
            members.clone(),
            groups.clone(),
            products.clone(),
            product_group_attachments.clone(),
        )),
        list_product_extras_groups: Arc::new(ListProductExtrasGroups::new(
            product_group_attachments.clone(),
        )),
        attach_service_complimentary_group: Arc::new(AttachServiceComplimentaryGroup::new(
            members.clone(),
            groups.clone(),
            services.clone(),
            service_group_attachments.clone(),
            clock.clone(),
        )),
        detach_service_complimentary_group: Arc::new(DetachServiceComplimentaryGroup::new(
            members.clone(),
            groups.clone(),
            services.clone(),
            service_group_attachments.clone(),
        )),
        list_service_complimentary_groups: Arc::new(ListServiceComplimentaryGroups::new(
            service_group_attachments.clone(),
        )),
        attach_service_extras_group: Arc::new(AttachServiceExtrasGroup::new(
            members.clone(),
            groups.clone(),
            services.clone(),
            service_group_attachments.clone(),
        )),
        detach_service_extras_group: Arc::new(DetachServiceExtrasGroup::new(
            members.clone(),
            groups,
            services.clone(),
            service_group_attachments.clone(),
        )),
        list_service_extras_groups: Arc::new(ListServiceExtrasGroups::new(
            service_group_attachments.clone(),
        )),
        toggle_product_like: Arc::new(ToggleProductLike::new(products.clone(), likes.clone())),
        set_product_like: Arc::new(SetProductLike::new(products.clone(), likes.clone())),
        list_liked_products: Arc::new(ListLikedProducts::new(likes.clone())),
        list_product_likers: Arc::new(ListProductLikers::new(likes.clone())),
        get_product_like_stats: Arc::new(GetProductLikeStats::new(likes.clone())),
        get_products_like_status: Arc::new(GetProductsLikeStatus::new(likes)),
        create_service_package: Arc::new(CreateServicePackage::new(
            members.clone(),
            services.clone(),
            service_packages.clone(),
            clock.clone(),
        )),
        list_service_packages: Arc::new(ListServicePackages::new(service_packages.clone())),
        update_service_package: Arc::new(UpdateServicePackage::new(
            members.clone(),
            services.clone(),
            service_packages.clone(),
            clock.clone(),
        )),
        delete_service_package: Arc::new(DeleteServicePackage::new(
            members.clone(),
            services.clone(),
            service_packages.clone(),
        )),
        get_store_items: Arc::new(GetStoreItems::new(
            members.clone(),
            products.clone(),
            services.clone(),
            product_group_attachments,
            service_group_attachments,
            service_packages,
            product_images,
        )),
        get_cart: Arc::new(GetCart::new(carts.clone(), products.clone())),
        get_vendor_cart: Arc::new(GetVendorCart::new(vendor_carts.clone(), clock.clone())),
        clear_cart: Arc::new(
            ClearCart::new(carts.clone(), realtime.clone())
                .with_vendor_updates(vendor_updates.clone()),
        ),
        dismiss_quote: Arc::new(DismissQuote::new(
            quote_dismissals,
            clock.clone(),
            realtime.clone(),
            vendor_carts,
        )),
        add_to_cart: Arc::new(
            AddToCart::new(carts.clone(), products, realtime.clone())
                .with_vendor_updates(vendor_updates.clone()),
        ),
        set_cart_item_quantity: Arc::new(
            SetCartItemQuantity::new(carts.clone(), realtime.clone())
                .with_vendor_updates(vendor_updates.clone()),
        ),
        remove_from_cart: Arc::new(
            RemoveFromCart::new(carts.clone(), realtime.clone())
                .with_vendor_updates(vendor_updates.clone()),
        ),
        place_order: Arc::new(
            PlaceOrder::new(
                order_uow.clone(),
                carts,
                stores.clone(),
                fee_rate,
                clock.clone(),
                realtime.clone(),
            )
            .with_vendor_updates(vendor_updates),
        ),
        get_order: Arc::new(GetOrder::new(orders.clone(), members.clone())),
        list_my_orders: Arc::new(ListMyOrders::new(orders.clone())),
        list_store_orders: Arc::new(ListStoreOrders::new(orders, members.clone())),
        confirm_delivery: Arc::new(
            ConfirmDelivery::new(
                order_uow.clone(),
                stores.clone(),
                clock.clone(),
                realtime.clone(),
            )
            .with_activity_tracking(activity.clone()),
        ),
        cancel_order: Arc::new(CancelOrder::new(
            order_uow,
            stores.clone(),
            clock.clone(),
            realtime,
        )),
        create_store_category: Arc::new(CreateStoreCategory::new(
            store_categories.clone(),
            clock.clone(),
        )),
        update_store_category: Arc::new(UpdateStoreCategory::new(
            store_categories.clone(),
            clock.clone(),
        )),
        delete_store_category: Arc::new(DeleteStoreCategory::new(store_categories.clone())),
        list_all_store_categories: Arc::new(ListAllStoreCategories::new(store_categories.clone())),
        list_active_store_categories: Arc::new(ListActiveStoreCategories::new(
            store_categories.clone(),
        )),
        assign_store_category: Arc::new(AssignStoreCategory::new(
            members.clone(),
            store_categories.clone(),
        )),
        remove_store_category: Arc::new(RemoveStoreCategory::new(
            members,
            store_categories.clone(),
        )),
        list_categories_for_store: Arc::new(ListCategoriesForStore::new(store_categories.clone())),
        list_stores_for_category: Arc::new(ListStoresForCategory::new(
            store_categories.clone(),
            stores,
        )),
        favourite_category: Arc::new(FavouriteCategory::new(
            store_categories,
            category_favourites.clone(),
        )),
        unfavourite_category: Arc::new(UnfavouriteCategory::new(category_favourites.clone())),
        list_favourite_categories: Arc::new(ListFavouriteCategories::new(category_favourites)),
        create_user_category: Arc::new(CreateUserCategory::new(
            user_categories.clone(),
            clock.clone(),
        )),
        list_user_categories: Arc::new(ListUserCategories::new(user_categories.clone())),
        list_assignable_categories: Arc::new(ListAssignableCategories::new(
            services,
            user_categories.clone(),
        )),
        get_user_category: Arc::new(GetUserCategory::new(user_categories.clone())),
        update_user_category: Arc::new(UpdateUserCategory::new(user_categories.clone(), clock)),
        delete_user_category: Arc::new(DeleteUserCategory::new(user_categories)),
    }
}

/// The messaging use cases the HTTP layer serves, built with real adapters.
pub struct MessagingServices {
    /// `POST /v1/messaging/conversations` (`kind: direct`).
    pub create_direct_conversation: Arc<CreateDirectConversation>,
    /// `POST /v1/messaging/conversations` (`kind: group`).
    pub create_group_conversation: Arc<CreateGroupConversation>,
    /// `POST /v1/messaging/conversations/{id}/participants`.
    pub add_participant: Arc<AddParticipant>,
    /// `GET /v1/messaging/conversations/{id}`.
    pub get_conversation: Arc<GetConversation>,
    /// `GET /v1/messaging/conversations`.
    pub list_user_conversations: Arc<ListUserConversations>,
    /// `GET /v1/messaging/groups`.
    pub list_group_conversations: Arc<ListGroupConversations>,
    /// `GET /v1/messaging/conversations/{id}/livekit-token`.
    pub get_conversation_livekit_token: Arc<GetConversationLivekitToken>,
    /// `GET /v1/messaging/stores/{store_id}/broadcast-recipients`.
    pub list_broadcast_recipients: Arc<ListBroadcastRecipients>,
    /// `POST /v1/messaging/stores/{store_id}/broadcasts`.
    pub send_broadcast: Arc<SendBroadcast>,
    /// `POST /v1/messaging/conversations/{id}/money-requests`.
    pub request_money: Arc<RequestMoney>,
    /// `POST /v1/messaging/conversations/{id}/messages`.
    pub send_message: Arc<SendMessage>,
    /// Retained catalog/cart product cards and synchronization.
    pub product_cards: Arc<kudicall_app::messaging::product_cards::ProductCards>,
    /// `GET /v1/messaging/conversations/{id}/messages`.
    pub list_messages: Arc<ListMessages>,
    /// Audio and file message endpoints.
    pub send_attachment: Arc<SendAttachment>,
    /// Reply endpoint.
    pub reply_to_message: Arc<ReplyToMessage>,
    /// Multi-destination forward endpoint.
    pub forward_message: Arc<ForwardMessage>,
    /// Durable read cursor endpoint.
    pub advance_read_state: Arc<AdvanceReadState>,
    /// `message_delivered` WebSocket command: records delivery receipts.
    pub acknowledge_delivery: Arc<AcknowledgeDelivery>,
    /// Ephemeral typing endpoint.
    pub publish_typing: Arc<PublishTyping>,
    /// Reaction add/remove endpoints.
    pub change_reaction: Arc<ChangeReaction>,
    /// Reaction summary endpoint.
    pub list_reactions: Arc<ListReactions>,
    /// Timed text/reply edit endpoint.
    pub edit_message: Arc<EditMessage>,
    /// Retained soft-delete endpoint.
    pub delete_message: Arc<DeleteMessage>,
    /// `POST /v1/messaging/conversations/{id}/assign`.
    pub assign_conversation: Arc<AssignConversation>,
    /// `POST /v1/messaging/conversations/{id}/transfer`.
    pub transfer_conversation: Arc<TransferConversation>,
    /// `POST /v1/messaging/conversations/{id}/unassign`.
    pub unassign_conversation: Arc<UnassignConversation>,
    /// `POST /v1/messaging/conversations/{id}/resolve`.
    pub resolve_conversation: Arc<ResolveConversation>,
    /// `GET /v1/messaging/team/unassigned`.
    pub get_unassigned_chats: Arc<GetUnassignedChats>,
    /// `GET /v1/messaging/team/my-chats`.
    pub get_my_assigned_chats: Arc<GetMyAssignedChats>,
    /// `GET /v1/messaging/team/workload`.
    pub get_team_workload: Arc<GetTeamWorkload>,
    /// `POST /v1/messaging/team/availability`.
    pub update_chat_availability: Arc<UpdateChatAvailability>,
    /// `POST /v1/messaging/location/start`.
    pub start_location_sharing: Arc<StartLocationSharing>,
    /// `POST /v1/messaging/location/{session_id}/stop`.
    pub stop_location_sharing: Arc<StopLocationSharing>,
    /// `POST /v1/messaging/location/{session_id}/pause`.
    pub pause_location_sharing: Arc<PauseLocationSharing>,
    /// `POST /v1/messaging/location/{session_id}/resume`.
    pub resume_location_sharing: Arc<ResumeLocationSharing>,
    /// `GET /v1/messaging/location/sessions`.
    pub get_active_location_sessions: Arc<GetActiveLocationSessions>,
    /// `POST /v1/messaging/location/{session_id}/update`.
    pub send_location_update: Arc<SendLocationUpdate>,
    /// `GET /v1/messaging/location/{session_id}/history`.
    pub get_location_history: Arc<GetLocationHistory>,
    /// `POST /v1/messaging/instant-products`.
    pub send_instant_product_offer: Arc<SendInstantProductOffer>,
    /// `GET /v1/messaging/instant-products/{offer_id}`.
    pub get_instant_product_offer: Arc<GetInstantProductOffer>,
    /// `POST /v1/messaging/instant-products/{offer_id}/respond`.
    pub respond_to_instant_product_offer: Arc<RespondToInstantProductOffer>,
    /// `POST /v1/messaging/instant-products/{offer_id}/convert`.
    pub convert_instant_product_offer: Arc<ConvertInstantProductOffer>,
    /// `POST /v1/messaging/instant-products/{offer_id}/mark-converted`.
    pub mark_instant_product_offer_converted: Arc<MarkInstantProductOfferConverted>,
    /// `POST /v1/messaging/instant-services`.
    pub send_instant_service_offer: Arc<SendInstantServiceOffer>,
    /// `GET /v1/messaging/instant-services/{offer_id}`.
    pub get_instant_service_offer: Arc<GetInstantServiceOffer>,
    /// `POST /v1/messaging/instant-services/{offer_id}/respond`.
    pub respond_to_instant_service_offer: Arc<RespondToInstantServiceOffer>,
    /// `POST /v1/messaging/chat-requests`.
    pub start_chat_request: Arc<StartChatRequest>,
    /// `GET /v1/messaging/chat-requests/mine`.
    pub list_my_chat_requests: Arc<ListMyChatRequests>,
    /// `GET /v1/messaging/chat-requests/incoming`.
    pub list_incoming_chat_requests: Arc<ListIncomingChatRequests>,
    /// `GET /v1/messaging/chat-requests/stores/{store_id}`.
    pub list_store_chat_requests: Arc<ListStoreChatRequests>,
    /// `POST /v1/messaging/chat-requests/{request_id}/accept`.
    pub accept_chat_request: Arc<AcceptChatRequest>,
    /// `POST /v1/messaging/chat-requests/{request_id}/decline`.
    pub decline_chat_request: Arc<DeclineChatRequest>,
    /// `GET /v1/messaging/chat-requests/{request_id}/messages`.
    pub get_chat_request_messages: Arc<GetChatRequestMessages>,
    /// `POST /v1/messaging/chat-requests/{request_id}/messages`.
    pub add_chat_request_message: Arc<AddChatRequestMessage>,
}

/// Build all messaging use cases with real adapters. No `Config` needed —
/// like `build_addresses`, nothing here calls an external provider.
/// `location_updates` is the one exception to "no external provider": the
/// location-sharing coordinate trail lives in Redis, so its adapter is
/// built by the caller (a real `RedisLocationUpdateStore` in production, a
/// `NoopLocationUpdateStore` in HTTP-layer tests that don't exercise
/// location sharing) and threaded through, the same way `realtime` already
/// is.
pub fn build_messaging(
    pool: PgPool,
    realtime: Arc<dyn kudicall_domain::realtime::RealtimePublisher>,
    location_updates: Arc<dyn kudicall_domain::messaging::LocationUpdateStore>,
    activity: Arc<RecordActivityEvent>,
    sfu: Arc<dyn SfuProvider>,
) -> MessagingServices {
    let clock = Arc::new(SystemClock);
    let user_repo = Arc::new(PgUserRepository::new(pool.clone()));
    let conversations: Arc<dyn ConversationRepository> =
        Arc::new(PgConversationRepository::new(pool.clone()));
    let messages: Arc<dyn MessageRepository> = Arc::new(PgMessageRepository::new(pool.clone()));
    let media: Arc<dyn MediaRepository> = Arc::new(PgMediaRepository::new(pool.clone()));
    let engagement: Arc<dyn MessageEngagementRepository> =
        Arc::new(PgMessageEngagementRepository::new(pool.clone()));
    let receipts: Arc<dyn ReceiptRepository> = Arc::new(PgReceiptRepository::new(pool.clone()));
    let broadcasts: Arc<dyn ChatBroadcastRepository> =
        Arc::new(PgChatBroadcastRepository::new(pool.clone()));
    let chat_money = Arc::new(PgChatMoneyRepository::new(pool.clone()));
    let chat_assignments: Arc<dyn ChatAssignmentRepository> =
        Arc::new(PgChatAssignmentRepository::new(pool.clone()));
    let team_member_status: Arc<dyn TeamMemberStatusRepository> =
        Arc::new(PgTeamMemberStatusRepository::new(pool.clone()));
    let team_members: Arc<dyn kudicall_domain::commerce::StoreTeamMemberRepository> =
        Arc::new(PgStoreTeamMemberRepository::new(pool.clone()));
    let location_sessions: Arc<dyn kudicall_domain::messaging::LocationSharingRepository> =
        Arc::new(PgLocationSharingRepository::new(pool.clone()));
    let products: Arc<dyn ProductRepository> = Arc::new(PgProductRepository::new(pool.clone()));
    let instant_product_offers: Arc<dyn InstantProductOfferRepository> =
        Arc::new(PgInstantProductOfferRepository::new(pool.clone()));
    let instant_service_offers: Arc<dyn InstantServiceOfferRepository> =
        Arc::new(PgInstantServiceOfferRepository::new(pool.clone()));
    let chat_requests: Arc<dyn ChatRequestRepository> =
        Arc::new(PgChatRequestRepository::new(pool.clone()));
    let chat_request_candidates: Arc<dyn BulkCandidateRanker> =
        Arc::new(PgCandidateRepository::new(pool.clone()));

    MessagingServices {
        create_direct_conversation: Arc::new(CreateDirectConversation::new(
            conversations.clone(),
            user_repo.clone(),
            Arc::new(PgStoreRepository::new(pool.clone())),
            clock.clone(),
        )),
        create_group_conversation: Arc::new(CreateGroupConversation::new(
            conversations.clone(),
            user_repo.clone(),
            clock.clone(),
        )),
        add_participant: Arc::new(AddParticipant::new(
            conversations.clone(),
            user_repo.clone(),
            clock.clone(),
        )),
        get_conversation: Arc::new(GetConversation::new(conversations.clone())),
        list_user_conversations: Arc::new(ListUserConversations::new(conversations.clone())),
        list_group_conversations: Arc::new(ListGroupConversations::new(conversations.clone())),
        get_conversation_livekit_token: Arc::new(GetConversationLivekitToken::new(
            conversations.clone(),
            sfu,
        )),
        list_broadcast_recipients: Arc::new(ListBroadcastRecipients::new(broadcasts.clone())),
        send_broadcast: Arc::new(SendBroadcast::new(
            broadcasts,
            clock.clone(),
            realtime.clone(),
        )),
        request_money: Arc::new(RequestMoney::new(
            conversations.clone(),
            chat_money,
            clock.clone(),
            realtime.clone(),
        )),
        product_cards: Arc::new(kudicall_app::messaging::product_cards::ProductCards::new(
            Arc::new(
                kudicall_infra::postgres::messaging::PgProductCardRepository::new(pool.clone()),
            ),
            conversations.clone(),
            realtime.clone(),
            clock.clone(),
        )),
        send_message: Arc::new(
            SendMessage::new(
                conversations.clone(),
                messages.clone(),
                clock.clone(),
                realtime.clone(),
            )
            .with_activity_tracking(activity.clone()),
        ),
        list_messages: Arc::new(ListMessages::new(conversations.clone(), messages.clone())),
        send_attachment: Arc::new(SendAttachment::new(
            conversations.clone(),
            messages.clone(),
            media,
            clock.clone(),
            realtime.clone(),
        )),
        reply_to_message: Arc::new(ReplyToMessage::new(
            conversations.clone(),
            messages.clone(),
            clock.clone(),
            realtime.clone(),
        )),
        forward_message: Arc::new(ForwardMessage::new(
            conversations.clone(),
            messages.clone(),
            clock.clone(),
            realtime.clone(),
        )),
        advance_read_state: Arc::new(AdvanceReadState::new(
            conversations.clone(),
            messages.clone(),
            engagement.clone(),
            clock.clone(),
            realtime.clone(),
        )),
        acknowledge_delivery: Arc::new(AcknowledgeDelivery::new(
            conversations.clone(),
            receipts,
            clock.clone(),
            realtime.clone(),
        )),
        publish_typing: Arc::new(PublishTyping::new(conversations.clone(), realtime.clone())),
        change_reaction: Arc::new(ChangeReaction::new(
            conversations.clone(),
            messages.clone(),
            engagement.clone(),
            clock.clone(),
            realtime.clone(),
        )),
        list_reactions: Arc::new(ListReactions::new(messages.clone(), engagement)),
        edit_message: Arc::new(EditMessage::new(
            messages.clone(),
            conversations.clone(),
            clock.clone(),
            realtime.clone(),
        )),
        delete_message: Arc::new(DeleteMessage::new(
            messages.clone(),
            conversations.clone(),
            clock.clone(),
            realtime.clone(),
        )),
        assign_conversation: Arc::new(AssignConversation::new(
            chat_assignments.clone(),
            team_members.clone(),
            clock.clone(),
        )),
        transfer_conversation: Arc::new(TransferConversation::new(
            chat_assignments.clone(),
            team_members.clone(),
        )),
        unassign_conversation: Arc::new(UnassignConversation::new(
            chat_assignments.clone(),
            team_members.clone(),
        )),
        resolve_conversation: Arc::new(ResolveConversation::new(
            chat_assignments.clone(),
            team_members.clone(),
        )),
        get_unassigned_chats: Arc::new(GetUnassignedChats::new(
            chat_assignments.clone(),
            team_members.clone(),
        )),
        get_my_assigned_chats: Arc::new(GetMyAssignedChats::new(chat_assignments)),
        get_team_workload: Arc::new(GetTeamWorkload::new(
            team_member_status.clone(),
            team_members.clone(),
        )),
        update_chat_availability: Arc::new(UpdateChatAvailability::new(
            team_member_status,
            team_members.clone(),
        )),
        start_location_sharing: Arc::new(StartLocationSharing::new(
            location_sessions.clone(),
            user_repo,
            conversations.clone(),
            realtime.clone(),
            clock.clone(),
        )),
        stop_location_sharing: Arc::new(StopLocationSharing::new(
            location_sessions.clone(),
            location_updates.clone(),
            realtime.clone(),
            clock.clone(),
        )),
        pause_location_sharing: Arc::new(PauseLocationSharing::new(location_sessions.clone())),
        resume_location_sharing: Arc::new(ResumeLocationSharing::new(
            location_sessions.clone(),
            clock.clone(),
        )),
        get_active_location_sessions: Arc::new(GetActiveLocationSessions::new(
            location_sessions.clone(),
            clock.clone(),
        )),
        send_location_update: Arc::new(SendLocationUpdate::new(
            location_sessions.clone(),
            location_updates.clone(),
            realtime.clone(),
            clock.clone(),
        )),
        get_location_history: Arc::new(GetLocationHistory::new(
            location_sessions,
            location_updates,
        )),
        send_instant_product_offer: Arc::new(SendInstantProductOffer::new(
            instant_product_offers.clone(),
            conversations.clone(),
            team_members.clone(),
            realtime.clone(),
            clock.clone(),
        )),
        get_instant_product_offer: Arc::new(GetInstantProductOffer::new(
            instant_product_offers.clone(),
        )),
        respond_to_instant_product_offer: Arc::new(RespondToInstantProductOffer::new(
            instant_product_offers.clone(),
            clock.clone(),
        )),
        convert_instant_product_offer: Arc::new(ConvertInstantProductOffer::new(
            instant_product_offers.clone(),
            products,
            team_members.clone(),
            clock.clone(),
        )),
        mark_instant_product_offer_converted: Arc::new(MarkInstantProductOfferConverted::new(
            instant_product_offers,
            team_members.clone(),
            clock.clone(),
        )),
        send_instant_service_offer: Arc::new(SendInstantServiceOffer::new(
            instant_service_offers.clone(),
            conversations.clone(),
            team_members.clone(),
            realtime.clone(),
            clock.clone(),
        )),
        get_instant_service_offer: Arc::new(GetInstantServiceOffer::new(
            instant_service_offers.clone(),
        )),
        respond_to_instant_service_offer: Arc::new(RespondToInstantServiceOffer::new(
            instant_service_offers,
            clock.clone(),
        )),
        start_chat_request: Arc::new(StartChatRequest::new(
            chat_requests.clone(),
            chat_request_candidates,
            team_members.clone(),
            realtime.clone(),
            clock.clone(),
        )),
        list_my_chat_requests: Arc::new(ListMyChatRequests::new(
            chat_requests.clone(),
            clock.clone(),
        )),
        list_incoming_chat_requests: Arc::new(ListIncomingChatRequests::new(
            chat_requests.clone(),
            clock.clone(),
        )),
        list_store_chat_requests: Arc::new(ListStoreChatRequests::new(
            chat_requests.clone(),
            team_members.clone(),
            clock.clone(),
        )),
        accept_chat_request: Arc::new(AcceptChatRequest::new(
            chat_requests.clone(),
            team_members.clone(),
            conversations,
            messages,
            realtime,
            clock.clone(),
        )),
        decline_chat_request: Arc::new(DeclineChatRequest::new(
            chat_requests.clone(),
            team_members.clone(),
            clock.clone(),
        )),
        get_chat_request_messages: Arc::new(GetChatRequestMessages::new(
            chat_requests.clone(),
            team_members,
        )),
        add_chat_request_message: Arc::new(AddChatRequestMessage::new(chat_requests, clock)),
    }
}

/// Production adapters shared by the calls and routing use cases.
///
/// Keeping these ports together lets the follow-up use-case wiring reuse the
/// exact same candidate repository and process-local bulk-dispatch signal
/// registry wherever those shared coordination points are required.
pub struct CallsAdapters {
    /// Persists and transitions calls and their channel-level races.
    pub calls: Arc<dyn CallRepository>,
    /// Durable offline-contact call lifecycle and room correlation.
    pub offline_contact_calls: Arc<dyn OfflineContactCallRepository>,
    /// Verifies LiveKit's body-bound webhook JWT.
    pub livekit_webhook_verifier: Arc<dyn LiveKitWebhookVerifier>,
    /// Sends the post-attempt SMS invitation.
    pub offline_call_invites: Arc<dyn OfflineCallInviteSender>,
    /// Persists call/chat-neutral instant-product offers.
    pub instant_product_offers: Arc<dyn CallInstantProductOfferRepository>,
    /// Reads catalog products presented during calls.
    pub products: Arc<dyn ProductRepository>,
    /// Persists live channel-participant presence.
    pub call_participants: Arc<dyn CallParticipantRepository>,
    /// Ranks eligible stores for immediate bulk dispatch.
    pub bulk_candidates: Arc<dyn BulkCandidateRanker>,
    /// Supplies the routing preview from the same candidate repository.
    pub routing_candidates: Arc<dyn RoutingCandidateSource>,
    /// Persists routed-call sessions and vendor attempts.
    pub routing_sessions: Arc<dyn RoutingSessionRepository>,
    /// Persists store call-waiting queue entries.
    pub call_queue: Arc<dyn CallQueueRepository>,
    /// Reads store-specific queue and call-waiting policy.
    pub store_call_settings: Arc<dyn StoreCallSettingsProvider>,
    /// Coordinates bulk dispatch completion inside this server process.
    pub bulk_dispatch_signals: Arc<dyn BulkDispatchSignalRegistry>,
    /// Atomically deduplicates PSTN fallback and reserves SIM capacity.
    pub pstn_dispatch_guard: Arc<dyn PstnDispatchGuard>,
    /// Publishes routing progress through the shared realtime transport.
    pub routing_events: Arc<dyn RoutingEventPublisher>,
    /// Mints LiveKit room tokens and performs SIP dial-out.
    pub sfu: Arc<dyn SfuProvider>,
    /// Delivers incoming-call pushes through the configured platform provider.
    pub push: Arc<dyn PushSender>,
    /// Reads stores needed by call authorization and dispatch.
    pub stores: Arc<dyn StoreRepository>,
    /// Reads store membership needed by call authorization and dispatch.
    pub store_team_members: Arc<dyn StoreTeamMemberRepository>,
    /// Reads registered devices targeted by incoming-call push delivery.
    pub device_tokens: Arc<dyn DeviceTokenRepository>,
    /// Reads call participants and store owners.
    pub users: Arc<dyn UserRepository>,
    /// Supplies a shared source of wall-clock time to call use cases.
    pub clock: Arc<dyn Clock>,
}

/// Construct every production adapter needed by the calls composition root.
///
/// The concrete realtime adapter is accepted so routing publication can reuse
/// its existing auto-reconnecting Redis publisher. The PSTN guard opens the
/// separate connection manager required by its own constructor.
///
/// # Errors
///
/// Returns [`DomainError`] when Redis cannot be reached, Firebase credentials
/// cannot be decoded, or configured APNs credentials cannot construct a VoIP
/// sender.
pub async fn build_calls_adapters(
    config: &Config,
    pool: PgPool,
    realtime: Arc<RedisRealtimeAdapter>,
) -> Result<CallsAdapters, DomainError> {
    let calls: Arc<dyn CallRepository> = Arc::new(PgCallRepository::new(pool.clone()));
    let offline_contact_calls: Arc<dyn OfflineContactCallRepository> =
        Arc::new(PgOfflineContactCallRepository::new(pool.clone()));
    let livekit_webhook_verifier: Arc<dyn LiveKitWebhookVerifier> =
        Arc::new(LiveKitSignedWebhookVerifier::new(
            config.livekit_api_key.expose_secret().to_string(),
            config.livekit_api_secret.expose_secret().to_string(),
        ));
    let offline_call_invites: Arc<dyn OfflineCallInviteSender> = Arc::new(TermiiOtpSender::new(
        reqwest::Client::new(),
        config.termii_base_url.clone(),
        config.termii_api_key.expose_secret().to_string(),
        config.termii_sender_id.clone(),
        config.termii_channel.clone(),
    ));
    let call_participants: Arc<dyn CallParticipantRepository> =
        Arc::new(PgCallParticipantRepository::new(pool.clone()));

    let candidates = Arc::new(PgCandidateRepository::new(pool.clone()));
    let bulk_candidates: Arc<dyn BulkCandidateRanker> = candidates.clone();
    let routing_candidates: Arc<dyn RoutingCandidateSource> = candidates;

    let routing_sessions: Arc<dyn RoutingSessionRepository> =
        Arc::new(PgRoutingSessionRepository::new(pool.clone()));
    let call_queue: Arc<dyn CallQueueRepository> =
        Arc::new(PgCallQueueRepository::new(pool.clone()));
    let store_call_settings: Arc<dyn StoreCallSettingsProvider> =
        Arc::new(PgStoreCallSettingsProvider::new(pool.clone()));

    let bulk_dispatch_signals: Arc<dyn BulkDispatchSignalRegistry> =
        Arc::new(InMemoryBulkDispatchSignalRegistry::new());
    let sim_ids = (1..=8)
        .map(|number| format!("sim{number}"))
        .filter(|sim| config.sip_trunk_map.route(sim).is_ok())
        .collect();
    let pstn_dispatch_guard: Arc<dyn PstnDispatchGuard> = Arc::new(
        RedisPstnDispatchGuard::connect(
            &config.redis_url,
            &config.pstn_dispatch_guard_key_prefix,
            sim_ids,
            std::time::Duration::from_secs(config.pstn_dispatch_guard_dedup_ttl_secs),
            std::time::Duration::from_secs(config.pstn_dispatch_guard_reservation_ttl_secs),
            config.pstn_dispatch_guard_capacity_per_sim,
        )
        .await?,
    );
    let routing_events: Arc<dyn RoutingEventPublisher> =
        Arc::new(RedisRoutingEventPublisher::new(realtime));

    let livekit_client = LiveKitClient::new(
        config.livekit_server_url.clone(),
        config.livekit_api_key.expose_secret(),
        config.livekit_api_secret.expose_secret(),
    )
    .expect("Config::build validates LIVEKIT_SERVER_URL uses a websocket scheme");
    let room_token_config = RoomTokenIssuerConfig::new(
        config.livekit_api_key.expose_secret(),
        config.livekit_api_secret.expose_secret(),
        std::time::Duration::from_secs(config.livekit_room_token_ttl_secs),
    )
    .expect("Config::build validates LiveKit credentials and room-token TTL");
    let sfu: Arc<dyn SfuProvider> = Arc::new(LiveKitSfuProvider::new(
        livekit_client,
        RoomTokenIssuer::new(room_token_config),
        config.sip_trunk_map.clone(),
    ));

    let service_account = FirebaseServiceAccount::parse_base64(
        config.firebase_service_account_json_base64.expose_secret(),
    )
    .map_err(|error| {
        DomainError::PushDeliveryFailed(format!(
            "invalid Firebase service account configuration: {error}"
        ))
    })?;
    let fcm = FcmPushSender::new(
        reqwest::Client::new(),
        service_account,
        "https://fcm.googleapis.com".to_string(),
    );
    let push: Arc<dyn PushSender> = match (
        &config.apns_key_id,
        &config.apns_team_id,
        &config.apns_bundle_id,
        &config.apns_private_key,
        config.apns_environment,
    ) {
        (Some(key_id), Some(team_id), Some(bundle_id), Some(private_key), Some(environment)) => {
            let apns = ApnsVoipSender::new(
                ApnsCredentials {
                    key_id: key_id.clone(),
                    team_id: team_id.clone(),
                    bundle_id: bundle_id.clone(),
                    private_key: private_key.expose_secret().to_string(),
                },
                environment,
                std::time::Duration::from_secs(config.apns_request_timeout_secs),
            )?;
            Arc::new(PlatformPushSender::new(fcm, apns))
        }
        (None, None, None, None, None) => Arc::new(fcm),
        _ => {
            return Err(DomainError::PushDeliveryFailed(
                "APNs configuration must be either complete or absent".to_string(),
            ));
        }
    };

    Ok(CallsAdapters {
        calls,
        offline_contact_calls,
        livekit_webhook_verifier,
        offline_call_invites,
        instant_product_offers: Arc::new(PgCallInstantProductOfferRepository::new(pool.clone())),
        products: Arc::new(PgProductRepository::new(pool.clone())),
        call_participants,
        bulk_candidates,
        routing_candidates,
        routing_sessions,
        call_queue,
        store_call_settings,
        bulk_dispatch_signals,
        pstn_dispatch_guard,
        routing_events,
        sfu,
        push,
        stores: Arc::new(PgStoreRepository::new(pool.clone())),
        store_team_members: Arc::new(PgStoreTeamMemberRepository::new(pool.clone())),
        device_tokens: Arc::new(PgDeviceTokenRepository::new(pool.clone())),
        users: Arc::new(PgUserRepository::new(pool)),
        clock: Arc::new(SystemClock),
    })
}

/// Call and routing use cases served by HTTP handlers and background workers.
///
/// Raw initiation, queue admission, and bulk dispatch remain private inside
/// [`InitiateCallWorkflow`], keeping that facade as the only supported call
/// initiation entry point.
pub struct CallsServices {
    /// Initiates direct, store, or bulk calls through the complete workflow.
    pub initiate_call_workflow: Arc<InitiateCallWorkflow>,
    /// Accepts a direct or bulk call attempt.
    pub accept_call: Arc<AcceptCall>,
    /// Declines a direct or bulk call attempt.
    pub decline_call: Arc<DeclineCall>,
    /// Terminates a live call or signals an active bulk dispatch.
    pub end_call: Arc<EndCall>,
    /// Signals that the active bulk candidate is reviewing the call.
    pub mark_reviewing: Arc<MarkReviewing>,
    /// Lists a user's call history.
    pub get_call_history: Arc<GetCallHistory>,
    /// Reads one participant-scoped call session.
    pub get_call_session: Arc<GetCallSession>,
    /// Connects one authenticated participant to call presence.
    pub join_call: Arc<JoinCall>,
    /// Disconnects one participant and ends an empty call.
    pub leave_call: Arc<LeaveCall>,
    /// Lists connected participants for an authorized caller.
    pub list_call_participants: Arc<ListCallParticipants>,
    /// Presents a product during a live call.
    pub send_call_instant_product: Arc<SendCallInstantProduct>,
    /// Reads a participant-authorized instant-product offer.
    pub get_call_instant_product_offer: Arc<GetCallInstantProductOffer>,
    /// Records a recipient's offer response.
    pub respond_to_call_instant_product_offer: Arc<RespondToCallInstantProductOffer>,
    /// Starts an offline-contact call from typed WS dispatch.
    pub start_offline_contact_call: Arc<StartOfflineContactCall>,
    /// Processes the public signature-verified LiveKit webhook.
    pub handle_livekit_webhook: Arc<HandleLiveKitWebhook>,
    /// Replaces a bulk call's questionnaire.
    pub update_questionnaire: Arc<UpdateQuestionnaire>,
    /// Typed ephemeral calculator sharing on an accepted channel.
    pub share_calculator: Arc<kudicall_app::calls::share_calculator::ShareCalculator>,
    /// Cancels a caller-owned queued call.
    pub cancel_queued_call: Arc<CancelQueuedCall>,
    /// Connects the next queued caller to a store recipient.
    pub connect_queued_call: Arc<ConnectQueuedCall>,
    /// Reads a queued call's current position.
    pub get_queue_position: Arc<GetQueuePosition>,
    /// Claims PSTN fallback capacity and dials through LiveKit SIP.
    pub trigger_pstn_fallback: Arc<TriggerPstnFallback>,
    /// Builds and persists a stable routed-call candidate preview.
    pub preview_batch_candidates: Arc<PreviewBatchCandidates>,
    /// Reads a customer-scoped routed-call batch.
    pub get_batch_state: Arc<GetBatchState>,
    /// Activates a previewed batch and rings its first candidate.
    pub start_batch_dispatch: Arc<StartBatchDispatch>,
    /// Accepts the current routed-call attempt atomically.
    pub accept_dispatch_attempt: Arc<AcceptDispatchAttempt>,
    /// Declines the current routed-call attempt and advances the batch.
    pub decline_dispatch_attempt: Arc<DeclineDispatchAttempt>,
    /// Marks the current routed-call attempt as under review.
    pub mark_dispatch_attempt_reviewing: Arc<MarkDispatchAttemptReviewing>,
    /// Settles a due routed-call attempt timeout and advances the batch.
    pub handle_dispatch_timeout: Arc<HandleDispatchTimeout>,
}

/// Build every calls and routing use case from one production adapter bundle.
///
/// The realtime publisher is passed separately because call use cases publish
/// the general realtime event model, while [`CallsAdapters::routing_events`]
/// adapts routing-specific events onto the same transport.
pub fn build_calls(
    config: &Config,
    adapters: CallsAdapters,
    realtime: Arc<dyn RealtimePublisher>,
    activity: Arc<RecordActivityEvent>,
) -> CallsServices {
    let CallsAdapters {
        calls,
        offline_contact_calls,
        livekit_webhook_verifier,
        offline_call_invites,
        instant_product_offers,
        products,
        call_participants,
        bulk_candidates,
        routing_candidates,
        routing_sessions,
        call_queue,
        store_call_settings,
        bulk_dispatch_signals,
        pstn_dispatch_guard,
        routing_events,
        sfu,
        push,
        stores,
        store_team_members,
        device_tokens,
        users,
        clock,
    } = adapters;

    let initiate_call = Arc::new(InitiateCall::new(
        calls.clone(),
        stores.clone(),
        store_team_members.clone(),
        bulk_candidates,
        sfu.clone(),
        push.clone(),
        device_tokens.clone(),
        realtime.clone(),
        clock.clone(),
    ));
    let enqueue_call = Arc::new(EnqueueCallIfNeeded::new(
        call_queue.clone(),
        store_call_settings,
        clock.clone(),
    ));
    let run_bulk_dispatch = Arc::new(RunBulkDispatch::new(
        calls.clone(),
        bulk_dispatch_signals.clone(),
        sfu.clone(),
        push,
        device_tokens,
        realtime.clone(),
        clock.clone(),
    ));
    let initiate_call_workflow = Arc::new(InitiateCallWorkflow::new(
        initiate_call,
        enqueue_call,
        run_bulk_dispatch,
        std::time::Duration::from_secs(config.bulk_dispatch_vendor_timeout_secs),
    ));
    let end_call = Arc::new(
        EndCall::new(
            calls.clone(),
            bulk_dispatch_signals.clone(),
            realtime.clone(),
            clock.clone(),
        )
        .with_activity_tracking(activity),
    );
    let start_offline_contact_call = Arc::new(StartOfflineContactCall::new(
        offline_contact_calls.clone(),
        pstn_dispatch_guard.clone(),
        sfu.clone(),
        clock.clone(),
    ));
    let handle_livekit_webhook = Arc::new(HandleLiveKitWebhook::new(
        livekit_webhook_verifier,
        offline_contact_calls,
        sfu.clone(),
        realtime.clone(),
        offline_call_invites,
        clock.clone(),
        std::time::Duration::from_secs(config.offline_call_max_secs),
    ));

    CallsServices {
        start_offline_contact_call,
        handle_livekit_webhook,
        initiate_call_workflow,
        accept_call: Arc::new(AcceptCall::new(
            calls.clone(),
            bulk_dispatch_signals.clone(),
            sfu.clone(),
            realtime.clone(),
            clock.clone(),
        )),
        decline_call: Arc::new(DeclineCall::new(
            calls.clone(),
            bulk_dispatch_signals.clone(),
            realtime.clone(),
            clock.clone(),
        )),
        end_call: end_call.clone(),
        mark_reviewing: Arc::new(MarkReviewing::new(calls.clone(), bulk_dispatch_signals)),
        get_call_history: Arc::new(GetCallHistory::new(calls.clone())),
        get_call_session: Arc::new(GetCallSession::new(calls.clone(), sfu.clone())),
        join_call: Arc::new(JoinCall::new(
            calls.clone(),
            call_participants.clone(),
            clock.clone(),
        )),
        leave_call: Arc::new(LeaveCall::new(
            calls.clone(),
            call_participants.clone(),
            end_call,
            clock.clone(),
        )),
        list_call_participants: Arc::new(ListCallParticipants::new(
            calls.clone(),
            call_participants,
        )),
        send_call_instant_product: Arc::new(SendCallInstantProduct::new(
            calls.clone(),
            products,
            store_team_members.clone(),
            instant_product_offers.clone(),
            clock.clone(),
        )),
        get_call_instant_product_offer: Arc::new(GetCallInstantProductOffer::new(
            instant_product_offers.clone(),
        )),
        respond_to_call_instant_product_offer: Arc::new(RespondToCallInstantProductOffer::new(
            instant_product_offers,
            clock.clone(),
        )),
        share_calculator: Arc::new(kudicall_app::calls::share_calculator::ShareCalculator::new(
            calls.clone(),
            realtime.clone(),
        )),
        update_questionnaire: Arc::new(UpdateQuestionnaire::new(calls.clone(), realtime)),
        cancel_queued_call: Arc::new(CancelQueuedCall::new(call_queue.clone(), clock.clone())),
        connect_queued_call: Arc::new(ConnectQueuedCall::new(call_queue.clone(), clock.clone())),
        get_queue_position: Arc::new(GetQueuePosition::new(call_queue)),
        trigger_pstn_fallback: Arc::new(TriggerPstnFallback::new(
            calls,
            users,
            pstn_dispatch_guard,
            sfu,
            clock.clone(),
        )),
        preview_batch_candidates: Arc::new(PreviewBatchCandidates::new(
            routing_candidates,
            routing_sessions.clone(),
            clock.clone(),
        )),
        get_batch_state: Arc::new(GetBatchState::new(routing_sessions.clone())),
        start_batch_dispatch: Arc::new(StartBatchDispatch::new(
            routing_sessions.clone(),
            stores.clone(),
            store_team_members.clone(),
            routing_events.clone(),
            clock.clone(),
        )),
        accept_dispatch_attempt: Arc::new(AcceptDispatchAttempt::new(
            routing_sessions.clone(),
            routing_events.clone(),
            clock.clone(),
        )),
        decline_dispatch_attempt: Arc::new(DeclineDispatchAttempt::new(
            routing_sessions.clone(),
            stores.clone(),
            store_team_members.clone(),
            routing_events.clone(),
            clock.clone(),
        )),
        mark_dispatch_attempt_reviewing: Arc::new(MarkDispatchAttemptReviewing::new(
            routing_sessions.clone(),
            routing_events.clone(),
            clock.clone(),
        )),
        handle_dispatch_timeout: Arc::new(HandleDispatchTimeout::new(
            routing_sessions,
            stores,
            store_team_members,
            routing_events,
            clock,
        )),
    }
}

/// The wallet use cases the HTTP layer serves, built with real adapters.
pub struct WalletServices {
    /// `POST /v1/wallet/transfer`.
    pub transfer_funds: Arc<TransferFunds>,
    /// `POST /v1/messaging/conversations/{id}/transfers`.
    pub transfer_money: Arc<TransferMoney>,
    /// `POST /v1/wallet/fund`.
    pub start_funding: Arc<StartFunding>,
    /// `GET /v1/wallet/balance`.
    pub get_balance: Arc<GetBalance>,
    /// `POST /v1/wallet/withdraw`.
    pub withdraw_funds: Arc<WithdrawFunds>,
    /// `POST /v1/webhooks/paystack`.
    pub handle_paystack_webhook: Arc<HandlePaystackWebhook>,
    /// `POST /v1/webhooks/monnify`.
    pub handle_monnify_webhook: Arc<HandleMonnifyWebhook>,
    /// The outbox worker's dispatch step. Not reachable from any route —
    /// `http::run` drives it on an interval, the same way `run_migrate` is a
    /// mode rather than a handler.
    pub dispatch_outbox_payouts: Arc<DispatchOutboxPayouts>,
    /// Delivers committed chat transfers into their conversation timelines.
    pub dispatch_chat_transfer_messages: Arc<DispatchChatTransferMessages>,
    /// The Paystack reconciliation job (P9-01/03/04/05). Not reachable from
    /// any route — `http::run` drives it on an interval, same shape as
    /// `dispatch_outbox_payouts`.
    pub reconcile_paystack_transactions: Arc<ReconcilePaystackTransactions>,
    /// The Monnify reconciliation job (P9-02/03/04/05). Same shape as
    /// `reconcile_paystack_transactions`, driven from the ledger's own
    /// withdrawal records rather than a provider list.
    pub reconcile_monnify_disbursements: Arc<ReconcileMonnifyDisbursements>,
    /// The Stellar USDC rail. `None` unless `STELLAR_ENABLED=true`.
    pub stellar: Option<StellarServices>,
}

/// The Stellar rail's use cases, the locks that keep their background passes to one
/// replica at a time, and the timing they run on.
///
/// None of the three jobs is reachable from a route: `http::run` drives them on an
/// interval, the same way it drives the outbox worker. The API endpoints that *start* a
/// deposit or withdrawal arrive in a later step.
pub struct StellarServices {
    /// Opens a deposit: allocates the memo and returns where to send the USDC.
    pub start_stellar_funding: Arc<StartStellarFunding>,
    /// Reads the next page of payments to the platform account and handles each one.
    pub poll_stellar_deposits: Arc<PollStellarDeposits>,
    /// Sends queued payouts. `None` when the rail is deposit-only (no signing key).
    pub dispatch_stellar_payouts: Option<Arc<DispatchStellarPayouts>>,
    /// Diffs Horizon against the ledger.
    pub reconcile_stellar_payments: Arc<ReconcileStellarPayments>,
    /// Held by whichever replica is polling deposits.
    pub deposit_lock: PgAdvisoryLock,
    /// Held by whichever replica is sending payouts: every payout takes the next
    /// sequence number on one account, so two senders would collide.
    pub payout_lock: PgAdvisoryLock,
    /// Held by whichever replica is reconciling.
    pub reconciliation_lock: PgAdvisoryLock,
    /// Intervals, windows and limits from configuration.
    pub timing: StellarTiming,
}

/// How often the Stellar passes run, and how much each may do.
#[derive(Debug, Clone, Copy)]
pub struct StellarTiming {
    /// Pause between deposit polls.
    pub deposit_poll_interval: std::time::Duration,
    /// Pause between payout passes.
    pub payout_poll_interval: std::time::Duration,
    /// Pause between reconciliation passes.
    pub reconciliation_interval: std::time::Duration,
    /// How far back each reconciliation looks.
    pub reconciliation_window: chrono::Duration,
    /// Most pages one deposit poll reads before yielding.
    pub max_pages_per_poll: usize,
    /// Most payouts one pass sends.
    pub payout_batch_size: u32,
}

/// What `build_stellar` needs from the surrounding wallet wiring. The Stellar rail
/// shares the Paystack and Monnify rails' unit of work, ledger and outbox: one ledger,
/// however the money arrives.
struct StellarDeps {
    unit_of_work: Arc<dyn WalletUnitOfWork>,
    ledger: Arc<dyn LedgerRepository>,
    outbox: Arc<dyn Outbox>,
    intents: Arc<dyn FundingIntentRepository>,
    users: Arc<dyn UserRepository>,
    fund_wallet: Arc<FundWallet>,
    issues: Arc<dyn ReconciliationIssueRepository>,
    realtime: Arc<dyn kudicall_domain::realtime::RealtimePublisher>,
    clock: Arc<SystemClock>,
    outbox_backoff: OutboxBackoff,
}

/// Build the Stellar rail from validated settings.
///
/// Every `expect` below restates something `Config::build` already refused to boot
/// without: addresses checksum-verified, the signing key proven to control the platform
/// account, the fee non-negative. They are unreachable on a `Config` this process was
/// allowed to start with.
fn build_stellar(
    settings: &crate::config::StellarSettings,
    pool: PgPool,
    deps: StellarDeps,
) -> StellarServices {
    // A client with timeouts. `reqwest::Client::new()` has none, and a Horizon that
    // accepts a connection and then says nothing would hold a worker — and the
    // advisory lock and database connection it is holding — until the process died.
    let http = reqwest::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(5))
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .expect("a client with only timeouts configured always builds");

    let horizon = Arc::new(HorizonClient::new(
        http,
        HorizonConfig {
            base_url: settings.horizon_url.clone(),
        },
        settings.platform_account.clone(),
    ));

    let policy = StellarDepositPolicy::new(
        settings.platform_account.clone(),
        settings.usdc_issuer.clone(),
    );
    let stellar_intents: Arc<dyn kudicall_domain::wallet::port::StellarFundingIntents> =
        Arc::new(PgStellarFundingIntents::new(pool.clone()));
    let observations: Arc<dyn kudicall_domain::wallet::port::StellarObservedPaymentStore> =
        Arc::new(PgStellarObservedPaymentStore::new(pool.clone()));

    let credit = Arc::new(CreditStellarDeposit::new(
        policy.clone(),
        stellar_intents.clone(),
        deps.intents,
        observations.clone(),
        deps.fund_wallet,
        deps.clock.clone(),
    ));
    let poll_stellar_deposits = Arc::new(PollStellarDeposits::new(
        settings.platform_account.clone(),
        horizon.clone(),
        Arc::new(PgStellarWatcherCursorStore::new(pool.clone())),
        credit,
    ));
    let start_stellar_funding = Arc::new(StartStellarFunding::new(
        stellar_intents,
        deps.users,
        policy,
        Arc::new(RandomMemoSource),
        deps.clock.clone(),
    ));
    let reconcile_stellar_payments = Arc::new(ReconcileStellarPayments::new(
        horizon.clone(),
        observations,
        deps.ledger.clone(),
        deps.issues,
        deps.clock.clone(),
    ));

    let dispatch_stellar_payouts = settings.payouts.as_ref().map(|payouts| {
        let signer = SecretKeySigner::from_seed(&payouts.signing_key, &settings.platform_account)
            .expect("Config::build proved the signing key controls the platform account");
        let sender = HorizonPayoutSender::new(
            horizon.clone(),
            Arc::new(PgStellarPayoutEnvelopeStore::new(pool.clone())),
            Arc::new(signer),
            deps.clock.clone(),
            StellarPayoutConfig {
                platform_account: settings.platform_account.clone(),
                usdc_issuer: settings.usdc_issuer.clone(),
                network_passphrase: settings.network.passphrase().to_string(),
                fee_stroops: settings.network_fee_stroops,
                validity: chrono::Duration::seconds(i64::from(settings.tx_validity_secs)),
            },
        )
        .expect("Config::build verified both addresses and the signer's account");

        Arc::new(DispatchStellarPayouts::new(
            deps.outbox.clone(),
            Arc::new(sender),
            deps.ledger.clone(),
            deps.unit_of_work.clone(),
            deps.outbox_backoff,
            deps.clock.clone(),
            deps.realtime.clone(),
        ))
    });

    StellarServices {
        start_stellar_funding,
        poll_stellar_deposits,
        dispatch_stellar_payouts,
        reconcile_stellar_payments,
        deposit_lock: PgAdvisoryLock::new(pool.clone(), lock_keys::STELLAR_DEPOSIT_WATCHER),
        payout_lock: PgAdvisoryLock::new(pool.clone(), lock_keys::STELLAR_PAYOUT_DISPATCHER),
        reconciliation_lock: PgAdvisoryLock::new(pool, lock_keys::STELLAR_RECONCILIATION),
        timing: StellarTiming {
            deposit_poll_interval: std::time::Duration::from_secs(
                settings.deposit_poll_interval_secs,
            ),
            payout_poll_interval: std::time::Duration::from_secs(
                settings.payout_poll_interval_secs,
            ),
            reconciliation_interval: std::time::Duration::from_secs(
                settings.reconciliation_interval_secs,
            ),
            reconciliation_window: chrono::Duration::hours(settings.reconciliation_window_hours),
            max_pages_per_poll: settings.max_pages_per_poll,
            payout_batch_size: settings.payout_batch_size,
        },
    }
}

/// Build the wallet use cases with real adapters.
///
/// Two surfaces come out of the same pool and the difference matters: the
/// balance read goes through [`PgWalletRepository`], which answers questions,
/// while every movement goes through [`PgWalletUnitOfWork`], which holds one
/// transaction across the claim, the locks, the entries and the snapshots.
///
/// `FundWallet` is built here but reachable only from the webhook — no route
/// credits a wallet on a caller's say-so. The provider's signature is the only
/// thing that starts that path.
/// The KYC use cases.
pub struct KycServices {
    /// `POST /v1/kyc/bvn/verify`.
    pub verify_bvn: Arc<VerifyBvn>,
    /// `GET /v1/kyc/status`.
    pub check_kyc_status: Arc<CheckKycStatus>,
}

/// Build the KYC use cases. Reuses the same Paystack bearer credential the
/// wallet's charge client uses — the BVN resolve endpoint is a separate
/// Paystack identity API from disbursement, not a second Paystack account.
pub fn build_kyc(config: &Config, pool: PgPool) -> KycServices {
    let clock = Arc::new(SystemClock);
    let repository: Arc<dyn kudicall_domain::kyc::KycRepository> =
        Arc::new(PgKycRepository::new(pool));
    let verifier: Arc<dyn kudicall_domain::kyc::BvnVerifier> = Arc::new(PaystackBvnVerifier::new(
        reqwest::Client::new(),
        PaystackBvnConfig {
            base_url: config.paystack_base_url.clone(),
            secret_key: config.paystack_secret_key.clone(),
        },
    ));
    let hasher: Arc<dyn kudicall_domain::kyc::KycIdentifierHasher> =
        Arc::new(Argon2KycIdentifierHasher);
    KycServices {
        verify_bvn: Arc::new(VerifyBvn::new(repository.clone(), verifier, hasher, clock)),
        check_kyc_status: Arc::new(CheckKycStatus::new(repository)),
    }
}

pub fn build_wallet(
    config: &Config,
    pool: PgPool,
    realtime: Arc<dyn kudicall_domain::realtime::RealtimePublisher>,
) -> WalletServices {
    let clock = Arc::new(SystemClock);
    let pool_for_users = pool.clone();
    let pool_for_stellar = pool.clone();
    let unit_of_work: Arc<dyn WalletUnitOfWork> = Arc::new(PgWalletUnitOfWork::new(pool.clone()));
    let wallets: Arc<dyn WalletRepository> = Arc::new(PgWalletRepository::new(pool.clone()));
    let intents: Arc<dyn FundingIntentRepository> =
        Arc::new(PgFundingIntentRepository::new(pool.clone()));
    let ledger: Arc<dyn LedgerRepository> = Arc::new(PgLedgerRepository::new(pool.clone()));
    let outbox: Arc<dyn Outbox> = Arc::new(PgOutbox::new(pool.clone()));
    let conversations: Arc<dyn ConversationRepository> =
        Arc::new(PgConversationRepository::new(pool.clone()));
    let chat_transfer_deliveries = Arc::new(PgChatTransferDeliveryRepository::new(pool.clone()));
    let pool_for_reconciliation = pool.clone();
    let events: Arc<dyn WebhookEventStore> = Arc::new(PgWebhookEventStore::new(pool));
    let gateway: Arc<dyn ChargeWebhookGateway> = Arc::new(PaystackWebhookGateway::new(
        config.paystack_secret_key.clone(),
    ));
    let payout_gateway: Arc<dyn PayoutWebhookGateway> = Arc::new(MonnifyWebhookGateway::new(
        config.monnify_secret_key.clone(),
    ));
    // The same secret key on both halves of funding: it is Paystack's bearer
    // token outbound and the HMAC key inbound.
    let charges: Arc<dyn ChargeProvider> = Arc::new(PaystackChargeClient::new(
        reqwest::Client::new(),
        PaystackConfig {
            base_url: config.paystack_base_url.clone(),
            secret_key: config.paystack_secret_key.clone(),
            callback_url: config.paystack_callback_url.clone(),
        },
    ));
    let users: Arc<dyn UserRepository> = Arc::new(PgUserRepository::new(pool_for_users));

    let payout_provider: Arc<dyn PayoutProvider> = Arc::new(MonnifyPayoutProvider::new(
        reqwest::Client::new(),
        MonnifyConfig {
            base_url: config.monnify_base_url.clone(),
            api_key: config.monnify_api_key.clone(),
            secret_key: config.monnify_secret_key.clone(),
            source_account_number: config.monnify_source_account_number.clone(),
        },
        clock.clone(),
    ));
    // Config::build refuses a zero value for all three, so a `NonZeroU32`
    // conversion here can only fail on a Config this process never should
    // have booted with.
    let outbox_backoff = OutboxBackoff::new(
        NonZeroU32::new(config.outbox_backoff_base_secs)
            .expect("Config::build validates outbox_backoff_base_secs is non-zero"),
        NonZeroU32::new(config.outbox_backoff_max_secs)
            .expect("Config::build validates outbox_backoff_max_secs is non-zero"),
        NonZeroU32::new(config.outbox_backoff_max_attempts)
            .expect("Config::build validates outbox_backoff_max_attempts is non-zero"),
    );
    let dispatch_outbox_payouts = Arc::new(DispatchOutboxPayouts::new(
        outbox.clone(),
        payout_provider,
        ledger.clone(),
        unit_of_work.clone(),
        outbox_backoff,
        clock.clone(),
        realtime.clone(),
    ));
    let dispatch_chat_transfer_messages = Arc::new(DispatchChatTransferMessages::new(
        outbox.clone(),
        chat_transfer_deliveries,
        outbox_backoff,
        clock.clone(),
        realtime.clone(),
    ));

    // Validated by `Config::build`: scale (`Money::new`) and non-negativity
    // are both checked there, so a bad env value fails the boot with an
    // env-var-shaped message rather than surfacing as a panic here.
    let withdrawal_fee = WithdrawalFee::flat(
        Money::new(config.withdrawal_fee_ngn, Currency::Ngn)
            .expect("Config::build validates the withdrawal fee's scale"),
    )
    .expect("Config::build validates the withdrawal fee is non-negative");

    let fund_wallet = Arc::new(FundWallet::new(
        unit_of_work.clone(),
        clock.clone(),
        realtime.clone(),
    ));
    let handle_monnify_webhook = Arc::new(HandleMonnifyWebhook::new(
        payout_gateway,
        events.clone(),
        ledger.clone(),
        outbox.clone(),
        unit_of_work.clone(),
        clock.clone(),
        realtime.clone(),
    ));

    let issues: Arc<dyn ReconciliationIssueRepository> = Arc::new(
        PgReconciliationIssueRepository::new(pool_for_reconciliation),
    );

    // Built here, not in a function of its own at the call site, because it shares this
    // wiring's unit of work, ledger and outbox: one ledger however the money arrives.
    let stellar = config.stellar.as_ref().map(|settings| {
        build_stellar(
            settings,
            pool_for_stellar,
            StellarDeps {
                unit_of_work: unit_of_work.clone(),
                ledger: ledger.clone(),
                outbox: outbox.clone(),
                intents: intents.clone(),
                users: users.clone(),
                fund_wallet: fund_wallet.clone(),
                issues: issues.clone(),
                realtime: realtime.clone(),
                clock: clock.clone(),
                outbox_backoff,
            },
        )
    });
    let paystack_fetcher: Arc<dyn PaystackTransactionFetcher> =
        Arc::new(PaystackReconciliationClient::new(
            reqwest::Client::new(),
            PaystackReconciliationConfig {
                base_url: config.paystack_base_url.clone(),
                secret_key: config.paystack_secret_key.clone(),
            },
        ));
    let reconcile_paystack_transactions = Arc::new(ReconcilePaystackTransactions::new(
        paystack_fetcher,
        ledger.clone(),
        issues.clone(),
        clock.clone(),
    ));

    let monnify_fetcher: Arc<dyn MonnifyDisbursementFetcher> =
        Arc::new(MonnifyReconciliationClient::new(
            reqwest::Client::new(),
            MonnifyReconciliationConfig {
                base_url: config.monnify_base_url.clone(),
                api_key: config.monnify_api_key.clone(),
                secret_key: config.monnify_secret_key.clone(),
            },
            clock.clone(),
        ));
    let reconcile_monnify_disbursements = Arc::new(ReconcileMonnifyDisbursements::new(
        monnify_fetcher,
        ledger,
        issues,
        clock.clone(),
    ));

    let transfer_funds = Arc::new(TransferFunds::new(
        unit_of_work.clone(),
        clock.clone(),
        realtime.clone(),
    ));
    let transfer_money = Arc::new(TransferMoney::new(conversations, transfer_funds.clone()));

    // Sending USDC is switched on only when the rail has a signing key and a price.
    let mut withdraw_funds = WithdrawFunds::new(
        unit_of_work.clone(),
        withdrawal_fee,
        clock.clone(),
        realtime.clone(),
    );
    if let Some(stellar) = config.stellar.as_ref() {
        if let Some(payouts) = stellar.payouts.as_ref() {
            withdraw_funds = withdraw_funds.with_stellar(
                WithdrawalFee::flat(
                    Money::new(payouts.withdrawal_fee_usd, Currency::Usd)
                        .expect("Config::build validates the USD fee's scale"),
                )
                .expect("Config::build validates the USD fee is non-negative"),
                stellar.platform_account.clone(),
            );
        }
    }

    WalletServices {
        withdraw_funds: Arc::new(withdraw_funds),
        transfer_funds,
        transfer_money,
        start_funding: Arc::new(StartFunding::new(
            intents.clone(),
            users,
            charges,
            clock.clone(),
        )),
        get_balance: Arc::new(GetBalance::new(wallets)),
        handle_paystack_webhook: Arc::new(HandlePaystackWebhook::new(
            gateway,
            events,
            intents,
            fund_wallet,
            clock,
        )),
        handle_monnify_webhook,
        dispatch_outbox_payouts,
        dispatch_chat_transfer_messages,
        reconcile_paystack_transactions,
        reconcile_monnify_disbursements,
        stellar,
    }
}

/// The catalog use cases the HTTP layer serves, built with real adapters.
pub struct CatalogServices {
    /// `GET /v1/keywords`.
    pub list_keywords: Arc<ListKeywords>,
    /// `POST /v1/keywords/{id}/favourite`.
    pub favourite_keyword: Arc<FavouriteKeyword>,
    /// `DELETE /v1/keywords/{id}/favourite`.
    pub unfavourite_keyword: Arc<UnfavouriteKeyword>,
    /// `GET /v1/keywords/favourites`.
    pub list_favourite_keywords: Arc<ListFavouriteKeywords>,
    /// Client keyword browse and detail reads.
    pub browse_catalog: Arc<BrowseCatalog>,
    /// Keyword click analytics.
    pub record_keyword_click: Arc<RecordKeywordClick>,
    /// Client keyword proposals.
    pub suggest_keyword: Arc<SuggestKeyword>,
    /// Caller keyword preference reads and toggles.
    pub keyword_preferences: Arc<KeywordPreferences>,
    /// Canonical product discovery.
    pub search_products: Arc<SearchProducts>,
    /// Store recommendation selection.
    pub recommend_stores: Arc<RecommendStores>,
}

/// Build all catalog use cases with real adapters. No `Config` needed —
/// mirrors `build_addresses`/`build_messaging`.
pub fn build_catalog(pool: PgPool) -> CatalogServices {
    let keywords: Arc<dyn KeywordRepository> = Arc::new(PgKeywordRepository::new(pool.clone()));
    let favourites: Arc<dyn KeywordFavouriteRepository> =
        Arc::new(PgKeywordFavouriteRepository::new(pool.clone()));
    let discovery: Arc<dyn CatalogDiscoveryPort> = Arc::new(PgCatalogDiscoveryAdapter::new(pool));

    CatalogServices {
        list_keywords: Arc::new(ListKeywords::new(keywords.clone())),
        favourite_keyword: Arc::new(FavouriteKeyword::new(keywords, favourites.clone())),
        unfavourite_keyword: Arc::new(UnfavouriteKeyword::new(favourites.clone())),
        list_favourite_keywords: Arc::new(ListFavouriteKeywords::new(favourites)),
        browse_catalog: Arc::new(BrowseCatalog::new(discovery.clone())),
        record_keyword_click: Arc::new(RecordKeywordClick::new(discovery.clone())),
        suggest_keyword: Arc::new(SuggestKeyword::new(discovery.clone())),
        keyword_preferences: Arc::new(KeywordPreferences::new(discovery.clone())),
        search_products: Arc::new(SearchProducts::new(discovery.clone())),
        recommend_stores: Arc::new(RecommendStores::new(discovery)),
    }
}

/// The media use cases the HTTP layer serves, built with real adapters.
pub struct MediaServices {
    /// `POST /v1/media`.
    pub create_media: Arc<CreateMedia>,
    /// `POST /v1/media/{id}/confirm`.
    pub confirm_media: Arc<ConfirmMedia>,
    /// `GET /v1/media/{id}`.
    pub get_media: Arc<GetMedia>,
    /// `DELETE /v1/media/{id}`.
    pub delete_media: Arc<DeleteMedia>,
}

/// Build all media use cases with real adapters: `CloudflareMediaStorage`
/// (Cloudflare Images + R2) and `PgMediaRepository`. The R2 `S3Client` is
/// built the same way as legacy's `create_r2_client`
/// (`crates/legacy/src/services/cloudflare_service.rs:841-880`) —
/// `region("auto")`, explicit credentials, no AWS IMDS lookup.
pub fn build_media(config: &Config, pool: PgPool) -> MediaServices {
    let clock = Arc::new(SystemClock);
    let repo: Arc<dyn MediaRepository> = Arc::new(PgMediaRepository::new(pool));

    let s3_config = aws_sdk_s3::config::Config::builder()
        .behavior_version(aws_sdk_s3::config::BehaviorVersion::latest())
        .region(aws_sdk_s3::config::Region::new("auto"))
        .credentials_provider(aws_sdk_s3::config::Credentials::new(
            config.r2_access_key_id.expose_secret(),
            config.r2_secret_access_key.expose_secret(),
            None,
            None,
            "cloudflare-r2",
        ))
        .endpoint_url(&config.r2_endpoint)
        .build();
    let s3 = aws_sdk_s3::Client::from_conf(s3_config);

    let storage: Arc<dyn MediaStorage> = Arc::new(CloudflareMediaStorage::new(
        reqwest::Client::new(),
        format!(
            "https://api.cloudflare.com/client/v4/accounts/{}/images",
            config.cloudflare_images_account_id
        ),
        config
            .cloudflare_images_api_token
            .expose_secret()
            .to_string(),
        config.cloudflare_images_delivery_url.clone(),
        s3,
        config.r2_bucket_name.clone(),
        config.r2_public_url.clone(),
    ));

    MediaServices {
        create_media: Arc::new(CreateMedia::new(storage.clone(), repo.clone(), clock)),
        confirm_media: Arc::new(ConfirmMedia::new(storage.clone(), repo.clone())),
        get_media: Arc::new(GetMedia::new(repo.clone())),
        delete_media: Arc::new(DeleteMedia::new(storage, repo)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calls_adapter_builder_is_compile_checked_with_production_inputs() {
        let _builder = build_calls_adapters;
    }

    #[test]
    fn calls_services_builder_is_compile_checked_with_production_inputs() {
        let _builder = build_calls;
    }
}

#[cfg(test)]
pub(crate) mod stellar_tests;
