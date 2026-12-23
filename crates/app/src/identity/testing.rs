//! In-memory fakes implementing every identity port, for use-case unit tests.
//! No I/O — the whole slice-A app layer is testable without a database.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use kudicall_common::{AdminId, OtpChallengeId, SessionId, UserId};
use kudicall_domain::error::DomainError;
use kudicall_domain::identity::{
    AccessToken, Admin, AdminOtpChallenge, AdminOtpChallengeRepository, AdminRepository,
    AdminSession, AdminTx, AdminUnitOfWork, Email, EmailOtpSender, IdentityTx, IdentityUnitOfWork,
    OtpChallenge, OtpChallengeRepository, OtpCode, OtpCodeHash, OtpHasher, OtpSender, PasswordHash,
    PasswordHasher, PhoneNumber, PinHasher, PinState, PinTx, PinUnitOfWork, PlaintextPassword,
    Profile, RefreshToken, RefreshTokenGenerator, RefreshTokenHash, RefreshTokenHasher,
    RefreshTokenRecord, Session, SessionRevocationReason, TokenIssuer, TransactionPin, User,
    UserRepository,
};
use std::sync::atomic::{AtomicU64, Ordering};

/// The shared in-memory database the fakes read and write.
#[derive(Default)]
pub struct Store {
    /// Stored OTP challenges.
    pub challenges: Vec<OtpChallenge>,
    /// Stored users.
    pub users: Vec<User>,
    /// `(phone, code)` pairs the sender delivered.
    pub sent: Vec<(String, String)>,
    /// Stored sessions.
    pub sessions: Vec<Session>,
    /// Stored refresh tokens.
    pub refresh_tokens: Vec<RefreshTokenRecord>,
    /// Stored admins.
    pub admins: Vec<Admin>,
    /// Stored admin OTP challenges.
    pub admin_challenges: Vec<AdminOtpChallenge>,
    /// Stored admin sessions.
    pub admin_sessions: Vec<AdminSession>,
    /// `(email, code)` pairs the email sender delivered.
    pub emails_sent: Vec<(String, String)>,
    /// Stored admin refresh tokens. Separate from `refresh_tokens` because in
    /// Postgres these are two tables (`refresh_tokens` / `admin_refresh_tokens`)
    /// — sharing one vector here would let an admin lookup by hash find a user's
    /// row and hide a real isolation bug.
    pub admin_refresh_tokens: Vec<RefreshTokenRecord>,
    /// Stored PIN state per user (absent = never set).
    pub pin_states: Vec<(UserId, PinState)>,
}

/// A handle to a shared [`Store`].
pub type SharedStore = Arc<Mutex<Store>>;

/// Deterministic hasher: the "hash" is the code bytes, so tests control matches.
pub struct FakeOtpHasher {
    /// The code `generate()` returns.
    pub next_code: OtpCode,
}

impl OtpHasher for FakeOtpHasher {
    fn generate(&self) -> OtpCode {
        self.next_code.clone()
    }
    fn hash(&self, code: &OtpCode) -> OtpCodeHash {
        OtpCodeHash::new(code.as_str().as_bytes().to_vec())
    }
    fn verify(&self, code: &OtpCode, hash: &OtpCodeHash) -> bool {
        code.as_str().as_bytes() == hash.as_bytes()
    }
}

/// Records what would have been sent.
pub struct FakeOtpSender {
    /// The shared store to record sends into.
    pub store: SharedStore,
    /// If true, `send` fails (to test the provider-unavailable path).
    pub fail: bool,
}

#[async_trait]
impl OtpSender for FakeOtpSender {
    async fn send(&self, phone: &PhoneNumber, code: &OtpCode) -> Result<(), DomainError> {
        if self.fail {
            return Err(DomainError::Storage("send failed".to_string()));
        }
        self.store
            .lock()
            .expect("store mutex")
            .sent
            .push((phone.as_str().to_string(), code.as_str().to_string()));
        Ok(())
    }
}

