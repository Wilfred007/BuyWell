//! Store-scoped product group management: create, rename, delete, and
//! membership.

use std::sync::Arc;

use kudicall_common::{Clock, ProductGroupId, ProductId, StoreId, UserId};
use kudicall_domain::commerce::{
    Product, ProductGroup, ProductGroupRepository, ProductRepository, StoreTeamMemberRepository,
};
use kudicall_domain::error::DomainError;

use crate::commerce::service_support::require_manager;
use crate::error::UseCaseError;

/// Input for creating a group.
#[derive(Debug)]
pub struct CreateProductGroupCommand {
    /// Authenticated caller, who must manage the store.
    pub actor_user_id: UserId,
    /// Store the group belongs to.
    pub store_id: StoreId,
    /// Display name, unique within this store.
    pub name: String,
}

/// Creates a store-scoped product group.
pub struct CreateProductGroup {
    members: Arc<dyn StoreTeamMemberRepository>,
    groups: Arc<dyn ProductGroupRepository>,
    clock: Arc<dyn Clock>,
}

impl CreateProductGroup {
    /// Build the use case over its ports.
    pub fn new(
        members: Arc<dyn StoreTeamMemberRepository>,
        groups: Arc<dyn ProductGroupRepository>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            members,
            groups,
            clock,
        }
    }

    /// Authorize and persist a new group.
    pub async fn execute(
        &self,
        cmd: CreateProductGroupCommand,
    ) -> Result<ProductGroup, UseCaseError> {
        require_manager(&self.members, cmd.store_id, cmd.actor_user_id).await?;
        let group = ProductGroup::new(
            ProductGroupId::generate(),
            cmd.store_id,
            cmd.name,
            self.clock.now(),
        );
        self.groups.save(&group).await?;
        Ok(group)
    }
}

/// Input for renaming a group.
#[derive(Debug)]
pub struct UpdateProductGroupCommand {
    /// Authenticated caller.
    pub actor_user_id: UserId,
    /// Group to rename.
    pub group_id: ProductGroupId,
    /// Replacement name.
    pub name: String,
}

/// Renames a group after checking store ownership.
pub struct UpdateProductGroup {
    members: Arc<dyn StoreTeamMemberRepository>,
    groups: Arc<dyn ProductGroupRepository>,
    clock: Arc<dyn Clock>,
}

impl UpdateProductGroup {
    /// Build the use case over its ports.
    pub fn new(
        members: Arc<dyn StoreTeamMemberRepository>,
        groups: Arc<dyn ProductGroupRepository>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            members,
            groups,
            clock,
        }
    }

    /// Authorize and rename.
    pub async fn execute(
        &self,
        cmd: UpdateProductGroupCommand,
    ) -> Result<ProductGroup, UseCaseError> {
        let mut group = self
            .groups
            .find_by_id(cmd.group_id)
            .await?
            .ok_or(DomainError::ProductGroupNotFound)?;
        require_manager(&self.members, group.store_id, cmd.actor_user_id).await?;
        group.name = cmd.name;
        group.updated_at = self.clock.now();
        self.groups.save(&group).await?;
        Ok(group)
    }
}

/// Input for deleting a group.
#[derive(Debug)]
pub struct DeleteProductGroupCommand {
    /// Authenticated caller.
    pub actor_user_id: UserId,
    /// Group to delete.
    pub group_id: ProductGroupId,
}

/// Deletes a group. Member products are not deleted — they become
/// ungrouped.
pub struct DeleteProductGroup {
    members: Arc<dyn StoreTeamMemberRepository>,
    groups: Arc<dyn ProductGroupRepository>,
}

impl DeleteProductGroup {
    /// Build the use case over its ports.
    pub fn new(
        members: Arc<dyn StoreTeamMemberRepository>,
        groups: Arc<dyn ProductGroupRepository>,
    ) -> Self {
        Self { members, groups }
    }

    /// Authorize and delete.
    pub async fn execute(&self, cmd: DeleteProductGroupCommand) -> Result<(), UseCaseError> {
        let group = self
            .groups
            .find_by_id(cmd.group_id)
            .await?
            .ok_or(DomainError::ProductGroupNotFound)?;
        require_manager(&self.members, group.store_id, cmd.actor_user_id).await?;
        self.groups.delete(cmd.group_id).await?;
        Ok(())
    }
}

