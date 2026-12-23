//! In-memory fakes implementing every commerce port, for use-case unit tests.
//! No I/O — the whole commerce app layer is testable without a database.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use kudicall_common::{
    CatalogCategoryId, Currency, IdempotencyKey, LedgerAccountId, Money, OrderId, ProductGroupId,
    ProductId, ServiceId, ServicePackageId, StoreCategoryId, StoreId, StoreReviewId,
    UserCategoryId, UserId,
};
use kudicall_domain::commerce::{
    Cart, CartRepository, CatalogCategory, CategoryFavouriteRepository, CommerceTx,
    CommerceUnitOfWork, LikedProduct, LikedProductCursor, Order, OrderBuyer, OrderCursor,
    OrderDetailContext, OrderRepository, OrderStatus, OrderStatusEntry, OrderSummary, OrderTx,
    OrderUnitOfWork, Price, Product, ProductComplimentaryGroup, ProductExtrasGroup, ProductGroup,
    ProductGroupAttachmentRepository, ProductGroupRepository, ProductImage, ProductImageRepository,
    ProductLike, ProductLikeRepository, ProductRepository, Service, ServiceComplimentaryGroup,
    ServiceExtrasGroup, ServiceGroupAttachmentRepository, ServicePackage, ServicePackageRepository,
    ServicePage, ServiceQuote, ServiceQuoteRepository, ServiceRepository, Store, StoreCategory,
    StoreCategoryRepository, StoreHours, StoreRepository, StoreReview, StoreReviewRepository,
    StoreTeamMember, StoreTeamMemberRepository, TeamRole, UserCategory, UserCategoryRepository,
};
use kudicall_domain::error::DomainError;
use kudicall_domain::wallet::entity::{BalanceSnapshot, LedgerAccount, LedgerTransaction};
use kudicall_domain::wallet::port::{CachedResponse, IdempotencyOutcome, RequestFingerprint};
use kudicall_domain::wallet::value_object::{EntryDirection, LedgerAccountKind};

/// A stored idempotency claim, mirroring `crate::wallet::testing::Claim`.
#[derive(Clone, Debug)]
pub struct OrderClaim {
    /// The endpoint the key was claimed against.
    pub endpoint: String,
    /// The fingerprint of the original request.
    pub fingerprint: String,
    /// The response to replay, once there is one.
    pub response: Option<String>,
}

/// The shared in-memory database the fakes read and write. Named `Db`, not
/// `Store` — the sibling `testing.rs` modules (`catalog`, `identity`,
/// `contacts`) all call their fake database `Store`, but commerce's *domain*
/// already has an entity called `Store`, so that name would shadow it here.
#[derive(Clone, Default)]
pub struct Db {
    /// Every known store.
    pub stores: Vec<Store>,
    /// Every known team membership, across all stores.
    pub team_members: Vec<StoreTeamMember>,
    /// Every known product, across all stores.
    pub products: Vec<Product>,
    /// Every known service listing.
    pub services: Vec<Service>,
    /// Platform-managed catalog categories.
    pub categories: Vec<CatalogCategory>,
    /// Every store review.
    pub store_reviews: Vec<StoreReview>,
    /// Every vendor price quote, one per `(service_id, customer_user_id)`.
    pub service_quotes: Vec<ServiceQuote>,
    /// Every store-scoped product group.
    pub product_groups: Vec<ProductGroup>,
    /// Group membership, as `(group_id, product_id)` pairs.
    pub product_group_members: Vec<(ProductGroupId, ProductId)>,
    /// Every product like.
    pub product_likes: Vec<ProductLike>,
    /// Every store-taxonomy category.
    pub store_categories: Vec<StoreCategory>,
    /// Store↔category assignments, as `(store_id, category_id)` pairs.
    pub store_category_assignments: Vec<(StoreId, StoreCategoryId)>,
    /// Every user's own private categories, across all users.
    pub user_categories: Vec<UserCategory>,
    /// User↔category favourites, as `(user_id, category_id)` pairs.
    pub category_favourites: Vec<(UserId, StoreCategoryId)>,
    /// Every product's complimentary-group attachments.
    pub product_complimentary_groups: Vec<ProductComplimentaryGroup>,
    /// Every product's extras-group attachments.
    pub product_extras_groups: Vec<ProductExtrasGroup>,
    /// Every product's image attachments.
    pub product_images: Vec<ProductImage>,
    /// Every service's complimentary-group attachments.
    pub service_complimentary_groups: Vec<ServiceComplimentaryGroup>,
    /// Every service's extras-group attachments.
    pub service_extras_groups: Vec<ServiceExtrasGroup>,
    /// Every service's priced packages.
    pub service_packages: Vec<ServicePackage>,
    /// Every buyer's cart, one per buyer.
    pub carts: Vec<Cart>,
    /// Every placed order.
    pub orders: Vec<Order>,
    /// Ledger accounts by id — wallets and platform accounts alike, so
    /// `PlaceOrder`/`ConfirmDelivery`/`CancelOrder` tests can be built with
    /// the same fixtures `crate::wallet::testing` uses.
    pub accounts: HashMap<LedgerAccountId, LedgerAccount>,
    /// Balance snapshots by account id.
    pub snapshots: HashMap<LedgerAccountId, BalanceSnapshot>,
    /// Committed ledger transactions, in order.
    pub transactions: Vec<LedgerTransaction>,
    /// Idempotency claims by user and key, for `OrderTx`'s own endpoints.
    pub claims: HashMap<(UserId, IdempotencyKey), OrderClaim>,
    /// The next entry sequence to hand out.
    pub next_seq: u64,
}

impl Db {
    /// Register a ledger account and its opening snapshot, mirroring
    /// `crate::wallet::testing::Store::with_platform_account`.
    pub fn with_account(&mut self, account: LedgerAccount, opening: Money) {
        self.snapshots.insert(
            account.id(),
            BalanceSnapshot::from_stored(
                account.id(),
                opening,
                0,
                chrono::DateTime::<chrono::Utc>::UNIX_EPOCH,
            ),
        );
        self.accounts.insert(account.id(), account);
    }
}

/// A handle to a shared [`Db`].
pub type SharedDb = Arc<Mutex<Db>>;

/// In-memory [`StoreRepository`].
pub struct InMemoryStoreRepository {
    /// The shared database.
    pub db: SharedDb,
}

#[async_trait]
impl StoreRepository for InMemoryStoreRepository {
    async fn find_by_id(&self, id: StoreId) -> Result<Option<Store>, DomainError> {
        let db = self.db.lock().expect("db mutex");
        Ok(db.stores.iter().find(|s| s.id == id).cloned())
    }

    async fn list_by_owner(&self, owner: UserId) -> Result<Vec<Store>, DomainError> {
        let db = self.db.lock().expect("db mutex");
        Ok(db
            .stores
            .iter()
            .filter(|s| s.owner_user_id == owner)
            .cloned()
            .collect())
    }

