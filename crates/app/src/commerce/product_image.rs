//! Attaching ready media objects to products as buyer-facing images.

use std::sync::Arc;

use kudicall_common::{Clock, MediaId, ProductId, UserId};
use kudicall_domain::commerce::{
    ProductImage, ProductImageRepository, ProductRepository, StoreTeamMemberRepository,
};
use kudicall_domain::error::DomainError;
use kudicall_domain::media::{MediaKind, MediaRepository, MediaStatus};

use crate::commerce::service_support::require_manager;
use crate::error::UseCaseError;

async fn authorize_product(
    members: &Arc<dyn StoreTeamMemberRepository>,
    products: &Arc<dyn ProductRepository>,
    product_id: ProductId,
    actor_user_id: UserId,
) -> Result<(), UseCaseError> {
    let product = products
        .find_by_id(product_id)
        .await?
        .ok_or(DomainError::ProductNotFound)?;
    require_manager(members, product.store_id, actor_user_id).await
}

async fn load_image(
    media: &Arc<dyn MediaRepository>,
    actor_user_id: UserId,
    product_id: ProductId,
    media_id: MediaId,
    position: u8,
    now: chrono::DateTime<chrono::Utc>,
) -> Result<ProductImage, UseCaseError> {
    let object = media
        .find_by_id(actor_user_id, media_id)
        .await?
        .ok_or(DomainError::InvalidProductImage)?;
    if object.kind != MediaKind::Image || object.status != MediaStatus::Ready {
        return Err(DomainError::InvalidProductImage.into());
    }
    let url = object.url.ok_or(DomainError::InvalidProductImage)?;
    Ok(ProductImage::new(product_id, media_id, url, position, now))
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use chrono::{TimeZone, Utc};
    use kudicall_common::{Currency, Money, StoreId, TestClock};
    use kudicall_domain::commerce::{Price, Product, StoreTeamMember, TeamRole};
    use kudicall_domain::media::{ContentType, Media};

    use super::*;
    use crate::commerce::testing::{
        Db, InMemoryProductImageRepository, InMemoryProductRepository,
        InMemoryStoreTeamMemberRepository,
    };
    use crate::media::testing::{FakeMediaRepository, Store as MediaStore};

    fn now() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn setup() -> (Arc<Mutex<Db>>, Arc<Mutex<MediaStore>>, UserId, ProductId) {
        let owner = UserId::generate();
        let store_id = StoreId::generate();
        let product_id = ProductId::generate();
        let product = Product::new(
            product_id,
            store_id,
            "Jollof rice".to_string(),
            None,
            Price::new(Money::new(2500.into(), Currency::Ngn).unwrap()).unwrap(),
            now(),
        );
        let db = Arc::new(Mutex::new(Db {
            team_members: vec![StoreTeamMember::new(
                store_id,
                owner,
                TeamRole::Owner,
                now(),
            )],
            products: vec![product],
            ..Default::default()
        }));
        (
            db,
            Arc::new(Mutex::new(MediaStore::default())),
            owner,
            product_id,
        )
    }

    fn members(db: Arc<Mutex<Db>>) -> Arc<dyn StoreTeamMemberRepository> {
        Arc::new(InMemoryStoreTeamMemberRepository { db })
    }

    fn products(db: Arc<Mutex<Db>>) -> Arc<dyn ProductRepository> {
        Arc::new(InMemoryProductRepository { db })
    }

    fn images(db: Arc<Mutex<Db>>) -> Arc<dyn ProductImageRepository> {
        Arc::new(InMemoryProductImageRepository { db })
    }

    fn media(store: Arc<Mutex<MediaStore>>) -> Arc<dyn MediaRepository> {
        Arc::new(FakeMediaRepository { store })
    }

    fn media_object(owner: UserId, kind: MediaKind, ready: bool) -> Media {
        let content_type = match kind {
            MediaKind::Image => "image/jpeg",
            MediaKind::File => "application/pdf",
        };
        let mut object = Media::new_pending(
            MediaId::generate(),
            owner,
            kind,
            ContentType::parse(kind, content_type).unwrap(),
            "provider-ref".to_string(),
            now(),
        );
        if ready {
            object
                .mark_ready("https://images.test/product".to_string())
                .unwrap();
        }
        object
    }

    fn add_use_case(db: Arc<Mutex<Db>>, media_store: Arc<Mutex<MediaStore>>) -> AddProductImage {
        AddProductImage::new(
            members(db.clone()),
            products(db.clone()),
            media(media_store),
            images(db),
            Arc::new(TestClock::new(now())),
        )
    }

    async fn assert_domain_error(
        result: Result<ProductImage, UseCaseError>,
        expected: DomainError,
    ) {
        let error = result.unwrap_err();
        assert_eq!(
            error.to_string(),
            UseCaseError::Domain(expected).to_string()
        );
    }

    #[tokio::test]
    async fn attach_then_list_round_trips() {
        let (db, media_store, owner, product_id) = setup();
        let object = media_object(owner, MediaKind::Image, true);
        media_store.lock().unwrap().media.push(object.clone());

        let attached = add_use_case(db.clone(), media_store)
            .execute(AddProductImageCommand {
                actor_user_id: owner,
                product_id,
                media_id: object.id,
                position: 2,
            })
            .await
            .unwrap();
        let listed = ListProductImages::new(images(db))
            .execute(product_id)
            .await
            .unwrap();

        assert_eq!(listed, vec![attached]);
    }

    #[tokio::test]
    async fn a_non_manager_cannot_attach() {
        let (db, media_store, _owner, product_id) = setup();
        let caller = UserId::generate();
        let object = media_object(caller, MediaKind::Image, true);
        media_store.lock().unwrap().media.push(object.clone());

        assert_domain_error(
            add_use_case(db, media_store)
                .execute(AddProductImageCommand {
                    actor_user_id: caller,
                    product_id,
                    media_id: object.id,
                    position: 0,
                })
                .await,
            DomainError::NotAuthorizedForStore,
        )
        .await;
    }

    #[tokio::test]
    async fn attaching_a_sixth_image_is_rejected() {
        let (db, media_store, owner, product_id) = setup();
        for position in 0..5 {
            db.lock().unwrap().product_images.push(ProductImage::new(
                product_id,
                MediaId::generate(),
                format!("https://images.test/{position}"),
                position,
                now(),
            ));
        }
        let object = media_object(owner, MediaKind::Image, true);
        media_store.lock().unwrap().media.push(object.clone());

        assert_domain_error(
            add_use_case(db, media_store)
                .execute(AddProductImageCommand {
                    actor_user_id: owner,
                    product_id,
                    media_id: object.id,
                    position: 0,
                })
                .await,
            DomainError::TooManyProductImages,
        )
        .await;
    }

    #[tokio::test]
    async fn attaching_to_an_already_used_position_is_rejected() {
        let (db, media_store, owner, product_id) = setup();
        db.lock().unwrap().product_images.push(ProductImage::new(
            product_id,
            MediaId::generate(),
            "https://images.test/existing".to_string(),
            1,
            now(),
        ));
        let object = media_object(owner, MediaKind::Image, true);
        media_store.lock().unwrap().media.push(object.clone());

        assert_domain_error(
            add_use_case(db, media_store)
                .execute(AddProductImageCommand {
                    actor_user_id: owner,
                    product_id,
                    media_id: object.id,
                    position: 1,
                })
                .await,
            DomainError::DuplicateProductImage,
        )
        .await;
    }

    #[tokio::test]
    async fn invalid_media_is_rejected() {
        let (db, media_store, owner, product_id) = setup();
        let pending = media_object(owner, MediaKind::Image, false);
        let wrong_kind = media_object(owner, MediaKind::File, true);
        let not_owned = media_object(UserId::generate(), MediaKind::Image, true);
        media_store.lock().unwrap().media.extend([
            pending.clone(),
            wrong_kind.clone(),
            not_owned.clone(),
        ]);
        let add = add_use_case(db, media_store);

        for media_id in [pending.id, wrong_kind.id, not_owned.id] {
            assert_domain_error(
                add.execute(AddProductImageCommand {
                    actor_user_id: owner,
                    product_id,
                    media_id,
                    position: 0,
                })
                .await,
                DomainError::InvalidProductImage,
            )
            .await;
        }
    }

    #[tokio::test]
    async fn detach_is_idempotent() {
        let (db, _media_store, owner, product_id) = setup();
        let media_id = MediaId::generate();
        db.lock().unwrap().product_images.push(ProductImage::new(
            product_id,
            media_id,
            "https://images.test/product".to_string(),
            0,
            now(),
        ));
        let remove = RemoveProductImage::new(
            members(db.clone()),
            products(db.clone()),
            images(db.clone()),
        );
        let command = || RemoveProductImageCommand {
            actor_user_id: owner,
            product_id,
            media_id,
        };

        remove.execute(command()).await.unwrap();
        remove.execute(command()).await.unwrap();

        assert!(db.lock().unwrap().product_images.is_empty());
    }
}

