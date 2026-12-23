//! [`GetStoreItems`]: the store's catalog feed for the owner/team management
//! view — products and services, joined with their buyer-facing selections.
//! Ports legacy's `/items` endpoint onto the new domain model.
//!
//! **Not a public buyer-browse endpoint** — legacy's own handler requires
//! the caller to be the store's owner or a team member (checked in the
//! handler, not the service, contradicting the original D15 research doc's
//! claim of "no auth check"). This use case reproduces that: any team
//! member may call it, a stranger gets [`DomainError::NotAuthorizedForStore`].
//! Because it is a management view, not a buyer-facing one, it returns
//! every product/service regardless of `is_active` — unlike
//! [`crate::commerce::ListStoreProducts`], there is no "stranger sees only
//! active" branch, since there is no stranger case here at all.
//!
//! **Grouping differs from legacy.** Legacy grouped both products and
//! services by category. In this domain, only [`Service`] carries a
//! [`CatalogCategory`] (D14) — [`Product`]'s grouping mechanism is the
//! separate, many-to-many [`ProductGroup`](kudicall_domain::commerce::ProductGroup),
//! not a single category, so a product cannot be placed in exactly one
//! category bucket the way legacy's `user_categories` model allowed. Owner
//! decision (2026-09-07): products are returned as one flat, paginated
//! list; only services are grouped by category. Services are not
//! independently paginated — capped at 100 per store, matching this
//! codebase's other fixed-cap conventions (e.g. `parse_product_ids_query`),
//! since a store's service catalog is expected to be small per this
//! bounded context's stated non-goals.

use std::sync::Arc;

use kudicall_common::{StoreId, UserId};
use kudicall_domain::commerce::{
    CatalogCategory, Product, ProductComplimentaryGroup, ProductExtrasGroup,
    ProductGroupAttachmentRepository, ProductImage, ProductImageRepository, ProductRepository,
    Service, ServiceComplimentaryGroup, ServiceExtrasGroup, ServiceGroupAttachmentRepository,
    ServicePackage, ServicePackageRepository, ServiceRepository, StoreTeamMemberRepository,
};
use kudicall_domain::error::DomainError;

use crate::error::UseCaseError;

/// Services are fetched in one page capped at this size — see the module
/// doc for why this bounded context does not paginate the service side of
/// the feed independently.
const SERVICE_FETCH_CAP: i64 = 100;

/// A product joined with its buyer-facing group selections and images.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProductItem {
    /// The product listing.
    pub product: Product,
    /// Required complimentary-group selections attached to it.
    pub complimentary_groups: Vec<ProductComplimentaryGroup>,
    /// Optional extras-group add-ons attached to it.
    pub extras_groups: Vec<ProductExtrasGroup>,
    /// Its displayed images, ordered by position.
    pub images: Vec<ProductImage>,
}

/// A service joined with its buyer-facing group selections and packages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceItem {
    /// The service listing.
    pub service: Service,
    /// Required complimentary-group selections attached to it.
    pub complimentary_groups: Vec<ServiceComplimentaryGroup>,
    /// Optional extras-group add-ons attached to it.
    pub extras_groups: Vec<ServiceExtrasGroup>,
    /// Its priced packages.
    pub packages: Vec<ServicePackage>,
}

/// A shared catalog category and the store's services in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CategoryItems {
    /// The category.
    pub category: CatalogCategory,
    /// The store's services in this category.
    pub services: Vec<ServiceItem>,
}

/// One-based page metadata over the product list only — see the module doc.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ItemsPage {
    /// The requested page.
    pub page: i64,
    /// Rows requested per page.
    pub per_page: i64,
    /// Total products in the store, before pagination.
    pub total: i64,
}

/// The store's full catalog feed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreItems {
    /// This page of the store's products.
    pub products: Vec<ProductItem>,
    /// Pagination metadata for [`Self::products`].
    pub pagination: ItemsPage,
    /// Every category with at least one of the store's services, each with
    /// its full (unpaginated) service list.
    pub categories: Vec<CategoryItems>,
}

/// Input for reading a store's catalog feed.
#[derive(Debug)]
pub struct GetStoreItemsCommand {
    /// The authenticated caller — must be the store's owner or a team
    /// member.
    pub actor_user_id: UserId,
    /// The store to read.
    pub store_id: StoreId,
    /// One-based page of products to return.
    pub page: i64,
    /// Products per page, from 1 through 100.
    pub per_page: i64,
}

