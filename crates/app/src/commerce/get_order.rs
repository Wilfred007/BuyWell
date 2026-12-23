//! [`GetOrder`]: read a single order, with everything its detail screen shows,
//! on behalf of someone allowed to see it.

use std::collections::HashMap;
use std::sync::Arc;

use kudicall_common::{OrderId, OrderItemId, UserId};
use kudicall_domain::commerce::{
    Order, OrderBuyer, OrderRepository, OrderStatusEntry, StoreTeamMemberRepository, TeamRole,
};
use kudicall_domain::error::DomainError;

use crate::error::UseCaseError;

/// How the person reading an order relates to it. One person can be both:
/// a store owner ordering from their own store is buyer and member.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OrderViewer {
    /// They placed the order.
    pub is_buyer: bool,
    /// Their role on the order's store team, if they are on it.
    pub team_role: Option<TeamRole>,
}

impl OrderViewer {
    /// Whether they may see the seller's side of the money.
    pub fn is_store_member(&self) -> bool {
        self.team_role.is_some()
    }

    /// Owners and managers act for the store; staff do not.
    pub fn is_store_manager(&self) -> bool {
        matches!(self.team_role, Some(TeamRole::Owner | TeamRole::Manager))
    }
}

/// An order plus what its detail screen needs around it.
#[derive(Debug, Clone)]
pub struct OrderDetail {
    /// The order itself.
    pub order: Order,
    /// The store's current name.
    pub store_name: String,
    /// The buyer.
    pub buyer: OrderBuyer,
    /// Current product image per line, keyed by line id.
    pub item_image_urls: HashMap<OrderItemId, String>,
    /// Status transitions, oldest first. Empty means the history is unknown
    /// (an order older than the history table), not that nothing happened.
    pub status_history: Vec<OrderStatusEntry>,
    /// How the reader relates to the order.
    pub viewer: OrderViewer,
}

/// Reads an order by id for `actor`. An order is visible to its buyer and to
/// any member of the store it was placed with, whatever their role, which is
/// the same audience as the store's order queue.
pub struct GetOrder {
    orders: Arc<dyn OrderRepository>,
    team_members: Arc<dyn StoreTeamMemberRepository>,
}

impl GetOrder {
    /// Build the use case.
    pub fn new(
        orders: Arc<dyn OrderRepository>,
        team_members: Arc<dyn StoreTeamMemberRepository>,
    ) -> Self {
        Self {
            orders,
            team_members,
        }
    }

