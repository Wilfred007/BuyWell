//! `PgFavouriteRepository`: the Postgres adapter for favourites.
//!
//! Every mutation runs in one transaction that first takes a per-owner
//! advisory lock. That serialises one account's changes, which is what makes
//! the idempotency-key claim and the rate-limit count race-free. Eligibility is
//! resolved by the same SQL for a candidate (add) and for stored rows (list),
//! so what can be added is exactly what is shown.
//!
//! Plain `sqlx::query` is used instead of the checked macros: no money column is
//! touched, and the list filters are optional binds on one static statement.

use async_trait::async_trait;
use chrono::{DateTime, Duration, Utc};
use kudicall_common::{FavouriteId, UserId};
use kudicall_domain::error::DomainError;
use kudicall_domain::favourites::{
    AddOutcome, FavouriteCategory, FavouriteCursor, FavouriteFilter, FavouriteRemoval,
    FavouriteRepository, FavouriteView, NewFavourite, SubjectType,
};
use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

use crate::postgres::map_sqlx;

/// Mutations one account may make per rolling minute.
const MUTATIONS_PER_MINUTE: i64 = 60;

/// How long an idempotency key is remembered.
const KEY_TTL_HOURS: i64 = 24;

/// Resolves candidate favourites (`f`) into display data and eligibility.
///
/// A user subject is visible when it is active and neither side has blocked the
/// other; it is also a customer when it has an order or a store conversation
/// with a store the owner owns or manages (staff do not count). A store
/// subject is visible when it is active. Rows that resolve to nothing are
/// dropped by the caller, which hides them without deleting them.
const RESOLVE: &str = r#"
SELECT f.id, f.subject_type, f.subject_id, f.created_at, f.updated_at,
       CASE WHEN f.subject_type = 'user'
            THEN NULLIF(btrim(concat_ws(' ', u.first_name, u.last_name)), '')
            ELSE s.name END AS name,
       CASE WHEN f.subject_type = 'user' THEN u.profile_image_id ELSE NULL END AS image_ref,
       (f.subject_type = 'user' AND u.id IS NOT NULL) AS is_contact,
       (f.subject_type = 'user' AND u.id IS NOT NULL AND EXISTS (
            SELECT 1 FROM stores cs
            WHERE (cs.owner_user_id = f.owner_user_id
                   OR EXISTS (SELECT 1 FROM store_team_members m
                              WHERE m.store_id = cs.id AND m.user_id = f.owner_user_id
                                AND m.role IN ('owner', 'manager')))
              AND (EXISTS (SELECT 1 FROM orders o
                           WHERE o.store_id = cs.id AND o.buyer_user_id = u.id)
                   OR EXISTS (SELECT 1 FROM conversations c
                              JOIN conversation_participants p ON p.conversation_id = c.id
                              WHERE c.store_id = cs.id AND p.user_id = u.id))
       )) AS is_customer,
       (f.subject_type = 'store' AND s.id IS NOT NULL) AS is_kudibook
FROM f
LEFT JOIN users u
       ON f.subject_type = 'user' AND u.id = f.subject_id AND u.status = 'active'
      AND NOT EXISTS (SELECT 1 FROM user_blocks b
                      WHERE (b.blocker_id = f.owner_user_id AND b.blocked_id = u.id)
                         OR (b.blocker_id = u.id AND b.blocked_id = f.owner_user_id))
LEFT JOIN stores s
       ON f.subject_type = 'store' AND s.id = f.subject_id AND s.status = 'active'
WHERE u.id IS NOT NULL OR s.id IS NOT NULL
"#;

#[derive(sqlx::FromRow)]
struct ResolvedRow {
    id: Uuid,
    subject_type: String,
    subject_id: Uuid,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    name: Option<String>,
    image_ref: Option<String>,
    is_contact: bool,
    is_customer: bool,
    is_kudibook: bool,
}

