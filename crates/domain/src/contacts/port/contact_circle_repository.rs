//! The [`ContactCircleRepository`] port: contact circles and their
//! membership.

use kudicall_common::{CircleId, UserId};

use crate::contacts::entity::{CircleMembership, ContactCircle};
use crate::error::DomainError;

/// Reads and writes contact circles and their membership. Non-transactional
/// at the port level — `create` bundles the circle insert and the founding
/// membership insert into one call so a caller can't observe a circle with
/// no members, but the atomicity of that bundling is an adapter-internal
/// detail (an internal SQL transaction in the Postgres adapter), not
/// something this trait exposes explicit `begin`/`commit` for.
#[async_trait::async_trait]
pub trait ContactCircleRepository: Send + Sync {
    /// Create a circle and its founding membership together.
    async fn create(
        &self,
        circle: &ContactCircle,
        creator_membership: &CircleMembership,
    ) -> Result<(), DomainError>;

    /// Find a circle by id, or `None` if it doesn't exist.
    async fn find_by_id(&self, id: CircleId) -> Result<Option<ContactCircle>, DomainError>;

    /// List every circle `user_id` belongs to.
    async fn list_for_user(&self, user_id: UserId) -> Result<Vec<ContactCircle>, DomainError>;

    /// Find one user's membership in one circle, or `None` if they aren't a
    /// member.
    async fn find_membership(
        &self,
        circle_id: CircleId,
        user_id: UserId,
    ) -> Result<Option<CircleMembership>, DomainError>;

    /// List every member of a circle.
    async fn list_members(&self, circle_id: CircleId)
        -> Result<Vec<CircleMembership>, DomainError>;

    /// Count a circle's current members (for the capacity check).
    async fn member_count(&self, circle_id: CircleId) -> Result<i64, DomainError>;

    /// Add one member. Callers must have already checked role and capacity —
    /// this method itself does not enforce either (that's `AddCircleMember`'s
    /// job, in `app`).
    async fn add_member(&self, membership: &CircleMembership) -> Result<(), DomainError>;
}
