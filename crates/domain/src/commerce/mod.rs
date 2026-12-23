//! The commerce bounded context: stores, catalog, carts, orders, and escrow
//! holdings.
//!
//! Store/team/Product (spec `2026-08-16-commerce-store-product.md`) and
//! Order/Cart/Escrow (spec `2026-08-17-commerce-order-cart-escrow.md`) are
//! both built. The escrow *ledger mechanics* themselves live in
//! `crate::wallet::service::escrow` — this bounded context owns the
//! `Order`/`Cart` entities and the transactional port
//! ([`OrderUnitOfWork`]/[`OrderTx`]) that composes them with a ledger write.

pub mod entity;
pub mod port;
pub mod service;
pub mod value_object;

pub use entity::{
    Cart, CartItem, CatalogCategory, CategoryFavourite, LikedProduct, LikedProductCursor,
    NewService, Order, OrderBuyer, OrderCursor, OrderDetailContext, OrderItem, OrderStatusEntry,
    OrderSummary, Product, ProductComplimentaryGroup, ProductExtrasGroup, ProductGroup,
    ProductImage, ProductLike, Service, ServiceComplimentaryGroup, ServiceExtrasGroup,
    ServiceImage, ServicePackage, ServiceQuote, Store, StoreCategory, StoreReview, StoreTeamMember,
    UserCategory,
};
pub use port::{
    CartRepository, CategoryFavouriteRepository, CommerceTx, CommerceUnitOfWork, OrderRepository,
    OrderTx, OrderUnitOfWork, ProductGroupAttachmentRepository, ProductGroupRepository,
    ProductImageRepository, ProductLikeRepository, ProductRepository,
    ServiceGroupAttachmentRepository, ServicePackageRepository, ServicePage,
    ServiceQuoteRepository, ServiceRepository, StoreCategoryRepository, StoreRepository,
    StoreReviewRepository, StoreTeamMemberRepository, UserCategoryRepository, VendorCartLine,
    VendorCartRepository, VendorCartView,
};
pub use service::compute_total;
pub use value_object::{
    DayHours, OrderStatus, Price, Rating, StoreHours, StoreStatus, StoreType, TeamRole,
};