impl ResolvedRow {
    fn into_view(self) -> Result<FavouriteView, DomainError> {
        let subject_type = SubjectType::parse(&self.subject_type).ok_or_else(|| {
            DomainError::Storage(format!("unknown subject_type: {}", self.subject_type))
        })?;
        let mut categories = Vec::new();
        if self.is_contact {
            categories.push(FavouriteCategory::Contacts);
        }
        if self.is_customer {
            categories.push(FavouriteCategory::Customers);
        }
        if self.is_kudibook {
            categories.push(FavouriteCategory::Kudibook);
        }
        Ok(FavouriteView {
            favourite_id: FavouriteId::from_uuid(self.id),
            subject_type,
            subject_id: self.subject_id,
            name: self.name,
            image_ref: self.image_ref,
            categories,
            created_at: self.created_at,
            updated_at: self.updated_at,
        })
    }
}

/// Postgres-backed [`FavouriteRepository`].
pub struct PgFavouriteRepository {
    pool: PgPool,
}

impl PgFavouriteRepository {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Start a mutation: take the owner's advisory lock for the transaction,
    /// refuse a key already used for a different request, then enforce the
    /// per-minute cap. Returns with the key recorded, in the open transaction.
    async fn begin_mutation(
        &self,
        owner: UserId,
        key: Uuid,
        fingerprint: &str,
        now: DateTime<Utc>,
    ) -> Result<Transaction<'static, Postgres>, DomainError> {
        let mut tx = self.pool.begin().await.map_err(map_sqlx)?;

        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
            .bind(format!("favourites:{}", owner.as_uuid()))
            .execute(&mut *tx)
            .await
            .map_err(map_sqlx)?;

        let first: Option<String> = sqlx::query_scalar(
            "SELECT request_fingerprint FROM idempotency_keys \
             WHERE user_id = $1 AND idempotency_key = $2",
        )
        .bind(owner.as_uuid())
        .bind(key)
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_sqlx)?;
        if first.as_deref().is_some_and(|f| f != fingerprint) {
            return Err(DomainError::FavouriteIdempotencyKeyReused);
        }

        let recent: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM favourite_audit \
             WHERE actor_user_id = $1 AND created_at > $2",
        )
        .bind(owner.as_uuid())
        .bind(now - Duration::seconds(60))
        .fetch_one(&mut *tx)
        .await
        .map_err(map_sqlx)?;
        if recent >= MUTATIONS_PER_MINUTE {
            return Err(DomainError::FavouriteRateLimited);
        }

        if first.is_none() {
            sqlx::query(
                "INSERT INTO idempotency_keys \
                 (id, user_id, idempotency_key, endpoint, request_fingerprint, status, response_body, \
                  created_at, updated_at, expires_at) \
                 VALUES ($1, $2, $3, 'favourites', $4, 'succeeded', '{}'::jsonb, $5, $5, $6)",
            )
            .bind(Uuid::new_v4())
            .bind(owner.as_uuid())
            .bind(key)
            .bind(fingerprint)
            .bind(now)
            .bind(now + Duration::hours(KEY_TTL_HOURS))
            .execute(&mut *tx)
            .await
            .map_err(map_sqlx)?;
        }
        Ok(tx)
    }
}