    async fn list_masters_by_owner(&self, owner: UserId) -> Result<Vec<Store>, DomainError> {
        let db = self.db.lock().expect("db mutex");
        Ok(db
            .stores
            .iter()
            .filter(|store| {
                store.owner_user_id == owner
                    && store.status == kudicall_domain::commerce::StoreStatus::Active
                    && store.is_master()
            })
            .cloned()
            .collect())
    }

    async fn list_clones_by_owner(&self, owner: UserId) -> Result<Vec<Store>, DomainError> {
        let db = self.db.lock().expect("db mutex");
        Ok(db
            .stores
            .iter()
            .filter(|store| {
                store.owner_user_id == owner
                    && store.status == kudicall_domain::commerce::StoreStatus::Active
                    && store.is_clone()
            })
            .cloned()
            .collect())
    }

    async fn list_clones_by_master(
        &self,
        master_store_id: StoreId,
    ) -> Result<Vec<Store>, DomainError> {
        let db = self.db.lock().expect("db mutex");
        Ok(db
            .stores
            .iter()
            .filter(|store| {
                store.master_store_id == Some(master_store_id)
                    && store.status == kudicall_domain::commerce::StoreStatus::Active
            })
            .cloned()
            .collect())
    }
}

/// In-memory [`StoreTeamMemberRepository`].
pub struct InMemoryStoreTeamMemberRepository {
    /// The shared database.
    pub db: SharedDb,
}

#[async_trait]
impl StoreTeamMemberRepository for InMemoryStoreTeamMemberRepository {
    async fn find(
        &self,
        store_id: StoreId,
        user_id: UserId,
    ) -> Result<Option<StoreTeamMember>, DomainError> {
        let db = self.db.lock().expect("db mutex");
        Ok(db
            .team_members
            .iter()
            .find(|m| m.store_id == store_id && m.user_id == user_id)
            .copied())
    }

    async fn list_by_store(&self, store_id: StoreId) -> Result<Vec<StoreTeamMember>, DomainError> {
        let db = self.db.lock().expect("db mutex");
        Ok(db
            .team_members
            .iter()
            .filter(|m| m.store_id == store_id)
            .copied()
            .collect())
    }
}

/// In-memory [`ProductRepository`].
pub struct InMemoryProductRepository {
    /// The shared database.
    pub db: SharedDb,
}

#[async_trait]
impl ProductRepository for InMemoryProductRepository {
    async fn find_by_id(&self, id: ProductId) -> Result<Option<Product>, DomainError> {
        let db = self.db.lock().expect("db mutex");
        Ok(db.products.iter().find(|p| p.id == id).cloned())
    }

    async fn list_by_store(&self, store_id: StoreId) -> Result<Vec<Product>, DomainError> {
        let db = self.db.lock().expect("db mutex");
        Ok(db
            .products
            .iter()
            .filter(|p| p.store_id == store_id)
            .cloned()
            .collect())
    }

    async fn save(&self, product: &Product) -> Result<(), DomainError> {
        let mut db = self.db.lock().expect("db mutex");
        match db.products.iter_mut().find(|p| p.id == product.id) {
            Some(slot) => *slot = product.clone(),
            None => db.products.push(product.clone()),
        }
        Ok(())
    }
}

/// In-memory [`ServiceRepository`].
pub struct InMemoryServiceRepository {
    /// The shared database.
    pub db: SharedDb,
}

#[async_trait]
impl ServiceRepository for InMemoryServiceRepository {
    async fn find_by_id(&self, id: ServiceId) -> Result<Option<Service>, DomainError> {
        Ok(self
            .db
            .lock()
            .expect("db mutex")
            .services
            .iter()
            .find(|service| service.id == id)
            .cloned())
    }

    async fn list_by_store(
        &self,
        store_id: StoreId,
        category_id: Option<CatalogCategoryId>,
        page: i64,
        per_page: i64,
    ) -> Result<ServicePage, DomainError> {
        let db = self.db.lock().expect("db mutex");
        let all: Vec<_> = db
            .services
            .iter()
            .filter(|service| {
                service.store_id == store_id
                    && category_id.is_none_or(|id| service.category_id == id)
            })
            .cloned()
            .collect();
        Ok(page_services(all, page, per_page))
    }

    async fn search_by_category(
        &self,
        category_id: CatalogCategoryId,
        query: Option<&str>,
        page: i64,
        per_page: i64,
    ) -> Result<ServicePage, DomainError> {
        let query = query.map(str::to_lowercase);
        let db = self.db.lock().expect("db mutex");
        let all: Vec<_> = db
            .services
            .iter()
            .filter(|service| {
                service.category_id == category_id
                    && service.is_active
                    && query.as_ref().is_none_or(|needle| {
                        service.name.to_lowercase().contains(needle)
                            || service.description.as_ref().is_some_and(|description| {
                                description.to_lowercase().contains(needle)
                            })
                    })
            })
            .cloned()
            .collect();
        Ok(page_services(all, page, per_page))
    }

    async fn save(&self, service: &Service) -> Result<(), DomainError> {
        let mut db = self.db.lock().expect("db mutex");
        match db
            .services
            .iter_mut()
            .find(|stored| stored.id == service.id)
        {
            Some(stored) => *stored = service.clone(),
            None => db.services.push(service.clone()),
        }
        Ok(())
    }

    async fn find_category(
        &self,
        id: CatalogCategoryId,
    ) -> Result<Option<CatalogCategory>, DomainError> {
        Ok(self
            .db
            .lock()
            .expect("db mutex")
            .categories
            .iter()
            .find(|category| category.id == id)
            .cloned())
    }

    async fn list_categories(&self) -> Result<Vec<CatalogCategory>, DomainError> {
        let mut categories: Vec<_> = self
            .db
            .lock()
            .expect("db mutex")
            .categories
            .iter()
            .filter(|category| category.is_active)
            .cloned()
            .collect();
        categories.sort_by(|left, right| left.name.cmp(&right.name).then(left.id.cmp(&right.id)));
        Ok(categories)
    }
}

/// In-memory [`ServiceQuoteRepository`].
pub struct InMemoryServiceQuoteRepository {
    /// The shared database.
    pub db: SharedDb,
}

#[async_trait]
impl ServiceQuoteRepository for InMemoryServiceQuoteRepository {
    async fn upsert(&self, quote: &ServiceQuote) -> Result<ServiceQuote, DomainError> {
        let mut db = self.db.lock().expect("db mutex");
        match db.service_quotes.iter_mut().find(|stored| {
            stored.service_id == quote.service_id
                && stored.customer_user_id == quote.customer_user_id
        }) {
            Some(stored) => {
                stored.store_id = quote.store_id;
                stored.vendor_user_id = quote.vendor_user_id;
                stored.quoted_price = quote.quoted_price;
                stored.expires_at = quote.expires_at;
                stored.updated_at = quote.updated_at;
                Ok(stored.clone())
            }
            None => {
                db.service_quotes.push(quote.clone());
                Ok(quote.clone())
            }
        }
    }

