//! Attaching a [`ProductGroup`] to a product as a required complimentary
//! selection or an optional extras add-on.

use std::sync::Arc;

use kudicall_common::{Clock, ProductGroupId, ProductId, UserId};
use kudicall_domain::commerce::{
    ProductComplimentaryGroup, ProductExtrasGroup, ProductGroup, ProductGroupAttachmentRepository,
    ProductGroupRepository, ProductRepository,
};
use kudicall_domain::error::DomainError;

use crate::commerce::service_support::require_manager;
use crate::error::UseCaseError;
use kudicall_domain::commerce::StoreTeamMemberRepository;

/// Shared authorization: the group and product must exist and belong to the
/// same store, and the caller must manage that store. Cross-store references
/// map to [`DomainError::ProductGroupNotFound`], matching
/// `AddProductToGroup`'s BOLA-safe convention elsewhere in this file's
/// sibling module.
async fn authorize(
    members: &Arc<dyn StoreTeamMemberRepository>,
    groups: &Arc<dyn ProductGroupRepository>,
    products: &Arc<dyn ProductRepository>,
    group_id: ProductGroupId,
    product_id: ProductId,
    actor_user_id: UserId,
) -> Result<ProductGroup, UseCaseError> {
    let group = groups
        .find_by_id(group_id)
        .await?
        .ok_or(DomainError::ProductGroupNotFound)?;
    let product = products
        .find_by_id(product_id)
        .await?
        .ok_or(DomainError::ProductNotFound)?;
    if product.store_id != group.store_id {
        return Err(DomainError::ProductGroupNotFound.into());
    }
    require_manager(members, group.store_id, actor_user_id).await?;
    Ok(group)
}

/// Input for attaching a required complimentary selection.
#[derive(Debug)]
pub struct AttachProductComplimentaryGroupCommand {
    /// Authenticated caller, who must manage the product's store.
    pub actor_user_id: UserId,
    /// The product to attach the selection to.
    pub product_id: ProductId,
    /// The group the caller picks from.
    pub group_id: ProductGroupId,
    /// Minimum number of picks required.
    pub min_selections: u32,
    /// Maximum number of picks allowed.
    pub max_selections: u32,
}

/// Attaches (or replaces) a product's complimentary-group selection.
pub struct AttachProductComplimentaryGroup {
    members: Arc<dyn StoreTeamMemberRepository>,
    groups: Arc<dyn ProductGroupRepository>,
    products: Arc<dyn ProductRepository>,
    attachments: Arc<dyn ProductGroupAttachmentRepository>,
    clock: Arc<dyn Clock>,
}

impl AttachProductComplimentaryGroup {
    /// Build the use case over its ports.
    pub fn new(
        members: Arc<dyn StoreTeamMemberRepository>,
        groups: Arc<dyn ProductGroupRepository>,
        products: Arc<dyn ProductRepository>,
        attachments: Arc<dyn ProductGroupAttachmentRepository>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            members,
            groups,
            products,
            attachments,
            clock,
        }
    }

    /// Authorize and attach.
    ///
    /// # Errors
    /// - [`DomainError::ProductGroupNotFound`] / [`DomainError::ProductNotFound`]
    ///   if either does not exist, or the group belongs to a different store.
    /// - [`DomainError::InvalidSelectionRange`] if the range is invalid.
    pub async fn execute(
        &self,
        cmd: AttachProductComplimentaryGroupCommand,
    ) -> Result<(), UseCaseError> {
        authorize(
            &self.members,
            &self.groups,
            &self.products,
            cmd.group_id,
            cmd.product_id,
            cmd.actor_user_id,
        )
        .await?;
        let attachment = ProductComplimentaryGroup::new(
            cmd.product_id,
            cmd.group_id,
            cmd.min_selections,
            cmd.max_selections,
            self.clock.now(),
        )?;
        self.attachments.attach_complimentary(&attachment).await?;
        Ok(())
    }
}

/// Input for detaching a complimentary selection.
#[derive(Debug)]
pub struct DetachProductComplimentaryGroupCommand {
    /// Authenticated caller.
    pub actor_user_id: UserId,
    /// The product to detach from.
    pub product_id: ProductId,
    /// The group to detach.
    pub group_id: ProductGroupId,
}

/// Detaches a product's complimentary-group selection. Not-currently-attached
/// is a no-op, matching the repository's own idempotency guarantee.
pub struct DetachProductComplimentaryGroup {
    members: Arc<dyn StoreTeamMemberRepository>,
    groups: Arc<dyn ProductGroupRepository>,
    products: Arc<dyn ProductRepository>,
    attachments: Arc<dyn ProductGroupAttachmentRepository>,
}