async fn audit(
    tx: &mut Transaction<'static, Postgres>,
    owner: UserId,
    subject_type: SubjectType,
    subject_id: Uuid,
    action: &str,
    result: &str,
    now: DateTime<Utc>,
) -> Result<(), DomainError> {
    sqlx::query(
        "INSERT INTO favourite_audit \
         (id, actor_user_id, subject_type, subject_id, action, result, created_at) \
         VALUES ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(Uuid::new_v4())
    .bind(owner.as_uuid())
    .bind(subject_type.as_str())
    .bind(subject_id)
    .bind(action)
    .bind(result)
    .bind(now)
    .execute(&mut **tx)
    .await
    .map_err(map_sqlx)?;
    tracing::info!(
        actor = %owner,
        subject_type = subject_type.as_str(),
        subject_id = %subject_id,
        action,
        result,
        "favourite mutation"
    );
    Ok(())
}

#[async_trait]
impl FavouriteRepository for PgFavouriteRepository {
    async fn add(&self, new: &NewFavourite) -> Result<AddOutcome, DomainError> {
        let fingerprint = format!("add|{}|{}", new.subject_type.as_str(), new.subject_id);
        let mut tx = self
            .begin_mutation(
                new.owner,
                new.idempotency_key.as_uuid(),
                &fingerprint,
                new.now,
            )
            .await?;

        // Resolve the candidate exactly as a stored row would be resolved.
        let sql = format!(
            "WITH f AS (SELECT $1::uuid AS id, $2::uuid AS owner_user_id, $3::text AS subject_type, \
                               $4::uuid AS subject_id, $5::timestamptz AS created_at, \
                               $5::timestamptz AS updated_at) {RESOLVE}"
        );
        let resolved = sqlx::query_as::<_, ResolvedRow>(&sql)
            .bind(new.id.as_uuid())
            .bind(new.owner.as_uuid())
            .bind(new.subject_type.as_str())
            .bind(new.subject_id)
            .bind(new.now)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_sqlx)?;

        let Some(resolved) = resolved else {
            // Keep the rejection in the audit trail (and in the rate count), then
            // commit so it survives, and report one uniform not-found.
            audit(
                &mut tx,
                new.owner,
                new.subject_type,
                new.subject_id,
                "add",
                "rejected",
                new.now,
            )
            .await?;
            tx.commit().await.map_err(map_sqlx)?;
            return Err(DomainError::FavouriteSubjectNotFound);
        };

        let (id, created, created_at, updated_at): (Uuid, bool, DateTime<Utc>, DateTime<Utc>) =
            sqlx::query_as(
                "INSERT INTO favourites \
                 (id, owner_user_id, subject_type, subject_id, created_at, updated_at) \
                 VALUES ($1, $2, $3, $4, $5, $5) \
                 ON CONFLICT (owner_user_id, subject_type, subject_id) \
                 DO UPDATE SET updated_at = GREATEST(favourites.updated_at, EXCLUDED.updated_at) \
                 RETURNING id, (xmax = 0) AS created, created_at, updated_at",
            )
            .bind(new.id.as_uuid())
            .bind(new.owner.as_uuid())
            .bind(new.subject_type.as_str())
            .bind(new.subject_id)
            .bind(new.now)
            .fetch_one(&mut *tx)
            .await
            .map_err(map_sqlx)?;

        audit(
            &mut tx,
            new.owner,
            new.subject_type,
            new.subject_id,
            "add",
            "ok",
            new.now,
        )
        .await?;
        tx.commit().await.map_err(map_sqlx)?;

        let mut view = resolved.into_view()?;
        view.favourite_id = FavouriteId::from_uuid(id);
        view.created_at = created_at;
        view.updated_at = updated_at;
        Ok(AddOutcome { view, created })
    }

    async fn remove(&self, remove: &FavouriteRemoval) -> Result<(), DomainError> {
        let fingerprint = format!(
            "remove|{}|{}",
            remove.subject_type.as_str(),
            remove.subject_id
        );
        let mut tx = self
            .begin_mutation(
                remove.owner,
                remove.idempotency_key.as_uuid(),
                &fingerprint,
                remove.now,
            )
            .await?;

        sqlx::query(
            "DELETE FROM favourites \
             WHERE owner_user_id = $1 AND subject_type = $2 AND subject_id = $3",
        )
        .bind(remove.owner.as_uuid())
        .bind(remove.subject_type.as_str())
        .bind(remove.subject_id)
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx)?;

        audit(
            &mut tx,
            remove.owner,
            remove.subject_type,
            remove.subject_id,
            "remove",
            "ok",
            remove.now,
        )
        .await?;
        tx.commit().await.map_err(map_sqlx)
    }

    async fn list(
        &self,
        owner: UserId,
        filter: &FavouriteFilter,
        after: Option<&FavouriteCursor>,
        limit: i64,
    ) -> Result<Vec<FavouriteView>, DomainError> {
        let sql = format!(
            "WITH f AS (SELECT * FROM favourites \
                        WHERE owner_user_id = $1 \
                          AND ($2::text IS NULL OR subject_type = $2) \
                          AND ($3::timestamptz IS NULL OR (updated_at, id) < ($3, $4))), \
             r AS ({RESOLVE}) \
             SELECT * FROM r \
             WHERE ($5::text IS NULL \
                    OR ($5 = 'contacts' AND is_contact) \
                    OR ($5 = 'customers' AND is_customer) \
                    OR ($5 = 'kudibook' AND is_kudibook)) \
             ORDER BY updated_at DESC, id DESC \
             LIMIT $6"
        );
        let rows = sqlx::query_as::<_, ResolvedRow>(&sql)
            .bind(owner.as_uuid())
            .bind(filter.subject_type.map(SubjectType::as_str))
            .bind(after.map(|c| c.updated_at))
            .bind(after.map(|c| c.id.as_uuid()))
            .bind(filter.category.map(FavouriteCategory::as_str))
            .bind(limit)
            .fetch_all(&self.pool)
            .await
            .map_err(map_sqlx)?;
        rows.into_iter().map(ResolvedRow::into_view).collect()
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;
    use kudicall_common::{IdempotencyKey, StoreId};

    use super::*;
    use crate::postgres::privacy::fixture::user;

    fn t0() -> DateTime<Utc> {
        Utc.timestamp_opt(1_800_000_000, 0).unwrap()
    }

    fn at(secs: i64) -> DateTime<Utc> {
        t0() + Duration::seconds(secs)
    }

    fn new_fav(owner: UserId, ty: SubjectType, subject: Uuid, now: DateTime<Utc>) -> NewFavourite {
        NewFavourite {
            id: FavouriteId::generate(),
            owner,
            subject_type: ty,
            subject_id: subject,
            idempotency_key: IdempotencyKey::generate(),
            now,
        }
    }

    fn removal(
        owner: UserId,
        ty: SubjectType,
        subject: Uuid,
        now: DateTime<Utc>,
    ) -> FavouriteRemoval {
        FavouriteRemoval {
            owner,
            subject_type: ty,
            subject_id: subject,
            idempotency_key: IdempotencyKey::generate(),
            now,
        }
    }

    async fn store(pool: &PgPool, owner: UserId, status: &str) -> StoreId {
        let id = StoreId::generate();
        sqlx::query(
            "INSERT INTO stores (id, owner_user_id, name, store_type, status, created_at, updated_at) \
             VALUES ($1, $2, 'Ada Fabrics', 'product', $3, now(), now())",
        )
        .bind(id.as_uuid())
        .bind(owner.as_uuid())
        .bind(status)
        .execute(pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO store_team_members (store_id, user_id, role) VALUES ($1, $2, 'owner')",
        )
        .bind(id.as_uuid())
        .bind(owner.as_uuid())
        .execute(pool)
        .await
        .unwrap();
        id
    }

    async fn member(pool: &PgPool, store: StoreId, user: UserId, role: &str) {
        sqlx::query("INSERT INTO store_team_members (store_id, user_id, role) VALUES ($1, $2, $3)")
            .bind(store.as_uuid())
            .bind(user.as_uuid())
            .bind(role)
            .execute(pool)
            .await
            .unwrap();
    }

    /// A store conversation the buyer takes part in.
    async fn chat(pool: &PgPool, store: StoreId, buyer: UserId) {
        let id = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO conversations (id, kind, creator_id, store_id) VALUES ($1, 'direct', $2, $3)",
        )
        .bind(id)
        .bind(buyer.as_uuid())
        .bind(store.as_uuid())
        .execute(pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO conversation_participants (conversation_id, user_id) VALUES ($1, $2)",
        )
        .bind(id)
        .bind(buyer.as_uuid())
        .execute(pool)
        .await
        .unwrap();
    }

    /// An order by `buyer` at `store`. Favourites only read `orders`, so the
    /// fixture skips the ledger entries a real order would carry: triggers are
    /// suspended for this transaction only.
    async fn order(pool: &PgPool, store: StoreId, buyer: UserId) {
        let tx_id = Uuid::new_v4();
        let mut tx = pool.begin().await.unwrap();
        sqlx::query("SET LOCAL session_replication_role = replica")
            .execute(&mut *tx)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO ledger_transactions \
             (id, kind, status, currency, initiated_via, description, created_at, posted_at) \
             VALUES ($1, 'purchase'::ledger_tx_kind, 'posted'::ledger_tx_status, 'NGN', \
                     'api'::initiated_via, 'test fixture', now(), now())",
        )
        .bind(tx_id)
        .execute(&mut *tx)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO orders (id, buyer_user_id, store_id, status, fee_amount, \
                                 ledger_transaction_id, created_at, updated_at) \
             VALUES ($1, $2, $3, 'placed', 50.0000, $4, now(), now())",
        )
        .bind(Uuid::new_v4())
        .bind(buyer.as_uuid())
        .bind(store.as_uuid())
        .bind(tx_id)
        .execute(&mut *tx)
        .await
        .unwrap();
        tx.commit().await.unwrap();
    }

    async fn list_all(repo: &PgFavouriteRepository, owner: UserId) -> Vec<FavouriteView> {
        repo.list(owner, &FavouriteFilter::default(), None, 100)
            .await
            .unwrap()
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn the_database_enforces_one_favourite_per_subject(pool: PgPool) {
        let (owner, other) = (user(&pool, 1).await, user(&pool, 2).await);
        let insert = |id: Uuid| {
            sqlx::query(
                "INSERT INTO favourites (id, owner_user_id, subject_type, subject_id, created_at, updated_at) \
                 VALUES ($1, $2, 'user', $3, now(), now())",
            )
            .bind(id)
            .bind(owner.as_uuid())
            .bind(other.as_uuid())
            .execute(&pool)
        };
        insert(Uuid::new_v4()).await.unwrap();
        assert!(insert(Uuid::new_v4()).await.is_err());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn adding_twice_refreshes_the_row_and_moves_it_to_the_top(pool: PgPool) {
        let owner = user(&pool, 1).await;
        let (a, b) = (user(&pool, 2).await, user(&pool, 3).await);
        let repo = PgFavouriteRepository::new(pool);

        let first = repo
            .add(&new_fav(owner, SubjectType::User, a.as_uuid(), at(0)))
            .await
            .unwrap();
        assert!(first.created);
        repo.add(&new_fav(owner, SubjectType::User, b.as_uuid(), at(1)))
            .await
            .unwrap();
        let again = repo
            .add(&new_fav(owner, SubjectType::User, a.as_uuid(), at(2)))
            .await
            .unwrap();
        assert!(!again.created);
        assert_eq!(again.view.favourite_id, first.view.favourite_id);
        assert_eq!(again.view.created_at, first.view.created_at);

        let rows = list_all(&repo, owner).await;
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].subject_id, a.as_uuid());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_contact_who_is_also_a_customer_is_one_row_with_both_categories(pool: PgPool) {
        let (owner, buyer) = (user(&pool, 1).await, user(&pool, 2).await);
        let shop = store(&pool, owner, "active").await;
        chat(&pool, shop, buyer).await;
        let repo = PgFavouriteRepository::new(pool);

        let out = repo
            .add(&new_fav(owner, SubjectType::User, buyer.as_uuid(), at(0)))
            .await
            .unwrap();
        assert_eq!(
            out.view.categories,
            vec![FavouriteCategory::Contacts, FavouriteCategory::Customers]
        );
        assert_eq!(list_all(&repo, owner).await.len(), 1);
        for (cat, expected) in [
            (FavouriteCategory::Contacts, 1),
            (FavouriteCategory::Customers, 1),
            (FavouriteCategory::Kudibook, 0),
        ] {
            let filter = FavouriteFilter {
                category: Some(cat),
                subject_type: None,
            };
            assert_eq!(
                repo.list(owner, &filter, None, 10).await.unwrap().len(),
                expected
            );
        }
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn an_order_alone_makes_a_customer(pool: PgPool) {
        let (owner, buyer) = (user(&pool, 1).await, user(&pool, 2).await);
        let shop = store(&pool, owner, "active").await;
        order(&pool, shop, buyer).await;
        let repo = PgFavouriteRepository::new(pool);
        let out = repo
            .add(&new_fav(owner, SubjectType::User, buyer.as_uuid(), at(0)))
            .await
            .unwrap();
        assert!(out.view.categories.contains(&FavouriteCategory::Customers));
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn customers_are_scoped_to_stores_the_caller_owns_or_manages(pool: PgPool) {
        let (owner, rival, staff, manager) = (
            user(&pool, 1).await,
            user(&pool, 2).await,
            user(&pool, 3).await,
            user(&pool, 4).await,
        );
        let (cust_of_rival, cust_of_owner) = (user(&pool, 5).await, user(&pool, 6).await);
        let rival_shop = store(&pool, rival, "active").await;
        let own_shop = store(&pool, owner, "active").await;
        chat(&pool, rival_shop, cust_of_rival).await;
        chat(&pool, own_shop, cust_of_owner).await;
        member(&pool, own_shop, staff, "staff").await;
        member(&pool, own_shop, manager, "manager").await;
        let repo = PgFavouriteRepository::new(pool);

        let cats = |out: AddOutcome| out.view.categories;
        // another store's customer is just a contact
        let a = repo
            .add(&new_fav(
                owner,
                SubjectType::User,
                cust_of_rival.as_uuid(),
                at(0),
            ))
            .await
            .unwrap();
        assert_eq!(cats(a), vec![FavouriteCategory::Contacts]);
        // plain staff do not see the store's customers
        let b = repo
            .add(&new_fav(
                staff,
                SubjectType::User,
                cust_of_owner.as_uuid(),
                at(1),
            ))
            .await
            .unwrap();
        assert_eq!(cats(b), vec![FavouriteCategory::Contacts]);
        // a manager does
        let c = repo
            .add(&new_fav(
                manager,
                SubjectType::User,
                cust_of_owner.as_uuid(),
                at(2),
            ))
            .await
            .unwrap();
        assert!(cats(c).contains(&FavouriteCategory::Customers));
        // a customer never reaches another customer's identity as a customer
        let d = repo
            .add(&new_fav(
                cust_of_owner,
                SubjectType::User,
                cust_of_rival.as_uuid(),
                at(3),
            ))
            .await
            .unwrap();
        assert_eq!(cats(d), vec![FavouriteCategory::Contacts]);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_blocked_user_is_rejected_hidden_and_returns_when_unblocked(pool: PgPool) {
        let (owner, other, blocker) = (
            user(&pool, 1).await,
            user(&pool, 2).await,
            user(&pool, 3).await,
        );
        let repo = PgFavouriteRepository::new(pool.clone());
        repo.add(&new_fav(owner, SubjectType::User, other.as_uuid(), at(0)))
            .await
            .unwrap();

        sqlx::query(
            "INSERT INTO user_blocks (blocker_id, blocked_id, created_at) VALUES ($1, $2, now())",
        )
        .bind(other.as_uuid())
        .bind(owner.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
        // blocked by the subject: hidden, row kept
        assert!(list_all(&repo, owner).await.is_empty());
        let kept: i64 = sqlx::query_scalar("SELECT count(*) FROM favourites")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(kept, 1);
        let err = repo
            .add(&new_fav(owner, SubjectType::User, other.as_uuid(), at(1)))
            .await
            .unwrap_err();
        assert!(matches!(err, DomainError::FavouriteSubjectNotFound));

        sqlx::query("DELETE FROM user_blocks")
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(list_all(&repo, owner).await.len(), 1);

        // the owner's own block hides the subject too
        sqlx::query(
            "INSERT INTO user_blocks (blocker_id, blocked_id, created_at) VALUES ($1, $2, now())",
        )
        .bind(owner.as_uuid())
        .bind(other.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
        assert!(list_all(&repo, owner).await.is_empty());
        let _ = blocker;
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn an_inactive_user_is_not_favouritable_or_listed(pool: PgPool) {
        let (owner, other) = (user(&pool, 1).await, user(&pool, 2).await);
        let repo = PgFavouriteRepository::new(pool.clone());
        repo.add(&new_fav(owner, SubjectType::User, other.as_uuid(), at(0)))
            .await
            .unwrap();
        sqlx::query("UPDATE users SET status = 'suspended' WHERE id = $1")
            .bind(other.as_uuid())
            .execute(&pool)
            .await
            .unwrap();
        assert!(list_all(&repo, owner).await.is_empty());
        assert!(repo
            .add(&new_fav(owner, SubjectType::User, other.as_uuid(), at(1)))
            .await
            .is_err());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_suspended_store_is_hidden_but_its_favourite_survives(pool: PgPool) {
        let (owner, seller) = (user(&pool, 1).await, user(&pool, 2).await);
        let shop = store(&pool, seller, "active").await;
        let repo = PgFavouriteRepository::new(pool.clone());
        let out = repo
            .add(&new_fav(owner, SubjectType::Store, shop.as_uuid(), at(0)))
            .await
            .unwrap();
        assert_eq!(out.view.categories, vec![FavouriteCategory::Kudibook]);
        assert_eq!(out.view.name.as_deref(), Some("Ada Fabrics"));

        sqlx::query("UPDATE stores SET status = 'suspended' WHERE id = $1")
            .bind(shop.as_uuid())
            .execute(&pool)
            .await
            .unwrap();
        assert!(list_all(&repo, owner).await.is_empty());
        assert!(matches!(
            repo.add(&new_fav(owner, SubjectType::Store, shop.as_uuid(), at(1)))
                .await
                .unwrap_err(),
            DomainError::FavouriteSubjectNotFound
        ));

        sqlx::query("UPDATE stores SET status = 'active' WHERE id = $1")
            .bind(shop.as_uuid())
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(list_all(&repo, owner).await.len(), 1);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_missing_subject_is_not_found_and_the_rejection_is_audited(pool: PgPool) {
        let owner = user(&pool, 1).await;
        let repo = PgFavouriteRepository::new(pool.clone());
        let err = repo
            .add(&new_fav(owner, SubjectType::Store, Uuid::new_v4(), at(0)))
            .await
            .unwrap_err();
        assert!(matches!(err, DomainError::FavouriteSubjectNotFound));
        let result: String = sqlx::query_scalar("SELECT result FROM favourite_audit")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(result, "rejected");
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn paging_stays_stable_while_rows_are_added_and_removed(pool: PgPool) {
        let owner = user(&pool, 1).await;
        let mut subjects = Vec::new();
        for n in 0..5u32 {
            subjects.push(user(&pool, 10 + n).await);
        }
        let repo = PgFavouriteRepository::new(pool.clone());
        for (i, s) in subjects.iter().enumerate() {
            repo.add(&new_fav(
                owner,
                SubjectType::User,
                s.as_uuid(),
                at(i as i64),
            ))
            .await
            .unwrap();
        }
        // newest first: s4, s3, s2, s1, s0
        let page1 = repo
            .list(owner, &FavouriteFilter::default(), None, 2)
            .await
            .unwrap();
        let cursor = {
            let last = page1.last().unwrap();
            FavouriteCursor {
                updated_at: last.updated_at,
                id: last.favourite_id,
            }
        };
        // between pages: a brand-new favourite appears on top, an unseen one is removed
        let fresh = user(&pool, 99).await;
        repo.add(&new_fav(owner, SubjectType::User, fresh.as_uuid(), at(50)))
            .await
            .unwrap();
        repo.remove(&removal(
            owner,
            SubjectType::User,
            subjects[1].as_uuid(),
            at(51),
        ))
        .await
        .unwrap();

        let rest = repo
            .list(owner, &FavouriteFilter::default(), Some(&cursor), 10)
            .await
            .unwrap();
        let seen: Vec<_> = rest.iter().map(|v| v.subject_id).collect();
        // s2 and s0 remain, in order, with no repeat of page one and no skip
        assert_eq!(seen, vec![subjects[2].as_uuid(), subjects[0].as_uuid()]);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn remove_clears_every_category_and_is_safe_to_retry(pool: PgPool) {
        let (owner, buyer) = (user(&pool, 1).await, user(&pool, 2).await);
        let shop = store(&pool, owner, "active").await;
        chat(&pool, shop, buyer).await;
        let repo = PgFavouriteRepository::new(pool);
        repo.add(&new_fav(owner, SubjectType::User, buyer.as_uuid(), at(0)))
            .await
            .unwrap();

        let r = removal(owner, SubjectType::User, buyer.as_uuid(), at(1));
        repo.remove(&r).await.unwrap();
        assert!(list_all(&repo, owner).await.is_empty());
        // the client timed out and retries with the same key
        repo.remove(&r).await.unwrap();
        // an absent favourite succeeds too
        repo.remove(&removal(owner, SubjectType::Store, Uuid::new_v4(), at(2)))
            .await
            .unwrap();
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_reused_key_for_a_different_request_conflicts_and_changes_nothing(pool: PgPool) {
        let owner = user(&pool, 1).await;
        let (a, b) = (user(&pool, 2).await, user(&pool, 3).await);
        let repo = PgFavouriteRepository::new(pool);
        let mut first = new_fav(owner, SubjectType::User, a.as_uuid(), at(0));
        repo.add(&first).await.unwrap();
        // same key, same request: accepted again
        first.now = at(1);
        repo.add(&first).await.unwrap();
        // same key, different subject: refused
        let mut other = new_fav(owner, SubjectType::User, b.as_uuid(), at(2));
        other.idempotency_key = first.idempotency_key;
        assert!(matches!(
            repo.add(&other).await.unwrap_err(),
            DomainError::FavouriteIdempotencyKeyReused
        ));
        assert_eq!(list_all(&repo, owner).await.len(), 1);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn the_sixty_first_mutation_in_a_minute_is_rate_limited(pool: PgPool) {
        let owner = user(&pool, 1).await;
        let target = user(&pool, 2).await;
        let repo = PgFavouriteRepository::new(pool.clone());
        for i in 0..MUTATIONS_PER_MINUTE {
            repo.add(&new_fav(
                owner,
                SubjectType::User,
                target.as_uuid(),
                at(i / 10),
            ))
            .await
            .unwrap();
        }
        let err = repo
            .add(&new_fav(owner, SubjectType::User, target.as_uuid(), at(7)))
            .await
            .unwrap_err();
        assert!(matches!(err, DomainError::FavouriteRateLimited));
        let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM favourite_audit")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(rows, MUTATIONS_PER_MINUTE);
        // a minute later the window has moved on
        repo.add(&new_fav(
            owner,
            SubjectType::User,
            target.as_uuid(),
            at(200),
        ))
        .await
        .unwrap();
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn one_owner_cannot_see_or_remove_anothers_favourites(pool: PgPool) {
        let (alice, bob, target) = (
            user(&pool, 1).await,
            user(&pool, 2).await,
            user(&pool, 3).await,
        );
        let repo = PgFavouriteRepository::new(pool);
        repo.add(&new_fav(alice, SubjectType::User, target.as_uuid(), at(0)))
            .await
            .unwrap();
        assert!(list_all(&repo, bob).await.is_empty());
        repo.remove(&removal(bob, SubjectType::User, target.as_uuid(), at(1)))
            .await
            .unwrap();
        assert_eq!(list_all(&repo, alice).await.len(), 1);
    }
}