    async fn list_active_for_customer(
        &self,
        customer_user_id: UserId,
        now: chrono::DateTime<chrono::Utc>,
    ) -> Result<Vec<ServiceQuote>, DomainError> {
        let mut quotes: Vec<_> = self
            .db
            .lock()
            .expect("db mutex")
            .service_quotes
            .iter()
            .filter(|quote| quote.customer_user_id == customer_user_id && quote.is_active(now))
            .cloned()
            .collect();
        quotes.sort_by_key(|quote| std::cmp::Reverse(quote.updated_at));
        Ok(quotes)
    }
}

fn page_services(services: Vec<Service>, page: i64, per_page: i64) -> ServicePage {
    let total = i64::try_from(services.len()).expect("test collection fits in i64");
    let offset = usize::try_from((page - 1) * per_page).expect("validated positive page");
    let limit = usize::try_from(per_page).expect("validated positive per_page");
    ServicePage {
        services: services.into_iter().skip(offset).take(limit).collect(),
        total,
        page,
        per_page,
    }
}

/// Unit-of-work over the shared database. Mirrors
/// `identity::testing::InMemoryIdentityUnitOfWork` — the tx mutates the
/// shared database directly and `commit` is a no-op flag.
pub struct InMemoryCommerceUnitOfWork {
    /// The shared database.
    pub db: SharedDb,
}

#[async_trait]
impl CommerceUnitOfWork for InMemoryCommerceUnitOfWork {
    async fn begin(&self) -> Result<Box<dyn CommerceTx>, DomainError> {
        Ok(Box::new(InMemoryCommerceTx {
            db: self.db.clone(),
        }))
    }
}

/// A fake transaction. Writes go straight to the shared database; `commit`
/// is a no-op. Rollback-on-drop is not modelled — the use-case tests only
/// assert state after a committed path.
pub struct InMemoryCommerceTx {
    /// The shared database.
    pub db: SharedDb,
}

#[async_trait]
impl CommerceTx for InMemoryCommerceTx {
    async fn find_store_for_update(
        &mut self,
        store_id: StoreId,
    ) -> Result<Option<Store>, DomainError> {
        Ok(self
            .db
            .lock()
            .expect("db mutex")
            .stores
            .iter()
            .find(|store| store.id == store_id)
            .cloned())
    }

    async fn create_store(&mut self, store: &Store) -> Result<(), DomainError> {
        self.db.lock().expect("db mutex").stores.push(store.clone());
        Ok(())
    }

    async fn add_team_member(&mut self, member: &StoreTeamMember) -> Result<(), DomainError> {
        self.db.lock().expect("db mutex").team_members.push(*member);
        Ok(())
    }

    async fn remove_team_member(
        &mut self,
        store_id: StoreId,
        user_id: UserId,
    ) -> Result<(), DomainError> {
        let mut db = self.db.lock().expect("db mutex");
        let target = db
            .team_members
            .iter()
            .find(|m| m.store_id == store_id && m.user_id == user_id)
            .copied();
        if let Some(target) = target {
            if target.role == TeamRole::Owner {
                let remaining_owners = db
                    .team_members
                    .iter()
                    .filter(|m| {
                        m.store_id == store_id && m.role == TeamRole::Owner && m.user_id != user_id
                    })
                    .count();
                if remaining_owners == 0 {
                    return Err(DomainError::CannotRemoveLastOwner);
                }
            }
        }
        db.team_members
            .retain(|m| !(m.store_id == store_id && m.user_id == user_id));
        Ok(())
    }

    async fn update_store_hours(
        &mut self,
        store_id: StoreId,
        hours: &StoreHours,
    ) -> Result<(), DomainError> {
        let mut db = self.db.lock().expect("db mutex");
        if let Some(store) = db.stores.iter_mut().find(|s| s.id == store_id) {
            store.hours = hours.clone();
        }
        Ok(())
    }

    async fn commit(self: Box<Self>) -> Result<(), DomainError> {
        Ok(())
    }
}

/// In-memory [`CartRepository`].
pub struct InMemoryCartRepository {
    /// The shared database.
    pub db: SharedDb,
}

#[async_trait]
impl CartRepository for InMemoryCartRepository {
    async fn find_by_buyer(&self, buyer: UserId) -> Result<Option<Cart>, DomainError> {
        let db = self.db.lock().expect("db mutex");
        Ok(db
            .carts
            .iter()
            .find(|cart| cart.buyer_user_id == buyer)
            .cloned())
    }

    async fn save(&self, cart: &Cart) -> Result<(), DomainError> {
        let mut db = self.db.lock().expect("db mutex");
        match db.carts.iter_mut().find(|c| c.id == cart.id) {
            Some(slot) => *slot = cart.clone(),
            None => db.carts.push(cart.clone()),
        }
        Ok(())
    }
}

/// In-memory [`RealtimePublisher`](kudicall_domain::realtime::RealtimePublisher),
/// recording every event published — for asserting cart/order use cases
/// actually emit what they claim to.
#[derive(Default)]
pub struct FakeRealtimePublisher {
    /// Every `(user_id, event)` pair published, in order.
    pub published: Mutex<Vec<(UserId, kudicall_domain::realtime::RealtimeEvent)>>,
}

#[async_trait]
impl kudicall_domain::realtime::RealtimePublisher for FakeRealtimePublisher {
    async fn publish(
        &self,
        user_id: UserId,
        event: kudicall_domain::realtime::RealtimeEvent,
    ) -> Result<(), DomainError> {
        self.published
            .lock()
            .expect("db mutex")
            .push((user_id, event));
        Ok(())
    }
}

/// The list row the fake derives from an order: the real query reads store
/// and user tables the fake doesn't model, so names are fixed placeholders.
fn summary_of(order: &Order) -> OrderSummary {
    OrderSummary {
        id: order.id,
        store_id: order.store_id,
        store_name: "store".to_string(),
        buyer: OrderBuyer {
            id: order.buyer_user_id,
            first_name: None,
            last_name: None,
            profile_image_id: None,
        },
        status: order.status,
        status_updated_at: order.updated_at,
        total: order
            .items_total()
            .expect("fake orders are same-currency NGN"),
        items_count: order.items.iter().map(|i| i.quantity).sum(),
        primary_item_image_url: None,
        created_at: order.created_at,
    }
}

/// Sort newest first, drop everything at or before `after`, keep `limit`.
fn page_of(rows: &mut [OrderSummary], after: Option<OrderCursor>, limit: u32) -> Vec<OrderSummary> {
    rows.sort_by(|a, b| (b.created_at, b.id.as_uuid()).cmp(&(a.created_at, a.id.as_uuid())));
    rows.iter()
        .filter(|row| {
            after
                .is_none_or(|c| (row.created_at, row.id.as_uuid()) < (c.created_at, c.id.as_uuid()))
        })
        .take(limit as usize)
        .cloned()
        .collect()
}

/// In-memory [`OrderRepository`].
pub struct InMemoryOrderRepository {
    /// The shared database.
    pub db: SharedDb,
}