/// Deterministic password hasher: the "hash" is the PHC string `"hash:<pw>"`,
/// so `verify(candidate, hash)` matches iff `hash == "hash:<candidate>"`. Lets
/// tests control matches without running Argon2.
pub struct FakePasswordHasher;

impl PasswordHasher for FakePasswordHasher {
    fn hash(&self, password: &PlaintextPassword) -> PasswordHash {
        PasswordHash::new(format!("hash:{}", password.expose()))
    }
    fn verify(&self, candidate: &str, hash: &PasswordHash) -> bool {
        hash.as_str() == format!("hash:{candidate}")
    }
}

/// Non-transactional admin repo over the shared store.
pub struct InMemoryAdminRepo {
    /// The shared store.
    pub store: SharedStore,
}

#[async_trait]
impl AdminRepository for InMemoryAdminRepo {
    async fn find_by_email(&self, email: &Email) -> Result<Option<Admin>, DomainError> {
        let store = self.store.lock().expect("store mutex");
        Ok(store.admins.iter().find(|a| &a.email == email).cloned())
    }
    async fn save_auth_state(&self, admin: &Admin) -> Result<(), DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        if let Some(slot) = store.admins.iter_mut().find(|a| a.id == admin.id) {
            *slot = admin.clone();
        }
        Ok(())
    }
    async fn insert(&self, admin: &Admin) -> Result<(), DomainError> {
        self.store
            .lock()
            .expect("store mutex")
            .admins
            .push(admin.clone());
        Ok(())
    }
    async fn any_exists(&self) -> Result<bool, DomainError> {
        Ok(!self.store.lock().expect("store mutex").admins.is_empty())
    }
}

/// Records what would have been emailed; can be made to fail.
pub struct FakeEmailOtpSender {
    /// The shared store to record sends into.
    pub store: SharedStore,
    /// If true, `send` fails (to test the provider-unavailable path).
    pub fail: bool,
}

#[async_trait]
impl EmailOtpSender for FakeEmailOtpSender {
    async fn send(&self, email: &Email, code: &OtpCode) -> Result<(), DomainError> {
        if self.fail {
            return Err(DomainError::Storage("email send failed".to_string()));
        }
        self.store
            .lock()
            .expect("store mutex")
            .emails_sent
            .push((email.as_str().to_string(), code.as_str().to_string()));
        Ok(())
    }
}

/// Non-transactional admin OTP challenge repo over the shared store.
pub struct InMemoryAdminOtpChallengeRepo {
    /// The shared store.
    pub store: SharedStore,
}

#[async_trait]
impl AdminOtpChallengeRepository for InMemoryAdminOtpChallengeRepo {
    async fn insert(&self, challenge: &AdminOtpChallenge) -> Result<(), DomainError> {
        self.store
            .lock()
            .expect("store mutex")
            .admin_challenges
            .push(challenge.clone());
        Ok(())
    }
}

/// Admin unit-of-work over the shared store. `commit` is a no-op; writes go
/// straight to the store (adequate for use-case tests asserting committed state).
pub struct InMemoryAdminUnitOfWork {
    /// The shared store.
    pub store: SharedStore,
}

#[async_trait]
impl AdminUnitOfWork for InMemoryAdminUnitOfWork {
    async fn begin(&self) -> Result<Box<dyn AdminTx>, DomainError> {
        Ok(Box::new(InMemoryAdminTx {
            store: self.store.clone(),
        }))
    }
}

/// A fake admin transaction over the shared store.
pub struct InMemoryAdminTx {
    /// The shared store.
    pub store: SharedStore,
}

