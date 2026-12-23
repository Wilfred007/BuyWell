//! `HorizonPayoutSender`: sends USDC from the platform account over Stellar.
//!
//! # The problem this is shaped around
//!
//! A Stellar payment is identified by the hash of a transaction that includes a
//! sequence number and a time window. If a send times out, the transaction may or may
//! not have reached the network, and **a second attempt that builds a fresh
//! transaction is a second payment**. Everything below exists so that cannot happen:
//!
//! 1. The first attempt builds and signs the transaction **once** and stores it
//!    ([`StellarPayoutEnvelopeStore`]) *before* any network call.
//! 2. Every later attempt finds that stored transaction and works with **it** —
//!    looking it up, or submitting the identical bytes. Never a rebuild.
//! 3. The transaction carries a time window. After it closes the transaction can
//!    never apply, which is the only thing that turns "I don't know" into "it did not
//!    happen".
//!
//! # When "not found" means "never happened"
//!
//! Not as soon as the window closes, and not when the lookup says 404. Horizon
//! ingests a few seconds behind the network, so a 404 can be a transaction that applied
//! and has not been ingested yet. The sender concludes failure only when **Horizon's
//! own history has advanced past the window** (a ledger it has ingested closed after
//! `max_time`) and the transaction is still absent: by then it cannot appear. Until
//! then the answer is [`Pending`](StellarPayoutResult::Pending) — never a rejection.

use std::sync::Arc;

use async_trait::async_trait;
use chrono::Duration;
use kudicall_common::Clock;
use kudicall_domain::error::DomainError;
use kudicall_domain::wallet::port::{
    EnvelopeClaim, PayoutEnvelopeStatus, StellarPayoutEnvelopeStore, StellarPayoutRejection,
    StellarPayoutResult, StellarPayoutSender, StoredPayoutEnvelope,
};
use kudicall_domain::wallet::service::stellar_deposit::USDC_CODE;
use kudicall_domain::wallet::service::withdrawal::StellarPayoutInstruction;
use kudicall_domain::wallet::value_object::StellarAddress;
use rust_decimal::Decimal;
use stellar_xdr::{
    Limits, OperationResult, OperationResultTr, PaymentResult, ReadXdr, TransactionResult,
    TransactionResultResult,
};

use super::horizon_client::{AccountInfo, HorizonClient, Submission, TransactionRecord};
use super::signer::TransactionSigner;
use super::transaction::{build_and_sign, PaymentSpec};

/// What the sender needs to know about the network and the platform account.
#[derive(Debug, Clone)]
pub struct StellarPayoutConfig {
    /// The platform account payouts are sent from.
    pub platform_account: StellarAddress,
    /// The issuer whose `USDC` is sent.
    pub usdc_issuer: StellarAddress,
    /// The network passphrase: `Public Global Stellar Network ; September 2015` for
    /// mainnet, `Test SDF Network ; September 2015` for testnet. A transaction signed
    /// for one is invalid on the other.
    pub network_passphrase: String,
    /// The fee to pay for the transaction, in stroops (10⁻⁷ XLM). 100 is the network
    /// minimum for one operation; a higher figure rides out congestion.
    pub fee_stroops: u32,
    /// How long a transaction stays valid from the moment it is built.
    ///
    /// This is the length of the uncertainty window: after it closes the transaction
    /// can never apply. **The outbox backoff must outlast it** (this plus the time for
    /// Horizon to ingest past it), or a payout is given up on while still possibly
    /// live and goes dead for a person to resolve. A couple of minutes is ample; the
    /// network confirms in seconds.
    pub validity: Duration,
}

/// Horizon implementation of [`StellarPayoutSender`].
pub struct HorizonPayoutSender {
    horizon: Arc<HorizonClient>,
    store: Arc<dyn StellarPayoutEnvelopeStore>,
    signer: Arc<dyn TransactionSigner>,
    clock: Arc<dyn Clock>,
    config: StellarPayoutConfig,
    source: [u8; 32],
    issuer: [u8; 32],
}

impl HorizonPayoutSender {
    /// Build the sender.
    ///
    /// # Errors
    ///
    /// [`DomainError::InvalidStellarAddress`] if the issuer does not decode, or if the
    /// signer's key is not the platform account — checked here so a mismatch fails at
    /// startup and not on the first payout.
    pub fn new(
        horizon: Arc<HorizonClient>,
        store: Arc<dyn StellarPayoutEnvelopeStore>,
        signer: Arc<dyn TransactionSigner>,
        clock: Arc<dyn Clock>,
        config: StellarPayoutConfig,
    ) -> Result<Self, DomainError> {
        let decode = |address: &StellarAddress| {
            stellar_strkey::ed25519::PublicKey::from_string(address.as_str())
                .map(|key| key.0)
                .map_err(|_| DomainError::InvalidStellarAddress)
        };
        let source = decode(&config.platform_account)?;
        let issuer = decode(&config.usdc_issuer)?;
        if signer.public_key() != source {
            return Err(DomainError::InvalidStellarAddress);
        }
        Ok(Self {
            horizon,
            store,
            signer,
            clock,
            config,
            source,
            issuer,
        })
    }