    /// Look up `order_id` for `actor`.
    ///
    /// # Errors
    /// [`DomainError::OrderNotFound`] if the order does not exist **or** the
    /// actor is neither its buyer nor a member of its store. The two cases are
    /// deliberately indistinguishable: an authenticated stranger must not be
    /// able to learn which order ids exist, so this is a 404, never a 403.
    /// The context and history are read only after that check passes.
    pub async fn execute(
        &self,
        actor: UserId,
        order_id: OrderId,
    ) -> Result<OrderDetail, UseCaseError> {
        let order = self
            .orders
            .find_by_id(order_id)
            .await?
            .ok_or(DomainError::OrderNotFound)?;
        let viewer = OrderViewer {
            is_buyer: order.buyer_user_id == actor,
            team_role: self
                .team_members
                .find(order.store_id, actor)
                .await?
                .map(|member| member.role),
        };
        if !viewer.is_buyer && !viewer.is_store_member() {
            return Err(DomainError::OrderNotFound.into());
        }
        let context = self
            .orders
            .detail_context(order_id)
            .await?
            .ok_or(DomainError::OrderNotFound)?;
        let status_history = self.orders.status_history(order_id).await?;
        Ok(OrderDetail {
            order,
            store_name: context.store_name,
            buyer: context.buyer,
            item_image_urls: context.item_image_urls,
            status_history,
            viewer,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commerce::testing::{
        Db, InMemoryOrderRepository, InMemoryStoreTeamMemberRepository,
    };
    use chrono::TimeZone;
    use kudicall_common::{Currency, LedgerTransactionId, Money, StoreId};
    use kudicall_domain::commerce::{StoreTeamMember, TeamRole};
    use rust_decimal::dec;
    use std::sync::{Arc, Mutex};

    fn now() -> chrono::DateTime<chrono::Utc> {
        chrono::Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn uc(db: Arc<Mutex<Db>>) -> GetOrder {
        GetOrder::new(
            Arc::new(InMemoryOrderRepository { db: db.clone() }),
            Arc::new(InMemoryStoreTeamMemberRepository { db }),
        )
    }

    /// One order in a fresh db, with its buyer and store.
    fn seeded() -> (Arc<Mutex<Db>>, Order) {
        let db = Arc::new(Mutex::new(Db::default()));
        let order = Order::new(
            OrderId::generate(),
            UserId::generate(),
            StoreId::generate(),
            vec![],
            Money::new(dec!(0.00), Currency::Ngn).unwrap(),
            LedgerTransactionId::generate(),
            now(),
        );
        db.lock().unwrap().orders.push(order.clone());
        (db, order)
    }

    fn is_not_found(err: &UseCaseError) -> bool {
        matches!(err, UseCaseError::Domain(DomainError::OrderNotFound))
    }

    #[tokio::test]
    async fn the_buyer_sees_their_order() {
        let (db, order) = seeded();
        let found = uc(db).execute(order.buyer_user_id, order.id).await.unwrap();
        assert_eq!(found.order.id, order.id);
    }

    #[tokio::test]
    async fn a_store_member_of_any_role_sees_the_order() {
        for role in [TeamRole::Owner, TeamRole::Manager, TeamRole::Staff] {
            let (db, order) = seeded();
            let member = UserId::generate();
            db.lock().unwrap().team_members.push(StoreTeamMember {
                store_id: order.store_id,
                user_id: member,
                role,
                created_at: now(),
            });
            let found = uc(db).execute(member, order.id).await.unwrap();
            assert_eq!(found.order.id, order.id, "role {role:?}");
        }
    }

    #[tokio::test]
    async fn a_stranger_gets_the_same_not_found_as_a_missing_order() {
        let (db, order) = seeded();
        let stranger = UserId::generate();

        let hidden = uc(db.clone())
            .execute(stranger, order.id)
            .await
            .unwrap_err();
        let missing = uc(db)
            .execute(stranger, OrderId::generate())
            .await
            .unwrap_err();

        assert!(is_not_found(&hidden), "an existing order must read as 404");
        assert!(is_not_found(&missing));
    }

    #[tokio::test]
    async fn a_member_of_a_different_store_is_a_stranger() {
        let (db, order) = seeded();
        let other_store_member = UserId::generate();
        db.lock().unwrap().team_members.push(StoreTeamMember {
            store_id: StoreId::generate(),
            user_id: other_store_member,
            role: TeamRole::Owner,
            created_at: now(),
        });
        let err = uc(db)
            .execute(other_store_member, order.id)
            .await
            .unwrap_err();
        assert!(is_not_found(&err));
    }

    #[tokio::test]
    async fn the_buyer_is_not_a_store_member() {
        let (db, order) = seeded();
        let detail = uc(db).execute(order.buyer_user_id, order.id).await.unwrap();
        assert!(detail.viewer.is_buyer);
        assert!(!detail.viewer.is_store_member());
        assert!(!detail.viewer.is_store_manager());
    }

    #[tokio::test]
    async fn only_owners_and_managers_count_as_store_managers() {
        for (role, manager) in [
            (TeamRole::Owner, true),
            (TeamRole::Manager, true),
            (TeamRole::Staff, false),
        ] {
            let (db, order) = seeded();
            let member = UserId::generate();
            db.lock().unwrap().team_members.push(StoreTeamMember {
                store_id: order.store_id,
                user_id: member,
                role,
                created_at: now(),
            });
            let detail = uc(db).execute(member, order.id).await.unwrap();
            assert!(!detail.viewer.is_buyer);
            assert!(detail.viewer.is_store_member());
            assert_eq!(detail.viewer.is_store_manager(), manager, "role {role:?}");
        }
    }

    #[tokio::test]
    async fn a_store_owner_who_is_also_the_buyer_is_both() {
        let (db, order) = seeded();
        db.lock().unwrap().team_members.push(StoreTeamMember {
            store_id: order.store_id,
            user_id: order.buyer_user_id,
            role: TeamRole::Owner,
            created_at: now(),
        });
        let detail = uc(db).execute(order.buyer_user_id, order.id).await.unwrap();
        assert!(detail.viewer.is_buyer && detail.viewer.is_store_manager());
    }

    #[tokio::test]
    async fn the_detail_carries_the_status_history() {
        let (db, order) = seeded();
        let detail = uc(db).execute(order.buyer_user_id, order.id).await.unwrap();
        assert_eq!(detail.status_history.len(), 1);
        assert_eq!(detail.status_history[0].occurred_at, order.created_at);
    }
}
