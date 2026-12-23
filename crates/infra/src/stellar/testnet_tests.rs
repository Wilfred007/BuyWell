//! An end-to-end run against the **public Stellar testnet**.
//!
//! Opt-in: every test here is `#[ignore]`, because it needs the network and takes
//! tens of seconds. Run it with
//!
//! ```text
//! cargo test -p kudicall-infra --lib -- --ignored testnet
//! ```
//!
//! Each run generates its own throwaway keypairs, funds them from Friendbot, issues
//! its own test `USDC`, and spends nothing real. Nothing from this project, and no key
//! that is used anywhere else, is sent anywhere.
//!
//! What it adds over the unit tests is the thing they cannot give: the code agreeing
//! with a **real network**. The transaction hash we compute, the signature the network
//! checks, the amount encoding, the trustline rule, and the shape of Horizon's JSON are
//! all assumptions until a ledger accepts them.

use std::sync::Arc;
use std::time::Duration as StdDuration;

use chrono::Duration;
use ed25519_dalek::SigningKey;
use kudicall_common::{
    Currency, IdempotencyKey, LedgerTransactionId, Money, SecretString, SystemClock,
};
use kudicall_domain::wallet::port::{StellarPaymentFeed, StellarPaymentFetcher};
use kudicall_domain::wallet::port::{
    StellarPayoutRejection, StellarPayoutResult, StellarPayoutSender,
};
use kudicall_domain::wallet::service::withdrawal::StellarPayoutInstruction;
use kudicall_domain::wallet::value_object::{
    StellarAddress, StellarMemo, StellarPayoutDestination,
};
use rand::RngCore;
use rust_decimal::dec;
use stellar_xdr::{
    AccountId, AlphaNum4, AssetCode4, ChangeTrustAsset, ChangeTrustOp, Memo, MuxedAccount,
    Operation, OperationBody, Preconditions, PublicKey, SequenceNumber, TimeBounds, TimePoint,
    Transaction, TransactionExt, Uint256,
};

use super::horizon_client::{HorizonClient, HorizonConfig, Submission};
use super::payout_sender::{HorizonPayoutSender, StellarPayoutConfig};
use super::signer::{SecretKeySigner, TransactionSigner};
use super::test_support::InMemoryEnvelopeStore;
use super::transaction::{build_and_sign, sign_transaction, PaymentSpec};

const HORIZON: &str = "https://horizon-testnet.stellar.org";
const FRIENDBOT: &str = "https://friendbot.stellar.org";
const PASSPHRASE: &str = "Test SDF Network ; September 2015";

struct Actor {
    signer: Arc<SecretKeySigner>,
    address: StellarAddress,
}

fn new_actor() -> Actor {
    let mut seed = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut seed);
    let private = stellar_strkey::ed25519::PrivateKey(seed);
    let public = SigningKey::from_bytes(&seed).verifying_key().to_bytes();
    let address =
        StellarAddress::parse(&stellar_strkey::ed25519::PublicKey(public).to_string()).unwrap();
    let signer = SecretKeySigner::from_seed(
        &SecretString::validated("TESTNET_KEY", private.as_unredacted().to_string().as_str())
            .unwrap(),
        &address,
    )
    .unwrap();
    Actor {
        signer: Arc::new(signer),
        address,
    }
}

fn horizon_for(account: &StellarAddress) -> Arc<HorizonClient> {
    Arc::new(HorizonClient::new(
        reqwest::Client::new(),
        HorizonConfig {
            base_url: HORIZON.to_string(),
        },
        account.clone(),
    ))
}

async fn fund(address: &StellarAddress) {
    let response = reqwest::Client::new()
        .get(format!("{FRIENDBOT}/?addr={address}"))
        .send()
        .await
        .expect("friendbot reachable");
    assert!(
        response.status().is_success(),
        "friendbot refused {address}: {}",
        response.status()
    );
}