#[async_trait]
impl OrderRepository for InMemoryOrderRepository {
    async fn find_by_id(&self, id: OrderId) -> Result<Option<Order>, DomainError> {
        let db = self.db.lock().expect("db mutex");
        Ok(db.orders.iter().find(|o| o.id == id).cloned())
    }

    async fn list_summaries_for_buyer(
        &self,
        buyer: UserId,
        store_owner: Option<UserId>,
        after: Option<OrderCursor>,
        limit: u32,
    ) -> Result<Vec<OrderSummary>, DomainError> {
        let db = self.db.lock().expect("db mutex");
        let owner_of = |store: StoreId| {
            db.stores
                .iter()
                .find(|s| s.id == store)
                .map(|s| s.owner_user_id)
        };
        let mut rows: Vec<OrderSummary> = db
            .orders
            .iter()
            .filter(|o| o.buyer_user_id == buyer)
            .filter(|o| store_owner.is_none_or(|owner| owner_of(o.store_id) == Some(owner)))
            .map(summary_of)
            .collect();
        Ok(page_of(&mut rows, after, limit))
    }

    async fn list_summaries_for_store(
        &self,
        store: StoreId,
        buyer: Option<UserId>,
        after: Option<OrderCursor>,
        limit: u32,
    ) -> Result<Vec<OrderSummary>, DomainError> {
        let db = self.db.lock().expect("db mutex");
        let mut rows: Vec<OrderSummary> = db
            .orders
            .iter()
            .filter(|o| o.store_id == store)
            .filter(|o| buyer.is_none_or(|b| o.buyer_user_id == b))
            .map(summary_of)
            .collect();
        Ok(page_of(&mut rows, after, limit))
    }

    async fn status_history(&self, order: OrderId) -> Result<Vec<OrderStatusEntry>, DomainError> {
        let db = self.db.lock().expect("db mutex");
        // The fake keeps no transition log, so it reports what the migration's
        // backfill would: placed at creation, plus the current status when the
        // order has moved on.
        let Some(order) = db.orders.iter().find(|o| o.id == order) else {
            return Ok(Vec::new());
        };
        let mut history = vec![OrderStatusEntry {
            status: OrderStatus::Placed,
            occurred_at: order.created_at,
        }];
        if order.status != OrderStatus::Placed {
            history.push(OrderStatusEntry {
                status: order.status,
                occurred_at: order.updated_at,
            });
        }
        Ok(history)
    }

    async fn detail_context(
        &self,
        order: OrderId,
    ) -> Result<Option<OrderDetailContext>, DomainError> {
        let db = self.db.lock().expect("db mutex");
        Ok(db
            .orders
            .iter()
            .find(|o| o.id == order)
            .map(|o| OrderDetailContext {
                store_name: "store".to_string(),
                buyer: OrderBuyer {
                    id: o.buyer_user_id,
                    first_name: None,
                    last_name: None,
                    profile_image_id: None,
                },
                item_image_urls: std::collections::HashMap::new(),
            }))
    }
}

/// In-memory [`OrderUnitOfWork`]. Same "copy on begin, publish on commit"
/// model as `crate::wallet::testing::FakeWalletUnitOfWork` — a movement's
/// writes are invisible until it commits, and vanish if it does not.
pub struct FakeOrderUnitOfWork {
    /// The published database — what committed order/ledger movements have
    /// produced.
    pub db: SharedDb,
}

#[async_trait]
impl OrderUnitOfWork for FakeOrderUnitOfWork {
    async fn begin(&self) -> Result<Box<dyn OrderTx>, DomainError> {
        let working = self
            .db
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        Ok(Box::new(FakeOrderTx {
            published: Arc::clone(&self.db),
            working,
        }))
    }
}

/// One in-flight order movement against a private copy of the database.
struct FakeOrderTx {
    published: SharedDb,
    working: Db,
}

#[async_trait]
impl OrderTx for FakeOrderTx {
    async fn claim_idempotency(
        &mut self,
        actor: UserId,
        key: IdempotencyKey,
        endpoint: &str,
        fingerprint: &RequestFingerprint,
    ) -> Result<IdempotencyOutcome, DomainError> {
        match self.working.claims.get(&(actor, key)) {
            None => {
                self.working.claims.insert(
                    (actor, key),
                    OrderClaim {
                        endpoint: endpoint.to_string(),
                        fingerprint: fingerprint.as_str().to_string(),
                        response: None,
                    },
                );
                Ok(IdempotencyOutcome::Started)
            }
            Some(claim) => {
                if claim.fingerprint != fingerprint.as_str() || claim.endpoint != endpoint {
                    return Ok(IdempotencyOutcome::Conflict);
                }
                Ok(match &claim.response {
                    Some(response) => {
                        IdempotencyOutcome::Succeeded(CachedResponse::new(response.clone()))
                    }
                    None => IdempotencyOutcome::InProgress,
                })
            }
        }
    }

    async fn complete_idempotency(
        &mut self,
        actor: UserId,
        key: IdempotencyKey,
        response: CachedResponse,
    ) -> Result<(), DomainError> {
        match self.working.claims.get_mut(&(actor, key)) {
            Some(claim) => {
                claim.response = Some(response.as_str().to_string());
                Ok(())
            }
            None => Err(DomainError::Storage(
                "no in-progress order idempotency claim to complete".to_string(),
            )),
        }
    }

    async fn find_product_prices(
        &mut self,
        ids: &[ProductId],
    ) -> Result<HashMap<ProductId, (String, Price, StoreId)>, DomainError> {
        let mut resolved = HashMap::new();
        for product in &self.working.products {
            if ids.contains(&product.id) && product.is_active {
                resolved.insert(
                    product.id,
                    (product.name.clone(), product.price, product.store_id),
                );
            }
        }
        Ok(resolved)
    }

    async fn find_wallet_account(
        &mut self,
        user: UserId,
        currency: Currency,
    ) -> Result<Option<LedgerAccount>, DomainError> {
        Ok(self
            .working
            .accounts
            .values()
            .find(|account| account.owner_user_id() == Some(user) && account.currency() == currency)
            .cloned())
    }

    async fn find_platform_account(
        &mut self,
        kind: LedgerAccountKind,
        currency: Currency,
    ) -> Result<Option<LedgerAccount>, DomainError> {
        if kind.is_user_owned() {
            return Err(DomainError::UnexpectedAccountKind);
        }
        Ok(self
            .working
            .accounts
            .values()
            .find(|account| account.kind() == kind && account.currency() == currency)
            .cloned())
    }

    async fn lock_snapshots(
        &mut self,
        accounts: &[LedgerAccountId],
    ) -> Result<Vec<BalanceSnapshot>, DomainError> {
        let mut ordered: Vec<LedgerAccountId> = accounts.to_vec();
        ordered.sort_by_key(|id| id.as_uuid());
        ordered.dedup();

        ordered
            .into_iter()
            .map(|account_id| {
                self.working
                    .snapshots
                    .get(&account_id)
                    .cloned()
                    .ok_or(DomainError::AccountNotFound)
            })
            .collect()
    }

