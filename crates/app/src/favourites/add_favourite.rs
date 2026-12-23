//! [`AddFavourite`]: bookmark a user or store.

use std::sync::Arc;

use kudicall_common::{Clock, FavouriteId, IdempotencyKey, UserId};
use kudicall_domain::error::DomainError;
use kudicall_domain::favourites::{AddOutcome, FavouriteRepository, NewFavourite, SubjectType};
use uuid::Uuid;

use crate::error::UseCaseError;

/// Input for adding a favourite. Every field is either the authenticated
/// caller's own identity or the path of the request, never a client claim about
/// categories or eligibility.
#[derive(Debug)]
pub struct AddFavouriteCommand {
    /// The authenticated caller.
    pub actor_user_id: UserId,
    /// What the subject is.
    pub subject_type: SubjectType,
    /// The subject's id.
    pub subject_id: Uuid,
    /// The request's `Idempotency-Key`.
    pub idempotency_key: IdempotencyKey,
}

/// Bookmarks a user or store for the caller.
pub struct AddFavourite {
    favourites: Arc<dyn FavouriteRepository>,
    clock: Arc<dyn Clock>,
}

impl AddFavourite {
    /// Builds the use case over its ports.
    pub fn new(favourites: Arc<dyn FavouriteRepository>, clock: Arc<dyn Clock>) -> Self {
        Self { favourites, clock }
    }

    /// Create the favourite, or refresh it so it moves to the top of the list.
    ///
    /// # Transaction boundary
    ///
    /// The repository runs one database transaction covering the rate-limit
    /// check, the eligibility read, the upsert, the audit row and the
    /// idempotency record. There is no external call anywhere, so nothing needs
    /// to move to the outbox.
    ///
    /// # Idempotency
    ///
    /// Repeating the same request, with the same key or a new one, leaves one
    /// favourite (unique on owner, subject type, subject id). Reusing a key for
    /// a different subject is refused.
    ///
    /// # Errors
    ///
    /// - [`DomainError::FavouriteSelf`] if the caller targets their own account.
    ///   Checked before any read.
    /// - [`DomainError::FavouriteSubjectNotFound`] if the subject is missing or
    ///   not eligible for the caller.
    /// - [`DomainError::FavouriteRateLimited`] past the mutation cap.
    /// - [`DomainError::FavouriteIdempotencyKeyReused`] if the key was used for a
    ///   different request.
    pub async fn execute(&self, cmd: AddFavouriteCommand) -> Result<AddOutcome, UseCaseError> {
        if cmd.subject_type == SubjectType::User && cmd.subject_id == cmd.actor_user_id.as_uuid() {
            return Err(DomainError::FavouriteSelf.into());
        }
        let new = NewFavourite {
            id: FavouriteId::generate(),
            owner: cmd.actor_user_id,
            subject_type: cmd.subject_type,
            subject_id: cmd.subject_id,
            idempotency_key: cmd.idempotency_key,
            now: self.clock.now(),
        };
        Ok(self.favourites.add(&new).await?)
    }
}

#[cfg(test)]
mod tests {
    use chrono::{Duration, TimeZone};
    use kudicall_common::TestClock;
    use kudicall_domain::favourites::FavouriteCategory;

    use super::*;
    use crate::favourites::testing::{new_store, FakeFavouriteRepository, SharedStore};

