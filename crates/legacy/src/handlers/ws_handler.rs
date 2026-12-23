use crate::config::Config;
use crate::db::DbPool;
use crate::models::call::ParticipantProfile;
use crate::models::store::notification::NotificationCreateRequest;
use crate::services::call_service::CallService;
use crate::services::call_settings_service::CallSettingsService;
use crate::services::chat_assignment_service::ChatAssignmentService;
use crate::services::chat_service::ChatService;
use crate::services::direct_call_service::DirectCallService;
use crate::services::jwt_service::JwtService;
use crate::services::pstn_fallback_service::PstnFallbackService;
use crate::services::{ApnsService, FirebaseService, NotificationService};
use actix::{Actor, ActorContext, Addr, AsyncContext, Handler, Message, StreamHandler};
use actix_web::{web, Error, HttpRequest, HttpResponse};
use actix_web_actors::ws;
use dashmap::DashMap;
use log::{error, info, warn};
use redis::Client as RedisClient;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::Row;
use std::sync::Arc;
use std::time::{Duration, Instant};
use uuid::Uuid;

// Import new message handlers
use crate::handlers::ws_message_handlers::{handle_start_call, handle_update_call_status};
use crate::services::call::BulkDispatchSignalMap;

// Shared user connection map: user_id -> Vec<Addr<MyWebSocket>> (supports multiple devices)
pub type UserConnMap = Arc<DashMap<String, Vec<Addr<MyWebSocket>>>>;

// Shared call request map: channel_id -> call_request
pub type CallRequestMap = Arc<DashMap<String, Option<String>>>;

/// Helper function to broadcast a message to all sessions of a user
pub fn broadcast_to_user(user_map: &UserConnMap, user_id: &str, message: String) {
    if let Some(sessions) = user_map.get(user_id) {
        for session in sessions.iter() {
            session.do_send(SendText(message.clone()));
        }
    }
}

// Heartbeat interval: send ping every 30 seconds
const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(30);
// Client timeout: if no pong received within 60 seconds, disconnect
const CLIENT_TIMEOUT: Duration = Duration::from_secs(60);

pub struct MyWebSocket {
    pub user_id: String,
    pub user_map: UserConnMap,
    pub call_request_map: CallRequestMap,
    pub bulk_dispatch_signals: BulkDispatchSignalMap,
    pub call_service: web::Data<Arc<CallService>>,
    pub db_pool: web::Data<DbPool>,
    pub redis: web::Data<RedisClient>,
    pub config: web::Data<Config>,
    pub assignment_service: web::Data<Arc<ChatAssignmentService>>,
    pub pstn_fallback_service: web::Data<Arc<PstnFallbackService>>,
    pub direct_call_service: web::Data<Arc<DirectCallService>>,
    pub call_settings_service: web::Data<CallSettingsService>,
    pub hb: Instant,
}

impl Actor for MyWebSocket {
    type Context = ws::WebsocketContext<Self>;

    fn started(&mut self, ctx: &mut Self::Context) {
        info!("WebSocket connected: {}", self.user_id);
        
        let addr = ctx.address();
        
        // Add this connection to the user's session list (supports multiple devices)
        self.user_map
            .entry(self.user_id.clone())
            .or_insert_with(Vec::new)
            .push(addr);
        
        let session_count = self.user_map
            .get(&self.user_id)
            .map(|v| v.len())
            .unwrap_or(0);
        
        info!("User {} now has {} active connection(s)", self.user_id, session_count);

        // Set up heartbeat
        self.hb = Instant::now();
        ctx.run_interval(HEARTBEAT_INTERVAL, |act, ctx| {
            // Check client heartbeats
            if Instant::now().duration_since(act.hb) > CLIENT_TIMEOUT {
                // Heartbeat timed out
                warn!(
                    "WebSocket client {} heartbeat timeout, disconnecting",
                    act.user_id
                );
                ctx.stop();
                return;
            }
            // Send ping
            ctx.ping(b"");
        });

        // Update online status for all stores where user is a team member
        let user_id_uuid = match Uuid::parse_str(&self.user_id) {
            Ok(uuid) => uuid,
            Err(e) => {
                error!(
                    "Invalid user_id format in WebSocket: {} - {}",
                    self.user_id, e
                );
                return;
            }
        };

        let assignment_service = self.assignment_service.get_ref().clone();
        let user_id_str = self.user_id.clone();

        // Spawn async task to update online status
        actix::spawn(async move {
            if let Err(e) = assignment_service
                .update_online_status_for_all_stores(user_id_uuid, true)
                .await
            {
                error!(
                    "[WebSocket] Failed to set online status for user {}: {}",
                    user_id_str, e
                );
            } else {
                info!(
                    "[WebSocket] ✅ Set user {} online status for all team stores",
                    user_id_str
                );
            }
        });
    }