    /// Find the stored transaction for this payout, or build, store and return one.
    async fn envelope_for(
        &self,
        instruction: &StellarPayoutInstruction,
    ) -> Result<Prepared, DomainError> {
        let key = instruction.idempotency_key();
        if let Some(existing) = self.store.find(key).await? {
            return Ok(Prepared::Ready(existing));
        }

        // Nothing has been signed yet, so refusing here is not a claim about the
        // network: no transaction exists that could be on it.
        let destination = instruction.destination().address();
        let Some(destination_account) = self.horizon.account(destination).await? else {
            return Ok(Prepared::Refused(
                StellarPayoutRejection::DestinationCannotReceive,
            ));
        };
        if !self.can_receive(&destination_account, instruction.amount().amount()) {
            return Ok(Prepared::Refused(
                StellarPayoutRejection::DestinationCannotReceive,
            ));
        }

        let platform = self
            .horizon
            .account(&self.config.platform_account)
            .await?
            .ok_or_else(|| {
                DomainError::Storage("the platform stellar account does not exist".to_string())
            })?;

        // The network's current number, or the highest we have already handed to a
        // payout still in flight, whichever is higher — so two payouts waiting on the
        // ledger take consecutive numbers instead of fighting over one.
        let in_flight = self.store.highest_unresolved_sequence().await?;
        let sequence = platform.sequence.max(in_flight.unwrap_or(0)) + 1;

        let max_time = self.clock.now() + self.config.validity;
        let destination_key = stellar_strkey::ed25519::PublicKey::from_string(destination.as_str())
            .map_err(|_| DomainError::InvalidStellarAddress)?
            .0;

        let signed = build_and_sign(
            &PaymentSpec {
                sequence,
                fee_stroops: self.config.fee_stroops,
                max_time: u64::try_from(max_time.timestamp())
                    .map_err(|_| DomainError::InvalidStellarPayment)?,
                memo: instruction.destination().memo(),
                destination: destination_key,
                asset_code: USDC_CODE,
                asset_issuer: self.issuer,
                amount: instruction.amount(),
                network_passphrase: &self.config.network_passphrase,
            },
            self.signer.as_ref(),
        )?;
        debug_assert_eq!(self.signer.public_key(), self.source);

        let stored = StoredPayoutEnvelope {
            idempotency_key: key,
            tx_hash: signed.hash,
            envelope_xdr: signed.envelope_xdr,
            sequence,
            max_time,
            status: PayoutEnvelopeStatus::Built,
            failure: None,
        };

        // Durable before this returns, and before anything is submitted.
        match self.store.insert(&stored).await? {
            EnvelopeClaim::Inserted => Ok(Prepared::Ready(stored)),
            // Another call built one first. Theirs is the payment; ours is discarded
            // unsent, which is safe because it was never submitted.
            EnvelopeClaim::AlreadyExists => self
                .store
                .find(key)
                .await?
                .map(Prepared::Ready)
                .ok_or_else(|| {
                    DomainError::Storage("a stellar payout envelope vanished after insert".into())
                }),
        }
    }

    /// Whether `account` can be paid `amount` USDC: it holds an authorised trustline
    /// to our issuer with room under its limit.
    fn can_receive(&self, account: &AccountInfo, amount: Decimal) -> bool {
        account.balances.iter().any(|line| {
            line.asset_code.as_deref() == Some(USDC_CODE)
                && line.asset_issuer.as_deref() == Some(self.config.usdc_issuer.as_str())
                && line.is_authorized != Some(false)
                && room_for(line.limit.as_deref(), &line.balance, amount)
        })
    }

