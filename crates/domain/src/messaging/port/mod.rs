//! Messaging ports: conversation repository, message repository, chat
//! assignment, and team-member presence. Signatures speak domain types
//! only.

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
pub mod location_update_store;
pub mod message_engagement_repository;
pub mod message_repository;
pub mod receipt_repository;
pub mod team_member_status_repository;

pub use call_instant_product_offer_repository::CallInstantProductOfferRepository;
pub use chat_assignment_repository::ChatAssignmentRepository;
pub use chat_broadcast_repository::{
    BroadcastClaim, BroadcastDelivery, BroadcastReceipt, BroadcastRecipient, BroadcastWrite,
    ChatBroadcastRepository,
};
pub use chat_money_repository::{ChatMoneyRepository, RequestMoneyOutcome, RequestMoneyReceipt};
pub use chat_request_repository::ChatRequestRepository;
pub use chat_transfer_delivery_repository::{ChatTransferDeliveryRepository, ChatTransferPayload};
pub use conversation_repository::ConversationRepository;
pub use instant_product_offer_repository::InstantProductOfferRepository;
pub use instant_service_offer_repository::InstantServiceOfferRepository;
pub use location_sharing_repository::LocationSharingRepository;
pub use location_update_store::LocationUpdateStore;
pub use message_engagement_repository::{MessageEngagementRepository, ReadAdvance};
pub use message_repository::{
    MessageDetail, MessageMediaDetail, MessageRepository, MoneySentMessageDetail,
    PaymentRequestMessageDetail,
};
pub use receipt_repository::{DeliveryOutcome, NewDelivery, ReceiptRepository};
pub use team_member_status_repository::TeamMemberStatusRepository;

pub mod product_card_repository;
pub use product_card_repository::{
    ProductCardDetail, ProductCardKind, ProductCardRepository, ProductCardStatus,
};