    fn stopped(&mut self, _ctx: &mut Self::Context) {
        info!("WebSocket disconnected: {}", self.user_id);
        
        let addr = _ctx.address();
        
        // Remove this specific connection from the user's session list
        if let Some(mut sessions) = self.user_map.get_mut(&self.user_id) {
            sessions.retain(|session| session != &addr);
            
            let remaining = sessions.len();
            info!("User {} has {} remaining connection(s)", self.user_id, remaining);
            
            // If no more sessions, remove the user entry entirely
            if sessions.is_empty() {
                drop(sessions); // Release the lock before removing
                self.user_map.remove(&self.user_id);
                info!("User {} has no more active connections", self.user_id);
            }
        }

        // Check if user still has active connections before setting offline
        // This prevents race conditions when multiple connections are created/destroyed rapidly
        let user_id_str = self.user_id.clone();
        let user_map_clone = self.user_map.clone();
        let assignment_service = self.assignment_service.get_ref().clone();

        // Update online status to false for all stores where user is a team member
        let user_id_uuid = match Uuid::parse_str(&self.user_id) {
            Ok(uuid) => uuid,
            Err(e) => {
                error!(
                    "Invalid user_id format in WebSocket: {} - {}",
                    self.user_id, e
                );
                return;
            }
        };

        // Spawn async task to update offline status with a small delay
        // This allows time for new connections to be established
        actix::spawn(async move {
            // Wait a bit to see if a new connection is established
            // Use tokio::time::sleep since we're in an async context
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;

            // Check if user still has an active connection
            if user_map_clone.contains_key(&user_id_str) {
                info!(
                    "[WebSocket] User {} still has active connection, skipping offline status update",
                    user_id_str
                );
                return;
            }

            // No active connections, safe to set offline
            if let Err(e) = assignment_service
                .update_online_status_for_all_stores(user_id_uuid, false)
                .await
            {
                error!(
                    "[WebSocket] Failed to set offline status for user {}: {}",
                    user_id_str, e
                );
            } else {
                info!(
                    "[WebSocket] ✅ Set user {} offline status for all team stores",
                    user_id_str
                );
            }
        });
    }
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WsIncomingMessage {
    StartCall {
        caller_id: String,
        // Batch dispatch field (NEW - for batch-based sequential routing)
        #[serde(default)]
        batch_id: Option<String>, // UUID from /v1/calls/batch-candidates
        // New unified routing fields (spec §1)
        #[serde(default)]
        id_type: Option<String>, // "callee_id" | "store_id" | "category_id" | "keyword_id" | "keyword" | "category"
        #[serde(default)]
        callee_id: Option<String>, // Unified target id (always a string in new protocol); also legacy direct callee
        // Legacy compat fields — kept so old clients keep working
        #[serde(default)]
        callee_ids: Option<Vec<String>>,
        #[serde(default)]
        product_id: Option<i32>, // Legacy alias for category_id
        #[serde(default)]
        store_id: Option<String>,
        #[serde(default)]
        keyword_id: Option<i32>, // Legacy integer keyword id
        #[serde(default)]
        call_ui_type: Option<String>, // UI hint only — ignored by backend
        call_type: String,
        #[serde(default)]
        call_request: Option<String>, // Optional message/reason for the call (deprecated, use questionnaire)
        // Call questionnaire fields (required for store/keyword calls)
        #[serde(default)]
        intent_type: Option<String>, // "browsing_inquiry" or "ready_to_buy"
        #[serde(default)]
        request_description: Option<String>, // Minimum 100 characters
        #[serde(default)]
        urgency_level: Option<String>, // "very_urgent", "somewhat_urgent", "not_urgent"
        #[serde(default)]
        is_one_time: Option<bool>, // true for one-time, false for recurring
        #[serde(default)]
        location_type: Option<String>, // "home", "office", "other"
        #[serde(default)]
        frequency_type: Option<String>, // "once", "occasionally", "very_often"
        #[serde(default)]
        call_request_images: Option<Vec<String>>,
        #[serde(default)]
        questionnaire_confirmed: Option<bool>, // Must be true
        #[serde(default)]
        caller_latitude: Option<f64>,
        #[serde(default)]
        caller_longitude: Option<f64>,
        #[serde(default)]
        requires_escrow: Option<bool>,
    },
    UpdateCallStatus {
        channel_id: String,
        status: String, // ringing, accepted, declined, ended
    },
    InitiateOfflineCall {
        channel_id: String,
        callee_id: String,
    },
    /// Vendor sets a quote for a service in customer's cart
    ServiceQuoteSet {
        item_id: i32,
        service_id: i32,
        final_price: f64,
        customer_id: String,
        vendor_id: String,
        store_id: String,
        vendor_message: Option<String>,
    },
    /// Client sends arbitrary data (e.g. during call or chat). Payload can be string, number, object, or array.
    /// If conversation_id is set, the message is stored as a chat message and the other participant is notified.
    Custom {
        event_type: String,
        #[serde(default)]
        payload: Option<serde_json::Value>,
        #[serde(default)]
        conversation_id: Option<String>,
    },
    /// React Native app sends {"type":"heartbeat",...} periodically to keep connection alive.
    /// Silently reset server-side timeout; no response required.
    Heartbeat {
        // Extra fields in the heartbeat payload are silently ignored by serde
    },
    /// Buyer sends cart actions (ADD, REMOVE, UPDATE_QTY) to broadcast to vendor's devices
    CartAction {
        action: String,  // "ADD", "REMOVE", "UPDATE_QTY"
        store_id: String,
        #[serde(default)]
        item_id: Option<i32>,
        #[serde(default)]
        service_id: Option<i32>,
        #[serde(default)]
        product_id: Option<i32>,
        #[serde(default)]
        quantity: Option<i32>,
        #[serde(default)]
        timestamp: Option<String>,
    },
    /// Vendor requests cart sync from buyer (triggers silent push to wake buyer's app)
    RequestCartSync {
        customer_id: String,
        store_id: String,
    },
    /// Buyer responds with their local cart state after being woken by silent push
    ActiveCartResponse {
        customer_id: String,
        store_id: String,
        cart_data: serde_json::Value,
    },
    /// Update questionnaire fields after call has started (for batch/keyword calls)
    QuestionnaireUpdate {
        channel_id: String,
        #[serde(default)]
        urgency_level: Option<String>,
        #[serde(default)]
        is_one_time: Option<bool>,
        #[serde(default)]
        frequency_type: Option<String>,
        #[serde(default)]
        location_type: Option<String>,
    },
    /// Vendor indicates they are reviewing the call request (sequential routing only)
    ReviewCall {
        channel_id: String,
        user_id: String,
        store_id: String,
    },
}

#[derive(Debug, Serialize, Clone)]
#[serde(tag = "type")]
pub enum WsOutgoingMessage {
    CallStarted {
        channel_id: String,
        status: String, // "ringing" when initiated, "accepted" when someone answers
        callee_profiles: Vec<ParticipantProfile>, // Profile info for all callees (user or store)
        call_request: Option<String>, // Optional message/reason for the call
        token: Option<String>, // LiveKit token for caller to join room immediately
        #[serde(skip_serializing_if = "Option::is_none")]
        id_type: Option<String>, // Echo of request id_type (spec §8)
    },
    /// Sent to caller after bulk dispatch queue is built (spec §4).
    CallDispatchingStarted {
        event_id: Uuid,
        batch_id: Option<Uuid>,
        channel_id: String,
        queue_size: i32,
        revision: i32,
    },
    /// Sent to caller when bulk dispatch queue is exhausted with no accepts (spec §4).
    CallDispatchFailed {
        event_id: Uuid,
        batch_id: Option<Uuid>,
        channel_id: String,
        terminal_reason: String, // "no_vendors_available" | "all_declined" | "all_timed_out" | "mixed" | "cancelled"
        message: String,
        tried_count: i32,
        revision: i32,
    },
    /// Sent to caller whenever a candidate's status changes during batch dispatch
    BatchCallCandidateUpdated {
        event_id: Uuid,
        batch_id: Option<Uuid>,
        channel_id: String,
        attempt_id: Option<Uuid>,
        store_id: String,
        position: i32,
        status: String, // "pending" | "ringing" | "reviewing" | "accepted" | "declined" | "timed_out" | "unavailable"
        reason: Option<String>,
        ring_started_at: Option<chrono::DateTime<chrono::Utc>>,
        ring_expires_at: Option<chrono::DateTime<chrono::Utc>>,
        revision: i32,
    },
    /// Sent to vendor when caller updates questionnaire during batch call
    QuestionnaireUpdated {
        channel_id: String,
        urgency_level: Option<String>,
        is_one_time: Option<bool>,
        frequency_type: Option<String>,
        location_type: Option<String>,
    },
    /// Sent to caller to confirm questionnaire update was processed
    QuestionnaireUpdateConfirmed {
        channel_id: String,
    },
    /// Sent to caller when vendor opens the IncomingCall screen
    VendorReviewing {
        channel_id: String,
        vendor_name: String,
        message: String,
    },
    /// Sequential routing: Vendor search started
    VendorSearchStarted {
        channel_id: String,
        message: String,
        total_vendors: i32,
    },
    /// Sequential routing: Vendor is being called
    VendorRinging {
        channel_id: String,
        store_id: String,
        store_name: String,
        position: i32,
        total: i32,
        message: String,
    },
    /// Sequential routing: Vendor is reviewing (UI-only, timeout still running)
    VendorReviewingSequential {
        channel_id: String,
        store_id: String,
        store_name: String,
        reviewer_name: String,
        message: String,
    },
    /// Sequential routing: Vendor timed out
    VendorTimeout {
        channel_id: String,
        store_id: String,
        message: String,
    },
    /// Sequential routing: No vendors available
    NoVendorsAvailable {
        channel_id: String,
        message: String,
        tried_count: i32,
    },
    IncomingCall {
        caller_id: String,
        caller_name: Option<String>,      // First name or full name
        caller_full_name: Option<String>, // Full name (first + last)
        caller_profile_image_url: Option<String>, // Profile image URL from Cloudflare
        call_type: String,
        channel_id: String,
        status: String,               // "ringing" initially, "accepted" when answered
        token: Option<String>,        // Only included when call is accepted
        call_request: Option<String>, // Optional message/reason for the call (deprecated)
        store_id: Option<String>,     // Store ID if call was made via a store
        #[serde(skip_serializing_if = "Option::is_none")]
        store_name: Option<String>, // Store name, so team members see "Call for {storeName}"
        // Call questionnaire data (for store/keyword calls)
        #[serde(skip_serializing_if = "Option::is_none")]
        intent_type: Option<String>, // "browsing_inquiry" or "ready_to_buy"
        #[serde(skip_serializing_if = "Option::is_none")]
        request_description: Option<String>, // User's request description
        #[serde(skip_serializing_if = "Option::is_none")]
        urgency_level: Option<String>, // "very_urgent", "somewhat_urgent", "not_urgent"
        #[serde(skip_serializing_if = "Option::is_none")]
        is_one_time: Option<bool>, // true for one-time, false for recurring
        #[serde(skip_serializing_if = "Option::is_none")]
        location_type: Option<String>, // "home", "office", "other"
        #[serde(skip_serializing_if = "Option::is_none")]
        frequency_type: Option<String>, // "once", "occasionally", "very_often"
        #[serde(skip_serializing_if = "Option::is_none")]
        call_request_images: Option<Vec<String>>, // Images attached to the call request
    },
    CallAccepted {
        channel_id: String,
        token: String,             // LiveKit token for joining the room
        participants: Vec<String>, // List of all participant IDs in the call
        participant_profiles: Vec<ParticipantProfile>, // Profile info for all participants
        call_request: Option<String>, // Optional message/reason for the call
        server_url: Option<String>, // LiveKit server URL (ws:// or wss://)
    },
    CallEnded {
        channel_id: String,
        ended_by: String, // User ID of who ended the call
        #[serde(skip_serializing_if = "Option::is_none")]
        reason: Option<String>, // "declined" | "timeout" | "answered_elsewhere" | None for normal hangup
    },
    CallDeclined {
        channel_id: String,
        callee_id: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        decline_reason: Option<String>,
        declined_at: String,
    },
    OrderStatusUpdated {
        order_id: String,
        new_status: String,
        timestamp: String,
    },
    WalletBalanceUpdated {
        user_id: String,
        new_balance: f64,
        transaction_type: String, // "deposit", "withdrawal", "transfer_in", "transfer_out"
        amount: f64,
        transaction_id: String,
        timestamp: String,
    },
    WalletTransactionNotification {
        user_id: String,
        transaction_type: String,
        amount: f64,
        description: String,
        transaction_id: String,
        timestamp: String,
    },
    CallStatisticsUpdated {
        statistics: crate::services::admin_service::CallStatistics,
        timestamp: String,
    },
    EscrowCreated {
        order_id: String,
        amount: f64,
        release_type: String,          // "on_delivery" or "custom_date"
        release_date: Option<String>,  // ISO 8601 timestamp for custom_date
        release_in_hours: Option<i64>, // Hours until release (for custom_date)
        message: String,
        timestamp: String,
    },
    EscrowReleased {
        order_id: String,
        escrow_id: String,
        amount: f64,
        new_balance: f64,
        timestamp: String,
    },
    ChatMessageReceived {
        message_id: String,
        conversation_id: String,
        sender_id: String,
        sender_name: Option<String>,
        sender_full_name: Option<String>,
        sender_profile_image_url: Option<String>,
        message_text: Option<String>,
        message_type: String,
        file_name: Option<String>,
        file_url: Option<String>,
        thumbnail_url: Option<String>,
        mime_type: Option<String>,
        file_size: Option<i64>,
        file_duration: Option<i32>,
        reply_to: Option<serde_json::Value>, // ReplyMetadata as JSON
        is_forwarded: Option<bool>,
        created_at: String,
        // Money message payload (for message_type money_request | money_sent)
        amount: Option<f64>,
        payment_request_id: Option<String>,
        money_status: Option<String>,
        // Custom message payload (for message_type custom)
        custom_event_type: Option<String>,
        custom_payload: Option<serde_json::Value>,
    },
    /// Sent to recipient when an instant product is sent in chat (or call). Includes full product payload so UI can render without a follow-up GET.
    InstantProductSent {
        message_id: String,
        conversation_id: String,
        sender_id: String,
        sender_name: Option<String>,
        sender_full_name: Option<String>,
        sender_profile_image_url: Option<String>,
        created_at: String,
        /// Full instant product details (InstantProductMessageDto as JSON)
        instant_product: serde_json::Value,
    },
    /// Sent to recipient when an instant service is sent in chat. Includes full service payload.
    InstantServiceSent {
        message_id: String,
        conversation_id: String,
        sender_id: String,
        sender_name: Option<String>,
        sender_full_name: Option<String>,
        sender_profile_image_url: Option<String>,
        created_at: String,
        /// Full instant service details (InstantServiceMessageDto as JSON)
        instant_service: serde_json::Value,
    },
    /// Sent to recipient when an existing catalog product is sent during a call.
    /// This does not create an entry in the instant_product_messages table – the product
    /// details are fetched directly from the products tables and sent as-is.
    ProductSentInCall {
        call_id: String,
        sender_id: String,
        sender_name: Option<String>,
        sender_full_name: Option<String>,
        sender_profile_image_url: Option<String>,
        recipient_id: Option<String>,
        /// Full product details (ProductResponse as JSON)
        product: serde_json::Value,
    },
    ChatAssigned {
        conversation_id: String,
        assigned_to: String,
        assigned_to_name: String,
        assigned_by: Option<String>,
        assignment_type: String, // "auto" or "manual"
        store_id: String,
        customer_name: Option<String>,
        last_message_preview: Option<String>,
    },
    ChatTransferred {
        conversation_id: String,
        from_user_id: String,
        from_user_name: String,
        to_user_id: String,
        to_user_name: String,
        reason: Option<String>,
    },
    ChatResolved {
        conversation_id: String,
        resolved_by: String,
        resolved_by_name: String,
    },
    ChatUnassigned {
        conversation_id: String,
        store_id: String,
        previous_assignee: Option<String>,
    },
    /// Sent to the customer when a vendor accepts their keyword/category chat request
    ChatRequestAccepted {
        request_id: String,
        conversation_id: Option<String>,
        store_id: String,
        keyword_id: Option<String>,
        keyword_name: Option<String>,
        store_category_id: Option<i32>,
    },
    /// Sent to vendors when a new keyword/category chat request is available
    NewChatRequest {
        request_id: String,
        user_id: String,
        keyword_id: Option<String>,
        keyword_name: Option<String>,
        keyword_image_url: Option<String>,
        store_category_id: Option<i32>,
        initial_message_text: String,
        expires_at: String,
        target_store_id: String, // The store this request targets (so vendor knows which store to use when accepting)
    },
    InternalNoteAdded {
        conversation_id: String,
        note_id: String,
        author_id: String,
        author_name: String,
        note_preview: String,
    },
    MessagesRead {
        conversation_id: String,
        message_ids: Vec<String>,
        read_by: String, // User ID who marked the messages as read
        timestamp: String,
    },
    TypingIndicator {
        conversation_id: String,
        user_id: String,
        user_name: Option<String>,
        is_typing: bool,
    },
    ReactionAdded {
        message_id: String,
        conversation_id: String,
        reaction: String,
        user_id: String,
        user_name: Option<String>,
    },
    ReactionRemoved {
        message_id: String,
        conversation_id: String,
        reaction: String,
        user_id: String,
    },
    MessageEdited {
        message_id: String,
        conversation_id: String,
        message_text: Option<String>,
        edited_at: Option<String>, // ISO 8601 timestamp
        /// For custom messages: event type and payload so recipient can update UI without refetch
        custom_event_type: Option<String>,
        custom_payload: Option<serde_json::Value>,
    },
    MessageDeleted {
        message_id: String,
        conversation_id: String,
    },
    LocationSharingStarted {
        session_id: String,
        sharer_id: String,
        sharer_name: Option<String>,
        sharer_full_name: Option<String>,
        conversation_id: Option<String>,
        expires_at: Option<String>, // ISO 8601 timestamp
    },
    LocationUpdateReceived {
        session_id: String,
        sharer_id: String,
        latitude: f64,
        longitude: f64,
        accuracy: Option<f64>,
        heading: Option<f64>,
        speed: Option<f64>,
        timestamp: String, // ISO 8601 timestamp
    },
    LocationSharingEnded {
        session_id: String,
        sharer_id: String,
    },
    /// Service quote received from vendor
    ServiceQuoteReceived {
        cart_item_id: i32,
        service_id: i32,
        final_price: f64,
        store_id: String,
        store_name: String,
        service_name: String,
    },
    Error {
        message: String,
        /// Stable machine-readable code the client can switch on, e.g.
        /// "contact_is_on_app" or "offline_call_rate_limited". Absent on
        /// generic validation errors that predate this field.
        #[serde(skip_serializing_if = "Option::is_none")]
        code: Option<String>,
    },
    OfflineCallAvailable {
        channel_id: String,
        callee_id: String,
        message: String, // "This person is not available. You can call them using an offline call."
    },
    QueuePosition {
        position: i32,
        total_in_queue: i32,
    },
    /// Server sends arbitrary data to client (e.g. during call or chat). Payload can be any JSON.
    CustomEvent {
        event_type: String,
        payload: serde_json::Value,
    },
    /// Broadcast cart action to all vendor devices
    CartActionBroadcast {
        customer_id: String,
        action: String,
        store_id: String,
        item_id: Option<i32>,
        service_id: Option<i32>,
        product_id: Option<i32>,
        quantity: Option<i32>,
        timestamp: String,
    },
    /// Vendor receives buyer's cart state after requesting sync
    CartSyncResponse {
        customer_id: String,
        store_id: String,
        cart_data: serde_json::Value,
    },
    /// Confirmation that silent push was sent to customer to request cart sync
    CartSyncRequested {
        customer_id: String,
        store_id: String,
        success: bool,
        message: String,
    },
}

#[derive(Message)]
#[rtype(result = "()")]
pub struct SendText(pub String);

impl Handler<SendText> for MyWebSocket {
    type Result = ();