/// Horizon ingests a little behind the network; wait for the account to appear.
async fn wait_for(horizon: &HorizonClient, address: &StellarAddress) {
    for _ in 0..30 {
        if horizon.account(address).await.unwrap().is_some() {
            return;
        }
        tokio::time::sleep(StdDuration::from_secs(2)).await;
    }
    panic!("account {address} never appeared on Horizon");
}

fn key_of(address: &StellarAddress) -> [u8; 32] {
    stellar_strkey::ed25519::PublicKey::from_string(address.as_str())
        .unwrap()
        .0
}

/// Sign and submit a trustline to `issuer`'s USDC, so `actor` can hold it.
async fn trust_usdc(horizon: &HorizonClient, actor: &Actor, issuer: &StellarAddress) {
    let sequence = horizon
        .account(&actor.address)
        .await
        .unwrap()
        .unwrap()
        .sequence
        + 1;
    let transaction = Transaction {
        source_account: MuxedAccount::Ed25519(Uint256(actor.signer.public_key())),
        fee: 100,
        seq_num: SequenceNumber(sequence),
        cond: Preconditions::Time(TimeBounds {
            min_time: TimePoint(0),
            max_time: TimePoint((chrono::Utc::now() + Duration::seconds(300)).timestamp() as u64),
        }),
        memo: Memo::None,
        operations: vec![Operation {
            source_account: None,
            body: OperationBody::ChangeTrust(ChangeTrustOp {
                line: ChangeTrustAsset::CreditAlphanum4(AlphaNum4 {
                    asset_code: AssetCode4(*b"USDC"),
                    issuer: AccountId(PublicKey::PublicKeyTypeEd25519(Uint256(key_of(issuer)))),
                }),
                limit: i64::MAX,
            }),
        }]
        .try_into()
        .unwrap(),
        ext: TransactionExt::V0,
    };
    let signed = sign_transaction(transaction, PASSPHRASE, actor.signer.as_ref()).unwrap();
    assert_eq!(
        horizon.submit(&signed.envelope_xdr).await.unwrap(),
        Submission::Applied,
        "the trustline for {} was refused",
        actor.address
    );
}

fn usd(amount: rust_decimal::Decimal) -> Money {
    Money::new(amount, Currency::Usd).unwrap()
}

fn instruction(
    to: &StellarAddress,
    amount: rust_decimal::Decimal,
    memo: u64,
) -> StellarPayoutInstruction {
    StellarPayoutInstruction::from_stored(
        IdempotencyKey::generate(),
        usd(amount),
        StellarPayoutDestination::new(to.clone(), StellarMemo::Id(memo)).unwrap(),
        LedgerTransactionId::generate(),
    )
    .unwrap()
}

async fn usdc_balance(horizon: &HorizonClient, address: &StellarAddress) -> String {
    horizon
        .account(address)
        .await
        .unwrap()
        .unwrap()
        .balances
        .into_iter()
        .find(|line| line.asset_code.as_deref() == Some("USDC"))
        .map(|line| line.balance)
        .unwrap_or_else(|| "none".to_string())
}

