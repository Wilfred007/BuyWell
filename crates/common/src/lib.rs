//! Cross-cutting primitives shared by every KudiCall crate: money, currency,
//! identifiers, time, base errors, and pagination.
//!
//! `common` sits at the bottom of the dependency graph and depends on no other
//! internal crate. The most-used types are re-exported at the
//! crate root, so downstream code writes `common::Money`, not
//! `common::money::amount::Money`.
#![warn(missing_docs)]

pub mod error;
pub mod id;
pub mod money;
pub mod pagination;
pub mod secret;
pub mod time;

pub use id::{
    AddressId, AdminId, CallId, CallInstantProductOfferId, CallParticipantId, CartId,
    CatalogCategoryId, ChatAssignmentId, ChatRequestId, ChatRequestMessageId, ChatRequestTargetId,
    CircleId, ConversationId, DeviceTokenId, FavouriteId, IdParseError, IdempotencyKey,
    InstantProductOfferId, InstantServiceOfferId, KeywordId, LedgerAccountId, LedgerTransactionId,
    LocationSharingSessionId, MediaId, MessageId, NotificationId, OrderId, OrderItemId,
    OtpChallengeId, OutboxMessageId, PaymentRequestId, ProductGroupId, ProductId,
    ReconciliationIssueId, RefreshTokenId, RoutingSessionId, ServiceId, ServicePackageId,
    ServiceQuoteId, SessionId, StoreCategoryId, StoreId, StoreReviewId, UserCategoryId, UserId,
    VendorQueueAttemptId, WalletId,
};
pub use money::amount::Money;
pub use money::currency::{Currency, UnknownCurrency};
pub use money::error::{MoneyError, MoneyParseError, MAX_MONEY_SCALE};
pub use money::rounding::{split_evenly, RoundingPolicy};
pub use secret::{SecretError, SecretString};
pub use time::{Clock, SystemClock};

#[cfg(feature = "test-support")]
pub use time::TestClock;