    fn handle(&mut self, msg: SendText, ctx: &mut Self::Context) {
        ctx.text(msg.0);
    }
}

/// Helper function to create a Firebase notification for an incoming call
/// This function now handles both iOS VoIP pushes and Android FCM notifications
async fn create_call_notification(
    db: &DbPool,
    redis: &RedisClient,
    config: &Config,
    callee_id: &str,
    caller_id: &str,
    caller_name: Option<String>,
    caller_full_name: Option<String>,
    caller_profile_image_url: Option<String>,
    call_type: &str,
    channel_id: &str,
    call_request: Option<String>,
    store_id: Option<String>,
    intent_type: Option<String>,
    request_description: Option<String>,
    urgency_level: Option<String>,
    is_one_time: Option<bool>,
    location_type: Option<String>,
    frequency_type: Option<String>,
    call_request_images: Option<Vec<String>>,
) {
    // Parse callee_id as UUID
    let callee_uuid = match Uuid::parse_str(callee_id) {
        Ok(uuid) => uuid,
        Err(e) => {
            warn!("Failed to parse callee_id {} as UUID: {}", callee_id, e);
            return;
        }
    };

    let notification_service =
        NotificationService::new(db.clone(), Arc::new(redis.clone()), config.clone());

    // Clone caller information early to avoid move errors
    let caller_name_cloned = caller_name.clone();
    let caller_full_name_cloned = caller_full_name.clone();
    let caller_profile_image_url_cloned = caller_profile_image_url.clone();

    // Query user_devices table to get device information
    let device_info_result = sqlx::query(
        r#"
        SELECT voip_token, fcm_token, platform
        FROM user_devices
        WHERE user_id = $1
        "#,
    )
    .bind(callee_uuid)
    .fetch_optional(db)
    .await;

    let (voip_token, mut fcm_token, mut platform) = match device_info_result {
        Ok(Some(row)) => {
            let voip: Option<String> = row.try_get("voip_token").ok();
            let fcm: Option<String> = row.try_get("fcm_token").ok();
            let plat: Option<String> = row.try_get("platform").ok();
            (voip, fcm, plat)
        }
        Ok(None) => {
            // No device record found, fallback to checking users.device_token for FCM
            let fallback_token: Option<String> = sqlx::query_scalar(
                "SELECT device_token FROM users WHERE id = $1 AND device_token IS NOT NULL",
            )
            .bind(callee_uuid)
            .fetch_optional(db)
            .await
            .unwrap_or(None);

            (None, fallback_token, Some("unknown".to_string()))
        }
        Err(e) => {
            warn!("Failed to query user_devices for user {}: {}", callee_id, e);
            // Fallback to checking users.device_token
            let fallback_token: Option<String> = sqlx::query_scalar(
                "SELECT device_token FROM users WHERE id = $1 AND device_token IS NOT NULL",
            )
            .bind(callee_uuid)
            .fetch_optional(db)
            .await
            .unwrap_or(None);

            (None, fallback_token, Some("unknown".to_string()))
        }
    };

    // If we still don't have a usable FCM token (None or empty string),
    // fall back to users.device_token even when a user_devices row exists.
    let needs_fallback_fcm = fcm_token
        .as_ref()
        .map(|t| t.trim().is_empty())
        .unwrap_or(true);

    if needs_fallback_fcm {
        match sqlx::query_scalar::<_, Option<String>>(
            "SELECT device_token FROM users WHERE id = $1 AND device_token IS NOT NULL",
        )
        .bind(callee_uuid)
        .fetch_optional(db)
        .await
        {
            Ok(Some(Some(token))) if !token.trim().is_empty() => {
                fcm_token = Some(token);
                if platform.is_none() {
                    platform = Some("unknown".to_string());
                }
            }
            Ok(_) => {
                // No fallback device token found; keep existing values
            }
            Err(e) => {
                warn!(
                    "Failed to fetch fallback device_token for user {}: {}",
                    callee_id, e
                );
            }
        }
    }

    // Determine caller name for push notifications
    let caller_display_name = caller_full_name_cloned
        .clone()
        .or(caller_name_cloned.clone())
        .unwrap_or_else(|| "Someone".to_string());

    // Generate LiveKit token for the callee to join immediately
    let livekit_token = crate::utils::livekit::LiveKitTokenService::create_token(
        &config.direct_call.livekit_api_key,
        &config.direct_call.livekit_api_secret,
        callee_id,
        channel_id,
        Some(3600), // 1 hour TTL
    ).ok();

    // Fetch call_uuid from database for VoIP push (will be used later too)
    let call_uuid_opt = match sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM calls WHERE channel_id = $1 AND callee_id = $2 LIMIT 1",
    )
    .bind(channel_id)
    .bind(callee_id)
    .fetch_optional(db)
    .await
    {
        Ok(Some(uuid)) => Some(uuid.to_string()),
        Ok(None) => {
            // Fallback: try with just channel_id
            match sqlx::query_scalar::<_, Uuid>(
                "SELECT id FROM calls WHERE channel_id = $1 LIMIT 1",
            )
            .bind(channel_id)
            .fetch_optional(db)
            .await
            {
                Ok(Some(uuid)) => Some(uuid.to_string()),
                _ => None,
            }
        }
        Err(e) => {
            warn!(
                "Failed to fetch call_uuid for channel_id {}: {}",
                channel_id, e
            );
            None
        }
    };