    async fn pending_debits(&mut self, account: LedgerAccountId) -> Result<Money, DomainError> {
        let currency = self
            .working
            .accounts
            .get(&account)
            .map(|a| a.currency())
            .ok_or(DomainError::AccountNotFound)?;
        let mut total = Money::zero(currency);
        for transaction in &self.working.transactions {
            if transaction.is_posted() {
                continue;
            }
            for entry in transaction.entries() {
                if entry.account_id() == account && entry.direction() == EntryDirection::Debit {
                    total = (total + entry.amount())?;
                }
            }
        }
        Ok(total)
    }

    async fn append(&mut self, transaction: &LedgerTransaction) -> Result<Vec<u64>, DomainError> {
        let mut sequences = Vec::with_capacity(transaction.entries().len());
        for _ in transaction.entries() {
            self.working.next_seq += 1;
            sequences.push(self.working.next_seq);
        }
        self.working.transactions.push(transaction.clone());
        Ok(sequences)
    }

    async fn save_snapshot(&mut self, snapshot: &BalanceSnapshot) -> Result<(), DomainError> {
        if !self.working.snapshots.contains_key(&snapshot.account_id()) {
            return Err(DomainError::AccountNotFound);
        }
        self.working
            .snapshots
            .insert(snapshot.account_id(), snapshot.clone());
        Ok(())
    }

    async fn create_order(&mut self, order: &Order) -> Result<(), DomainError> {
        self.working.orders.push(order.clone());
        Ok(())
    }

    async fn find_order_for_update(&mut self, id: OrderId) -> Result<Option<Order>, DomainError> {
        Ok(self.working.orders.iter().find(|o| o.id == id).cloned())
    }

    async fn update_order_status(
        &mut self,
        id: OrderId,
        status: OrderStatus,
    ) -> Result<(), DomainError> {
        let order = self
            .working
            .orders
            .iter_mut()
            .find(|o| o.id == id)
            .ok_or(DomainError::OrderNotFound)?;
        order.status = status;
        Ok(())
    }

    async fn find_store_membership(
        &mut self,
        store: StoreId,
        user: UserId,
    ) -> Result<Option<TeamRole>, DomainError> {
        Ok(self
            .working
            .team_members
            .iter()
            .find(|m| m.store_id == store && m.user_id == user)
            .map(|m| m.role))
    }

    async fn clear_cart(&mut self, buyer: UserId) -> Result<(), DomainError> {
        if let Some(cart) = self
            .working
            .carts
            .iter_mut()
            .find(|c| c.buyer_user_id == buyer)
        {
            cart.clear();
        }
        Ok(())
    }

    async fn commit(self: Box<Self>) -> Result<(), DomainError> {
        let mut published = self
            .published
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *published = self.working;
        Ok(())
    }
}

/// In-memory [`StoreReviewRepository`].
pub struct InMemoryStoreReviewRepository {
    /// The shared database.
    pub db: SharedDb,
}

#[async_trait]
impl StoreReviewRepository for InMemoryStoreReviewRepository {
    async fn find_by_store_and_user(
        &self,
        store_id: StoreId,
        user_id: UserId,
    ) -> Result<Option<StoreReview>, DomainError> {
        Ok(self
            .db
            .lock()
            .expect("db mutex")
            .store_reviews
            .iter()
            .find(|review| review.store_id == store_id && review.user_id == user_id)
            .cloned())
    }

    async fn find_by_id(&self, id: StoreReviewId) -> Result<Option<StoreReview>, DomainError> {
        Ok(self
            .db
            .lock()
            .expect("db mutex")
            .store_reviews
            .iter()
            .find(|review| review.id == id)
            .cloned())
    }

    async fn list_by_store(&self, store_id: StoreId) -> Result<Vec<StoreReview>, DomainError> {
        let mut reviews: Vec<_> = self
            .db
            .lock()
            .expect("db mutex")
            .store_reviews
            .iter()
            .filter(|review| review.store_id == store_id)
            .cloned()
            .collect();
        reviews.sort_by_key(|item| std::cmp::Reverse(item.created_at));
        Ok(reviews)
    }

    async fn save(&self, review: &StoreReview) -> Result<(), DomainError> {
        let mut db = self.db.lock().expect("db mutex");
        match db
            .store_reviews
            .iter_mut()
            .find(|stored| stored.id == review.id)
        {
            Some(stored) => *stored = review.clone(),
            None => db.store_reviews.push(review.clone()),
        }
        Ok(())
    }

    async fn delete(&self, id: StoreReviewId) -> Result<(), DomainError> {
        self.db
            .lock()
            .expect("db mutex")
            .store_reviews
            .retain(|review| review.id != id);
        Ok(())
    }
}

/// In-memory [`ProductGroupRepository`].
pub struct InMemoryProductGroupRepository {
    /// The shared database.
    pub db: SharedDb,
}

#[async_trait]
impl ProductGroupRepository for InMemoryProductGroupRepository {
    async fn find_by_id(&self, id: ProductGroupId) -> Result<Option<ProductGroup>, DomainError> {
        Ok(self
            .db
            .lock()
            .expect("db mutex")
            .product_groups
            .iter()
            .find(|group| group.id == id)
            .cloned())
    }

    async fn list_by_store(&self, store_id: StoreId) -> Result<Vec<ProductGroup>, DomainError> {
        Ok(self
            .db
            .lock()
            .expect("db mutex")
            .product_groups
            .iter()
            .filter(|group| group.store_id == store_id)
            .cloned()
            .collect())
    }

    async fn save(&self, group: &ProductGroup) -> Result<(), DomainError> {
        let mut db = self.db.lock().expect("db mutex");
        match db
            .product_groups
            .iter_mut()
            .find(|stored| stored.id == group.id)
        {
            Some(stored) => *stored = group.clone(),
            None => db.product_groups.push(group.clone()),
        }
        Ok(())
    }

    async fn delete(&self, id: ProductGroupId) -> Result<(), DomainError> {
        let mut db = self.db.lock().expect("db mutex");
        db.product_groups.retain(|group| group.id != id);
        db.product_group_members
            .retain(|(group_id, _)| *group_id != id);
        Ok(())
    }

    async fn list_members(&self, group_id: ProductGroupId) -> Result<Vec<ProductId>, DomainError> {
        Ok(self
            .db
            .lock()
            .expect("db mutex")
            .product_group_members
            .iter()
            .filter(|(id, _)| *id == group_id)
            .map(|(_, product_id)| *product_id)
            .collect())
    }

    async fn add_member(
        &self,
        group_id: ProductGroupId,
        product_id: ProductId,
    ) -> Result<(), DomainError> {
        let mut db = self.db.lock().expect("db mutex");
        if !db
            .product_group_members
            .iter()
            .any(|(g, p)| *g == group_id && *p == product_id)
        {
            db.product_group_members.push((group_id, product_id));
        }
        Ok(())
    }