impl DetachProductComplimentaryGroup {
    /// Build the use case over its ports.
    pub fn new(
        members: Arc<dyn StoreTeamMemberRepository>,
        groups: Arc<dyn ProductGroupRepository>,
        products: Arc<dyn ProductRepository>,
        attachments: Arc<dyn ProductGroupAttachmentRepository>,
    ) -> Self {
        Self {
            members,
            groups,
            products,
            attachments,
        }
    }

    /// Authorize and detach.
    pub async fn execute(
        &self,
        cmd: DetachProductComplimentaryGroupCommand,
    ) -> Result<(), UseCaseError> {
        authorize(
            &self.members,
            &self.groups,
            &self.products,
            cmd.group_id,
            cmd.product_id,
            cmd.actor_user_id,
        )
        .await?;
        self.attachments
            .detach_complimentary(cmd.product_id, cmd.group_id)
            .await?;
        Ok(())
    }
}

/// Lists a product's complimentary-group selections. Read-only — no
/// ownership gate, matching `ListCategoriesForStore`'s public-browse
/// convention (a product's complimentary options are buyer-facing).
pub struct ListProductComplimentaryGroups {
    attachments: Arc<dyn ProductGroupAttachmentRepository>,
}

impl ListProductComplimentaryGroups {
    /// Build the query use case.
    pub fn new(attachments: Arc<dyn ProductGroupAttachmentRepository>) -> Self {
        Self { attachments }
    }

    /// Every complimentary attachment on `product_id`.
    pub async fn execute(
        &self,
        product_id: ProductId,
    ) -> Result<Vec<ProductComplimentaryGroup>, UseCaseError> {
        Ok(self
            .attachments
            .list_complimentary_for_product(product_id)
            .await?)
    }
}

/// Input for attaching an optional extras add-on.
#[derive(Debug)]
pub struct AttachProductExtrasGroupCommand {
    /// Authenticated caller, who must manage the product's store.
    pub actor_user_id: UserId,
    /// The product to attach the add-on to.
    pub product_id: ProductId,
    /// The group the caller may add from.
    pub group_id: ProductGroupId,
}

/// Attaches a product's extras add-on. Already-attached is a no-op.
pub struct AttachProductExtrasGroup {
    members: Arc<dyn StoreTeamMemberRepository>,
    groups: Arc<dyn ProductGroupRepository>,
    products: Arc<dyn ProductRepository>,
    attachments: Arc<dyn ProductGroupAttachmentRepository>,
}

impl AttachProductExtrasGroup {
    /// Build the use case over its ports.
    pub fn new(
        members: Arc<dyn StoreTeamMemberRepository>,
        groups: Arc<dyn ProductGroupRepository>,
        products: Arc<dyn ProductRepository>,
        attachments: Arc<dyn ProductGroupAttachmentRepository>,
    ) -> Self {
        Self {
            members,
            groups,
            products,
            attachments,
        }
    }

    /// Authorize and attach.
    pub async fn execute(&self, cmd: AttachProductExtrasGroupCommand) -> Result<(), UseCaseError> {
        authorize(
            &self.members,
            &self.groups,
            &self.products,
            cmd.group_id,
            cmd.product_id,
            cmd.actor_user_id,
        )
        .await?;
        self.attachments
            .attach_extras(cmd.product_id, cmd.group_id)
            .await?;
        Ok(())
    }
}

/// Input for detaching an extras add-on.
#[derive(Debug)]
pub struct DetachProductExtrasGroupCommand {
    /// Authenticated caller.
    pub actor_user_id: UserId,
    /// The product to detach from.
    pub product_id: ProductId,
    /// The group to detach.
    pub group_id: ProductGroupId,
}

/// Detaches a product's extras add-on. Not-currently-attached is a no-op.
pub struct DetachProductExtrasGroup {
    members: Arc<dyn StoreTeamMemberRepository>,
    groups: Arc<dyn ProductGroupRepository>,
    products: Arc<dyn ProductRepository>,
    attachments: Arc<dyn ProductGroupAttachmentRepository>,
}

impl DetachProductExtrasGroup {
    /// Build the use case over its ports.
    pub fn new(
        members: Arc<dyn StoreTeamMemberRepository>,
        groups: Arc<dyn ProductGroupRepository>,
        products: Arc<dyn ProductRepository>,
        attachments: Arc<dyn ProductGroupAttachmentRepository>,
    ) -> Self {
        Self {
            members,
            groups,
            products,
            attachments,
        }
    }

    /// Authorize and detach.
    pub async fn execute(&self, cmd: DetachProductExtrasGroupCommand) -> Result<(), UseCaseError> {
        authorize(
            &self.members,
            &self.groups,
            &self.products,
            cmd.group_id,
            cmd.product_id,
            cmd.actor_user_id,
        )
        .await?;
        self.attachments
            .detach_extras(cmd.product_id, cmd.group_id)
            .await?;
        Ok(())
    }
}

