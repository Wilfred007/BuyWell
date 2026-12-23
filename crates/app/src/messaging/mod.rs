//! Application use cases for the messaging context: create direct/group
//! conversations, add a participant, get/list conversations, send/list
//! messages, team chat routing (assign/transfer/unassign/resolve, the
//! unassigned queue, and the team workload dashboard), location sharing
//! (start/stop/pause/resume, post/read updates, list active sessions),
//! instant product/service offers (send/get/respond, plus
//! convert-to-permanent and mark-as-converted for products), and chat
//! requests (start/list/accept/decline, plus pre-conversation messages).

pub mod accept_chat_request;
pub mod acknowledge_delivery;
pub mod add_chat_request_message;
pub mod add_participant;
pub mod advance_read_state;
pub mod assign_conversation;
pub mod change_reaction;
pub mod convert_instant_product_offer;
pub mod create_direct_conversation;
pub mod create_group_conversation;
pub mod decline_chat_request;
pub mod delete_message;
pub mod dispatch_chat_transfer_messages;
pub mod edit_message;
pub mod forward_message;
pub mod get_active_location_sessions;
pub mod get_chat_request_messages;
pub mod get_conversation;
pub mod get_conversation_livekit_token;
pub mod get_instant_product_offer;
pub mod get_instant_service_offer;
pub mod get_location_history;
pub mod get_my_assigned_chats;
pub mod get_team_workload;
pub mod get_unassigned_chats;
pub mod instant_product;
pub mod list_broadcast_recipients;
pub mod list_group_conversations;
pub mod list_incoming_chat_requests;
pub mod list_messages;
pub mod list_my_chat_requests;
pub mod list_reactions;
pub mod list_store_chat_requests;
pub mod list_user_conversations;
pub mod mark_instant_product_offer_converted;
pub mod pause_location_sharing;
pub mod product_cards;
pub mod publish_typing;
pub mod reply_to_message;
pub mod request_money;
pub mod resolve_conversation;
pub mod respond_to_instant_product_offer;
pub mod respond_to_instant_service_offer;
pub mod resume_location_sharing;
pub mod send_attachment;
pub mod send_broadcast;
pub mod send_instant_product_offer;
pub mod send_instant_service_offer;
pub mod send_location_update;
pub mod send_message;
pub mod start_chat_request;
pub mod start_location_sharing;
pub mod stop_location_sharing;
pub mod testing;
pub mod transfer_conversation;
pub mod transfer_money;
pub mod unassign_conversation;
pub mod update_chat_availability;