    // Determine call_ui_type (default to "store" as per spec)
    let call_ui_type = if store_id.is_some() { "store" } else { "store" };

    // Build deep links
    let token_param = if let Some(ref t) = livekit_token { format!("?token={}", t) } else { "".to_string() };
    let accept_deep_link = format!("kudicall://call/accept/{}{}", channel_id, token_param);
    let end_deep_link = format!("kudicall://call/end/{}", channel_id);
    let default_deep_link = format!("kudicall://call/{}{}", channel_id, token_param);

    // Send iOS VoIP push if platform is iOS and voip_token exists
    if let Some(ref platform_str) = platform {
        if platform_str == "ios" {
            if let Some(ref token) = voip_token {
                if !token.is_empty() {
                    // Clone values needed for async closure
                    let token_clone = token.clone();
                    let caller_name_clone = caller_display_name.clone();
                    let channel_id_clone = channel_id.to_string();
                    let call_type_clone = call_type.to_string();
                    let callee_id_clone = callee_id.to_string();
                    let caller_id_clone = caller_id.to_string();
                    let caller_name_opt_clone = caller_name_cloned.clone();
                    let caller_full_name_opt_clone = caller_full_name_cloned.clone();
                    let caller_profile_image_url_opt_clone =
                        caller_profile_image_url_cloned.clone();
                    let call_request_opt_clone = call_request.clone();
                    let call_uuid_opt_clone = call_uuid_opt.clone();
                    let accept_deep_link_clone = accept_deep_link.clone();
                    let end_deep_link_clone = end_deep_link.clone();
                    let default_deep_link_clone = default_deep_link.clone();
                    let intent_type_clone = intent_type.clone();
                    let request_description_clone = request_description.clone();
                    let urgency_level_clone = urgency_level.clone();
                    let is_one_time_clone = is_one_time;
                    let location_type_clone = location_type.clone();
                    let frequency_type_clone = frequency_type.clone();
                    let call_request_images_clone = call_request_images.clone();

                    // Initialize APNs service
                    match ApnsService::new(config) {
                        Ok(apns_service) => {
                            // Send VoIP push notification
                            if let Err(e) = apns_service
                                .send_voip_push(
                                    &token_clone,
                                    &caller_name_clone,
                                    &channel_id_clone,
                                    &call_type_clone,
                                    &caller_id_clone,
                                    caller_name_opt_clone.as_deref(),
                                    caller_full_name_opt_clone.as_deref(),
                                    caller_profile_image_url_opt_clone.as_deref(),
                                    call_request_opt_clone.as_deref(),
                                    call_uuid_opt_clone.as_deref(),
                                    call_ui_type,
                                    intent_type_clone.as_deref(),
                                    request_description_clone.as_deref(),
                                    urgency_level_clone.as_deref(),
                                    is_one_time_clone,
                                    location_type_clone.as_deref(),
                                    frequency_type_clone.as_deref(),
                                    call_request_images_clone.as_ref(),
                                    Some(&accept_deep_link_clone),
                                    Some(&end_deep_link_clone),
                                    Some(&default_deep_link_clone),
                                    livekit_token.as_deref(),
                                    None, // store_name: not resolved on this legacy/unused path
                                )
                                .await
                            {
                                warn!(
                                    "Failed to send VoIP push to iOS device for user {}: {}",
                                    callee_id_clone, e
                                );
                            } else {
                                info!(
                                    "Sent VoIP push to iOS device for user: {}, channel: {}",
                                    callee_id_clone, channel_id_clone
                                );
                            }
                        }
                        Err(e) => {
                            warn!("Failed to initialize APNs service: {}", e);
                        }
                    }
                }
            }
        }
    }

    // Send Android FCM notification if platform is Android and fcm_token exists
    // OR if no platform is set but we have a device_token (fallback for existing flow)
    let should_send_fcm = if let Some(ref platform_str) = platform {
        platform_str == "android" && fcm_token.is_some()
    } else {
        // Fallback: send FCM if we have a token (for backward compatibility)
        fcm_token.is_some()
    };

    if should_send_fcm {
        if let Some(ref token) = fcm_token {
            if !token.is_empty() {
                let firebase_service = FirebaseService::new(config);

                // Build FCM data payload
                let mut fcm_data = json!({
                    "type": "INCOMING_CALL",
                    "channel_id": channel_id,
                    "caller_name": caller_display_name,
                    "call_type": call_type,
                    "caller_id": caller_id,
                    "fullScreenIntent": "true",
                    "importance": "high",
                    "native_call_ui": "true",
                    "call_ui_type": call_ui_type,
                });

                if let Some(ref name) = caller_name_cloned {
                    fcm_data["caller_name"] = json!(name.clone());
                }
                if let Some(ref full_name) = caller_full_name_cloned {
                    fcm_data["caller_full_name"] = json!(full_name.clone());
                }
                if let Some(ref profile_url) = caller_profile_image_url_cloned {
                    fcm_data["caller_profile_image_url"] = json!(profile_url.clone());
                }
                if let Some(request) = call_request.as_ref() {
                    fcm_data["call_request"] = json!(request);
                }
                if let Some(ref uuid) = call_uuid_opt {
                    fcm_data["call_uuid"] = json!(uuid);
                }
                if let Some(ref t) = livekit_token {
                    fcm_data["token"] = json!(t);
                }

                // Add questionnaire data if present
                if let Some(ref intent) = intent_type {
                    fcm_data["intent_type"] = json!(intent);
                }
                if let Some(ref desc) = request_description {
                    fcm_data["request_description"] = json!(desc);
                }
                if let Some(ref urgency) = urgency_level {
                    fcm_data["urgency_level"] = json!(urgency);
                }
                if let Some(one_time) = is_one_time {
                    fcm_data["is_one_time"] = json!(one_time);
                }
                if let Some(ref loc) = location_type {
                    fcm_data["location_type"] = json!(loc);
                }
                if let Some(ref freq) = frequency_type {
                    fcm_data["frequency_type"] = json!(freq);
                }
                if let Some(ref images) = call_request_images {
                    fcm_data["call_request_images"] = json!(images);
                }

                // Build deep links
                let token_param = if let Some(ref t) = livekit_token { format!("?token={}", t) } else { "".to_string() };
                let accept_deep_link = format!("kudicall://call/accept/{}{}", channel_id, token_param);
                let end_deep_link = format!("kudicall://call/end/{}", channel_id);
                let default_deep_link = format!("kudicall://call/{}{}", channel_id, token_param);

                // Send high-priority FCM call notification
                if let Err(e) = firebase_service
                    .send_call_notification(
                        token,
                        &format!("Incoming Call"),
                        &format!("{} is calling", caller_display_name),
                        fcm_data,
                        Some(accept_deep_link),
                        Some(end_deep_link),
                        Some(default_deep_link),
                    )
                    .await
                {
                    warn!(
                        "Failed to send FCM call notification to Android device for user {}: {}",
                        callee_id, e
                    );
                } else {
                    info!(
                        "Sent FCM call notification to Android device for user: {}, channel: {}",
                        callee_id, channel_id
                    );
                }
            }
        }
    }

    // Parse store_id if provided
    let store_uuid = store_id.and_then(|sid| Uuid::parse_str(&sid).ok());

    // Fetch call record to get call UUID for native call UI (CallKit/ConnectionService)
    let call_uuid =
        match sqlx::query_scalar::<_, Uuid>("SELECT id FROM calls WHERE channel_id = $1 LIMIT 1")
            .bind(channel_id)
            .fetch_optional(db)
            .await
        {
            Ok(Some(uuid)) => Some(uuid),
            Ok(None) => {
                warn!("No call found for channel_id: {}", channel_id);
                None
            }
            Err(e) => {
                warn!(
                    "Failed to fetch call UUID for channel_id {}: {}",
                    channel_id, e
                );
                None
            }
        };

    // Build notification title from caller name
    let title = caller_full_name_cloned
        .clone()
        .or(caller_name_cloned.clone())
        .unwrap_or_else(|| "Incoming Call".to_string());

    // Build notification message based on call type and call_request
    let call_type_label = if call_type.to_lowercase() == "video" {
        "video call"
    } else {
        "call"
    };

    let notification_message = if let Some(request_msg) = call_request.as_ref() {
        if !request_msg.trim().is_empty() {
            format!("Incoming {}: {}", call_type_label, request_msg)
        } else {
            format!("Incoming {}", call_type_label)
        }
    } else {
        format!("Incoming {}", call_type_label)
    };

    // Build deep link URLs for notification actions
    let accept_deep_link = format!("kudicall://call/accept/{}", channel_id);
    let end_deep_link = format!("kudicall://call/end/{}", channel_id);
    let default_deep_link = format!("kudicall://call/{}", channel_id);

    // Determine if this is a video call for native UI
    let is_video_call = call_type.to_lowercase() == "video";

    // Build notification metadata
    let mut metadata = json!({
        "caller_id": caller_id,
        "call_type": call_type,
        "channel_id": channel_id,
        // Deep link URLs for notification actions
        "accept_deep_link": accept_deep_link.clone(),
        "end_deep_link": end_deep_link.clone(),
        "default_deep_link": default_deep_link.clone(),
        // Native call UI flags and data
        "native_call_ui": true,
        "has_video": is_video_call,
    });

    // Add call UUID for CallKit/ConnectionService if available
    if let Some(uuid) = call_uuid {
        metadata["call_uuid"] = json!(uuid.to_string());
    }

    if let Some(ref name) = caller_name_cloned {
        metadata["caller_name"] = json!(name.clone());
    }
    if let Some(ref full_name) = caller_full_name_cloned {
        metadata["caller_full_name"] = json!(full_name.clone());
    }
    if let Some(ref profile_url) = caller_profile_image_url_cloned {
        metadata["caller_profile_image_url"] = json!(profile_url.clone());
    }
    if let Some(request) = call_request.as_ref() {
        metadata["call_request"] = json!(request);
    }
    if let Some(sid) = store_uuid {
        metadata["store_id"] = json!(sid.to_string());
    }