    /// Work out where a stored, unresolved transaction stands.
    async fn resolve(
        &self,
        envelope: StoredPayoutEnvelope,
    ) -> Result<StellarPayoutResult, DomainError> {
        match envelope.status {
            PayoutEnvelopeStatus::Settled => {
                return Ok(StellarPayoutResult::Settled {
                    tx_hash: envelope.tx_hash,
                })
            }
            PayoutEnvelopeStatus::Failed => {
                return Ok(StellarPayoutResult::Rejected(rejection_from_token(
                    envelope.failure.as_deref().unwrap_or_default(),
                )))
            }
            PayoutEnvelopeStatus::Built | PayoutEnvelopeStatus::Submitted => {}
        }

        let key = envelope.idempotency_key;
        let window_over = self.clock.now() > envelope.max_time;

        // Read **before** the lookup: history only moves forward, so a lookup made
        // after this has seen at least what this reported. Read after, the lookup could
        // predate it and a transaction ingested in between would be missed.
        let history_closed_at = if window_over {
            self.horizon.history_closed_at().await?
        } else {
            None
        };

        if let Some(record) = self.horizon.transaction(&envelope.tx_hash).await? {
            return self.conclude(&envelope, record).await;
        }

        if window_over {
            return if history_closed_at.is_some_and(|closed| closed > envelope.max_time) {
                // Horizon has ingested a ledger that closed after the last moment this
                // transaction could apply, and it is not in any of them.
                self.store
                    .update(key, PayoutEnvelopeStatus::Failed, Some(EXPIRED))
                    .await?;
                Ok(StellarPayoutResult::Rejected(rejection_from_token(EXPIRED)))
            } else {
                // Window closed by our clock, but Horizon has not ingested far enough
                // to say. It might apply in a ledger Horizon has yet to show us.
                Ok(StellarPayoutResult::Pending {
                    tx_hash: Some(envelope.tx_hash),
                })
            };
        }

        // Still inside its window and not on the ledger: submit it. The same bytes as
        // before, so a transaction that had in fact applied is simply reported again.
        self.store
            .update(key, PayoutEnvelopeStatus::Submitted, None)
            .await?;
        match self.horizon.submit(&envelope.envelope_xdr).await? {
            Submission::Applied => {
                self.store
                    .update(key, PayoutEnvelopeStatus::Settled, None)
                    .await?;
                Ok(StellarPayoutResult::Settled {
                    tx_hash: envelope.tx_hash,
                })
            }
            Submission::NotConfirmed(reason) => {
                // Says nothing about whether it applied; the next look settles it.
                tracing::warn!(%reason, hash = %envelope.tx_hash, "stellar submission not confirmed");
                Ok(StellarPayoutResult::Pending {
                    tx_hash: Some(envelope.tx_hash),
                })
            }
        }
    }

    /// The ledger has a record of the transaction: that is the answer.
    async fn conclude(
        &self,
        envelope: &StoredPayoutEnvelope,
        record: TransactionRecord,
    ) -> Result<StellarPayoutResult, DomainError> {
        let key = envelope.idempotency_key;
        if record.successful {
            self.store
                .update(key, PayoutEnvelopeStatus::Settled, None)
                .await?;
            return Ok(StellarPayoutResult::Settled {
                tx_hash: envelope.tx_hash.clone(),
            });
        }

        // On the ledger and failed: it consumed its sequence number and can never
        // succeed later, so this is as final as a settlement.
        let token = record
            .result_xdr
            .as_deref()
            .map(classify_failure)
            .unwrap_or_else(|| "failed: result not provided".to_string());
        self.store
            .update(key, PayoutEnvelopeStatus::Failed, Some(&token))
            .await?;
        Ok(StellarPayoutResult::Rejected(rejection_from_token(&token)))
    }
}

/// A payout is either ready to resolve or refused before anything was signed.
enum Prepared {
    Ready(StoredPayoutEnvelope),
    Refused(StellarPayoutRejection),
}

#[async_trait]
impl StellarPayoutSender for HorizonPayoutSender {
    async fn send(
        &self,
        instruction: &StellarPayoutInstruction,
    ) -> Result<StellarPayoutResult, DomainError> {
        match self.envelope_for(instruction).await? {
            Prepared::Ready(envelope) => self.resolve(envelope).await,
            Prepared::Refused(rejection) => Ok(StellarPayoutResult::Rejected(rejection)),
        }
    }
}

// ── failure tokens ────────────────────────────────────────────────────────
//
// What is stored in `stellar_payouts.failure`, so a settled-as-failed payout reports
// the same rejection on every later call without re-reading the network.

const CANNOT_RECEIVE: &str = "destination_cannot_receive";
const UNDERFUNDED: &str = "platform_underfunded";
const EXPIRED: &str = "expired_unapplied";

fn rejection_from_token(token: &str) -> StellarPayoutRejection {
    match token {
        CANNOT_RECEIVE => StellarPayoutRejection::DestinationCannotReceive,
        UNDERFUNDED => StellarPayoutRejection::PlatformUnderfunded,
        EXPIRED => StellarPayoutRejection::Failed(
            "the transaction expired before it could apply".to_string(),
        ),
        other => StellarPayoutRejection::Failed(other.to_string()),
    }
}

