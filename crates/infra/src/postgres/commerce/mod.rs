//! Postgres adapters for the commerce context: stores, team membership,
//! products, carts, orders, and escrow.

pub mod cart_repository;
pub mod category_favourite_repository;
pub mod order_repository;
pub mod order_unit_of_work;
pub mod product_group_attachment_repository;
pub mod product_group_repository;
pub mod product_image_repository;
pub mod product_like_repository;
pub mod product_repository;
pub mod service_group_attachment_repository;
pub mod service_package_repository;
pub mod service_quote_repository;
pub mod service_repository;
pub mod store_category_repository;
pub mod store_repository;
pub mod store_review_repository;
pub mod store_team_member_repository;
pub mod unit_of_work;
pub mod user_category_repository;
pub mod vendor_cart_repository;

pub use cart_repository::PgCartRepository;
pub use category_favourite_repository::PgCategoryFavouriteRepository;
pub use order_repository::PgOrderRepository;
pub use order_unit_of_work::PgOrderUnitOfWork;
pub use product_group_attachment_repository::PgProductGroupAttachmentRepository;
pub use product_group_repository::PgProductGroupRepository;
pub use product_image_repository::PgProductImageRepository;
pub use product_like_repository::PgProductLikeRepository;
pub use product_repository::PgProductRepository;
pub use service_group_attachment_repository::PgServiceGroupAttachmentRepository;
pub use service_package_repository::PgServicePackageRepository;
pub use service_quote_repository::PgServiceQuoteRepository;
pub use service_repository::PgServiceRepository;
pub use store_category_repository::PgStoreCategoryRepository;
pub use store_repository::PgStoreRepository;
pub use store_review_repository::PgStoreReviewRepository;
pub use store_team_member_repository::PgStoreTeamMemberRepository;
pub use unit_of_work::{PgCommerceTx, PgCommerceUnitOfWork};
pub use user_category_repository::PgUserCategoryRepository;

pub use vendor_cart_repository::PgVendorCartRepository;

/// Customer-owned service quote expiration adapter.
pub mod quote_dismissal_repository;