/// Input for attaching a product image.
#[derive(Debug)]
pub struct AddProductImageCommand {
    /// Authenticated caller, who must manage the product's store.
    pub actor_user_id: UserId,
    /// Product receiving the image.
    pub product_id: ProductId,
    /// Ready image media object owned by the caller.
    pub media_id: MediaId,
    /// Display position, from zero through four.
    pub position: u8,
}

/// Attaches a ready media image to a product.
pub struct AddProductImage {
    members: Arc<dyn StoreTeamMemberRepository>,
    products: Arc<dyn ProductRepository>,
    media: Arc<dyn MediaRepository>,
    images: Arc<dyn ProductImageRepository>,
    clock: Arc<dyn Clock>,
}

impl AddProductImage {
    /// Build the use case over its ports.
    pub fn new(
        members: Arc<dyn StoreTeamMemberRepository>,
        products: Arc<dyn ProductRepository>,
        media: Arc<dyn MediaRepository>,
        images: Arc<dyn ProductImageRepository>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            members,
            products,
            media,
            images,
            clock,
        }
    }

    /// Authorize, validate, and attach the image.
    pub async fn execute(&self, cmd: AddProductImageCommand) -> Result<ProductImage, UseCaseError> {
        authorize_product(
            &self.members,
            &self.products,
            cmd.product_id,
            cmd.actor_user_id,
        )
        .await?;
        let image = load_image(
            &self.media,
            cmd.actor_user_id,
            cmd.product_id,
            cmd.media_id,
            cmd.position,
            self.clock.now(),
        )
        .await?;
        let current = self.images.list_for_product(cmd.product_id).await?;
        if current.len() >= 5 || cmd.position > 4 {
            return Err(DomainError::TooManyProductImages.into());
        }
        if current
            .iter()
            .any(|existing| existing.media_id == cmd.media_id || existing.position == cmd.position)
        {
            return Err(DomainError::DuplicateProductImage.into());
        }
        self.images.add(&image).await?;
        Ok(image)
    }
}

