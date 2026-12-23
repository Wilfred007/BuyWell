//! [`RemoveFavourite`]: drop a bookmark.

use std::sync::Arc;

use kudicall_common::{Clock, IdempotencyKey, UserId};
use kudicall_domain::favourites::{FavouriteRemoval, FavouriteRepository, SubjectType};
use uuid::Uuid;

use crate::error::UseCaseError;

/// Input for removing a favourite.
#[derive(Debug)]
pub struct RemoveFavouriteCommand {
    /// The authenticated caller.
    pub actor_user_id: UserId,
    /// What the subject is.
    pub subject_type: SubjectType,
    /// The subject's id.
    pub subject_id: Uuid,
    /// The request's `Idempotency-Key`.
    pub idempotency_key: IdempotencyKey,
}

/// Removes the caller's bookmark of a user or store.
pub struct RemoveFavourite {
    favourites: Arc<dyn FavouriteRepository>,
    clock: Arc<dyn Clock>,
}

impl RemoveFavourite {
    /// Builds the use case over its ports.
    pub fn new(favourites: Arc<dyn FavouriteRepository>, clock: Arc<dyn Clock>) -> Self {
        Self { favourites, clock }
    }

    /// Delete the caller's favourite of the subject, with all its categories.
    ///
    /// # Transaction boundary
    ///
    /// One repository transaction: rate-limit check, delete, audit row and
    /// idempotency record. No external calls.
    ///
    /// # Idempotency
    ///
    /// Removing a favourite that does not exist succeeds, so a retry after a
    /// timeout is always safe.
    ///
    /// # Errors
    ///
    /// - [`kudicall_domain::DomainError::FavouriteRateLimited`] past the mutation
    ///   cap.
    /// - [`kudicall_domain::DomainError::FavouriteIdempotencyKeyReused`] if the
    ///   key was used for a different request.
    pub async fn execute(&self, cmd: RemoveFavouriteCommand) -> Result<(), UseCaseError> {
        let removal = FavouriteRemoval {
            owner: cmd.actor_user_id,
            subject_type: cmd.subject_type,
            subject_id: cmd.subject_id,
            idempotency_key: cmd.idempotency_key,
            now: self.clock.now(),
        };
        Ok(self.favourites.remove(&removal).await?)
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;
    use kudicall_common::TestClock;
    use kudicall_domain::error::DomainError;
    use kudicall_domain::favourites::FavouriteCategory;

    use super::*;
    use crate::favourites::add_favourite::{AddFavourite, AddFavouriteCommand};
    use crate::favourites::testing::{new_store, FakeFavouriteRepository};

    fn clock() -> Arc<TestClock> {
        Arc::new(TestClock::new(
            chrono::Utc.timestamp_opt(1_700_000_000, 0).unwrap(),
        ))
    }

    fn remove_cmd(actor: UserId, subject: Uuid, key: IdempotencyKey) -> RemoveFavouriteCommand {
        RemoveFavouriteCommand {
            actor_user_id: actor,
            subject_type: SubjectType::User,
            subject_id: subject,
            idempotency_key: key,
        }
    }

    #[tokio::test]
    async fn removes_the_favourite_and_a_retry_still_succeeds() {
        let store = new_store();
        let repo: Arc<dyn FavouriteRepository> = Arc::new(FakeFavouriteRepository {
            store: store.clone(),
        });
        let (actor, subject) = (UserId::generate(), Uuid::new_v4());
        store.lock().unwrap().eligible.insert(
            (SubjectType::User, subject),
            vec![FavouriteCategory::Contacts],
        );
        AddFavourite::new(repo.clone(), clock())
            .execute(AddFavouriteCommand {
                actor_user_id: actor,
                subject_type: SubjectType::User,
                subject_id: subject,
                idempotency_key: IdempotencyKey::generate(),
            })
            .await
            .unwrap();

        let uc = RemoveFavourite::new(repo, clock());
        let key = IdempotencyKey::generate();
        uc.execute(remove_cmd(actor, subject, key)).await.unwrap();
        assert!(store.lock().unwrap().rows.is_empty());
        // the client timed out and retries with the same key
        uc.execute(remove_cmd(actor, subject, key)).await.unwrap();
    }

    #[tokio::test]
    async fn removing_an_absent_favourite_succeeds() {
        let store = new_store();
        let uc = RemoveFavourite::new(Arc::new(FakeFavouriteRepository { store }), clock());
        uc.execute(remove_cmd(
            UserId::generate(),
            Uuid::new_v4(),
            IdempotencyKey::generate(),
        ))
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn a_key_reused_for_a_different_subject_is_refused() {
        let store = new_store();
        let uc = RemoveFavourite::new(Arc::new(FakeFavouriteRepository { store }), clock());
        let (actor, key) = (UserId::generate(), IdempotencyKey::generate());
        uc.execute(remove_cmd(actor, Uuid::new_v4(), key))
            .await
            .unwrap();
        let err = uc
            .execute(remove_cmd(actor, Uuid::new_v4(), key))
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::FavouriteIdempotencyKeyReused)
        ));
    }
}
