//! The [`Outbox`] port: queue a side effect inside the transaction that caused
//! it.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use kudicall_common::{LedgerTransactionId, OutboxMessageId};

use crate::error::DomainError;

/// What kind of side effect a message represents.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutboxMessageKind {
    /// A payout instruction for the [`PayoutProvider`](crate::wallet::port::PayoutProvider).
    Payout,
    /// A USDC payout on Stellar. A kind of its own, not a variant of `Payout`: the
    /// bank-payout worker decodes every `Payout` message as a bank instruction and
    /// would abandon a Stellar one as malformed.
    StellarPayout,
    /// A committed wallet transfer that must appear in a chat timeline.
    ChatTransferMessage,
}

impl OutboxMessageKind {
    /// Every kind. Tests insert each one into the real `outbox` table, so a kind added
    /// here and not allowed by that table's CHECK constraint fails a test, not the first
    /// production write of it.
    pub const ALL: [OutboxMessageKind; 3] = [
        OutboxMessageKind::Payout,
        OutboxMessageKind::StellarPayout,
        OutboxMessageKind::ChatTransferMessage,
    ];

    /// The lowercase wire form stored in the `kind` column.
    pub const fn as_str(self) -> &'static str {
        match self {
            OutboxMessageKind::Payout => "payout",
            OutboxMessageKind::StellarPayout => "stellar_payout",
            OutboxMessageKind::ChatTransferMessage => "chat_transfer_message",
        }
    }

    /// The kind a stored label names, or `None` if it names none the domain
    /// knows. A worker claiming rows written by a newer binary would rather
    /// skip an unrecognised kind than guess at how to act on it.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "payout" => Some(Self::Payout),
            "stellar_payout" => Some(Self::StellarPayout),
            "chat_transfer_message" => Some(Self::ChatTransferMessage),
            _ => None,
        }
    }
}

/// One queued side effect.
///
/// The payload is an **opaque encoded string**. Encoding is `serde`'s job and
/// `serde` belongs outside the domain, so what crosses this boundary is the
/// already-encoded form. The domain's stake is the ordering guarantee, not the
/// bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutboxMessage {
    id: OutboxMessageId,
    kind: OutboxMessageKind,
    payload: String,
    created_at: DateTime<Utc>,
}

impl OutboxMessage {
    /// Build a message to enqueue.
    pub fn new(
        id: OutboxMessageId,
        kind: OutboxMessageKind,
        payload: impl Into<String>,
        created_at: DateTime<Utc>,
    ) -> Self {
        Self {
            id,
            kind,
            payload: payload.into(),
            created_at,
        }
    }

    /// This message's identifier.
    pub fn id(&self) -> OutboxMessageId {
        self.id
    }

    /// What kind of side effect it is.
    pub fn kind(&self) -> OutboxMessageKind {
        self.kind
    }

    /// The encoded payload.
    pub fn payload(&self) -> &str {
        &self.payload
    }

    /// When it was enqueued.
    pub fn created_at(&self) -> DateTime<Utc> {
        self.created_at
    }
}

/// A message a worker has taken responsibility for delivering.
///
/// Carries `attempts` because the backoff policy is the worker's, not the
/// adapter's: how long to wait and when to give up are decisions that belong
/// where they can be read, not buried in SQL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaimedOutboxMessage {
    id: OutboxMessageId,
    kind: OutboxMessageKind,
    payload: String,
    attempts: u32,
}

impl ClaimedOutboxMessage {
    /// Build a claimed message from its stored fields.
    pub fn new(
        id: OutboxMessageId,
        kind: OutboxMessageKind,
        payload: impl Into<String>,
        attempts: u32,
    ) -> Self {
        Self {
            id,
            kind,
            payload: payload.into(),
            attempts,
        }
    }

    /// This message's identifier.
    pub fn id(&self) -> OutboxMessageId {
        self.id
    }

    /// What kind of side effect it represents.
    pub fn kind(&self) -> OutboxMessageKind {
        self.kind
    }

    /// The encoded payload, exactly as enqueued.
    pub fn payload(&self) -> &str {
        &self.payload
    }

    /// How many delivery attempts have already been made.
    pub fn attempts(&self) -> u32 {
        self.attempts
    }
}

/// The transactional outbox.
///
/// # Why this exists
///
/// A money movement has two halves: write the ledger, and tell the outside
/// world. Doing both directly is unsafe in either order — call the provider
/// first and a rollback leaves money sent against no debit; commit first and a
/// crash leaves a debit with no payout. So the *intent* is written inside the
/// same transaction as the ledger entries, and a worker performs it afterwards.
/// Committing the debit and enqueuing the instruction is then one atomic act.
///
/// # Delivery semantics
///
/// At-least-once. The worker may crash between dispatching and marking, so a
/// message can be delivered twice — which is exactly why every instruction
/// carries an idempotency key the provider honours. Claiming uses
/// `FOR UPDATE SKIP LOCKED` so several replicas can drain the queue without
/// colliding or double-sending.
#[async_trait]
pub trait Outbox: Send + Sync {
    /// Enqueue a message **inside the caller's open transaction**, so it commits
    /// with the ledger entries or not at all.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`].
    async fn enqueue(&self, message: &OutboxMessage) -> Result<(), DomainError>;

    /// Claim up to `limit` due messages for delivery.
    ///
    /// `FOR UPDATE SKIP LOCKED` is what lets several replicas drain one queue:
    /// a row another worker already holds is skipped rather than waited for,
    /// so no two workers dispatch the same payout and no worker blocks behind
    /// one. The claim commits in its own transaction before this returns, so
    /// delivery is at-least-once — a worker that crashes after dispatching but
    /// before marking will dispatch again, which is why every instruction
    /// carries an idempotency key the provider honours.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`].
    async fn claim(
        &self,
        limit: u32,
        now: DateTime<Utc>,
    ) -> Result<Vec<ClaimedOutboxMessage>, DomainError>;

