//! The [`DeviceTokenRepository`] port: device-token registration, listing,
//! and revocation.

use kudicall_common::{DeviceTokenId, UserId};

use crate::error::DomainError;
use crate::notification::entity::DeviceToken;
use crate::notification::value_object::{DeviceIdentifier, TokenKind};

/// Reads and writes device tokens.
#[async_trait::async_trait]
pub trait DeviceTokenRepository: Send + Sync {
    /// Upsert on `(user_id, device_identifier)` within the token's kind:
    /// re-registering the same device updates its token in place rather than
    /// creating a duplicate row. A regular and a VoIP token for the same
    /// device are separate registrations and never overwrite each other. Returns the persisted entity — on a conflict, its
    /// `id` is the pre-existing row's id, not `token.id` (mirrors what an
    /// `INSERT ... ON CONFLICT DO UPDATE ... RETURNING` naturally gives
    /// back; the caller cannot otherwise learn which id actually survived).
    async fn register(&self, token: &DeviceToken) -> Result<DeviceToken, DomainError>;

    /// List every device token registered for `user_id`.
    async fn list_for_user(&self, user_id: UserId) -> Result<Vec<DeviceToken>, DomainError>;

    /// Delete scoped by `user_id AND id` in one call. Zero rows affected
    /// means [`DomainError::DeviceTokenNotFound`] whether the id never
    /// existed or belongs to someone else — no separate ownership check, no
    /// oracle for which.
    async fn revoke(&self, user_id: UserId, id: DeviceTokenId) -> Result<(), DomainError>;

    /// Delete the caller's tokens for one physical device. `kind` limits the
    /// delete to that kind; `None` removes every kind, which is what logout
    /// wants. Zero rows affected is [`DomainError::DeviceTokenNotFound`], with
    /// the same no-oracle scoping to `user_id` as [`Self::revoke`].
    async fn revoke_by_device_identifier(
        &self,
        user_id: UserId,
        device_identifier: &DeviceIdentifier,
        kind: Option<TokenKind>,
    ) -> Result<(), DomainError>;
}