/// Reads a store's catalog feed for its owner/team.
pub struct GetStoreItems {
    members: Arc<dyn StoreTeamMemberRepository>,
    products: Arc<dyn ProductRepository>,
    services: Arc<dyn ServiceRepository>,
    product_attachments: Arc<dyn ProductGroupAttachmentRepository>,
    service_attachments: Arc<dyn ServiceGroupAttachmentRepository>,
    packages: Arc<dyn ServicePackageRepository>,
    product_images: Arc<dyn ProductImageRepository>,
}

impl GetStoreItems {
    /// Build the use case over its ports.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        members: Arc<dyn StoreTeamMemberRepository>,
        products: Arc<dyn ProductRepository>,
        services: Arc<dyn ServiceRepository>,
        product_attachments: Arc<dyn ProductGroupAttachmentRepository>,
        service_attachments: Arc<dyn ServiceGroupAttachmentRepository>,
        packages: Arc<dyn ServicePackageRepository>,
        product_images: Arc<dyn ProductImageRepository>,
    ) -> Self {
        Self {
            members,
            products,
            services,
            product_attachments,
            service_attachments,
            packages,
            product_images,
        }
    }

    /// Authorize, then compose the paginated product page and the full
    /// category-grouped service list.
    ///
    /// # Errors
    /// - [`DomainError::InvalidItemsPagination`] if `page`/`per_page` are
    ///   out of range.
    /// - [`DomainError::NotAuthorizedForStore`] if the caller is not the
    ///   store's owner or a team member.
    pub async fn execute(&self, cmd: GetStoreItemsCommand) -> Result<StoreItems, UseCaseError> {
        if cmd.page < 1 || !(1..=100).contains(&cmd.per_page) {
            return Err(DomainError::InvalidItemsPagination.into());
        }
        if self
            .members
            .find(cmd.store_id, cmd.actor_user_id)
            .await?
            .is_none()
        {
            return Err(DomainError::NotAuthorizedForStore.into());
        }

        let products = self.paginated_products(&cmd).await?;
        let categories = self.categorized_services(cmd.store_id).await?;

        Ok(StoreItems {
            pagination: ItemsPage {
                page: cmd.page,
                per_page: cmd.per_page,
                total: products.total,
            },
            products: products.items,
            categories,
        })
    }

    async fn paginated_products(
        &self,
        cmd: &GetStoreItemsCommand,
    ) -> Result<PaginatedProducts, UseCaseError> {
        let all_products = self.products.list_by_store(cmd.store_id).await?;
        let total = all_products.len() as i64;
        let offset = ((cmd.page - 1) * cmd.per_page) as usize;

        let mut items = Vec::new();
        for product in all_products
            .into_iter()
            .skip(offset)
            .take(cmd.per_page as usize)
        {
            let complimentary_groups = self
                .product_attachments
                .list_complimentary_for_product(product.id)
                .await?;
            let extras_groups = self
                .product_attachments
                .list_extras_for_product(product.id)
                .await?;
            let images = self.product_images.list_for_product(product.id).await?;
            items.push(ProductItem {
                product,
                complimentary_groups,
                extras_groups,
                images,
            });
        }

        Ok(PaginatedProducts { items, total })
    }

    async fn categorized_services(
        &self,
        store_id: StoreId,
    ) -> Result<Vec<CategoryItems>, UseCaseError> {
        let page = self
            .services
            .list_by_store(store_id, None, 1, SERVICE_FETCH_CAP)
            .await?;

        let mut categories: Vec<CategoryItems> = Vec::new();
        for service in page.services {
            let complimentary_groups = self
                .service_attachments
                .list_complimentary_for_service(service.id)
                .await?;
            let extras_groups = self
                .service_attachments
                .list_extras_for_service(service.id)
                .await?;
            let packages = self.packages.list_for_service(service.id).await?;
            let category_id = service.category_id;
            let item = ServiceItem {
                service,
                complimentary_groups,
                extras_groups,
                packages,
            };

            if let Some(bucket) = categories
                .iter_mut()
                .find(|bucket| bucket.category.id == category_id)
            {
                bucket.services.push(item);
            } else {
                let category = self
                    .services
                    .find_category(category_id)
                    .await?
                    .ok_or(DomainError::CatalogCategoryNotFound)?;
                categories.push(CategoryItems {
                    category,
                    services: vec![item],
                });
            }
        }

        Ok(categories)
    }
}