#[async_trait]
impl AdminTx for InMemoryAdminTx {
    async fn find_admin_by_email(&mut self, email: &Email) -> Result<Option<Admin>, DomainError> {
        let store = self.store.lock().expect("store mutex");
        Ok(store.admins.iter().find(|a| &a.email == email).cloned())
    }
    async fn find_latest_admin_challenge_for_update(
        &mut self,
        admin_id: AdminId,
    ) -> Result<Option<AdminOtpChallenge>, DomainError> {
        let store = self.store.lock().expect("store mutex");
        Ok(store
            .admin_challenges
            .iter()
            .filter(|c| c.admin_id == admin_id && c.consumed_at.is_none())
            .max_by_key(|c| c.created_at)
            .cloned())
    }
    async fn save_admin_challenge(
        &mut self,
        challenge: &AdminOtpChallenge,
    ) -> Result<(), DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        if let Some(slot) = store
            .admin_challenges
            .iter_mut()
            .find(|c| c.id == challenge.id)
        {
            *slot = challenge.clone();
        }
        Ok(())
    }
    async fn create_admin_session(&mut self, session: &AdminSession) -> Result<(), DomainError> {
        self.store
            .lock()
            .expect("store mutex")
            .admin_sessions
            .push(session.clone());
        Ok(())
    }
    async fn insert_admin_refresh_token(
        &mut self,
        token: &RefreshTokenRecord,
    ) -> Result<(), DomainError> {
        self.store
            .lock()
            .expect("store mutex")
            .admin_refresh_tokens
            .push(token.clone());
        Ok(())
    }
    async fn find_admin_by_id(&mut self, id: AdminId) -> Result<Option<Admin>, DomainError> {
        let store = self.store.lock().expect("store mutex");
        Ok(store.admins.iter().find(|a| a.id == id).cloned())
    }
    async fn find_admin_refresh_token_by_hash_for_update(
        &mut self,
        hash: &RefreshTokenHash,
    ) -> Result<Option<RefreshTokenRecord>, DomainError> {
        let store = self.store.lock().expect("store mutex");
        Ok(store
            .admin_refresh_tokens
            .iter()
            .find(|t| &t.token_hash == hash)
            .cloned())
    }
    async fn find_admin_session_for_update(
        &mut self,
        id: SessionId,
    ) -> Result<Option<AdminSession>, DomainError> {
        let store = self.store.lock().expect("store mutex");
        Ok(store.admin_sessions.iter().find(|s| s.id == id).cloned())
    }
    async fn consume_admin_refresh_token(
        &mut self,
        token: &RefreshTokenRecord,
    ) -> Result<(), DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        if let Some(slot) = store
            .admin_refresh_tokens
            .iter_mut()
            .find(|t| t.id == token.id)
        {
            *slot = token.clone();
        }
        Ok(())
    }
    async fn touch_admin_session(
        &mut self,
        id: SessionId,
        now: DateTime<Utc>,
    ) -> Result<(), DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        if let Some(s) = store.admin_sessions.iter_mut().find(|s| s.id == id) {
            s.touch(now);
        }
        Ok(())
    }
    async fn revoke_admin_session(
        &mut self,
        id: SessionId,
        reason: SessionRevocationReason,
        now: DateTime<Utc>,
    ) -> Result<(), DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        if let Some(s) = store.admin_sessions.iter_mut().find(|s| s.id == id) {
            // First revocation wins — mirrors the `WHERE revoked_at IS NULL`
            // guard in the Postgres adapter.
            if !s.is_revoked() {
                s.revoke(reason, now);
            }
        }
        Ok(())
    }
    async fn revoke_all_admin_sessions_for_admin(
        &mut self,
        admin_id: AdminId,
        reason: SessionRevocationReason,
        now: DateTime<Utc>,
    ) -> Result<(), DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        for s in store
            .admin_sessions
            .iter_mut()
            .filter(|s| s.admin_id == admin_id && !s.is_revoked())
        {
            s.revoke(reason, now);
        }
        Ok(())
    }
    async fn commit(self: Box<Self>) -> Result<(), DomainError> {
        Ok(())
    }
}

/// Issues a recognisable fake token.
pub struct FakeTokenIssuer {
    /// Token expiry to embed.
    pub expires_at: DateTime<Utc>,
}

impl TokenIssuer for FakeTokenIssuer {
    fn issue_access(&self, user: &User) -> Result<AccessToken, DomainError> {
        Ok(AccessToken::new(
            format!("token-for-{}", user.id),
            self.expires_at,
        ))
    }
    fn issue_admin_access(&self, admin: &Admin) -> Result<AccessToken, DomainError> {
        // The role is in the fake token so a test can assert the *current* role
        // was signed, not the one held at login.
        Ok(AccessToken::new(
            format!("admin-token-for-{}-{}", admin.id, admin.role.as_str()),
            self.expires_at,
        ))
    }
}