/// Input for changing a product's group membership.
#[derive(Debug)]
pub struct SetProductGroupMembershipCommand {
    /// Authenticated caller.
    pub actor_user_id: UserId,
    /// Group being assigned to or removed from.
    pub group_id: ProductGroupId,
    /// Product being assigned or removed.
    pub product_id: ProductId,
}

/// Assigns a product to a group. Both must belong to the same store the
/// caller manages.
pub struct AddProductToGroup {
    members: Arc<dyn StoreTeamMemberRepository>,
    groups: Arc<dyn ProductGroupRepository>,
    products: Arc<dyn ProductRepository>,
}

impl AddProductToGroup {
    /// Build the use case over its ports.
    pub fn new(
        members: Arc<dyn StoreTeamMemberRepository>,
        groups: Arc<dyn ProductGroupRepository>,
        products: Arc<dyn ProductRepository>,
    ) -> Self {
        Self {
            members,
            groups,
            products,
        }
    }

    /// Authorize and assign.
    pub async fn execute(&self, cmd: SetProductGroupMembershipCommand) -> Result<(), UseCaseError> {
        let (group, product) = self.authorize(&cmd).await?;
        self.groups.add_member(group.id, product.id).await?;
        Ok(())
    }

    async fn authorize(
        &self,
        cmd: &SetProductGroupMembershipCommand,
    ) -> Result<(ProductGroup, Product), UseCaseError> {
        let group = self
            .groups
            .find_by_id(cmd.group_id)
            .await?
            .ok_or(DomainError::ProductGroupNotFound)?;
        let product = self
            .products
            .find_by_id(cmd.product_id)
            .await?
            .ok_or(DomainError::ProductNotFound)?;
        if product.store_id != group.store_id {
            return Err(DomainError::ProductGroupNotFound.into());
        }
        require_manager(&self.members, group.store_id, cmd.actor_user_id).await?;
        Ok((group, product))
    }
}

/// Removes a product from a group. Both must belong to the same store the
/// caller manages.
pub struct RemoveProductFromGroup {
    members: Arc<dyn StoreTeamMemberRepository>,
    groups: Arc<dyn ProductGroupRepository>,
    products: Arc<dyn ProductRepository>,
}

impl RemoveProductFromGroup {
    /// Build the use case over its ports.
    pub fn new(
        members: Arc<dyn StoreTeamMemberRepository>,
        groups: Arc<dyn ProductGroupRepository>,
        products: Arc<dyn ProductRepository>,
    ) -> Self {
        Self {
            members,
            groups,
            products,
        }
    }

    /// Authorize and remove.
    pub async fn execute(&self, cmd: SetProductGroupMembershipCommand) -> Result<(), UseCaseError> {
        let group = self
            .groups
            .find_by_id(cmd.group_id)
            .await?
            .ok_or(DomainError::ProductGroupNotFound)?;
        let product = self
            .products
            .find_by_id(cmd.product_id)
            .await?
            .ok_or(DomainError::ProductNotFound)?;
        if product.store_id != group.store_id {
            return Err(DomainError::ProductGroupNotFound.into());
        }
        require_manager(&self.members, group.store_id, cmd.actor_user_id).await?;
        self.groups.remove_member(group.id, product.id).await?;
        Ok(())
    }
}

/// Lists every group a store has defined.
pub struct ListStoreGroups {
    groups: Arc<dyn ProductGroupRepository>,
}

impl ListStoreGroups {
    /// Build the query use case.
    pub fn new(groups: Arc<dyn ProductGroupRepository>) -> Self {
        Self { groups }
    }

    /// Return `store_id`'s groups.
    pub async fn execute(&self, store_id: StoreId) -> Result<Vec<ProductGroup>, UseCaseError> {
        Ok(self.groups.list_by_store(store_id).await?)
    }
}

/// Lists the products currently assigned to one group.
pub struct ListGroupMembers {
    groups: Arc<dyn ProductGroupRepository>,
    products: Arc<dyn ProductRepository>,
}

impl ListGroupMembers {
    /// Build the query use case.
    pub fn new(
        groups: Arc<dyn ProductGroupRepository>,
        products: Arc<dyn ProductRepository>,
    ) -> Self {
        Self { groups, products }
    }