/// Lists a product's extras add-ons. Read-only, same public-browse
/// convention as [`ListProductComplimentaryGroups`].
pub struct ListProductExtrasGroups {
    attachments: Arc<dyn ProductGroupAttachmentRepository>,
}

impl ListProductExtrasGroups {
    /// Build the query use case.
    pub fn new(attachments: Arc<dyn ProductGroupAttachmentRepository>) -> Self {
        Self { attachments }
    }

    /// Every extras attachment on `product_id`.
    pub async fn execute(
        &self,
        product_id: ProductId,
    ) -> Result<Vec<ProductExtrasGroup>, UseCaseError> {
        Ok(self.attachments.list_extras_for_product(product_id).await?)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use chrono::{TimeZone, Utc};
    use kudicall_common::{Currency, Money, StoreId, TestClock};
    use kudicall_domain::commerce::{Price, Product, StoreTeamMember, TeamRole};

    use super::*;
    use crate::commerce::testing::{
        Db, InMemoryProductGroupAttachmentRepository, InMemoryProductGroupRepository,
        InMemoryProductRepository, InMemoryStoreTeamMemberRepository,
    };

    fn now() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn setup() -> (Arc<Mutex<Db>>, UserId, StoreId, ProductId, ProductGroupId) {
        let owner = UserId::generate();
        let store_id = StoreId::generate();
        let product_id = ProductId::generate();
        let group = ProductGroup::new(
            ProductGroupId::generate(),
            store_id,
            "Sides".to_string(),
            now(),
        );
        let db = Arc::new(Mutex::new(Db {
            team_members: vec![StoreTeamMember::new(
                store_id,
                owner,
                TeamRole::Owner,
                now(),
            )],
            products: vec![Product::new(
                product_id,
                store_id,
                "Burger".to_string(),
                None,
                Price::new(Money::new(rust_decimal::Decimal::from(1500), Currency::Ngn).unwrap())
                    .unwrap(),
                now(),
            )],
            product_groups: vec![group.clone()],
            ..Default::default()
        }));
        (db, owner, store_id, product_id, group.id)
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

    fn attachments(db: Arc<Mutex<Db>>) -> Arc<dyn ProductGroupAttachmentRepository> {
        Arc::new(InMemoryProductGroupAttachmentRepository { db })
    }

    #[tokio::test]
    async fn attaches_and_lists_a_complimentary_selection() {
        let (db, owner, _store, product_id, group_id) = setup();
        let uc = AttachProductComplimentaryGroup::new(
            members(db.clone()),
            groups(db.clone()),
            products(db.clone()),
            attachments(db.clone()),
            Arc::new(TestClock::new(now())),
        );
        uc.execute(AttachProductComplimentaryGroupCommand {
            actor_user_id: owner,
            product_id,
            group_id,
            min_selections: 1,
            max_selections: 2,
        })
        .await
        .unwrap();

        let list = ListProductComplimentaryGroups::new(attachments(db))
            .execute(product_id)
            .await
            .unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].min_selections, 1);
        assert_eq!(list[0].max_selections, 2);
    }

    #[tokio::test]
    async fn a_non_manager_cannot_attach() {
        let (db, _owner, _store, product_id, group_id) = setup();
        let uc = AttachProductExtrasGroup::new(
            members(db.clone()),
            groups(db.clone()),
            products(db.clone()),
            attachments(db),
        );
        let err = uc
            .execute(AttachProductExtrasGroupCommand {
                actor_user_id: UserId::generate(),
                product_id,
                group_id,
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::NotAuthorizedForStore)
        ));
    }

    #[tokio::test]
    async fn detach_extras_is_idempotent() {
        let (db, owner, _store, product_id, group_id) = setup();
        let uc = DetachProductExtrasGroup::new(
            members(db.clone()),
            groups(db.clone()),
            products(db.clone()),
            attachments(db),
        );
        uc.execute(DetachProductExtrasGroupCommand {
            actor_user_id: owner,
            product_id,
            group_id,
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn attaching_a_group_from_a_different_store_is_rejected() {
        let (db, owner, _store, product_id, _group_id) = setup();
        let foreign_group = ProductGroup::new(
            ProductGroupId::generate(),
            StoreId::generate(),
            "Foreign".to_string(),
            now(),
        );
        db.lock()
            .unwrap()
            .product_groups
            .push(foreign_group.clone());
        let uc = AttachProductExtrasGroup::new(
            members(db.clone()),
            groups(db.clone()),
            products(db.clone()),
            attachments(db),
        );
        let err = uc
            .execute(AttachProductExtrasGroupCommand {
                actor_user_id: owner,
                product_id,
                group_id: foreign_group.id,
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::ProductGroupNotFound)
        ));
    }
}