/// Deterministic refresh-token generator: yields `refresh-0`, `refresh-1`, …
/// so rotation tests can predict and distinguish successive tokens.
#[derive(Default)]
pub struct FakeRefreshTokenGenerator {
    counter: AtomicU64,
}

impl FakeRefreshTokenGenerator {
    /// A generator starting from `refresh-0`.
    pub fn new() -> Self {
        Self::default()
    }
}

impl RefreshTokenGenerator for FakeRefreshTokenGenerator {
    fn generate(&self) -> RefreshToken {
        let n = self.counter.fetch_add(1, Ordering::SeqCst);
        RefreshToken::new(format!("refresh-{n}"))
    }
}

/// Deterministic refresh-token hasher: the "hash" is the token's own bytes, so a
/// lookup by hash finds exactly the token that produced it.
pub struct FakeRefreshTokenHasher;

impl RefreshTokenHasher for FakeRefreshTokenHasher {
    fn hash(&self, token: &RefreshToken) -> RefreshTokenHash {
        RefreshTokenHash::new(token.expose().as_bytes().to_vec())
    }
}

/// Non-transactional challenge repo over the shared store.
pub struct InMemoryOtpChallengeRepo {
    /// The shared store.
    pub store: SharedStore,
}

#[async_trait]
impl OtpChallengeRepository for InMemoryOtpChallengeRepo {
    async fn insert(&self, challenge: &OtpChallenge) -> Result<(), DomainError> {
        self.store
            .lock()
            .expect("store mutex")
            .challenges
            .push(challenge.clone());
        Ok(())
    }
    async fn count_recent_for_phone(
        &self,
        phone: &PhoneNumber,
        since: DateTime<Utc>,
    ) -> Result<i64, DomainError> {
        let store = self.store.lock().expect("store mutex");
        let n = store
            .challenges
            .iter()
            .filter(|c| &c.phone == phone && c.created_at >= since)
            .count();
        Ok(n as i64)
    }
}

/// Unit-of-work over the shared store. The tx mutates the shared store directly
/// and `commit` is a no-op flag (drop-without-commit leaves the store as-is,
/// adequate for the use-case tests that assert on committed state).
pub struct InMemoryIdentityUnitOfWork {
    /// The shared store.
    pub store: SharedStore,
}

#[async_trait]
impl IdentityUnitOfWork for InMemoryIdentityUnitOfWork {
    async fn begin(&self) -> Result<Box<dyn IdentityTx>, DomainError> {
        Ok(Box::new(InMemoryIdentityTx {
            store: self.store.clone(),
        }))
    }
}

/// A fake transaction. Writes go straight to the shared store; `commit` is a
/// no-op. Rollback-on-drop is not modelled — the use-case tests only assert
/// state after a committed path, and the domain guards single-use.
pub struct InMemoryIdentityTx {
    /// The shared store.
    pub store: SharedStore,
}

