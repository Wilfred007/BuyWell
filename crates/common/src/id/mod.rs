//! Strongly-typed identifier newtypes and the `newtype_id!` macro that
//! generates them. Distinct types per identifier prevent mixing — e.g. passing
//! a `UserId` where a `WalletId` is expected will not compile.

pub mod address;
pub mod admin;
pub mod call;
pub mod call_instant_product_offer;
pub mod call_participant;
pub mod cart;
pub mod chat_assignment;
pub mod chat_request;
pub mod circle;
pub mod conversation;
pub mod device_token;
pub mod favourite;
pub mod instant_offer;
pub mod keyword;
pub mod location_sharing;
pub mod macros;
pub mod media;
pub mod message;
pub mod notification;
pub mod order;
pub mod order_item;
pub mod otp;
pub mod outbox;
pub mod payment_request;
pub mod product;
pub mod product_group;
pub mod reconciliation;
pub mod routing_session;
pub mod service;
pub mod service_package;
pub mod service_quote;
pub mod session;
pub mod store;
pub mod store_category;
pub mod store_review;
pub mod transaction;
pub mod user;
pub mod user_category;
pub mod vendor_queue_attempt;
pub mod wallet;

pub use address::AddressId;
pub use admin::AdminId;
pub use call::CallId;
pub use call_instant_product_offer::CallInstantProductOfferId;
pub use call_participant::CallParticipantId;
pub use cart::CartId;
pub use chat_assignment::ChatAssignmentId;
pub use chat_request::{ChatRequestId, ChatRequestMessageId, ChatRequestTargetId};
pub use circle::CircleId;
pub use conversation::ConversationId;
pub use device_token::DeviceTokenId;
pub use favourite::FavouriteId;
pub use instant_offer::{InstantProductOfferId, InstantServiceOfferId};
pub use keyword::KeywordId;
pub use location_sharing::LocationSharingSessionId;
pub use media::MediaId;
pub use message::MessageId;
pub use notification::NotificationId;
pub use order::OrderId;
pub use order_item::OrderItemId;
pub use otp::OtpChallengeId;
pub use outbox::OutboxMessageId;
pub use payment_request::PaymentRequestId;
pub use product::ProductId;
pub use product_group::ProductGroupId;
pub use reconciliation::ReconciliationIssueId;
pub use routing_session::RoutingSessionId;
pub use service::{CatalogCategoryId, ServiceId};
pub use service_package::ServicePackageId;
pub use service_quote::ServiceQuoteId;
pub use session::{RefreshTokenId, SessionId};
pub use store::StoreId;
pub use store_category::StoreCategoryId;
pub use store_review::StoreReviewId;
pub use transaction::{IdempotencyKey, LedgerTransactionId};
pub use user::UserId;
pub use user_category::UserCategoryId;
pub use vendor_queue_attempt::VendorQueueAttemptId;
pub use wallet::{LedgerAccountId, WalletId};

/// Failure to parse a strongly-typed identifier from a string that was not a
/// valid UUID. Carries the identifier type name and the offending input.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid {kind}: {value:?}")]
pub struct IdParseError {
    /// The name of the identifier type that failed to parse, e.g. `"UserId"`.
    pub kind: &'static str,
    /// The input that was not a valid UUID.
    pub value: String,
}