    fn t0() -> chrono::DateTime<chrono::Utc> {
        chrono::Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn build(store: &SharedStore, clock: Arc<TestClock>) -> AddFavourite {
        AddFavourite::new(
            Arc::new(FakeFavouriteRepository {
                store: store.clone(),
            }),
            clock,
        )
    }

    fn cmd(actor: UserId, subject: Uuid, key: IdempotencyKey) -> AddFavouriteCommand {
        AddFavouriteCommand {
            actor_user_id: actor,
            subject_type: SubjectType::User,
            subject_id: subject,
            idempotency_key: key,
        }
    }

    fn eligible(store: &SharedStore, subject: Uuid, cats: Vec<FavouriteCategory>) {
        store
            .lock()
            .unwrap()
            .eligible
            .insert((SubjectType::User, subject), cats);
    }

    #[tokio::test]
    async fn creates_then_refreshes_without_duplicating() {
        let store = new_store();
        let clock = Arc::new(TestClock::new(t0()));
        let uc = build(&store, clock.clone());
        let (actor, subject) = (UserId::generate(), Uuid::new_v4());
        eligible(&store, subject, vec![FavouriteCategory::Contacts]);

        let first = uc
            .execute(cmd(actor, subject, IdempotencyKey::generate()))
            .await
            .unwrap();
        assert!(first.created);

        clock.advance(Duration::seconds(10));
        let second = uc
            .execute(cmd(actor, subject, IdempotencyKey::generate()))
            .await
            .unwrap();
        assert!(!second.created);
        assert_eq!(second.view.favourite_id, first.view.favourite_id);
        assert!(second.view.updated_at > first.view.updated_at);
        assert_eq!(store.lock().unwrap().rows.len(), 1);
    }

    #[tokio::test]
    async fn favouriting_yourself_is_refused_before_any_write() {
        let store = new_store();
        let uc = build(&store, Arc::new(TestClock::new(t0())));
        let actor = UserId::generate();
        let err = uc
            .execute(cmd(actor, actor.as_uuid(), IdempotencyKey::generate()))
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::FavouriteSelf)
        ));
        assert!(store.lock().unwrap().mutations.is_empty());
    }

    #[tokio::test]
    async fn an_ineligible_subject_is_not_found_and_nothing_is_saved() {
        let store = new_store();
        let uc = build(&store, Arc::new(TestClock::new(t0())));
        let err = uc
            .execute(cmd(
                UserId::generate(),
                Uuid::new_v4(),
                IdempotencyKey::generate(),
            ))
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::FavouriteSubjectNotFound)
        ));
        assert!(store.lock().unwrap().rows.is_empty());
    }

    #[tokio::test]
    async fn the_same_key_for_a_different_subject_is_refused() {
        let store = new_store();
        let uc = build(&store, Arc::new(TestClock::new(t0())));
        let (actor, a, b) = (UserId::generate(), Uuid::new_v4(), Uuid::new_v4());
        eligible(&store, a, vec![FavouriteCategory::Contacts]);
        eligible(&store, b, vec![FavouriteCategory::Contacts]);
        let key = IdempotencyKey::generate();
        uc.execute(cmd(actor, a, key)).await.unwrap();
        let err = uc.execute(cmd(actor, b, key)).await.unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::FavouriteIdempotencyKeyReused)
        ));
    }

    #[tokio::test]
    async fn the_same_key_and_subject_is_accepted_again() {
        let store = new_store();
        let uc = build(&store, Arc::new(TestClock::new(t0())));
        let (actor, a) = (UserId::generate(), Uuid::new_v4());
        eligible(&store, a, vec![FavouriteCategory::Contacts]);
        let key = IdempotencyKey::generate();
        uc.execute(cmd(actor, a, key)).await.unwrap();
        uc.execute(cmd(actor, a, key)).await.unwrap();
        assert_eq!(store.lock().unwrap().rows.len(), 1);
    }

    #[tokio::test]
    async fn mutations_past_the_cap_are_rate_limited() {
        let store = new_store();
        store.lock().unwrap().rate_cap = 2;
        let uc = build(&store, Arc::new(TestClock::new(t0())));
        let (actor, a) = (UserId::generate(), Uuid::new_v4());
        eligible(&store, a, vec![FavouriteCategory::Contacts]);
        for _ in 0..2 {
            uc.execute(cmd(actor, a, IdempotencyKey::generate()))
                .await
                .unwrap();
        }
        let err = uc
            .execute(cmd(actor, a, IdempotencyKey::generate()))
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::FavouriteRateLimited)
        ));
    }
}