#[async_trait]
impl IdentityTx for InMemoryIdentityTx {
    async fn find_challenge_for_update(
        &mut self,
        id: OtpChallengeId,
    ) -> Result<Option<OtpChallenge>, DomainError> {
        let store = self.store.lock().expect("store mutex");
        Ok(store.challenges.iter().find(|c| c.id == id).cloned())
    }
    async fn save_challenge(&mut self, challenge: &OtpChallenge) -> Result<(), DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        if let Some(slot) = store.challenges.iter_mut().find(|c| c.id == challenge.id) {
            *slot = challenge.clone();
        }
        Ok(())
    }
    async fn find_user_by_phone(
        &mut self,
        phone: &PhoneNumber,
    ) -> Result<Option<User>, DomainError> {
        let store = self.store.lock().expect("store mutex");
        Ok(store.users.iter().find(|u| &u.phone == phone).cloned())
    }
    async fn create_user(&mut self, user: &User) -> Result<(), DomainError> {
        self.store
            .lock()
            .expect("store mutex")
            .users
            .push(user.clone());
        Ok(())
    }
    async fn find_user_by_id(&mut self, id: UserId) -> Result<Option<User>, DomainError> {
        let store = self.store.lock().expect("store mutex");
        Ok(store.users.iter().find(|u| u.id == id).cloned())
    }
    async fn create_session(&mut self, session: &Session) -> Result<(), DomainError> {
        self.store
            .lock()
            .expect("store mutex")
            .sessions
            .push(session.clone());
        Ok(())
    }
    async fn insert_refresh_token(
        &mut self,
        token: &RefreshTokenRecord,
    ) -> Result<(), DomainError> {
        self.store
            .lock()
            .expect("store mutex")
            .refresh_tokens
            .push(token.clone());
        Ok(())
    }
    async fn find_refresh_token_by_hash_for_update(
        &mut self,
        hash: &RefreshTokenHash,
    ) -> Result<Option<RefreshTokenRecord>, DomainError> {
        let store = self.store.lock().expect("store mutex");
        Ok(store
            .refresh_tokens
            .iter()
            .find(|t| &t.token_hash == hash)
            .cloned())
    }
    async fn find_session_for_update(
        &mut self,
        id: SessionId,
    ) -> Result<Option<Session>, DomainError> {
        let store = self.store.lock().expect("store mutex");
        Ok(store.sessions.iter().find(|s| s.id == id).cloned())
    }
    async fn consume_refresh_token(
        &mut self,
        token: &RefreshTokenRecord,
    ) -> Result<(), DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        if let Some(slot) = store.refresh_tokens.iter_mut().find(|t| t.id == token.id) {
            *slot = token.clone();
        }
        Ok(())
    }
    async fn touch_session(
        &mut self,
        id: SessionId,
        now: DateTime<Utc>,
    ) -> Result<(), DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        if let Some(s) = store.sessions.iter_mut().find(|s| s.id == id) {
            s.touch(now);
        }
        Ok(())
    }
    async fn revoke_session(
        &mut self,
        id: SessionId,
        reason: SessionRevocationReason,
        now: DateTime<Utc>,
    ) -> Result<(), DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        if let Some(s) = store.sessions.iter_mut().find(|s| s.id == id) {
            // First revocation wins, mirroring the Pg `WHERE revoked_at IS NULL`.
            if !s.is_revoked() {
                s.revoke(reason, now);
            }
        }
        Ok(())
    }
    async fn revoke_all_sessions_for_user(
        &mut self,
        user_id: UserId,
        reason: SessionRevocationReason,
        now: DateTime<Utc>,
    ) -> Result<(), DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        for s in store.sessions.iter_mut() {
            if s.user_id == user_id && !s.is_revoked() {
                s.revoke(reason, now);
            }
        }
        Ok(())
    }
    async fn commit(self: Box<Self>) -> Result<(), DomainError> {
        Ok(())
    }
}

/// In-memory [`UserRepository`].
pub struct FakeUserRepository {
    /// The shared store.
    pub store: SharedStore,
}

#[async_trait]
impl UserRepository for FakeUserRepository {
    async fn find_by_id(&self, id: UserId) -> Result<Option<User>, DomainError> {
        let store = self.store.lock().expect("store mutex");
        Ok(store.users.iter().find(|u| u.id == id).cloned())
    }

    async fn save_profile(&self, id: UserId, profile: &Profile) -> Result<(), DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        let user = store
            .users
            .iter_mut()
            .find(|u| u.id == id)
            .ok_or_else(|| DomainError::Storage("user not found".to_string()))?;
        user.profile = profile.clone();
        Ok(())
    }
}

/// Records phone-hash registration calls; can be made to fail (to test that a
/// registrar failure does not fail `VerifyOtp`).
pub struct FakePhoneHashRegistrar {
    /// Every `user_id` `register` was called with, in order.
    pub calls: Arc<Mutex<Vec<UserId>>>,
    /// If true, `register` always fails.
    pub fail: bool,
}