/// Turn a failed transaction's result into a stored token.
///
/// A payment fails for one of two kinds of reason: the destination cannot take it
/// (no account, no trustline, not authorised, line full) or we cannot send it (not
/// enough USDC, or not enough XLM for the fee). The first is the user's to fix; the
/// second is ours, and pages. Anything else is kept verbatim for the log.
fn classify_failure(result_xdr: &str) -> String {
    let Ok(result) = TransactionResult::from_xdr_base64(result_xdr, Limits::none()) else {
        return "failed: result could not be decoded".to_string();
    };
    match result.result {
        TransactionResultResult::TxFailed(operations) => match operations.first() {
            Some(OperationResult::OpInner(OperationResultTr::Payment(payment))) => match payment {
                PaymentResult::NoDestination
                | PaymentResult::NoTrust
                | PaymentResult::NotAuthorized
                | PaymentResult::LineFull => CANNOT_RECEIVE.to_string(),
                PaymentResult::Underfunded
                | PaymentResult::SrcNoTrust
                | PaymentResult::SrcNotAuthorized => UNDERFUNDED.to_string(),
                other => format!("failed: payment {other:?}"),
            },
            other => format!("failed: operation {other:?}"),
        },
        TransactionResultResult::TxInsufficientBalance => UNDERFUNDED.to_string(),
        other => format!("failed: {other:?}"),
    }
}