    /// Return the hydrated products belonging to `group_id`.
    pub async fn execute(&self, group_id: ProductGroupId) -> Result<Vec<Product>, UseCaseError> {
        let ids = self.groups.list_members(group_id).await?;
        let mut products = Vec::with_capacity(ids.len());
        for id in ids {
            if let Some(product) = self.products.find_by_id(id).await? {
                products.push(product);
            }
        }
        Ok(products)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commerce::testing::{
        Db, InMemoryProductGroupRepository, InMemoryProductRepository,
        InMemoryStoreTeamMemberRepository,
    };
    use chrono::{TimeZone, Utc};
    use kudicall_common::{Currency, Money, ProductId, TestClock};
    use kudicall_domain::commerce::{Price, Product, StoreTeamMember, TeamRole};
    use std::sync::Mutex;

    fn now() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn setup() -> (Arc<Mutex<Db>>, UserId, UserId, StoreId, ProductId) {
        let owner = UserId::generate();
        let attacker = UserId::generate();
        let store_id = StoreId::generate();
        let product_id = ProductId::generate();
        let db = Arc::new(Mutex::new(Db::default()));
        {
            let mut db = db.lock().unwrap();
            db.team_members.push(StoreTeamMember::new(
                store_id,
                owner,
                TeamRole::Owner,
                now(),
            ));
            db.products.push(Product::new(
                product_id,
                store_id,
                "Ankara fabric".to_string(),
                None,
                Price::new(Money::new(rust_decimal::Decimal::from(2500), Currency::Ngn).unwrap())
                    .unwrap(),
                now(),
            ));
        }
        (db, owner, attacker, store_id, product_id)
    }

    fn members(db: Arc<Mutex<Db>>) -> Arc<dyn StoreTeamMemberRepository> {
        Arc::new(InMemoryStoreTeamMemberRepository { db })
    }

    fn groups(db: Arc<Mutex<Db>>) -> Arc<dyn ProductGroupRepository> {
        Arc::new(InMemoryProductGroupRepository { db })
    }

    fn products(db: Arc<Mutex<Db>>) -> Arc<dyn ProductRepository> {
        Arc::new(InMemoryProductRepository { db })
    }

    #[tokio::test]
    async fn owner_creates_a_group_and_assigns_a_product() {
        let (db, owner, _, store_id, product_id) = setup();
        let create = CreateProductGroup::new(
            members(db.clone()),
            groups(db.clone()),
            Arc::new(TestClock::new(now())),
        );
        let group = create
            .execute(CreateProductGroupCommand {
                actor_user_id: owner,
                store_id,
                name: "Combo meals".to_string(),
            })
            .await
            .unwrap();

        let add = AddProductToGroup::new(
            members(db.clone()),
            groups(db.clone()),
            products(db.clone()),
        );
        add.execute(SetProductGroupMembershipCommand {
            actor_user_id: owner,
            group_id: group.id,
            product_id,
        })
        .await
        .unwrap();

        let list = ListGroupMembers::new(groups(db.clone()), products(db))
            .execute(group.id)
            .await
            .unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, product_id);
    }

    #[tokio::test]
    async fn a_non_manager_cannot_create_a_group() {
        let (db, _, attacker, store_id, _) = setup();
        let create = CreateProductGroup::new(
            members(db.clone()),
            groups(db),
            Arc::new(TestClock::new(now())),
        );
        let err = create
            .execute(CreateProductGroupCommand {
                actor_user_id: attacker,
                store_id,
                name: "Combo meals".to_string(),
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::NotAuthorizedForStore)
        ));
    }

    #[tokio::test]
    async fn assigning_a_product_from_a_different_store_is_rejected() {
        let (db, owner, _, store_id, _) = setup();
        let create = CreateProductGroup::new(
            members(db.clone()),
            groups(db.clone()),
            Arc::new(TestClock::new(now())),
        );
        let group = create
            .execute(CreateProductGroupCommand {
                actor_user_id: owner,
                store_id,
                name: "Combo meals".to_string(),
            })
            .await
            .unwrap();

        let foreign_product = ProductId::generate();
        db.lock().unwrap().products.push(Product::new(
            foreign_product,
            StoreId::generate(),
            "Other store's item".to_string(),
            None,
            Price::new(Money::new(rust_decimal::Decimal::from(1000), Currency::Ngn).unwrap())
                .unwrap(),
            now(),
        ));

        let add = AddProductToGroup::new(members(db.clone()), groups(db.clone()), products(db));
        let err = add
            .execute(SetProductGroupMembershipCommand {
                actor_user_id: owner,
                group_id: group.id,
                product_id: foreign_product,
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::ProductGroupNotFound)
        ));
    }
}