struct PaginatedProducts {
    items: Vec<ProductItem>,
    total: i64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commerce::testing::{
        Db, InMemoryProductGroupAttachmentRepository, InMemoryProductImageRepository,
        InMemoryProductRepository, InMemoryServiceGroupAttachmentRepository,
        InMemoryServicePackageRepository, InMemoryServiceRepository,
        InMemoryStoreTeamMemberRepository,
    };
    use chrono::{TimeZone, Utc};
    use kudicall_common::{CatalogCategoryId, Currency, Money, ProductId, ServiceId};
    use kudicall_domain::commerce::{NewService, Price, StoreTeamMember, TeamRole};
    use std::sync::Mutex;

    fn now() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn price(amount: i64) -> Price {
        Price::new(Money::new(rust_decimal::Decimal::from(amount), Currency::Ngn).unwrap()).unwrap()
    }

    fn uc(db: Arc<Mutex<Db>>) -> GetStoreItems {
        GetStoreItems::new(
            Arc::new(InMemoryStoreTeamMemberRepository { db: db.clone() }),
            Arc::new(InMemoryProductRepository { db: db.clone() }),
            Arc::new(InMemoryServiceRepository { db: db.clone() }),
            Arc::new(InMemoryProductGroupAttachmentRepository { db: db.clone() }),
            Arc::new(InMemoryServiceGroupAttachmentRepository { db: db.clone() }),
            Arc::new(InMemoryServicePackageRepository { db: db.clone() }),
            Arc::new(InMemoryProductImageRepository { db }),
        )
    }

    fn seeded() -> (Arc<Mutex<Db>>, UserId, StoreId) {
        let owner = UserId::generate();
        let store_id = StoreId::generate();
        let category = CatalogCategory {
            id: CatalogCategoryId::generate(),
            name: "Beauty".to_string(),
            description: None,
            icon_media_id: None,
            is_active: true,
        };
        let service = Service::new(NewService {
            id: ServiceId::generate(),
            store_id,
            category_id: category.id,
            name: "Haircut".to_string(),
            description: None,
            price: price(3000),
            images: Vec::new(),
            now: now(),
        })
        .unwrap();
        let db = Arc::new(Mutex::new(Db {
            team_members: vec![StoreTeamMember::new(
                store_id,
                owner,
                TeamRole::Owner,
                now(),
            )],
            products: vec![Product::new(
                ProductId::generate(),
                store_id,
                "Ankara fabric".to_string(),
                None,
                price(2500),
                now(),
            )],
            services: vec![service],
            categories: vec![category],
            ..Default::default()
        }));
        (db, owner, store_id)
    }

    #[tokio::test]
    async fn a_team_member_sees_products_and_categorized_services() {
        let (db, owner, store_id) = seeded();
        let items = uc(db)
            .execute(GetStoreItemsCommand {
                actor_user_id: owner,
                store_id,
                page: 1,
                per_page: 20,
            })
            .await
            .unwrap();

        assert_eq!(items.products.len(), 1);
        assert_eq!(items.pagination.total, 1);
        assert_eq!(items.categories.len(), 1);
        assert_eq!(items.categories[0].category.name, "Beauty");
        assert_eq!(items.categories[0].services.len(), 1);
    }

    #[tokio::test]
    async fn a_stranger_is_rejected() {
        let (db, _owner, store_id) = seeded();
        let err = uc(db)
            .execute(GetStoreItemsCommand {
                actor_user_id: UserId::generate(),
                store_id,
                page: 1,
                per_page: 20,
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::NotAuthorizedForStore)
        ));
    }

    #[tokio::test]
    async fn an_out_of_range_page_is_rejected() {
        let (db, owner, store_id) = seeded();
        let err = uc(db)
            .execute(GetStoreItemsCommand {
                actor_user_id: owner,
                store_id,
                page: 0,
                per_page: 20,
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::InvalidItemsPagination)
        ));
    }

    #[tokio::test]
    async fn product_pagination_returns_the_second_page() {
        let (db, owner, store_id) = seeded();
        {
            let mut d = db.lock().unwrap();
            d.products.push(Product::new(
                ProductId::generate(),
                store_id,
                "Second product".to_string(),
                None,
                price(1000),
                now(),
            ));
        }
        let items = uc(db)
            .execute(GetStoreItemsCommand {
                actor_user_id: owner,
                store_id,
                page: 2,
                per_page: 1,
            })
            .await
            .unwrap();
        assert_eq!(items.products.len(), 1);
        assert_eq!(items.pagination.total, 2);
    }
}