    async fn remove_member(
        &self,
        group_id: ProductGroupId,
        product_id: ProductId,
    ) -> Result<(), DomainError> {
        self.db
            .lock()
            .expect("db mutex")
            .product_group_members
            .retain(|(g, p)| !(*g == group_id && *p == product_id));
        Ok(())
    }
}

/// In-memory [`StoreCategoryRepository`].
pub struct InMemoryStoreCategoryRepository {
    /// The shared database.
    pub db: SharedDb,
}

#[async_trait]
impl StoreCategoryRepository for InMemoryStoreCategoryRepository {
    async fn create(&self, category: &StoreCategory) -> Result<StoreCategory, DomainError> {
        let mut db = self.db.lock().expect("db mutex");
        db.store_categories.push(category.clone());
        Ok(category.clone())
    }

    async fn find_by_id(&self, id: StoreCategoryId) -> Result<Option<StoreCategory>, DomainError> {
        Ok(self
            .db
            .lock()
            .expect("db mutex")
            .store_categories
            .iter()
            .find(|c| c.id == id)
            .cloned())
    }

    async fn list_active(&self) -> Result<Vec<StoreCategory>, DomainError> {
        let mut categories: Vec<_> = self
            .db
            .lock()
            .expect("db mutex")
            .store_categories
            .iter()
            .filter(|c| c.is_active)
            .cloned()
            .collect();
        categories.sort_by(|left, right| left.name.cmp(&right.name).then(left.id.cmp(&right.id)));
        Ok(categories)
    }

    async fn list_all(&self) -> Result<Vec<StoreCategory>, DomainError> {
        let mut categories = self.db.lock().expect("db mutex").store_categories.clone();
        categories.sort_by(|left, right| left.name.cmp(&right.name).then(left.id.cmp(&right.id)));
        Ok(categories)
    }

    async fn save(&self, category: &StoreCategory) -> Result<(), DomainError> {
        let mut db = self.db.lock().expect("db mutex");
        let slot = db
            .store_categories
            .iter_mut()
            .find(|c| c.id == category.id)
            .expect("save called on a category not previously created");
        *slot = category.clone();
        Ok(())
    }

    async fn delete(&self, id: StoreCategoryId) -> Result<(), DomainError> {
        let mut db = self.db.lock().expect("db mutex");
        db.store_categories.retain(|c| c.id != id);
        db.store_category_assignments
            .retain(|(_, category_id)| *category_id != id);
        Ok(())
    }

    async fn assign(
        &self,
        store_id: StoreId,
        category_id: StoreCategoryId,
    ) -> Result<(), DomainError> {
        let mut db = self.db.lock().expect("db mutex");
        if !db
            .store_category_assignments
            .iter()
            .any(|(s, c)| *s == store_id && *c == category_id)
        {
            db.store_category_assignments.push((store_id, category_id));
        }
        Ok(())
    }

    async fn unassign(
        &self,
        store_id: StoreId,
        category_id: StoreCategoryId,
    ) -> Result<(), DomainError> {
        self.db
            .lock()
            .expect("db mutex")
            .store_category_assignments
            .retain(|(s, c)| !(*s == store_id && *c == category_id));
        Ok(())
    }

    async fn list_for_store(&self, store_id: StoreId) -> Result<Vec<StoreCategory>, DomainError> {
        let db = self.db.lock().expect("db mutex");
        Ok(db
            .store_category_assignments
            .iter()
            .filter(|(s, _)| *s == store_id)
            .filter_map(|(_, category_id)| {
                db.store_categories
                    .iter()
                    .find(|c| c.id == *category_id)
                    .cloned()
            })
            .collect())
    }

    async fn list_stores_for_category(
        &self,
        category_id: StoreCategoryId,
    ) -> Result<Vec<StoreId>, DomainError> {
        Ok(self
            .db
            .lock()
            .expect("db mutex")
            .store_category_assignments
            .iter()
            .filter(|(_, c)| *c == category_id)
            .map(|(store_id, _)| *store_id)
            .collect())
    }
}

/// In-memory [`UserCategoryRepository`].
pub struct InMemoryUserCategoryRepository {
    /// The shared database.
    pub db: SharedDb,
}

#[async_trait]
impl UserCategoryRepository for InMemoryUserCategoryRepository {
    async fn create(&self, category: &UserCategory) -> Result<UserCategory, DomainError> {
        let mut db = self.db.lock().expect("db mutex");
        db.user_categories.push(category.clone());
        Ok(category.clone())
    }

    async fn find_by_id(
        &self,
        user_id: UserId,
        id: UserCategoryId,
    ) -> Result<Option<UserCategory>, DomainError> {
        Ok(self
            .db
            .lock()
            .expect("db mutex")
            .user_categories
            .iter()
            .find(|c| c.user_id == user_id && c.id == id)
            .cloned())
    }

    async fn list_for_user(&self, user_id: UserId) -> Result<Vec<UserCategory>, DomainError> {
        Ok(self
            .db
            .lock()
            .expect("db mutex")
            .user_categories
            .iter()
            .filter(|c| c.user_id == user_id)
            .cloned()
            .collect())
    }

    async fn save(&self, category: &UserCategory) -> Result<(), DomainError> {
        let mut db = self.db.lock().expect("db mutex");
        let slot = db
            .user_categories
            .iter_mut()
            .find(|c| c.user_id == category.user_id && c.id == category.id)
            .expect("save called on a category not previously created");
        *slot = category.clone();
        Ok(())
    }

    async fn delete(&self, user_id: UserId, id: UserCategoryId) -> Result<(), DomainError> {
        let mut db = self.db.lock().expect("db mutex");
        let before = db.user_categories.len();
        db.user_categories
            .retain(|c| !(c.user_id == user_id && c.id == id));
        if db.user_categories.len() == before {
            return Err(DomainError::UserCategoryNotFound);
        }
        Ok(())
    }
}

/// In-memory [`CategoryFavouriteRepository`].
pub struct InMemoryCategoryFavouriteRepository {
    /// The shared database.
    pub db: SharedDb,
}

#[async_trait]
impl CategoryFavouriteRepository for InMemoryCategoryFavouriteRepository {
    async fn add(&self, user_id: UserId, category_id: StoreCategoryId) -> Result<(), DomainError> {
        let mut db = self.db.lock().expect("db mutex");
        if !db
            .category_favourites
            .iter()
            .any(|(u, c)| *u == user_id && *c == category_id)
        {
            db.category_favourites.push((user_id, category_id));
        }
        Ok(())
    }

    async fn remove(
        &self,
        user_id: UserId,
        category_id: StoreCategoryId,
    ) -> Result<(), DomainError> {
        self.db
            .lock()
            .expect("db mutex")
            .category_favourites
            .retain(|(u, c)| !(*u == user_id && *c == category_id));
        Ok(())
    }

    async fn list_for_user(&self, user_id: UserId) -> Result<Vec<StoreCategory>, DomainError> {
        let db = self.db.lock().expect("db mutex");
        Ok(db
            .category_favourites
            .iter()
            .filter(|(u, _)| *u == user_id)
            .filter_map(|(_, category_id)| {
                db.store_categories
                    .iter()
                    .find(|c| c.id == *category_id)
                    .cloned()
            })
            .collect())
    }
}