#[async_trait]
impl kudicall_domain::contacts::PhoneHashRegistrar for FakePhoneHashRegistrar {
    async fn register(&self, user_id: UserId, _phone: &PhoneNumber) -> Result<(), DomainError> {
        if self.fail {
            return Err(DomainError::Storage("registrar failed".to_string()));
        }
        self.calls.lock().expect("calls mutex").push(user_id);
        Ok(())
    }
}

/// Deterministic PIN hasher: the "hash" is `"pin:<digits>"`.
pub struct FakePinHasher;

impl PinHasher for FakePinHasher {
    fn hash(&self, pin: &TransactionPin) -> PasswordHash {
        PasswordHash::new(format!("pin:{}", pin.expose()))
    }
    fn verify(&self, candidate: &TransactionPin, hash: &PasswordHash) -> bool {
        hash.as_str() == format!("pin:{}", candidate.expose())
    }
}

/// PIN unit-of-work over the shared store.
pub struct InMemoryPinUnitOfWork {
    /// The shared store.
    pub store: SharedStore,
}

#[async_trait]
impl PinUnitOfWork for InMemoryPinUnitOfWork {
    async fn begin(&self) -> Result<Box<dyn PinTx>, DomainError> {
        Ok(Box::new(InMemoryPinTx {
            store: self.store.clone(),
        }))
    }
}

/// A fake PIN transaction: writes go straight to the store, `commit` is a
/// no-op. Because rollback is not modelled, a test that expects state to
/// survive a failed attempt proves the use case reached `save`, and one that
/// expects no change proves it never called it.
pub struct InMemoryPinTx {
    /// The shared store.
    pub store: SharedStore,
}

#[async_trait]
impl PinTx for InMemoryPinTx {
    async fn load_for_update(&mut self, user: UserId) -> Result<Option<PinState>, DomainError> {
        let store = self.store.lock().expect("store mutex");
        if !store.users.iter().any(|u| u.id == user) {
            return Ok(None);
        }
        Ok(Some(
            store
                .pin_states
                .iter()
                .find(|(id, _)| *id == user)
                .map(|(_, s)| s.clone())
                .unwrap_or_default(),
        ))
    }
    async fn save(&mut self, user: UserId, state: &PinState) -> Result<(), DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        match store.pin_states.iter_mut().find(|(id, _)| *id == user) {
            Some(slot) => slot.1 = state.clone(),
            None => store.pin_states.push((user, state.clone())),
        }
        Ok(())
    }
    async fn find_challenge_for_update(
        &mut self,
        id: OtpChallengeId,
    ) -> Result<Option<OtpChallenge>, DomainError> {
        let store = self.store.lock().expect("store mutex");
        Ok(store.challenges.iter().find(|c| c.id == id).cloned())
    }
    async fn save_challenge(&mut self, challenge: &OtpChallenge) -> Result<(), DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        if let Some(slot) = store.challenges.iter_mut().find(|c| c.id == challenge.id) {
            *slot = challenge.clone();
        }
        Ok(())
    }
    async fn commit(self: Box<Self>) -> Result<(), DomainError> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fakes_are_object_safe_and_satisfy_the_ports() {
        // Compile-time proof the fakes implement the ports as trait objects.
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        let _repo: &dyn OtpChallengeRepository = &InMemoryOtpChallengeRepo {
            store: store.clone(),
        };
        let _uow: &dyn IdentityUnitOfWork = &InMemoryIdentityUnitOfWork { store };
    }

    #[test]
    fn admin_fakes_are_object_safe() {
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        let _h: &dyn PasswordHasher = &FakePasswordHasher;
        let _r: &dyn AdminRepository = &InMemoryAdminRepo {
            store: store.clone(),
        };
        let _e: &dyn EmailOtpSender = &FakeEmailOtpSender {
            store: store.clone(),
            fail: false,
        };
        let _c: &dyn AdminOtpChallengeRepository = &InMemoryAdminOtpChallengeRepo {
            store: store.clone(),
        };
        let _uow: &dyn AdminUnitOfWork = &InMemoryAdminUnitOfWork { store };
    }
}
