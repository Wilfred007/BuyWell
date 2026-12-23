//! In-memory fake of the favourites port, for use-case unit tests. It follows
//! the Postgres adapter's rules: eligibility decides both what can be added and
//! what a list shows, the first idempotency fingerprint wins, and mutations are
//! rate limited per owner.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use chrono::{DateTime, Duration, Utc};
use kudicall_common::{FavouriteId, UserId};
use kudicall_domain::error::DomainError;
use kudicall_domain::favourites::{
    AddOutcome, FavouriteCategory, FavouriteCursor, FavouriteFilter, FavouriteRemoval,
    FavouriteRepository, FavouriteView, NewFavourite, SubjectType,
};
use uuid::Uuid;

/// One stored favourite row.
#[derive(Debug, Clone)]
pub struct Row {
    /// Favourite id.
    pub id: FavouriteId,
    /// Owner.
    pub owner: UserId,
    /// Subject type.
    pub subject_type: SubjectType,
    /// Subject id.
    pub subject_id: Uuid,
    /// Creation time.
    pub created_at: DateTime<Utc>,
    /// Last refresh time.
    pub updated_at: DateTime<Utc>,
}

/// The shared in-memory database.
#[derive(Default)]
pub struct Store {
    /// Favourite rows.
    pub rows: Vec<Row>,
    /// Categories a subject currently yields for every caller. A subject that
    /// is absent is missing or ineligible.
    pub eligible: HashMap<(SubjectType, Uuid), Vec<FavouriteCategory>>,
    /// `(owner, key)` to the fingerprint it was first used with.
    pub keys: HashMap<(UserId, String), String>,
    /// Mutation times per owner, for the rate limit.
    pub mutations: Vec<(UserId, DateTime<Utc>)>,
    /// Mutations allowed per owner per minute.
    pub rate_cap: usize,
}

/// A handle to a shared [`Store`].
pub type SharedStore = Arc<Mutex<Store>>;

/// A store with a generous rate cap.
pub fn new_store() -> SharedStore {
    Arc::new(Mutex::new(Store {
        rate_cap: 60,
        ..Store::default()
    }))
}

/// In-memory [`FavouriteRepository`].
pub struct FakeFavouriteRepository {
    /// The shared store.
    pub store: SharedStore,
}

fn view(row: &Row, categories: Vec<FavouriteCategory>) -> FavouriteView {
    FavouriteView {
        favourite_id: row.id,
        subject_type: row.subject_type,
        subject_id: row.subject_id,
        name: Some("Subject".to_string()),
        image_ref: None,
        categories,
        created_at: row.created_at,
        updated_at: row.updated_at,
    }
}

fn check_rate_and_key(
    store: &mut Store,
    owner: UserId,
    key: String,
    fingerprint: String,
    now: DateTime<Utc>,
) -> Result<(), DomainError> {
    let recent = store
        .mutations
        .iter()
        .filter(|(o, at)| *o == owner && now - *at < Duration::seconds(60))
        .count();
    if recent >= store.rate_cap {
        return Err(DomainError::FavouriteRateLimited);
    }
    match store.keys.get(&(owner, key.clone())) {
        Some(first) if *first != fingerprint => {
            return Err(DomainError::FavouriteIdempotencyKeyReused)
        }
        Some(_) => {}
        None => {
            store.keys.insert((owner, key), fingerprint);
        }
    }
    store.mutations.push((owner, now));
    Ok(())
}

#[async_trait]
impl FavouriteRepository for FakeFavouriteRepository {
    async fn add(&self, new: &NewFavourite) -> Result<AddOutcome, DomainError> {
        let mut s = self.store.lock().expect("store mutex");
        check_rate_and_key(
            &mut s,
            new.owner,
            new.idempotency_key.to_string(),
            format!("add|{}|{}", new.subject_type.as_str(), new.subject_id),
            new.now,
        )?;
        let categories = s
            .eligible
            .get(&(new.subject_type, new.subject_id))
            .cloned()
            .ok_or(DomainError::FavouriteSubjectNotFound)?;
        let existing = s.rows.iter_mut().find(|r| {
            r.owner == new.owner
                && r.subject_type == new.subject_type
                && r.subject_id == new.subject_id
        });
        if let Some(row) = existing {
            row.updated_at = new.now;
            return Ok(AddOutcome {
                view: view(row, categories),
                created: false,
            });
        }
        let row = Row {
            id: new.id,
            owner: new.owner,
            subject_type: new.subject_type,
            subject_id: new.subject_id,
            created_at: new.now,
            updated_at: new.now,
        };
        let out = view(&row, categories);
        s.rows.push(row);
        Ok(AddOutcome {
            view: out,
            created: true,
        })
    }

    async fn remove(&self, remove: &FavouriteRemoval) -> Result<(), DomainError> {
        let mut s = self.store.lock().expect("store mutex");
        check_rate_and_key(
            &mut s,
            remove.owner,
            remove.idempotency_key.to_string(),
            format!(
                "remove|{}|{}",
                remove.subject_type.as_str(),
                remove.subject_id
            ),
            remove.now,
        )?;
        s.rows.retain(|r| {
            !(r.owner == remove.owner
                && r.subject_type == remove.subject_type
                && r.subject_id == remove.subject_id)
        });
        Ok(())
    }

    async fn list(
        &self,
        owner: UserId,
        filter: &FavouriteFilter,
        after: Option<&FavouriteCursor>,
        limit: i64,
    ) -> Result<Vec<FavouriteView>, DomainError> {
        let s = self.store.lock().expect("store mutex");
        let mut out: Vec<FavouriteView> = s
            .rows
            .iter()
            .filter(|r| r.owner == owner)
            .filter_map(|r| {
                let cats = s.eligible.get(&(r.subject_type, r.subject_id))?.clone();
                Some(view(r, cats))
            })
            .filter(|v| filter.subject_type.is_none_or(|t| t == v.subject_type))
            .filter(|v| filter.category.is_none_or(|c| v.categories.contains(&c)))
            .collect();
        out.sort_by(|a, b| {
            (b.updated_at, b.favourite_id.as_uuid()).cmp(&(a.updated_at, a.favourite_id.as_uuid()))
        });
        if let Some(c) = after {
            out.retain(|v| {
                (v.updated_at, v.favourite_id.as_uuid()) < (c.updated_at, c.id.as_uuid())
            });
        }
        out.truncate(limit as usize);
        Ok(out)
    }
}