    // Add questionnaire data to metadata if present
    if let Some(ref intent) = intent_type {
        metadata["intent_type"] = json!(intent);
    }
    if let Some(ref desc) = request_description {
        metadata["request_description"] = json!(desc);
    }
    if let Some(ref urgency) = urgency_level {
        metadata["urgency_level"] = json!(urgency);
    }
    if let Some(one_time) = is_one_time {
        metadata["is_one_time"] = json!(one_time);
    }
    if let Some(ref location) = location_type {
        metadata["location_type"] = json!(location);
    }
    if let Some(ref frequency) = frequency_type {
        metadata["frequency_type"] = json!(frequency);
    }

    let notification_request = NotificationCreateRequest {
        user_id: callee_uuid,
        store_id: store_uuid,
        notification_type: "INCOMING_CALL".to_string(),
        title,
        message: notification_message,
        metadata: Some(metadata),
    };

    // Create notification (non-blocking, log errors but don't fail)
    if let Err(e) = notification_service
        .create_notification(notification_request)
        .await
    {
        warn!("Failed to create call notification: {}", e);
    } else {
        info!(
            "Created call notification for callee: {}, channel: {}, caller: {}",
            callee_id, channel_id, caller_id
        );
    }
}

impl StreamHandler<Result<ws::Message, ws::ProtocolError>> for MyWebSocket {
    fn handle(&mut self, msg: Result<ws::Message, ws::ProtocolError>, ctx: &mut Self::Context) {
        match msg {
            Ok(ws::Message::Ping(msg)) => {
                self.hb = Instant::now();
                ctx.pong(&msg)
            }
            Ok(ws::Message::Pong(_)) => {
                // Client responded to our ping, update heartbeat
                self.hb = Instant::now();
            }
            Ok(ws::Message::Text(text)) => {
                log::debug!("Received text from {}: {}", self.user_id, text);
                
                // Normalize message type to snake_case for case-insensitive handling
                let normalized_text = if let Ok(mut json_value) = serde_json::from_str::<serde_json::Value>(text.to_string().as_str()) {
                    if let Some(msg_type) = json_value.get_mut("type").and_then(|t| t.as_str()) {
                        // Convert PascalCase or camelCase to snake_case
                        let normalized_type = msg_type
                            .chars()
                            .enumerate()
                            .flat_map(|(i, c)| {
                                if c.is_uppercase() && i > 0 {
                                    vec!['_', c.to_lowercase().next().unwrap()]
                                } else {
                                    vec![c.to_lowercase().next().unwrap()]
                                }
                            })
                            .collect::<String>();
                        
                        json_value["type"] = serde_json::Value::String(normalized_type);
                        serde_json::to_string(&json_value).unwrap_or_else(|_| text.to_string())
                    } else {
                        text.to_string()
                    }
                } else {
                    text.to_string()
                };
                
                if let Ok(in_msg) = serde_json::from_str::<WsIncomingMessage>(&normalized_text) {
                    match in_msg {
                        WsIncomingMessage::StartCall {
                            caller_id,
                            batch_id,
                            id_type,
                            callee_id,
                            callee_ids,
                            product_id,
                            store_id,
                            keyword_id,
                            call_ui_type: _,
                            call_type,
                            call_request,
                            intent_type,
                            request_description,
                            urgency_level,
                            is_one_time,
                            location_type,
                            frequency_type,
                            call_request_images,
                            questionnaire_confirmed,
                            caller_latitude,
                            caller_longitude,
                            requires_escrow,
                        } => {
                            let db_pool = self.db_pool.get_ref().clone();
                            let redis = Arc::new(self.redis.as_ref().clone());
                            let config = Arc::new(self.config.as_ref().clone());
                            let call_service = self.call_service.get_ref().clone();
                            let user_map = self.user_map.clone();
                            let call_request_map = self.call_request_map.clone();
                            let bulk_dispatch_signals = self.bulk_dispatch_signals.clone();
                            let pstn_fallback_service =
                                self.pstn_fallback_service.get_ref().clone();
                            let direct_call_service = self.direct_call_service.get_ref().clone();
                            let call_settings_service = self.call_settings_service.as_ref().clone();

                            actix_rt::spawn(async move {
                                handle_start_call(
                                    caller_id,
                                    batch_id,
                                    id_type,
                                    callee_id,
                                    callee_ids,
                                    product_id,
                                    store_id,
                                    keyword_id,
                                    call_type,
                                    call_request,
                                    intent_type,
                                    request_description,
                                    urgency_level,
                                    is_one_time,
                                    location_type,
                                    frequency_type,
                                    call_request_images,
                                    questionnaire_confirmed,
                                    caller_latitude,
                                    caller_longitude,
                                    requires_escrow,
                                    db_pool,
                                    redis,
                                    config,
                                    call_service,
                                    user_map,
                                    call_request_map,
                                    bulk_dispatch_signals,
                                    pstn_fallback_service,
                                    direct_call_service,
                                    call_settings_service,
                                )
                                .await;
                            });
                        }
                        WsIncomingMessage::UpdateCallStatus { channel_id, status } => {
                            // Delegate to the new modular handler
                            let db_pool = self.db_pool.get_ref().clone();
                            let redis = Arc::new(self.redis.as_ref().clone());
                            let config = Arc::new(self.config.as_ref().clone());
                            let call_service = self.call_service.get_ref().clone();
                            let user_map = self.user_map.clone();
                            let call_request_map = self.call_request_map.clone();
                            let user_id = self.user_id.clone();

                            actix_rt::spawn(async move {
                                handle_update_call_status(
                                    channel_id,
                                    status,
                                    user_id,
                                    db_pool,
                                    redis,
                                    config,
                                    call_service,
                                    user_map,
                                    call_request_map,
                                )
                                .await;
                            });
                        }
                        WsIncomingMessage::InitiateOfflineCall {
                            channel_id,
                            callee_id,
                        } => {
                            // Handle offline call initiation - trigger PSTN fallback
                            let db_pool = self.db_pool.get_ref().clone();
                            let pstn_fallback_service =
                                self.pstn_fallback_service.get_ref().clone();
                            let user_id = self.user_id.clone();

                            actix_rt::spawn(async move {
                                info!(
                                    "InitiateOfflineCall received from {} for channel {} and callee {}",
                                    user_id, channel_id, callee_id
                                );

                                // Get store_id from call records if available
                                let store_id_result: Result<Option<String>, _> = sqlx::query_scalar(
                                    "SELECT store_id::text FROM calls WHERE channel_id = $1 LIMIT 1"
                                )
                                .bind(&channel_id)
                                .fetch_optional(&db_pool)
                                .await;

                                let store_id = store_id_result.ok().flatten();

                                // Create PSTN fallback job
                                let job = crate::services::pstn_fallback_service::PstnFallbackJob {
                                    channel_id: channel_id.clone(),
                                    callee_id: callee_id.clone(),
                                    caller_id: user_id.clone(),
                                    call_uuid: None,
                                    store_id,
                                    preferred_sim: None,
                                };

                                match pstn_fallback_service.enqueue(job) {
                                    Ok(_) => {
                                        info!(
                                            "PSTN fallback job enqueued successfully for offline call: channel={}, callee={}",
                                            channel_id, callee_id
                                        );
                                    }
                                    Err(e) => {
                                        error!(
                                            "Failed to enqueue PSTN fallback job for offline call: {}",
                                            e
                                        );
                                    }
                                }
                            });
                        }
                        WsIncomingMessage::Heartbeat {} => {
                            // Client is alive — reset server-side timeout clock, no response needed
                            self.hb = Instant::now();
                        }
                        WsIncomingMessage::CartAction {
                            action,
                            store_id,
                            item_id,
                            service_id,
                            product_id,
                            quantity,
                            timestamp,
                        } => {
                            // Handle cart action broadcast to vendor devices
                            let db_pool = self.db_pool.get_ref().clone();
                            let user_map = self.user_map.clone();
                            let buyer_id = self.user_id.clone();

                            actix_rt::spawn(async move {
                                use crate::handlers::ws_message_handlers::handle_cart_action;

                                if let Err(e) = handle_cart_action(
                                    action,
                                    store_id,
                                    &buyer_id,
                                    item_id,
                                    service_id,
                                    product_id,
                                    quantity,
                                    timestamp,
                                    &db_pool,
                                    &user_map,
                                )
                                .await
                                {
                                    error!("[CartAction] Failed to handle cart action: {}", e);
                                }
                            });
                        }
                        WsIncomingMessage::RequestCartSync {
                            customer_id,
                            store_id,
                        } => {
                            // Vendor requests cart sync from buyer via silent push
                            let db_pool = self.db_pool.get_ref().clone();
                            let config = self.config.get_ref().clone();
                            let vendor_id = self.user_id.clone();
                            let addr = ctx.address();

                            actix_rt::spawn(async move {
                                use crate::handlers::ws_message_handlers::handle_request_cart_sync;

                                match handle_request_cart_sync(
                                    customer_id.clone(),
                                    store_id.clone(),
                                    &vendor_id,
                                    &db_pool,
                                    &config,
                                )
                                .await
                                {
                                    Ok(_) => {
                                        // Send success response to vendor
                                        let response = WsOutgoingMessage::CartSyncRequested {
                                            customer_id,
                                            store_id,
                                            success: true,
                                            message: "Silent push sent to customer".to_string(),
                                        };
                                        if let Ok(json) = serde_json::to_string(&response) {
                                            addr.do_send(SendText(json));
                                        }
                                    }
                                    Err(e) => {
                                        error!("[RequestCartSync] Failed to handle request: {}", e);
                                        // Send error response to vendor
                                        let response = WsOutgoingMessage::Error {
                                            message: format!("Failed to request cart sync: {}", e),
                                            code: None,
                                        };
                                        if let Ok(json) = serde_json::to_string(&response) {
                                            addr.do_send(SendText(json));
                                        }
                                    }
                                }
                            });
                        }
                        WsIncomingMessage::ActiveCartResponse {
                            customer_id,
                            store_id,
                            cart_data,
                        } => {
                            // Buyer responds with cart data, broadcast to vendor
                            let db_pool = self.db_pool.get_ref().clone();
                            let user_map = self.user_map.clone();

                            actix_rt::spawn(async move {
                                use crate::handlers::ws_message_handlers::handle_active_cart_response;

                                if let Err(e) = handle_active_cart_response(
                                    customer_id,
                                    store_id,
                                    cart_data,
                                    &db_pool,
                                    &user_map,
                                )
                                .await
                                {
                                    error!("[ActiveCartResponse] Failed to handle response: {}", e);
                                }
                            });
                        }
                        WsIncomingMessage::QuestionnaireUpdate {
                            channel_id,
                            urgency_level,
                            is_one_time,
                            frequency_type,
                            location_type,
                        } => {
                            // Handle questionnaire update after call has started
                            let db_pool = self.db_pool.get_ref().clone();
                            let user_map = self.user_map.clone();
                            let caller_id = self.user_id.clone();

                            actix_rt::spawn(async move {
                                use crate::handlers::ws_message_handlers::handle_questionnaire_update;

                                if let Err(e) = handle_questionnaire_update(
                                    channel_id,
                                    caller_id,
                                    urgency_level,
                                    is_one_time,
                                    frequency_type,
                                    location_type,
                                    &db_pool,
                                    &user_map,
                                )
                                .await
                                {
                                    error!("[QuestionnaireUpdate] Failed to handle update: {}", e);
                                }
                            });
                        }
                        WsIncomingMessage::ReviewCall {
                            channel_id,
                            user_id,
                            store_id,
                        } => {
                            // Handle vendor reviewing call (sequential routing)
                            let db_pool = self.db_pool.get_ref().clone();
                            let redis = Arc::new(self.redis.as_ref().clone());
                            let config = Arc::new(self.config.as_ref().clone());
                            let call_service = self.call_service.get_ref().clone();
                            let user_map = self.user_map.clone();

                            actix_rt::spawn(async move {
                                use crate::services::call::SequentialRoutingService;

                                info!(
                                    "[ReviewCall] Vendor {} at store {} reviewing call {}",
                                    user_id, store_id, channel_id
                                );

                                let sequential_service = SequentialRoutingService::new(
                                    db_pool.clone(),
                                    redis,
                                    config,
                                    call_service,
                                );

                                // Get routing session
                                match sequential_service
                                    .session_service
                                    .get_session_by_channel(&channel_id)
                                    .await
                                {
                                    Ok(Some(session)) => {
                                        // Parse UUIDs
                                        let user_uuid = match Uuid::parse_str(&user_id) {
                                            Ok(uuid) => uuid,
                                            Err(e) => {
                                                error!("[ReviewCall] Invalid user_id: {}", e);
                                                return;
                                            }
                                        };

                                        let store_uuid = match Uuid::parse_str(&store_id) {
                                            Ok(uuid) => uuid,
                                            Err(e) => {
                                                error!("[ReviewCall] Invalid store_id: {}", e);
                                                return;
                                            }
                                        };

                                        // Handle reviewing
                                        if let Err(e) = sequential_service
                                            .handle_vendor_reviewing(
                                                session.id,
                                                store_uuid,
                                                user_uuid,
                                                user_map,
                                            )
                                            .await
                                        {
                                            error!("[ReviewCall] Failed to handle reviewing: {}", e);
                                        }
                                    }
                                    Ok(None) => {
                                        info!(
                                            "[ReviewCall] No routing session found for channel {}",
                                            channel_id
                                        );
                                    }
                                    Err(e) => {
                                        error!(
                                            "[ReviewCall] Failed to get routing session: {}",
                                            e
                                        );
                                    }
                                }
                            });
                        }
                        WsIncomingMessage::ServiceQuoteSet {
                            item_id,
                            service_id,
                            final_price,
                            customer_id,
                            vendor_id,
                            store_id,
                            vendor_message,
                        } => {
                            // Handle vendor setting a quote for a service
                            let db_pool = self.db_pool.get_ref().clone();
                            let user_map = self.user_map.clone();
                            let vendor_user_id = self.user_id.clone();

                            actix_rt::spawn(async move {
                                use crate::models::cart::SetServiceQuoteRequest;
                                use crate::services::cart_service::CartService;

                                let request = SetServiceQuoteRequest {
                                    item_id,
                                    service_id,
                                    final_price,
                                    customer_id: customer_id.clone(),
                                    vendor_id: vendor_id.clone(),
                                    store_id: store_id.clone(),
                                    vendor_message: vendor_message.clone(),
                                };

                                let vendor_uuid = match Uuid::parse_str(&vendor_user_id) {
                                    Ok(uuid) => uuid,
                                    Err(e) => {
                                        error!("Invalid vendor user_id: {}", e);
                                        return;
                                    }
                                };

                                match CartService::set_service_quote(&db_pool, request, vendor_uuid).await {
                                    Ok(quote_response) => {
                                        info!(
                                            "Service quote set successfully: item_id={}, service_id={}, price={}",
                                            item_id, service_id, final_price
                                        );

                                        // Broadcast to customer via WebSocket (all sessions)
                                        if let Some(customer_sessions) = user_map.get(&customer_id) {
                                            // Get store and service names for the notification
                                            let store_name = sqlx::query_scalar::<_, String>(
                                                "SELECT name FROM stores WHERE id = $1"
                                            )
                                            .bind(Uuid::parse_str(&store_id).unwrap())
                                            .fetch_one(&db_pool)
                                            .await
                                            .unwrap_or_else(|_| "Store".to_string());

                                            let service_name = sqlx::query_scalar::<_, String>(
                                                "SELECT service_name FROM services WHERE id = $1"
                                            )
                                            .bind(service_id)
                                            .fetch_one(&db_pool)
                                            .await
                                            .unwrap_or_else(|_| "Service".to_string());

                                            let ws_message = WsOutgoingMessage::ServiceQuoteReceived {
                                                cart_item_id: item_id,
                                                service_id,
                                                final_price,
                                                store_id: store_id.clone(),
                                                store_name,
                                                service_name,
                                            };

                                            if let Ok(json) = serde_json::to_string(&ws_message) {
                                                for session in customer_sessions.iter() {
                                                    session.do_send(SendText(json.clone()));
                                                }
                                                info!("Quote broadcasted to {} customer session(s): {}", customer_sessions.len(), customer_id);
                                            }
                                        } else {
                                            info!("Customer {} not connected, quote saved for REST fallback", customer_id);
                                        }

                                        // Send "Price Updated" notification to both users via WebSocket
                                        let notification_message = format!(
                                            "Price Updated: {} - ₦{:.2}{}",
                                            quote_response.service_name,
                                            quote_response.quoted_price,
                                            quote_response.vendor_message
                                                .as_ref()
                                                .map(|msg| format!("\n{}", msg))
                                                .unwrap_or_default()
                                        );

                                        // Notify customer (all sessions)
                                        if let Some(customer_sessions) = user_map.get(&customer_id) {
                                            let notification = WsOutgoingMessage::CustomEvent {
                                                event_type: "price_updated".to_string(),
                                                payload: serde_json::json!({
                                                    "item_id": item_id,
                                                    "service_id": service_id,
                                                    "service_name": quote_response.service_name,
                                                    "price": quote_response.quoted_price,
                                                    "message": notification_message,
                                                    "vendor_message": quote_response.vendor_message,
                                                }),
                                            };

                                            if let Ok(json) = serde_json::to_string(&notification) {
                                                for session in customer_sessions.iter() {
                                                    session.do_send(SendText(json.clone()));
                                                }
                                                info!("Price update notification sent to {} customer session(s): {}", customer_sessions.len(), customer_id);
                                            }
                                        }

                                        // Notify vendor (confirmation) (all sessions)
                                        if let Some(vendor_sessions) = user_map.get(&vendor_user_id) {
                                            let notification = WsOutgoingMessage::CustomEvent {
                                                event_type: "price_update_confirmed".to_string(),
                                                payload: serde_json::json!({
                                                    "item_id": item_id,
                                                    "service_id": service_id,
                                                    "service_name": quote_response.service_name,
                                                    "price": quote_response.quoted_price,
                                                    "message": notification_message,
                                                }),
                                            };

                                            if let Ok(json) = serde_json::to_string(&notification) {
                                                for session in vendor_sessions.iter() {
                                                    session.do_send(SendText(json.clone()));
                                                }
                                                info!("Price update confirmation sent to {} vendor session(s): {}", vendor_sessions.len(), vendor_user_id);
                                            }
                                        }
                                    }
                                    Err(e) => {
                                        error!("Failed to set service quote: {}", e);
                                        // Send error back to vendor
                                        if let Some(vendor_sessions) = user_map.get(&vendor_user_id) {
                                            let error_msg = WsOutgoingMessage::Error {
                                                message: format!("Failed to set quote: {}", e),
                                                code: None,
                                            };
                                            if let Ok(json) = serde_json::to_string(&error_msg) {
                                                for session in vendor_sessions.iter() {
                                                    session.do_send(SendText(json.clone()));
                                                }
                                            }
                                        }
                                    }
                                }
                            });
                        }
                        WsIncomingMessage::Custom {
                            event_type,
                            payload,
                            conversation_id,
                        } => {
                            let payload_value =
                                payload.clone().unwrap_or(serde_json::Value::Null);
                            if let Some(conv_id_str) = conversation_id {
                                // Chat context: persist as message and notify other participant
                                info!(
                                    "[WebSocket] Custom message from {} (chat): event_type={}, conversation_id={}, payload={:?}",
                                    self.user_id, event_type, conv_id_str, payload_value
                                );
                                let user_id = self.user_id.clone();
                                let db_pool = self.db_pool.clone();
                                let user_map = self.user_map.clone();
                                let event_type = event_type.clone();
                                let payload = payload_value.clone();
                                actix_rt::spawn(async move {
                                    let conv_id = match Uuid::parse_str(&conv_id_str) {
                                        Ok(u) => u,
                                        Err(e) => {
                                            warn!(
                                                "[WebSocket] Invalid conversation_id for custom message: {}",
                                                e
                                            );
                                            if let Some(sessions) = user_map.get(&user_id) {
                                                let error_json = serde_json::to_string(&WsOutgoingMessage::Error {
                                                    message: "Invalid conversation_id".to_string(),
                                                    code: None,
                                                })
                                                .unwrap_or_default();
                                                for session in sessions.iter() {
                                                    let _ = session.do_send(SendText(error_json.clone()));
                                                }
                                            }
                                            return;
                                        }
                                    };
                                    let sender_uuid = match Uuid::parse_str(&user_id) {
                                        Ok(u) => u,
                                        Err(e) => {
                                            warn!("[WebSocket] Invalid user_id: {}", e);
                                            return;
                                        }
                                    };
                                    let chat_service = ChatService::new(db_pool.get_ref().clone());
                                    match chat_service
                                        .save_custom_message(
                                            conv_id,
                                            sender_uuid,
                                            event_type.clone(),
                                            payload.clone(),
                                        )
                                        .await
                                    {
                                        Ok((dto, recipient_id)) => {
                                            let reply_to_json = dto
                                                .reply_to
                                                .as_ref()
                                                .map(|r| serde_json::to_value(r).unwrap_or(serde_json::Value::Null));
                                            let custom_event_type = dto
                                                .custom_payload
                                                .as_ref()
                                                .map(|c| c.event_type.clone());
                                            let custom_payload = dto
                                                .custom_payload
                                                .as_ref()
                                                .map(|c| c.payload.clone());
                                            let ws_message = WsOutgoingMessage::ChatMessageReceived {
                                                message_id: dto.id.to_string(),
                                                conversation_id: dto.conversation_id.or(dto.group_conversation_id).unwrap_or_default().to_string(),
                                                sender_id: dto.sender_id.to_string(),
                                                sender_name: dto.sender_name.clone(),
                                                sender_full_name: dto.sender_full_name.clone(),
                                                sender_profile_image_url: dto.sender_profile_image_url.clone(),
                                                message_text: None,
                                                message_type: dto.message_type.clone(),
                                                file_name: None,
                                                file_url: None,
                                                thumbnail_url: None,
                                                mime_type: None,
                                                file_size: None,
                                                file_duration: None,
                                                reply_to: reply_to_json,
                                                is_forwarded: Some(dto.is_forwarded),
                                                created_at: dto.created_at.to_rfc3339(),
                                                amount: None,
                                                payment_request_id: None,
                                                money_status: None,
                                                custom_event_type,
                                                custom_payload,
                                            };
                                            send_chat_message_notification(
                                                &user_map,
                                                &recipient_id.to_string(),
                                                ws_message.clone(),
                                            );
                                            // Confirm to sender that the message was stored
                                            if let Some(sessions) = user_map.get(&user_id) {
                                                let msg_json = serde_json::to_string(&ws_message).unwrap_or_default();
                                                for session in sessions.iter() {
                                                    let _ = session.do_send(SendText(msg_json.clone()));
                                                }
                                            }
                                        }
                                        Err(e) => {
                                            warn!(
                                                "[WebSocket] Failed to save custom message: {}",
                                                e
                                            );
                                            if let Some(sessions) = user_map.get(&user_id) {
                                                let error_json = serde_json::to_string(&WsOutgoingMessage::Error {
                                                    message: format!("Failed to save message: {}", e),
                                                    code: None,
                                                })
                                                .unwrap_or_default();
                                                for session in sessions.iter() {
                                                    let _ = session.do_send(SendText(error_json.clone()));
                                                }
                                            }
                                        }
                                    }
                                });
                            } else if event_type == "questionnaire_update" {
                                // Persist the canonical questionnaire snapshot to the call row (spec §6).
                                let user_id = self.user_id.clone();
                                let db_pool = self.db_pool.clone();
                                let payload_for_persist = payload_value.clone();
                                actix_rt::spawn(async move {
                                    let p = &payload_for_persist;
                                    let intent = p.get("intent_type").and_then(|v| v.as_str());
                                    let description = p.get("request_description").and_then(|v| v.as_str());
                                    let urgency = p.get("urgency_level").and_then(|v| v.as_str());
                                    let one_time = p.get("is_one_time").and_then(|v| v.as_bool());
                                    let location = p.get("location_type").and_then(|v| v.as_str());
                                    let frequency = p.get("frequency_type").and_then(|v| v.as_str());
                                    let confirmed = p.get("questionnaire_confirmed").and_then(|v| v.as_bool()).unwrap_or(false);
                                    let _ = sqlx::query(
                                        r#"UPDATE calls SET
                                            intent_type = $1::call_intent_type,
                                            request_description = $2,
                                            urgency_level = $3::call_urgency_level,
                                            is_one_time = $4,
                                            location_type = $5::call_location_type,
                                            frequency_type = $6::call_frequency_type,
                                            questionnaire_confirmed = $7
                                           WHERE (caller_id = $8 OR callee_id = $8)
                                             AND status IN ('accepted', 'ringing')
                                             AND id IN (
                                                SELECT id FROM calls
                                                WHERE (caller_id = $8 OR callee_id = $8)
                                                  AND status IN ('accepted', 'ringing')
                                                ORDER BY created_at DESC LIMIT 1
                                             )"#,
                                    )
                                    .bind(intent)
                                    .bind(description)
                                    .bind(urgency)
                                    .bind(one_time)
                                    .bind(location)
                                    .bind(frequency)
                                    .bind(confirmed)
                                    .bind(user_id)
                                    .execute(db_pool.get_ref())
                                    .await;
                                });
                                // Still forward to the vendor so they see the questionnaire data.
                                let user_id2 = self.user_id.clone();
                                let user_map2 = self.user_map.clone();
                                let db_pool2 = self.db_pool.clone();
                                let event_type_fwd = event_type.clone();
                                let payload_fwd = payload_value.clone();
                                actix_rt::spawn(async move {
                                    let row = sqlx::query(
                                        "SELECT caller_id, callee_id FROM calls
                                         WHERE (caller_id = $1 OR callee_id = $1)
                                           AND status IN ('accepted', 'ringing')
                                         ORDER BY created_at DESC LIMIT 1",
                                    )
                                    .bind(&user_id2)
                                    .fetch_optional(db_pool2.get_ref())
                                    .await;
                                    if let Ok(Some(row)) = row {
                                        let caller_id: String = row.get("caller_id");
                                        let callee_id: String = row.get("callee_id");
                                        let other_id = if caller_id.eq_ignore_ascii_case(&user_id2) { callee_id } else { caller_id };
                                        send_chat_message_notification(
                                            &user_map2,
                                            &other_id,
                                            WsOutgoingMessage::CustomEvent { event_type: event_type_fwd, payload: payload_fwd },
                                        );
                                    }
                                });
                            } else {
                                // Call context: forward to the other participant so they see the popup; echo to sender for confirmation
                                info!(
                                    "[WebSocket] Custom message from {} (call): event_type={}, payload={:?}",
                                    self.user_id, event_type, payload_value
                                );
                                let user_id = self.user_id.clone();
                                let user_map = self.user_map.clone();
                                let db_pool = self.db_pool.clone();
                                let event_type_fwd = event_type.clone();
                                let payload_fwd = payload_value.clone();
                                actix_rt::spawn(async move {
                                    // Find active call where this user is caller or callee
                                    let row = sqlx::query(
                                        r#"
                                        SELECT caller_id, callee_id
                                        FROM calls
                                        WHERE (caller_id = $1 OR callee_id = $1)
                                          AND status IN ('accepted', 'ringing')
                                        ORDER BY created_at DESC
                                        LIMIT 1
                                        "#,
                                    )
                                    .bind(&user_id)
                                    .fetch_optional(db_pool.get_ref())
                                    .await;
                                    if let Ok(Some(row)) = row {
                                        let caller_id: String = row.get("caller_id");
                                        let callee_id: String = row.get("callee_id");
                                        let other_id = if caller_id.eq_ignore_ascii_case(&user_id) {
                                            callee_id
                                        } else {
                                            caller_id
                                        };
                                        let ws_message = WsOutgoingMessage::CustomEvent {
                                            event_type: event_type_fwd,
                                            payload: payload_fwd,
                                        };
                                        send_chat_message_notification(
                                            &user_map,
                                            &other_id,
                                            ws_message,
                                        );
                                    }
                                });
                                // Echo to sender so they get confirmation (frontend can hide overlay for echo_*)
                                let echo = WsOutgoingMessage::CustomEvent {
                                    event_type: format!("echo_{}", event_type),
                                    payload: payload_value,
                                };
                                if let Ok(json) = serde_json::to_string(&echo) {
                                    ctx.text(json);
                                }
                            }
                        }
                    }
                } else {
                    // Check for known-but-differently-formatted messages from React Native
                    let handled = if let Ok(val) = serde_json::from_str::<serde_json::Value>(&text) {
                        if let Some(inner) = val.get("check_online_status") {
                            // React Native sends {"check_online_status":{"user_id":"..."}} to check presence.
                            // Respond with online status and don't log a warning.
                            if let Some(uid) = inner.get("user_id").and_then(|v| v.as_str()) {
                                let is_online = self.user_map.contains_key(uid);
                                let response = serde_json::json!({
                                    "type": "online_status",
                                    "user_id": uid,
                                    "is_online": is_online
                                });
                                if let Ok(json) = serde_json::to_string(&response) {
                                    ctx.text(json);
                                }
                            }
                            true // handled
                        } else if val.get("type").and_then(|v| v.as_str()) == Some("UpdateCallStatus") {
                            // Frontend sometimes sends PascalCase "UpdateCallStatus" instead of snake_case "update_call_status"
                            // Handle this variant for backward compatibility
                            if let (Some(channel_id), Some(status)) = (
                                val.get("channel_id").and_then(|v| v.as_str()),
                                val.get("status").and_then(|v| v.as_str()),
                            ) {
                                info!(
                                    "Received PascalCase UpdateCallStatus from {} - normalizing to snake_case",
                                    self.user_id
                                );
                                let db_pool = self.db_pool.get_ref().clone();
                                let redis = Arc::new(self.redis.as_ref().clone());
                                let config = Arc::new(self.config.as_ref().clone());
                                let call_service = self.call_service.get_ref().clone();
                                let user_map = self.user_map.clone();
                                let call_request_map = self.call_request_map.clone();
                                let user_id = self.user_id.clone();
                                let channel_id = channel_id.to_string();
                                let status = status.to_string();

                                actix_rt::spawn(async move {
                                    handle_update_call_status(
                                        channel_id,
                                        status,
                                        user_id,
                                        db_pool,
                                        redis,
                                        config,
                                        call_service,
                                        user_map,
                                        call_request_map,
                                    )
                                    .await;
                                });
                                true // handled
                            } else {
                                false
                            }
                        } else {
                            false
                        }
                    } else {
                        false
                    };

                    if !handled {
                        warn!("Invalid message format from {}: {}", self.user_id, text);
                        let err = WsOutgoingMessage::Error {
                            message: "Invalid message format".to_string(),
                            code: None,
                        };
                        if let Ok(json) = serde_json::to_string(&err) {
                            ctx.text(json);
                        }
                    }
                }
            }
            Ok(ws::Message::Binary(_)) => {
                warn!("Received unexpected binary message from {}", self.user_id);
            }
            Ok(ws::Message::Close(_)) => {
                info!("WebSocket closing for {}", self.user_id);
                ctx.stop()
            }
            Err(e) => {
                error!("WebSocket error for {}: {:?}", self.user_id, e);
            }
            _ => {}
        }
    }
}