/// Input for detaching a product image.
#[derive(Debug)]
pub struct RemoveProductImageCommand {
    /// Authenticated caller, who must manage the product's store.
    pub actor_user_id: UserId,
    /// Product losing the image.
    pub product_id: ProductId,
    /// Attached media object to remove.
    pub media_id: MediaId,
}

/// Detaches an image from a product.
pub struct RemoveProductImage {
    members: Arc<dyn StoreTeamMemberRepository>,
    products: Arc<dyn ProductRepository>,
    images: Arc<dyn ProductImageRepository>,
}

impl RemoveProductImage {
    /// Build the use case over its ports.
    pub fn new(
        members: Arc<dyn StoreTeamMemberRepository>,
        products: Arc<dyn ProductRepository>,
        images: Arc<dyn ProductImageRepository>,
    ) -> Self {
        Self {
            members,
            products,
            images,
        }
    }

    /// Authorize and detach the image if it is attached.
    pub async fn execute(&self, cmd: RemoveProductImageCommand) -> Result<(), UseCaseError> {
        authorize_product(
            &self.members,
            &self.products,
            cmd.product_id,
            cmd.actor_user_id,
        )
        .await?;
        self.images.remove(cmd.product_id, cmd.media_id).await?;
        Ok(())
    }
}

/// Lists a product's buyer-facing images.
pub struct ListProductImages {
    images: Arc<dyn ProductImageRepository>,
}

impl ListProductImages {
    /// Build the query use case.
    pub fn new(images: Arc<dyn ProductImageRepository>) -> Self {
        Self { images }
    }

    /// Every image attached to `product_id`, in display order.
    pub async fn execute(&self, product_id: ProductId) -> Result<Vec<ProductImage>, UseCaseError> {
        Ok(self.images.list_for_product(product_id).await?)
    }
}
