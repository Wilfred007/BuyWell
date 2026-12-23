//! The commerce unit-of-work: [`CommerceUnitOfWork`] begins a transaction
//! that yields a [`CommerceTx`] handle, over which the app runs the atomic
//! create-store-with-owner and remove-team-member-with-invariant-check
//! sequences, then commits. The concrete `sqlx::Transaction` lives entirely
//! in infra; the app sees only these domain-typed methods. Dropping a
//! `CommerceTx` without `commit` rolls back.

use crate::commerce::entity::{Store, StoreTeamMember};
use crate::commerce::value_object::StoreHours;
use crate::error::DomainError;
use kudicall_common::{StoreId, UserId};

/// Opens commerce transactions.
#[async_trait::async_trait]
pub trait CommerceUnitOfWork: Send + Sync {
    /// Begin a transaction and return its handle. The transaction is live
    /// until the handle is committed or dropped.
    async fn begin(&self) -> Result<Box<dyn CommerceTx>, DomainError>;
}

/// A live commerce transaction. All operations run inside one database
/// transaction; `commit` finalises it, dropping without commit rolls back.
#[async_trait::async_trait]
pub trait CommerceTx: Send {
    /// Lock and load a store for a mutation whose validity depends on its
    /// current owner, status, or hierarchy position.
    async fn find_store_for_update(
        &mut self,
        store_id: StoreId,
    ) -> Result<Option<Store>, DomainError>;

    /// Insert a new store within this transaction. Does **not** insert the
    /// store's first `Owner` membership — the caller (`CreateStore`) calls
    /// [`Self::add_team_member`] separately, within the same transaction.
    async fn create_store(&mut self, store: &Store) -> Result<(), DomainError>;

    /// Insert a new team membership within this transaction.
    async fn add_team_member(&mut self, member: &StoreTeamMember) -> Result<(), DomainError>;

    /// Remove a team membership within this transaction. Implementations
    /// must lock the store's team rows (`SELECT … FOR UPDATE`) before
    /// counting remaining `Owner`s, so two concurrent removals of different
    /// owners cannot both succeed and leave the store with zero (the
    /// canonical-lock-ordering rule).
    async fn remove_team_member(
        &mut self,
        store_id: StoreId,
        user_id: UserId,
    ) -> Result<(), DomainError>;

    /// Replace a store's weekly hours within this transaction.
    async fn update_store_hours(
        &mut self,
        store_id: StoreId,
        hours: &StoreHours,
    ) -> Result<(), DomainError>;

    /// Commit the transaction, consuming the handle.
    async fn commit(self: Box<Self>) -> Result<(), DomainError>;
}