// WebSocket handshake and actor start
pub async fn ws_index(
    req: HttpRequest,
    stream: web::Payload,
    user_map: web::Data<UserConnMap>,
    call_request_map: web::Data<CallRequestMap>,
    bulk_dispatch_signals: web::Data<BulkDispatchSignalMap>,
    call_service: web::Data<Arc<CallService>>,
    db_pool: web::Data<DbPool>,
    redis: web::Data<RedisClient>,
    config: web::Data<Config>,
    assignment_service: web::Data<Arc<ChatAssignmentService>>,
    pstn_fallback_service: web::Data<Arc<PstnFallbackService>>,
    direct_call_service: web::Data<Arc<DirectCallService>>,
    call_settings_service: web::Data<CallSettingsService>,
    query: web::Query<std::collections::HashMap<String, String>>,
) -> Result<HttpResponse, Error> {
    // Log connection attempt for debugging React Native issues
    let user_agent = req
        .headers()
        .get("user-agent")
        .and_then(|h| h.to_str().ok())
        .unwrap_or("unknown");
    let origin = req
        .headers()
        .get("origin")
        .and_then(|h| h.to_str().ok())
        .unwrap_or("none");

    let is_react_native = user_agent.contains("ReactNative")
        || user_agent.contains("okhttp") // Android WebSocket library
        || user_agent.contains("CFNetwork") // iOS WebSocket library
        || origin == "none"; // React Native often doesn't send Origin

    info!(
        "WebSocket connection attempt - User-Agent: {}, Origin: {}, React Native: {}, Headers: {:?}, Query: {:?}, URI: {}",
        user_agent,
        origin,
        is_react_native,
        req.headers(),
        query,
        req.uri()
    );

    // A JWT is the only accepted proof of identity here. This endpoint used
    // to also accept a bare `?user_id=<uuid>` with no verification at all —
    // that let anyone who knew or guessed a user's id connect as them and
    // receive their calls/chat. Removed entirely rather than hardened: an
    // unauthenticated identity claim is never acceptable, not even as a
    // fallback (CLAUDE.md section 2.3).
    let user_id = if let Some(token) = query.get("token") {
        let jwt_service = JwtService::new(
            config.auth.jwt_secret.clone(),
            config.auth.session_duration_hours,
        );

        match jwt_service.validate_token(token) {
            Ok(token_data) => {
                info!("WebSocket authenticated user: {}", token_data.claims.sub);
                // Normalize user_id from JWT to ensure consistent format in user_map
                token_data.claims.sub.to_lowercase().trim().to_string()
            }
            Err(e) => {
                error!("WebSocket authentication failed: {}", e);
                return Ok(HttpResponse::Unauthorized().json(serde_json::json!({
                    "error": "Invalid or expired token",
                    "details": format!("{}", e)
                })));
            }
        }
    } else {
        error!("WebSocket connection requires a token parameter");
        return Ok(HttpResponse::Unauthorized().json(serde_json::json!({
            "error": "Missing token parameter",
            "hint": "Add ?token=YOUR_JWT_TOKEN to the WebSocket URL"
        })));
    };

    let ws = MyWebSocket {
        user_id: user_id.clone(),
        user_map: user_map.get_ref().clone(),
        call_request_map: call_request_map.get_ref().clone(),
        bulk_dispatch_signals: bulk_dispatch_signals.get_ref().clone(),
        call_service: call_service.clone(),
        db_pool: db_pool.clone(),
        redis: redis.clone(),
        config: config.clone(),
        assignment_service: assignment_service.clone(),
        pstn_fallback_service: pstn_fallback_service.clone(),
        direct_call_service: direct_call_service.clone(),
        call_settings_service: call_settings_service.clone(),
        hb: Instant::now(),
    };

    // Start WebSocket connection
    match ws::start(ws, &req, stream) {
        Ok(response) => {
            info!(
                "WebSocket handshake successful for user: {} (React Native: {})",
                user_id, is_react_native
            );
            Ok(response)
        }
        Err(e) => {
            error!(
                "WebSocket handshake failed for user: {} (React Native: {}) - Error: {:?}, Headers: {:?}",
                user_id, is_react_native, e, req.headers()
            );
            // Return a more descriptive error for debugging
            Err(actix_web::error::ErrorInternalServerError(format!(
                "WebSocket handshake failed: {:?}. Check server logs for details.",
                e
            )))
        }
    }
}

