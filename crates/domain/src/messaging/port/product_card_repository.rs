//! Identity-only persistence port for retained catalog and cart messages.

use super::MessageDetail;
use crate::error::DomainError;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use kudicall_common::{ConversationId, MessageId, Money, ProductId, StoreId, UserId};

/// The canonical source of a product card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProductCardKind {
    /// A merchant shares an active catalog listing.
    SharedProduct,
    /// A buyer shares their own canonical cart line.
    CartProduct,
}
impl ProductCardKind {
    /// Stable persisted message kind.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SharedProduct => "shared_product",
            Self::CartProduct => "cart_product",
        }
    }
}
/// Whether the canonical cart line remains present.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProductCardStatus {
    /// The source was available at snapshot time.
    Active,
    /// The buyer removed the source cart line.
    Removed,
}
impl ProductCardStatus {
    /// Stable persisted lifecycle state.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Removed => "removed",
        }
    }
}
/// Immutable catalog details captured when sent, or refreshed by explicit cart sync.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProductCardDetail {
    /// Canonical product identity retained even if the catalog changes.
    pub product_id: ProductId,
    /// Merchant identity at snapshot time.
    pub store_id: StoreId,
    /// Listing name at snapshot time.
    pub product_name: String,
    /// Optional listing description at snapshot time.
    pub description: Option<String>,
    /// Exact NGN unit price at snapshot time.
    pub unit_price: Money,
    /// First canonical product image at snapshot time.
    pub image_url: Option<String>,
    /// Canonical quantity, retained when a line is removed.
    pub quantity: u32,
    /// Source presence at snapshot time.
    pub status: ProductCardStatus,
}
/// Atomic authorization, canonical snapshot capture and retained revisions.
#[async_trait]
pub trait ProductCardRepository: Send + Sync {
    /// Derives all content from a locked catalog or actor-owned cart line.
    async fn send(
        &self,
        conversation_id: ConversationId,
        actor_id: UserId,
        product_id: ProductId,
        kind: ProductCardKind,
        now: DateTime<Utc>,
    ) -> Result<MessageDetail, DomainError>;
    /// Retains the prior snapshot and refreshes an original sender-owned cart card.
    async fn sync_cart(
        &self,
        message_id: MessageId,
        actor_id: UserId,
        now: DateTime<Utc>,
    ) -> Result<MessageDetail, DomainError>;
}