/// In-memory [`ProductLikeRepository`].
pub struct InMemoryProductLikeRepository {
    /// The shared database.
    pub db: SharedDb,
}

#[async_trait]
impl ProductLikeRepository for InMemoryProductLikeRepository {
    async fn is_liked(&self, product_id: ProductId, user_id: UserId) -> Result<bool, DomainError> {
        Ok(self
            .db
            .lock()
            .expect("db mutex")
            .product_likes
            .iter()
            .any(|like| like.product_id == product_id && like.user_id == user_id))
    }

    async fn like(&self, product_id: ProductId, user_id: UserId) -> Result<(), DomainError> {
        let mut db = self.db.lock().expect("db mutex");
        if !db
            .product_likes
            .iter()
            .any(|like| like.product_id == product_id && like.user_id == user_id)
        {
            db.product_likes
                .push(ProductLike::new(product_id, user_id, chrono::Utc::now()));
        }
        Ok(())
    }

    async fn unlike(&self, product_id: ProductId, user_id: UserId) -> Result<(), DomainError> {
        self.db
            .lock()
            .expect("db mutex")
            .product_likes
            .retain(|like| !(like.product_id == product_id && like.user_id == user_id));
        Ok(())
    }

    async fn like_count(&self, product_id: ProductId) -> Result<i64, DomainError> {
        Ok(self
            .db
            .lock()
            .expect("db mutex")
            .product_likes
            .iter()
            .filter(|like| like.product_id == product_id)
            .count() as i64)
    }

    async fn list_likers(&self, product_id: ProductId) -> Result<Vec<UserId>, DomainError> {
        let mut likes: Vec<_> = self
            .db
            .lock()
            .expect("db mutex")
            .product_likes
            .iter()
            .filter(|like| like.product_id == product_id)
            .cloned()
            .collect();
        likes.sort_by_key(|item| std::cmp::Reverse(item.created_at));
        Ok(likes.into_iter().map(|like| like.user_id).collect())
    }

    async fn list_liked_products_page(
        &self,
        user_id: UserId,
        after: Option<LikedProductCursor>,
        limit: u32,
    ) -> Result<Vec<LikedProduct>, DomainError> {
        let db = self.db.lock().expect("db mutex");
        let mut rows: Vec<LikedProduct> = db
            .product_likes
            .iter()
            .filter(|like| like.user_id == user_id)
            .filter_map(|like| {
                let product = db.products.iter().find(|p| p.id == like.product_id)?;
                let store_name = db
                    .stores
                    .iter()
                    .find(|s| s.id == product.store_id)
                    .map(|s| s.name.clone())
                    .unwrap_or_default();
                let image_url = db
                    .product_images
                    .iter()
                    .filter(|img| img.product_id == product.id)
                    .min_by_key(|img| img.position)
                    .map(|img| img.url.clone());
                Some(LikedProduct {
                    product: product.clone(),
                    liked_at: like.created_at,
                    store_name,
                    store_image_url: None,
                    image_url,
                })
            })
            .collect();
        rows.sort_by_key(|row| std::cmp::Reverse((row.liked_at, row.product.id.as_uuid())));
        if let Some(after) = after {
            let key = (after.liked_at, after.product_id.as_uuid());
            rows.retain(|row| (row.liked_at, row.product.id.as_uuid()) < key);
        }
        rows.truncate(limit as usize);
        Ok(rows)
    }

    async fn list_liked_among(
        &self,
        product_ids: &[ProductId],
        user_id: UserId,
    ) -> Result<HashSet<ProductId>, DomainError> {
        let wanted: HashSet<_> = product_ids.iter().copied().collect();
        Ok(self
            .db
            .lock()
            .expect("db mutex")
            .product_likes
            .iter()
            .filter(|like| like.user_id == user_id && wanted.contains(&like.product_id))
            .map(|like| like.product_id)
            .collect())
    }
}

/// In-memory [`ProductGroupAttachmentRepository`].
pub struct InMemoryProductGroupAttachmentRepository {
    /// The shared database.
    pub db: SharedDb,
}

#[async_trait]
impl ProductGroupAttachmentRepository for InMemoryProductGroupAttachmentRepository {
    async fn attach_complimentary(
        &self,
        attachment: &ProductComplimentaryGroup,
    ) -> Result<(), DomainError> {
        let mut db = self.db.lock().expect("db mutex");
        db.product_complimentary_groups.retain(|a| {
            !(a.product_id == attachment.product_id && a.group_id == attachment.group_id)
        });
        db.product_complimentary_groups.push(*attachment);
        Ok(())
    }

    async fn detach_complimentary(
        &self,
        product_id: ProductId,
        group_id: ProductGroupId,
    ) -> Result<(), DomainError> {
        self.db
            .lock()
            .expect("db mutex")
            .product_complimentary_groups
            .retain(|a| !(a.product_id == product_id && a.group_id == group_id));
        Ok(())
    }

    async fn list_complimentary_for_product(
        &self,
        product_id: ProductId,
    ) -> Result<Vec<ProductComplimentaryGroup>, DomainError> {
        Ok(self
            .db
            .lock()
            .expect("db mutex")
            .product_complimentary_groups
            .iter()
            .filter(|a| a.product_id == product_id)
            .copied()
            .collect())
    }

    async fn attach_extras(
        &self,
        product_id: ProductId,
        group_id: ProductGroupId,
    ) -> Result<(), DomainError> {
        let mut db = self.db.lock().expect("db mutex");
        if !db
            .product_extras_groups
            .iter()
            .any(|a| a.product_id == product_id && a.group_id == group_id)
        {
            db.product_extras_groups.push(ProductExtrasGroup {
                product_id,
                group_id,
                created_at: chrono::Utc::now(),
            });
        }
        Ok(())
    }

    async fn detach_extras(
        &self,
        product_id: ProductId,
        group_id: ProductGroupId,
    ) -> Result<(), DomainError> {
        self.db
            .lock()
            .expect("db mutex")
            .product_extras_groups
            .retain(|a| !(a.product_id == product_id && a.group_id == group_id));
        Ok(())
    }

    async fn list_extras_for_product(
        &self,
        product_id: ProductId,
    ) -> Result<Vec<ProductExtrasGroup>, DomainError> {
        Ok(self
            .db
            .lock()
            .expect("db mutex")
            .product_extras_groups
            .iter()
            .filter(|a| a.product_id == product_id)
            .copied()
            .collect())
    }
}

/// In-memory [`ProductImageRepository`].
pub struct InMemoryProductImageRepository {
    /// The shared database.
    pub db: SharedDb,
}

#[async_trait]
impl ProductImageRepository for InMemoryProductImageRepository {
    async fn add(&self, image: &ProductImage) -> Result<(), DomainError> {
        self.db
            .lock()
            .expect("db mutex")
            .product_images
            .push(image.clone());
        Ok(())
    }