pub async fn get_call_by_channel_id_handler(
    path: actix_web::web::Path<String>,
    call_service: actix_web::web::Data<std::sync::Arc<crate::services::call_service::CallService>>,
) -> actix_web::Result<actix_web::HttpResponse> {
    let channel_id = path.into_inner();
    log::info!(
        "get_call_by_channel_id_handler called with channel_id: {}",
        channel_id
    );
    match call_service.get_call_by_channel_id(&channel_id).await {
        Ok(call) => {
            log::info!("Call found for channel_id: {}", channel_id);
            Ok(actix_web::HttpResponse::Ok().json(call))
        }
        Err(e) => {
            log::error!("Error fetching call for channel_id {}: {}", channel_id, e);
            Ok(actix_web::HttpResponse::InternalServerError().body(format!("Error: {}", e)))
        }
    }
}

/// Helper function to send notification via WebSocket (chat, call, or generic event)
/// This can be called from various handlers to notify recipients
pub fn send_chat_message_notification(
    user_map: &UserConnMap,
    recipient_id: &str,
    message: WsOutgoingMessage,
) {
    // Normalize recipient_id to match user_map key format
    let normalized_id = recipient_id.to_lowercase().trim().to_string();
    let sessions = user_map
        .get(&normalized_id)
        .or_else(|| user_map.get(recipient_id));

    if let Some(sessions) = sessions {
        // Determine context based on message type for clearer logging
        let context = match &message {
            WsOutgoingMessage::ChatMessageReceived { .. } => "chat message",
            WsOutgoingMessage::InstantProductSent { .. } => "instant product",
            WsOutgoingMessage::InstantServiceSent { .. } => "instant service",
            WsOutgoingMessage::CustomEvent { .. } => "call event",
            _ => "event",
        };

        match serde_json::to_string(&message) {
            Ok(json) => {
                info!(
                    "Sending {} notification via WebSocket to recipient {} ({} session(s))",
                    context,
                    recipient_id,
                    sessions.len()
                );
                for addr in sessions.iter() {
                    addr.do_send(SendText(json.clone()));
                }
            }
            Err(e) => {
                error!(
                    "Failed to serialize {} for WebSocket notification: {}",
                    context, e
                );
            }
        }
    } else {
        info!(
            "Recipient {} not connected via WebSocket, skipping notification",
            recipient_id
        );
    }
}

