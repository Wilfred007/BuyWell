//! Commerce ports: read-only repositories plus [`CommerceUnitOfWork`] (store
//! creation, team-member removal) and [`OrderUnitOfWork`] (checkout, delivery
//! confirmation, cancellation — the money-moving transactional surface).
//! Signatures speak domain types only.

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

pub use cart_repository::CartRepository;
pub use category_favourite_repository::CategoryFavouriteRepository;
pub use order_repository::OrderRepository;
pub use order_unit_of_work::{OrderTx, OrderUnitOfWork};
pub use product_group_attachment_repository::ProductGroupAttachmentRepository;
pub use product_group_repository::ProductGroupRepository;
pub use product_image_repository::ProductImageRepository;
pub use product_like_repository::ProductLikeRepository;
pub use product_repository::ProductRepository;
pub use service_group_attachment_repository::ServiceGroupAttachmentRepository;
pub use service_package_repository::ServicePackageRepository;
pub use service_quote_repository::ServiceQuoteRepository;
pub use service_repository::{ServicePage, ServiceRepository};
pub use store_category_repository::StoreCategoryRepository;
pub use store_repository::StoreRepository;
pub use store_review_repository::StoreReviewRepository;
pub use store_team_member_repository::StoreTeamMemberRepository;
pub use unit_of_work::{CommerceTx, CommerceUnitOfWork};
pub use user_category_repository::UserCategoryRepository;

pub use vendor_cart_repository::{VendorCartLine, VendorCartRepository, VendorCartView};

/// Customer-owned service quote expiration port.
pub mod quote_dismissal_repository;