    async fn remove(
        &self,
        product_id: ProductId,
        media_id: kudicall_common::MediaId,
    ) -> Result<(), DomainError> {
        self.db
            .lock()
            .expect("db mutex")
            .product_images
            .retain(|image| !(image.product_id == product_id && image.media_id == media_id));
        Ok(())
    }

    async fn list_for_product(
        &self,
        product_id: ProductId,
    ) -> Result<Vec<ProductImage>, DomainError> {
        let mut images: Vec<_> = self
            .db
            .lock()
            .expect("db mutex")
            .product_images
            .iter()
            .filter(|image| image.product_id == product_id)
            .cloned()
            .collect();
        images.sort_by_key(|image| image.position);
        Ok(images)
    }
}

/// In-memory [`ServiceGroupAttachmentRepository`].
pub struct InMemoryServiceGroupAttachmentRepository {
    /// The shared database.
    pub db: SharedDb,
}

#[async_trait]
impl ServiceGroupAttachmentRepository for InMemoryServiceGroupAttachmentRepository {
    async fn attach_complimentary(
        &self,
        attachment: &ServiceComplimentaryGroup,
    ) -> Result<(), DomainError> {
        let mut db = self.db.lock().expect("db mutex");
        db.service_complimentary_groups.retain(|a| {
            !(a.service_id == attachment.service_id && a.group_id == attachment.group_id)
        });
        db.service_complimentary_groups.push(*attachment);
        Ok(())
    }

    async fn detach_complimentary(
        &self,
        service_id: ServiceId,
        group_id: ProductGroupId,
    ) -> Result<(), DomainError> {
        self.db
            .lock()
            .expect("db mutex")
            .service_complimentary_groups
            .retain(|a| !(a.service_id == service_id && a.group_id == group_id));
        Ok(())
    }

    async fn list_complimentary_for_service(
        &self,
        service_id: ServiceId,
    ) -> Result<Vec<ServiceComplimentaryGroup>, DomainError> {
        Ok(self
            .db
            .lock()
            .expect("db mutex")
            .service_complimentary_groups
            .iter()
            .filter(|a| a.service_id == service_id)
            .copied()
            .collect())
    }

    async fn attach_extras(
        &self,
        service_id: ServiceId,
        group_id: ProductGroupId,
    ) -> Result<(), DomainError> {
        let mut db = self.db.lock().expect("db mutex");
        if !db
            .service_extras_groups
            .iter()
            .any(|a| a.service_id == service_id && a.group_id == group_id)
        {
            db.service_extras_groups.push(ServiceExtrasGroup {
                service_id,
                group_id,
                created_at: chrono::Utc::now(),
            });
        }
        Ok(())
    }

    async fn detach_extras(
        &self,
        service_id: ServiceId,
        group_id: ProductGroupId,
    ) -> Result<(), DomainError> {
        self.db
            .lock()
            .expect("db mutex")
            .service_extras_groups
            .retain(|a| !(a.service_id == service_id && a.group_id == group_id));
        Ok(())
    }

    async fn list_extras_for_service(
        &self,
        service_id: ServiceId,
    ) -> Result<Vec<ServiceExtrasGroup>, DomainError> {
        Ok(self
            .db
            .lock()
            .expect("db mutex")
            .service_extras_groups
            .iter()
            .filter(|a| a.service_id == service_id)
            .copied()
            .collect())
    }
}

/// In-memory [`ServicePackageRepository`].
pub struct InMemoryServicePackageRepository {
    /// The shared database.
    pub db: SharedDb,
}

#[async_trait]
impl ServicePackageRepository for InMemoryServicePackageRepository {
    async fn create(&self, package: &ServicePackage) -> Result<ServicePackage, DomainError> {
        let mut db = self.db.lock().expect("db mutex");
        db.service_packages.push(package.clone());
        Ok(package.clone())
    }

    async fn find_by_id(
        &self,
        id: ServicePackageId,
    ) -> Result<Option<ServicePackage>, DomainError> {
        Ok(self
            .db
            .lock()
            .expect("db mutex")
            .service_packages
            .iter()
            .find(|p| p.id == id)
            .cloned())
    }

    async fn list_for_service(
        &self,
        service_id: ServiceId,
    ) -> Result<Vec<ServicePackage>, DomainError> {
        Ok(self
            .db
            .lock()
            .expect("db mutex")
            .service_packages
            .iter()
            .filter(|p| p.service_id == service_id)
            .cloned()
            .collect())
    }

    async fn save(&self, package: &ServicePackage) -> Result<(), DomainError> {
        let mut db = self.db.lock().expect("db mutex");
        let slot = db
            .service_packages
            .iter_mut()
            .find(|p| p.id == package.id)
            .expect("save called on a package not previously created");
        *slot = package.clone();
        Ok(())
    }

    async fn delete(&self, id: ServicePackageId) -> Result<(), DomainError> {
        self.db
            .lock()
            .expect("db mutex")
            .service_packages
            .retain(|p| p.id != id);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fakes_are_object_safe() {
        let db: SharedDb = Arc::new(Mutex::new(Db::default()));
        let _stores: &dyn StoreRepository = &InMemoryStoreRepository { db: db.clone() };
        let _members: &dyn StoreTeamMemberRepository =
            &InMemoryStoreTeamMemberRepository { db: db.clone() };
        let _products: &dyn ProductRepository = &InMemoryProductRepository { db: db.clone() };
        let _services: &dyn ServiceRepository = &InMemoryServiceRepository { db: db.clone() };
        let _service_quotes: &dyn ServiceQuoteRepository =
            &InMemoryServiceQuoteRepository { db: db.clone() };
        let _uow: &dyn CommerceUnitOfWork = &InMemoryCommerceUnitOfWork { db: db.clone() };
        let _carts: &dyn CartRepository = &InMemoryCartRepository { db: db.clone() };
        let _orders: &dyn OrderRepository = &InMemoryOrderRepository { db: db.clone() };
        let _order_uow: &dyn OrderUnitOfWork = &FakeOrderUnitOfWork { db: db.clone() };
        let _reviews: &dyn StoreReviewRepository =
            &InMemoryStoreReviewRepository { db: db.clone() };
        let _groups: &dyn ProductGroupRepository =
            &InMemoryProductGroupRepository { db: db.clone() };
        let _likes: &dyn ProductLikeRepository = &InMemoryProductLikeRepository { db: db.clone() };
        let _product_images: &dyn ProductImageRepository =
            &InMemoryProductImageRepository { db: db.clone() };
        let _store_categories: &dyn StoreCategoryRepository =
            &InMemoryStoreCategoryRepository { db: db.clone() };
        let _user_categories: &dyn UserCategoryRepository =
            &InMemoryUserCategoryRepository { db: db.clone() };
        let _category_favourites: &dyn CategoryFavouriteRepository =
            &InMemoryCategoryFavouriteRepository { db: db.clone() };
        let _realtime: &dyn kudicall_domain::realtime::RealtimePublisher =
            &FakeRealtimePublisher::default();
    }
}