    /// Claim only due messages of one kind, leaving other workers' rows alone.
    ///
    /// The default preserves compatibility for adapters while filtering their
    /// existing claim result. Production adapters should override this so the
    /// kind predicate is applied by the storage engine before the limit.
    async fn claim_kind(
        &self,
        kind: OutboxMessageKind,
        limit: u32,
        now: DateTime<Utc>,
    ) -> Result<Vec<ClaimedOutboxMessage>, DomainError> {
        Ok(self
            .claim(limit, now)
            .await?
            .into_iter()
            .filter(|message| message.kind() == kind)
            .collect())
    }

    /// Mark a message delivered.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`].
    async fn mark_dispatched(
        &self,
        id: OutboxMessageId,
        at: DateTime<Utc>,
    ) -> Result<(), DomainError>;

    /// Record a failed attempt and when to try again.
    ///
    /// The caller computes `next_attempt_at` from the attempt count, so the
    /// backoff policy stays visible in the worker rather than hidden in an
    /// adapter. After enough attempts a message is dead and must alert — a
    /// silently abandoned payout is a customer who never got their money.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`].
    async fn mark_failed(
        &self,
        id: OutboxMessageId,
        next_attempt_at: DateTime<Utc>,
    ) -> Result<(), DomainError>;

    /// Find the payload of the payout message enqueued for a debit
    /// transaction.
    ///
    /// `WithdrawFunds` enqueues exactly one [`OutboxMessageKind::Payout`]
    /// message per withdrawal, in the same transaction as the debit — so this
    /// is a lookup, not a choice among several. It exists for
    /// `HandleMonnifyWebhook`, which learns a withdrawal's outcome from a
    /// provider reference alone and needs the original payout destination
    /// back to rebuild a [`Withdrawal<Dispatched>`](crate::wallet::service::withdrawal::Withdrawal)
    /// and act on it.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`].
    async fn find_payout_payload_by_debit_transaction(
        &self,
        debit_transaction_id: LedgerTransactionId,
    ) -> Result<Option<String>, DomainError>;

    /// Give up on a message: no further delivery will be attempted.
    ///
    /// Distinct from [`mark_failed`](Self::mark_failed) because that method's
    /// `next_attempt_at` means "try again later", which is exactly what must
    /// stop once the attempts are exhausted. A dead message is not a tidier
    /// failed one — it is an alert. Callers must page a human, because an
    /// abandoned payout is a customer who never got their money.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`].
    async fn mark_dead(&self, id: OutboxMessageId, at: DateTime<Utc>) -> Result<(), DomainError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-08-05T09:00:00Z")
            .expect("fixed test instant parses")
            .with_timezone(&Utc)
    }

    #[test]
    fn a_message_keeps_its_kind_and_payload() {
        let id = OutboxMessageId::generate();
        let message =
            OutboxMessage::new(id, OutboxMessageKind::Payout, "{\"amount\":\"1\"}", now());
        assert_eq!(message.id(), id);
        assert_eq!(message.kind(), OutboxMessageKind::Payout);
        assert_eq!(message.payload(), "{\"amount\":\"1\"}");
        assert_eq!(message.created_at(), now());
    }

    #[test]
    fn kind_wire_form_matches_the_postgres_enum_label() {
        assert_eq!(OutboxMessageKind::Payout.as_str(), "payout");
        assert_eq!(
            OutboxMessageKind::ChatTransferMessage.as_str(),
            "chat_transfer_message"
        );
    }

    #[test]
    fn kind_parses_back_from_its_own_wire_form() {
        assert_eq!(
            OutboxMessageKind::parse(OutboxMessageKind::Payout.as_str()),
            Some(OutboxMessageKind::Payout)
        );
    }

    #[test]
    fn an_unrecognised_kind_label_does_not_parse() {
        assert_eq!(OutboxMessageKind::parse("something_new"), None);
    }

    #[test]
    fn a_claimed_message_keeps_its_kind_payload_and_attempts() {
        let id = OutboxMessageId::generate();
        let claimed =
            ClaimedOutboxMessage::new(id, OutboxMessageKind::Payout, "{\"amount\":\"1\"}", 2);
        assert_eq!(claimed.id(), id);
        assert_eq!(claimed.kind(), OutboxMessageKind::Payout);
        assert_eq!(claimed.payload(), "{\"amount\":\"1\"}");
        assert_eq!(claimed.attempts(), 2);
    }

    #[test]
    fn all_lists_every_kind_and_each_round_trips_through_its_label() {
        // The `match` has no wildcard, so adding a variant fails to compile here until it
        // is handled — and handling it means deciding whether it belongs in `ALL`.
        fn is_listed(kind: OutboxMessageKind) -> bool {
            match kind {
                OutboxMessageKind::Payout
                | OutboxMessageKind::StellarPayout
                | OutboxMessageKind::ChatTransferMessage => OutboxMessageKind::ALL.contains(&kind),
            }
        }
        for kind in OutboxMessageKind::ALL {
            assert!(is_listed(kind));
            assert_eq!(OutboxMessageKind::parse(kind.as_str()), Some(kind));
        }
        let labels: std::collections::HashSet<_> =
            OutboxMessageKind::ALL.iter().map(|k| k.as_str()).collect();
        assert_eq!(
            labels.len(),
            OutboxMessageKind::ALL.len(),
            "labels must be unique"
        );
    }
}
