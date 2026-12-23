//! Test doubles shared by the Stellar adapters' tests.

use std::collections::HashMap;
use std::sync::Mutex;

use async_trait::async_trait;
use kudicall_common::IdempotencyKey;
use kudicall_domain::error::DomainError;
use kudicall_domain::wallet::port::{
    EnvelopeClaim, PayoutEnvelopeStatus, StellarPayoutEnvelopeStore, StoredPayoutEnvelope,
};

/// In-memory [`StellarPayoutEnvelopeStore`] that keeps the real store's rules: one
/// envelope per key, and a final status never changes to a different one.
#[derive(Default)]
pub(super) struct InMemoryEnvelopeStore {
    pub rows: Mutex<HashMap<IdempotencyKey, StoredPayoutEnvelope>>,
}

#[async_trait]
impl StellarPayoutEnvelopeStore for InMemoryEnvelopeStore {
    async fn find(&self, key: IdempotencyKey) -> Result<Option<StoredPayoutEnvelope>, DomainError> {
        Ok(self.rows.lock().unwrap().get(&key).cloned())
    }

    async fn insert(&self, envelope: &StoredPayoutEnvelope) -> Result<EnvelopeClaim, DomainError> {
        let mut rows = self.rows.lock().unwrap();
        if rows.contains_key(&envelope.idempotency_key) {
            return Ok(EnvelopeClaim::AlreadyExists);
        }
        rows.insert(envelope.idempotency_key, envelope.clone());
        Ok(EnvelopeClaim::Inserted)
    }

    async fn update(
        &self,
        key: IdempotencyKey,
        status: PayoutEnvelopeStatus,
        failure: Option<&str>,
    ) -> Result<(), DomainError> {
        let mut rows = self.rows.lock().unwrap();
        let row = rows
            .get_mut(&key)
            .ok_or(DomainError::InvalidStatusTransition)?;
        if !row.status.is_unresolved() && row.status != status {
            return Err(DomainError::InvalidStatusTransition);
        }
        row.status = status;
        row.failure = failure.map(str::to_string);
        Ok(())
    }

    async fn highest_unresolved_sequence(&self) -> Result<Option<i64>, DomainError> {
        Ok(self
            .rows
            .lock()
            .unwrap()
            .values()
            .filter(|row| row.status.is_unresolved())
            .map(|row| row.sequence)
            .max())
    }
}