#[tokio::test]
#[ignore = "needs network access to the Stellar testnet; run with --ignored"]
async fn a_real_payout_settles_exactly_once_and_reads_back_as_a_deposit() {
    // ── a world of our own: an issuer, the platform, a recipient, and a stranger ──
    let issuer = new_actor();
    let platform = new_actor();
    let recipient = new_actor();
    let stranger = new_actor(); // funded, but never opens a USDC trustline
    for actor in [&issuer, &platform, &recipient, &stranger] {
        fund(&actor.address).await;
    }
    let horizon = horizon_for(&platform.address);
    for actor in [&issuer, &platform, &recipient, &stranger] {
        wait_for(&horizon, &actor.address).await;
    }

    trust_usdc(&horizon, &platform, &issuer.address).await;
    trust_usdc(&horizon, &recipient, &issuer.address).await;

    // The issuer pays the platform 1,000 test USDC, built by the production builder.
    let issuer_sequence = horizon
        .account(&issuer.address)
        .await
        .unwrap()
        .unwrap()
        .sequence
        + 1;
    let funding = build_and_sign(
        &PaymentSpec {
            sequence: issuer_sequence,
            fee_stroops: 100,
            max_time: (chrono::Utc::now() + Duration::seconds(300)).timestamp() as u64,
            memo: &StellarMemo::None,
            destination: key_of(&platform.address),
            asset_code: "USDC",
            asset_issuer: key_of(&issuer.address),
            amount: usd(dec!(1000)),
            network_passphrase: PASSPHRASE,
        },
        issuer.signer.as_ref(),
    )
    .unwrap();
    assert_eq!(
        horizon.submit(&funding.envelope_xdr).await.unwrap(),
        Submission::Applied,
        "the issuer could not fund the platform — the production builder's output was refused"
    );

    // ── the sender under test ──────────────────────────────────────────────
    let sender = HorizonPayoutSender::new(
        horizon.clone(),
        Arc::new(InMemoryEnvelopeStore::default()),
        platform.signer.clone(),
        Arc::new(SystemClock),
        StellarPayoutConfig {
            platform_account: platform.address.clone(),
            usdc_issuer: issuer.address.clone(),
            network_passphrase: PASSPHRASE.to_string(),
            fee_stroops: 100,
            validity: Duration::seconds(120),
        },
    )
    .unwrap();

    // ── a real payout ──────────────────────────────────────────────────────
    let payout = instruction(&recipient.address, dec!(5), 777);
    let mut result = sender.send(&payout).await.unwrap();
    for _ in 0..30 {
        if !matches!(result, StellarPayoutResult::Pending { .. }) {
            break;
        }
        tokio::time::sleep(StdDuration::from_secs(2)).await;
        result = sender.send(&payout).await.unwrap();
    }
    let StellarPayoutResult::Settled { tx_hash } = &result else {
        panic!("expected the payout to settle on testnet, got {result:?}");
    };
    assert_eq!(
        usdc_balance(&horizon, &recipient.address).await,
        "5.0000000"
    );

    // ── asking again is the same payment, not a second one ─────────────────
    let again = sender.send(&payout).await.unwrap();
    assert_eq!(again, result, "a retry must report the same transaction");
    assert_eq!(
        usdc_balance(&horizon, &recipient.address).await,
        "5.0000000",
        "a retry must not pay twice"
    );

    // ── the ledger agrees with the hash we computed ────────────────────────
    let on_ledger = horizon
        .transaction(tx_hash)
        .await
        .unwrap()
        .expect("found by our hash");
    assert!(on_ledger.successful);

    // ── a destination that cannot receive is refused before anything is signed ──
    let refused = sender
        .send(&instruction(&stranger.address, dec!(1), 1))
        .await
        .unwrap();
    assert_eq!(
        refused,
        StellarPayoutResult::Rejected(StellarPayoutRejection::DestinationCannotReceive)
    );

    // ── Phase 4's deposit reading, against real Horizon JSON ───────────────
    // The recipient's side of the same payment: this is what a deposit watcher on
    // that account would see, and the first time the parser meets a real record.
    let recipient_view = HorizonClient::new(
        reqwest::Client::new(),
        HorizonConfig {
            base_url: HORIZON.to_string(),
        },
        recipient.address.clone(),
    );
    let page = recipient_view
        .next_page(&recipient.address, None)
        .await
        .expect("a real Horizon record parses");
    assert_eq!(
        page.payments.len(),
        1,
        "the funding and trustline records are not deposits"
    );
    let seen = &page.payments[0];
    assert_eq!(seen.tx_hash(), tx_hash);
    assert_eq!(seen.amount(), dec!(5));
    assert_eq!(seen.memo(), &StellarMemo::Id(777));
    assert!(seen.asset().is("USDC", &issuer.address));
    assert_eq!(seen.source(), &platform.address);
    assert_eq!(
        seen.op_index(),
        0,
        "this payment is the first operation of its transaction"
    );
    assert!(seen.successful());

    let listed = recipient_view
        .list_since(chrono::Utc::now() - Duration::hours(1))
        .await
        .expect("listing works against real Horizon");
    assert_eq!(listed.len(), 1);
}
