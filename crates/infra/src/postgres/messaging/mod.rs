//! Postgres adapters for the messaging bounded context.

pub mod call_instant_product_offer_repository;
pub mod chat_assignment_repository;
pub mod chat_broadcast_repository;
pub mod chat_money_repository;
pub mod chat_request_repository;
pub mod chat_transfer_delivery_repository;
pub mod conversation_repository;
pub mod instant_product_offer_repository;
pub mod instant_service_offer_repository;
pub mod location_sharing_repository;
pub mod message_engagement_repository;
pub mod message_repository;
pub mod receipt_repository;
pub mod team_member_status_repository;

pub use call_instant_product_offer_repository::PgCallInstantProductOfferRepository;
pub use chat_assignment_repository::PgChatAssignmentRepository;
pub use chat_broadcast_repository::PgChatBroadcastRepository;
pub use chat_money_repository::PgChatMoneyRepository;
pub use chat_transfer_delivery_repository::PgChatTransferDeliveryRepository;

#[cfg(test)]
mod tests;
pub use chat_request_repository::PgChatRequestRepository;
pub use conversation_repository::PgConversationRepository;
pub use instant_product_offer_repository::PgInstantProductOfferRepository;
pub use instant_service_offer_repository::PgInstantServiceOfferRepository;
pub use location_sharing_repository::PgLocationSharingRepository;
pub use message_engagement_repository::PgMessageEngagementRepository;
pub use message_repository::PgMessageRepository;
pub use receipt_repository::PgReceiptRepository;
pub use team_member_status_repository::PgTeamMemberStatusRepository;

/// Canonical retained product card persistence.
pub mod product_card_repository;
pub use product_card_repository::PgProductCardRepository;