/// Whether a trustline with `balance` and `limit` has room for `amount` more.
/// An unreadable figure is "no": better to refuse a payment we could have made than to
/// send one that fails.
fn room_for(limit: Option<&str>, balance: &str, amount: Decimal) -> bool {
    let (Some(limit), Ok(balance)) = (limit, balance.parse::<Decimal>()) else {
        return false;
    };
    limit
        .parse::<Decimal>()
        .is_ok_and(|limit| limit - balance >= amount)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stellar::horizon_client::HorizonConfig;
    use crate::stellar::signer::SecretKeySigner;
    use crate::stellar::test_support::InMemoryEnvelopeStore as FakeStore;
    use chrono::{DateTime, Utc};
    use ed25519_dalek::SigningKey;
    use kudicall_common::{
        Currency, IdempotencyKey, LedgerTransactionId, Money, SecretString, TestClock,
    };
    use kudicall_domain::wallet::value_object::{StellarMemo, StellarPayoutDestination};
    use rust_decimal::dec;
    use serde_json::json;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use stellar_xdr::{TransactionResultExt, VecM, WriteXdr};
    use wiremock::matchers::{method, path, path_regex};
    use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

    const TESTNET: &str = "Test SDF Network ; September 2015";
    const ISSUER: &str = "GA5ZSEJYB37JRC5AVCIA5MOP4RHTM335X2KGX3IHOJAPP5RE34K4KZVN";
    const RECIPIENT: &str = "GBRPYHIL2CI3FNQ4BXLFMNDLFJUNPU2HY3ZMFSHONUCEOASW7QC7OX2H";

    fn t0() -> DateTime<Utc> {
        DateTime::from_timestamp(1_786_000_000, 0).unwrap()
    }

    /// The platform's key, derived from a fixed throwaway seed.
    fn keypair() -> (SecretKeySigner, StellarAddress) {
        let seed = stellar_strkey::ed25519::PrivateKey([42; 32]);
        let public = SigningKey::from_bytes(&seed.0).verifying_key().to_bytes();
        let address =
            StellarAddress::parse(&stellar_strkey::ed25519::PublicKey(public).to_string()).unwrap();
        let signer = SecretKeySigner::from_seed(
            &SecretString::validated("K", seed.as_unredacted().to_string().as_str()).unwrap(),
            &address,
        )
        .unwrap();
        (signer, address)
    }

    struct Harness {
        sender: HorizonPayoutSender,
        server: MockServer,
        store: Arc<FakeStore>,
        clock: Arc<TestClock>,
        account: StellarAddress,
    }

    async fn harness() -> Harness {
        harness_with(|_| ()).await
    }

    /// Start a server, mounting `extra` first so a test can override a default.
    async fn harness_with(extra: impl FnOnce(&MockServer)) -> Harness {
        let server = MockServer::start().await;
        extra(&server);
        let (signer, account) = keypair();
        let store = Arc::new(FakeStore::default());
        let clock = Arc::new(TestClock::new(t0()));
        let sender = HorizonPayoutSender::new(
            Arc::new(HorizonClient::new(
                reqwest::Client::new(),
                HorizonConfig {
                    base_url: server.uri(),
                },
                account.clone(),
            )),
            store.clone(),
            Arc::new(signer),
            clock.clone(),
            StellarPayoutConfig {
                platform_account: account.clone(),
                usdc_issuer: StellarAddress::parse(ISSUER).unwrap(),
                network_passphrase: TESTNET.to_string(),
                fee_stroops: 100,
                validity: Duration::seconds(120),
            },
        )
        .unwrap();
        Harness {
            sender,
            server,
            store,
            clock,
            account,
        }
    }

    fn usd(amount: rust_decimal::Decimal) -> Money {
        Money::new(amount, Currency::Usd).unwrap()
    }

    fn instruction() -> StellarPayoutInstruction {
        StellarPayoutInstruction::from_stored(
            IdempotencyKey::generate(),
            usd(dec!(50)),
            StellarPayoutDestination::new(
                StellarAddress::parse(RECIPIENT).unwrap(),
                StellarMemo::Id(555),
            )
            .unwrap(),
            LedgerTransactionId::generate(),
        )
        .unwrap()
    }

    fn trustline(limit: &str, balance: &str, authorized: Option<bool>) -> serde_json::Value {
        let mut line = json!({
            "asset_type": "credit_alphanum4", "asset_code": "USDC", "asset_issuer": ISSUER,
            "balance": balance, "limit": limit,
        });
        if let Some(authorized) = authorized {
            line["is_authorized"] = json!(authorized);
        }
        line
    }

    async fn mount_accounts(h: &Harness, recipient_balances: Vec<serde_json::Value>) {
        Mock::given(method("GET"))
            .and(path(format!("/accounts/{}", h.account)))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "sequence": "1000", "balances": [{"asset_type": "native", "balance": "100.0000000"}]
            })))
            .mount(&h.server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("/accounts/{RECIPIENT}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "sequence": "5", "balances": recipient_balances
            })))
            .mount(&h.server)
            .await;
    }

    async fn mount_root(h: &Harness, closed_at: DateTime<Utc>) {
        Mock::given(method("GET"))
            .and(path("/"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "history_latest_ledger_closed_at": closed_at.to_rfc3339()
            })))
            .mount(&h.server)
            .await;
    }

    async fn mount_lookup(h: &Harness, response: ResponseTemplate) {
        Mock::given(method("GET"))
            .and(path_regex("^/transactions/[0-9a-f]{64}$"))
            .respond_with(response)
            .mount(&h.server)
            .await;
    }

    async fn mount_submit(h: &Harness, response: ResponseTemplate) {
        Mock::given(method("POST"))
            .and(path("/transactions"))
            .respond_with(response)
            .mount(&h.server)
            .await;
    }

    fn found(successful: bool, result_xdr: Option<String>) -> ResponseTemplate {
        ResponseTemplate::new(200).set_body_json(json!({
            "successful": successful, "result_xdr": result_xdr
        }))
    }

    fn not_found() -> ResponseTemplate {
        ResponseTemplate::new(404)
    }

    fn failed_payment(result: PaymentResult) -> String {
        TransactionResult {
            fee_charged: 100,
            result: TransactionResultResult::TxFailed(
                VecM::try_from(vec![OperationResult::OpInner(OperationResultTr::Payment(
                    result,
                ))])
                .unwrap(),
            ),
            ext: TransactionResultExt::V0,
        }
        .to_xdr_base64(Limits::none())
        .unwrap()
    }

    async fn requests_to(h: &Harness, verb: &str, path_prefix: &str) -> usize {
        h.server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .filter(|r| r.method.as_str() == verb && r.url.path().starts_with(path_prefix))
            .count()
    }

    fn only_row(h: &Harness) -> StoredPayoutEnvelope {
        let rows = h.store.rows.lock().unwrap();
        assert_eq!(rows.len(), 1, "exactly one transaction per payout");
        rows.values().next().unwrap().clone()
    }

    // ── the happy path, and what it must do in what order ──────────────────

    /// A submit responder that records whether the transaction was already stored when
    /// it arrived — the ordering the whole design depends on.
    struct CheckStoredFirst {
        store: Arc<FakeStore>,
        was_stored: Arc<AtomicBool>,
        calls: Arc<AtomicUsize>,
    }

    impl Respond for CheckStoredFirst {
        fn respond(&self, request: &Request) -> ResponseTemplate {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let body = form_decode(&String::from_utf8_lossy(&request.body));
            let stored = self
                .store
                .rows
                .lock()
                .unwrap()
                .values()
                .any(|row| body.contains(&row.envelope_xdr));
            self.was_stored.store(stored, Ordering::SeqCst);
            ResponseTemplate::new(200).set_body_json(json!({ "successful": true }))
        }
    }

    /// Undo the form encoding of the three base64 characters that need it.
    fn form_decode(body: &str) -> String {
        body.replace("%2B", "+")
            .replace("%2F", "/")
            .replace("%3D", "=")
    }

    #[tokio::test]
    async fn a_payout_is_stored_before_it_is_submitted_and_settles() {
        let h = harness().await;
        mount_accounts(&h, vec![trustline("1000.0000000", "0.0000000", Some(true))]).await;
        mount_lookup(&h, not_found()).await;
        let was_stored = Arc::new(AtomicBool::new(false));
        let calls = Arc::new(AtomicUsize::new(0));
        Mock::given(method("POST"))
            .and(path("/transactions"))
            .respond_with(CheckStoredFirst {
                store: h.store.clone(),
                was_stored: was_stored.clone(),
                calls: calls.clone(),
            })
            .mount(&h.server)
            .await;

        let result = h.sender.send(&instruction()).await.unwrap();

        let row = only_row(&h);
        assert_eq!(
            result,
            StellarPayoutResult::Settled {
                tx_hash: row.tx_hash.clone()
            }
        );
        assert!(
            was_stored.load(Ordering::SeqCst),
            "the signed transaction must be durable BEFORE the network call"
        );
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(row.status, PayoutEnvelopeStatus::Settled);
        assert_eq!(row.sequence, 1001, "the account's 1000, plus one");
    }

    #[tokio::test]
    async fn asking_again_after_it_settled_answers_without_touching_the_network() {
        let h = harness().await;
        mount_accounts(&h, vec![trustline("1000.0000000", "0.0000000", Some(true))]).await;
        mount_lookup(&h, not_found()).await;
        mount_submit(
            &h,
            ResponseTemplate::new(200).set_body_json(json!({"successful": true})),
        )
        .await;
        let instruction = instruction();
        let first = h.sender.send(&instruction).await.unwrap();
        let requests_before = h.server.received_requests().await.unwrap().len();

        let again = h.sender.send(&instruction).await.unwrap();

        assert_eq!(again, first);
        assert_eq!(
            h.server.received_requests().await.unwrap().len(),
            requests_before,
            "a settled payout is answered from the store"
        );
    }

    #[tokio::test]
    async fn a_crash_after_building_resubmits_the_same_transaction_never_a_new_one() {
        let h = harness().await;
        mount_accounts(&h, vec![trustline("1000.0000000", "0.0000000", Some(true))]).await;
        mount_lookup(&h, not_found()).await;
        let instruction = instruction();

        // First attempt builds and stores, then its submission is lost.
        mount_submit(&h, ResponseTemplate::new(504)).await;
        let first = h.sender.send(&instruction).await.unwrap();
        assert!(matches!(first, StellarPayoutResult::Pending { .. }));
        let stored = only_row(&h);

        // The network now accepts submissions; the retry must carry the same bytes.
        h.server.reset().await;
        mount_accounts(&h, vec![trustline("1000.0000000", "0.0000000", Some(true))]).await;
        mount_lookup(&h, not_found()).await;
        mount_submit(
            &h,
            ResponseTemplate::new(200).set_body_json(json!({"successful": true})),
        )
        .await;
        let second = h.sender.send(&instruction).await.unwrap();

        assert!(matches!(second, StellarPayoutResult::Settled { .. }));
        let after = only_row(&h);
        assert_eq!(
            after.tx_hash, stored.tx_hash,
            "the SAME payment, not a second one"
        );
        assert_eq!(after.envelope_xdr, stored.envelope_xdr);
        assert_eq!(
            requests_to(&h, "GET", "/accounts").await,
            0,
            "no new sequence number was fetched: nothing was rebuilt"
        );
    }

    // ── refused before anything is signed ──────────────────────────────────

    #[tokio::test]
    async fn a_destination_that_cannot_receive_is_refused_with_nothing_signed_or_sent() {
        let cases: Vec<(&str, Vec<serde_json::Value>)> = vec![
            (
                "no trustline",
                vec![json!({"asset_type": "native", "balance": "5"})],
            ),
            (
                "not authorised",
                vec![trustline("1000.0000000", "0", Some(false))],
            ),
            (
                "line full",
                vec![trustline("100.0000000", "75.0000000", Some(true))],
            ),
            (
                "someone else's USDC",
                vec![json!({
                    "asset_type": "credit_alphanum4", "asset_code": "USDC",
                    "asset_issuer": RECIPIENT, "balance": "0", "limit": "1000", "is_authorized": true
                })],
            ),
        ];
        for (name, balances) in cases {
            let h = harness().await;
            mount_accounts(&h, balances).await;

            let result = h.sender.send(&instruction()).await.unwrap();

            assert_eq!(
                result,
                StellarPayoutResult::Rejected(StellarPayoutRejection::DestinationCannotReceive),
                "{name}"
            );
            assert!(
                h.store.rows.lock().unwrap().is_empty(),
                "{name}: nothing was stored"
            );
            assert_eq!(requests_to(&h, "POST", "/transactions").await, 0, "{name}");
        }
    }

    #[tokio::test]
    async fn a_destination_account_that_does_not_exist_is_refused() {
        let h = harness().await;
        Mock::given(method("GET"))
            .and(path(format!("/accounts/{RECIPIENT}")))
            .respond_with(ResponseTemplate::new(404))
            .mount(&h.server)
            .await;

        let result = h.sender.send(&instruction()).await.unwrap();

        assert_eq!(
            result,
            StellarPayoutResult::Rejected(StellarPayoutRejection::DestinationCannotReceive)
        );
    }

    #[tokio::test]
    async fn an_unreachable_horizon_is_an_error_never_a_refusal() {
        let h = harness().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(500))
            .mount(&h.server)
            .await;

        assert!(h.sender.send(&instruction()).await.is_err());
    }

    // ── what the ledger says wins ──────────────────────────────────────────

    #[tokio::test]
    async fn a_transaction_the_ledger_already_has_is_settled_without_resubmitting() {
        let h = harness().await;
        mount_accounts(&h, vec![trustline("1000.0000000", "0.0000000", Some(true))]).await;
        mount_submit(&h, ResponseTemplate::new(504)).await;
        mount_lookup(&h, not_found()).await;
        let instruction = instruction();
        h.sender.send(&instruction).await.unwrap(); // built, stored, lost

        h.server.reset().await;
        mount_lookup(&h, found(true, None)).await;
        let result = h.sender.send(&instruction).await.unwrap();

        assert!(matches!(result, StellarPayoutResult::Settled { .. }));
        assert_eq!(requests_to(&h, "POST", "/transactions").await, 0);
        assert_eq!(only_row(&h).status, PayoutEnvelopeStatus::Settled);
    }

    #[tokio::test]
    async fn a_transaction_that_failed_on_the_ledger_is_a_proven_refusal() {
        for (result, expected_token, expected) in [
            (
                PaymentResult::NoTrust,
                CANNOT_RECEIVE,
                StellarPayoutRejection::DestinationCannotReceive,
            ),
            (
                PaymentResult::Underfunded,
                UNDERFUNDED,
                StellarPayoutRejection::PlatformUnderfunded,
            ),
        ] {
            let h = harness().await;
            mount_accounts(&h, vec![trustline("1000.0000000", "0.0000000", Some(true))]).await;
            mount_submit(&h, ResponseTemplate::new(504)).await;
            mount_lookup(&h, not_found()).await;
            let instruction = instruction();
            h.sender.send(&instruction).await.unwrap();

            h.server.reset().await;
            mount_lookup(&h, found(false, Some(failed_payment(result)))).await;
            let answer = h.sender.send(&instruction).await.unwrap();

            assert_eq!(answer, StellarPayoutResult::Rejected(expected));
            let row = only_row(&h);
            assert_eq!(row.status, PayoutEnvelopeStatus::Failed);
            assert_eq!(row.failure.as_deref(), Some(expected_token));
        }
    }

    // ── uncertainty is never a refusal ─────────────────────────────────────

    #[tokio::test]
    async fn a_submission_that_is_not_confirmed_is_pending_not_rejected() {
        for response in [
            ResponseTemplate::new(504),
            ResponseTemplate::new(400).set_body_string("tx_bad_seq"),
            ResponseTemplate::new(500),
        ] {
            let h = harness().await;
            mount_accounts(&h, vec![trustline("1000.0000000", "0.0000000", Some(true))]).await;
            mount_lookup(&h, not_found()).await;
            mount_submit(&h, response).await;

            let result = h.sender.send(&instruction()).await.unwrap();

            assert!(
                matches!(result, StellarPayoutResult::Pending { tx_hash: Some(_) }),
                "{result:?}"
            );
            assert_eq!(only_row(&h).status, PayoutEnvelopeStatus::Submitted);
        }
    }

    #[tokio::test]
    async fn a_closed_window_with_horizon_behind_is_still_pending_not_rejected() {
        // THE safety property. Our clock says the window is over, but Horizon has not
        // yet ingested a ledger from after it, so the transaction could still be in one
        // Horizon has not shown us. Refunding the user here pays them twice.
        let h = harness().await;
        mount_accounts(&h, vec![trustline("1000.0000000", "0.0000000", Some(true))]).await;
        mount_lookup(&h, not_found()).await;
        mount_submit(&h, ResponseTemplate::new(504)).await;
        let instruction = instruction();
        h.sender.send(&instruction).await.unwrap();
        let max_time = only_row(&h).max_time;

        h.clock.advance(Duration::seconds(600));
        h.server.reset().await;
        mount_lookup(&h, not_found()).await;
        mount_root(&h, max_time - Duration::seconds(30)).await; // Horizon is behind the window

        let result = h.sender.send(&instruction).await.unwrap();

        assert!(
            matches!(result, StellarPayoutResult::Pending { .. }),
            "{result:?}"
        );
        assert_eq!(
            only_row(&h).status,
            PayoutEnvelopeStatus::Submitted,
            "not failed"
        );
        assert_eq!(
            requests_to(&h, "POST", "/transactions").await,
            0,
            "nor resubmitted once its window has closed"
        );
    }

    #[tokio::test]
    async fn a_closed_window_with_horizon_past_it_and_no_transaction_is_a_proven_refusal() {
        let h = harness().await;
        mount_accounts(&h, vec![trustline("1000.0000000", "0.0000000", Some(true))]).await;
        mount_lookup(&h, not_found()).await;
        mount_submit(&h, ResponseTemplate::new(504)).await;
        let instruction = instruction();
        h.sender.send(&instruction).await.unwrap();
        let max_time = only_row(&h).max_time;

        h.clock.advance(Duration::seconds(600));
        h.server.reset().await;
        mount_lookup(&h, not_found()).await;
        mount_root(&h, max_time + Duration::seconds(30)).await; // Horizon has ingested past it

        let result = h.sender.send(&instruction).await.unwrap();

        assert!(matches!(
            result,
            StellarPayoutResult::Rejected(StellarPayoutRejection::Failed(_))
        ));
        let row = only_row(&h);
        assert_eq!(row.status, PayoutEnvelopeStatus::Failed);
        assert_eq!(row.failure.as_deref(), Some(EXPIRED));

        // And the answer is stable: asking again does not touch the network.
        let requests_before = h.server.received_requests().await.unwrap().len();
        let again = h.sender.send(&instruction).await.unwrap();
        assert_eq!(again, result);
        assert_eq!(
            h.server.received_requests().await.unwrap().len(),
            requests_before
        );
    }

    #[tokio::test]
    async fn a_late_ingested_transaction_beats_the_expiry_rule() {
        // Horizon is past the window AND now has the transaction: it applied, and was
        // merely ingested late. Settled, not refunded.
        let h = harness().await;
        mount_accounts(&h, vec![trustline("1000.0000000", "0.0000000", Some(true))]).await;
        mount_lookup(&h, not_found()).await;
        mount_submit(&h, ResponseTemplate::new(504)).await;
        let instruction = instruction();
        h.sender.send(&instruction).await.unwrap();
        let max_time = only_row(&h).max_time;

        h.clock.advance(Duration::seconds(600));
        h.server.reset().await;
        mount_lookup(&h, found(true, None)).await;
        mount_root(&h, max_time + Duration::seconds(30)).await;

        let result = h.sender.send(&instruction).await.unwrap();

        assert!(
            matches!(result, StellarPayoutResult::Settled { .. }),
            "{result:?}"
        );
    }

    #[tokio::test]
    async fn a_lookup_that_errors_is_an_error_never_a_refusal() {
        let h = harness().await;
        mount_accounts(&h, vec![trustline("1000.0000000", "0.0000000", Some(true))]).await;
        mount_lookup(&h, not_found()).await;
        mount_submit(&h, ResponseTemplate::new(504)).await;
        let instruction = instruction();
        h.sender.send(&instruction).await.unwrap();

        h.server.reset().await;
        mount_lookup(&h, ResponseTemplate::new(500)).await;
        let result = h.sender.send(&instruction).await;

        assert!(result.is_err(), "{result:?}");
        assert_eq!(only_row(&h).status, PayoutEnvelopeStatus::Submitted);
    }

    // ── sequence numbers and construction ──────────────────────────────────

    #[tokio::test]
    async fn two_payouts_in_flight_take_consecutive_sequence_numbers() {
        let h = harness().await;
        mount_accounts(&h, vec![trustline("1000.0000000", "0.0000000", Some(true))]).await;
        mount_lookup(&h, not_found()).await;
        mount_submit(&h, ResponseTemplate::new(504)).await;

        h.sender.send(&instruction()).await.unwrap();
        h.sender.send(&instruction()).await.unwrap();

        let mut sequences: Vec<i64> = h
            .store
            .rows
            .lock()
            .unwrap()
            .values()
            .map(|row| row.sequence)
            .collect();
        sequences.sort_unstable();
        assert_eq!(
            sequences,
            vec![1001, 1002],
            "the account still reports 1000, but the first is unresolved so the second takes the next"
        );
    }

    #[tokio::test]
    async fn a_signer_for_another_account_is_refused_at_construction() {
        let (signer, _) = keypair();
        let other = StellarAddress::parse(RECIPIENT).unwrap();
        let server = MockServer::start().await;

        let built = HorizonPayoutSender::new(
            Arc::new(HorizonClient::new(
                reqwest::Client::new(),
                HorizonConfig {
                    base_url: server.uri(),
                },
                other.clone(),
            )),
            Arc::new(FakeStore::default()),
            Arc::new(signer),
            Arc::new(TestClock::new(t0())),
            StellarPayoutConfig {
                platform_account: other,
                usdc_issuer: StellarAddress::parse(ISSUER).unwrap(),
                network_passphrase: TESTNET.to_string(),
                fee_stroops: 100,
                validity: Duration::seconds(120),
            },
        );

        assert!(
            built.is_err(),
            "the configured account is not the one the key controls"
        );
    }
}