/// Broadcast call statistics to all connected admins
/// This function should be called when call statistics change
pub async fn broadcast_call_statistics_to_admins(
    user_map: &UserConnMap,
    db_pool: &DbPool,
    statistics: crate::services::admin_service::CallStatistics,
) {
    // Get all active admin IDs from database
    let admin_ids: Vec<Uuid> =
        match sqlx::query_scalar!("SELECT id FROM admins WHERE status = 'active'")
            .fetch_all(db_pool)
            .await
        {
            Ok(ids) => ids,
            Err(e) => {
                error!("Failed to fetch admin IDs: {}", e);
                return;
            }
        };

    let message = WsOutgoingMessage::CallStatisticsUpdated {
        statistics,
        timestamp: chrono::Utc::now().to_rfc3339(),
    };

    let json_message = match serde_json::to_string(&message) {
        Ok(json) => json,
        Err(e) => {
            error!("Failed to serialize call statistics message: {}", e);
            return;
        }
    };

    // Broadcast to all connected admins
    let mut broadcast_count = 0;
    for admin_id in admin_ids {
        // Normalize admin_id to match user_map key format
        let admin_id_str = admin_id.to_string().to_lowercase().trim().to_string();
        let sessions = user_map.get(&admin_id_str).or_else(|| {
            // Fallback to non-normalized version for backward compatibility
            user_map.get(&admin_id.to_string())
        });

        if let Some(sessions) = sessions {
            info!("Broadcasting call statistics to admin: {} ({} session(s))", admin_id_str, sessions.len());
            for addr in sessions.iter() {
                addr.do_send(SendText(json_message.clone()));
            }
            broadcast_count += sessions.len();
        }
    }

    if broadcast_count > 0 {
        info!(
            "Broadcast call statistics to {} connected admin(s)",
            broadcast_count
        );
    } else {
        info!("No admins connected, skipping call statistics broadcast");
    }
}
