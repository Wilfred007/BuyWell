//! The Stellar rail, wired the way the server wires it.
//!
//! The unit tests in `app` and `infra` prove each piece against fakes. These prove the
//! pieces are *connected*: that `Config` becomes a working rail through `build_wallet`,
//! and that a deposit carried by a mock Horizon ends up as a balance in a real database.
//! A miswired adapter — the wrong store behind a port, a lock on the wrong key — is the
//! kind of fault that passes every test above this one.

use std::sync::Arc;

use kudicall_common::{Currency, IdempotencyKey, Money, UserId};
use kudicall_domain::wallet::port::RequestFingerprint;
use kudicall_domain::wallet::value_object::{
    StellarAddress, StellarMemo, StellarPayoutDestination,
};
use rust_decimal::dec;
use serde_json::json;
use sqlx::PgPool;
use wiremock::matchers::{method, path_regex};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::config::tests::{full_valid_map, getter};
use crate::config::Config;
use crate::wiring::{build_wallet, WalletServices};

// Throwaway keys and a real issuer id, as in the config tests.
pub(crate) const SEED: &str = "SAVCUKRKFIVCUKRKFIVCUKRKFIVCUKRKFIVCUKRKFIVCUKRKFIVCVLG5";
pub(crate) const PLATFORM: &str = "GAMX62ZD4FWIKMWGVPEDR6WNL2TYTPQMO2ZJEAZUAON7VCZ5G2GWDF7W";
pub(crate) const SENDER: &str = "GBCQRID2VFAXA7Z6WLNZJSEJPKALFQIZOR3LNXRBHLBHHX35Q3CP6J7I";
pub(crate) const ISSUER: &str = "GA5ZSEJYB37JRC5AVCIA5MOP4RHTM335X2KGX3IHOJAPP5RE34K4KZVN";
pub(crate) const HASH: &str = "3389e9f0f1a65f19736cacf544c2e825313e8447f569233bb8db39aa607c8889";

pub(crate) fn config(horizon_url: &str, extra: &[(&'static str, &'static str)]) -> Config {
    let mut map = full_valid_map();
    let url: &'static str = Box::leak(horizon_url.to_string().into_boxed_str());
    map.insert("STELLAR_ENABLED", "true");
    map.insert("STELLAR_HORIZON_URL", url);
    map.insert("STELLAR_NETWORK", "testnet");
    map.insert("STELLAR_PLATFORM_ACCOUNT", PLATFORM);
    map.insert("STELLAR_USDC_ISSUER", ISSUER);
    for (key, value) in extra {
        map.insert(key, value);
    }
    Config::build(getter(map)).expect("a valid configuration")
}

pub(crate) fn wallet(config: &Config, pool: PgPool) -> WalletServices {
    build_wallet(
        config,
        pool,
        Arc::new(kudicall_infra::redis::realtime::NoopRealtimePublisher),
    )
}

pub(crate) async fn insert_user(pool: &PgPool) -> UserId {
    let id = uuid::Uuid::new_v4();
    sqlx::query("INSERT INTO users (id, phone_number) VALUES ($1, $2)")
        .bind(id)
        .bind(format!("+234{:010}", id.as_u128() % 1_000_000_000))
        .execute(pool)
        .await
        .expect("insert user");
    UserId::from_uuid(id)
}

pub(crate) async fn usd_balance(pool: &PgPool, user: UserId) -> Option<rust_decimal::Decimal> {
    sqlx::query_scalar(
        "SELECT s.balance FROM ledger_balance_snapshots s
         JOIN ledger_accounts a ON a.id = s.account_id
         WHERE a.owner_user_id = $1 AND a.currency = 'USD'",
    )
    .bind(user.as_uuid())
    .fetch_optional(pool)
    .await
    .expect("read balance")
}

pub(crate) fn usd(amount: rust_decimal::Decimal) -> Money {
    Money::new(amount, Currency::Usd).unwrap()
}

/// Credit `amount` USD to `user` through the real deposit path: open a deposit, have the
/// mock Horizon report a payment carrying its memo, and poll once.
///
/// For tests that need a funded wallet and would otherwise have to fake a balance. The
/// money gets there the way it does in production, so the wallet, the ledger and the
/// observation trail are all genuine.
pub(crate) async fn deposit(
    pool: &PgPool,
    horizon: &MockServer,
    stellar: &crate::wiring::StellarServices,
    user: UserId,
    amount: rust_decimal::Decimal,
) {
    let instruction = stellar
        .start_stellar_funding
        .execute(
            kudicall_app::wallet::start_stellar_funding::StartStellarFundingCommand {
                user_id: user,
                amount: usd(amount),
            },
        )
        .await
        .expect("deposit opened");

    let op = ((100u64 << 32) | (1 << 12) | 1).to_string();
    // A distinct hash per call, so two deposits are two payments.
    let hash = format!("{:064x}", uuid::Uuid::new_v4().as_u128());
    horizon.reset().await;
    Mock::given(method("GET"))
        .and(path_regex(format!("^/accounts/{PLATFORM}/payments$")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "_embedded": { "records": [{
                "id": op, "paging_token": format!("{op}-{hash}"), "type": "payment",
                "created_at": chrono::Utc::now().to_rfc3339(),
                "transaction_hash": hash, "transaction_successful": true,
                "from": SENDER, "to": PLATFORM, "amount": format!("{amount}.0000000"),
                "asset_type": "credit_alphanum4", "asset_code": "USDC", "asset_issuer": ISSUER,
                "transaction": { "memo_type": "id", "memo": instruction.memo.to_string() }
            }]}
        })))
        .mount(horizon)
        .await;

    let outcome = stellar
        .poll_stellar_deposits
        .execute()
        .await
        .expect("polled");
    assert_eq!(outcome.credited, 1, "{outcome:?}");
    let _ = pool; // the balance is read by the caller where it matters
}

#[sqlx::test(migrations = "../../migrations")]
async fn with_the_rail_off_nothing_stellar_is_built(pool: PgPool) {
    let off = Config::build(getter(full_valid_map())).unwrap();

    assert!(wallet(&off, pool).stellar.is_none());
}

#[sqlx::test(migrations = "../../migrations")]
async fn without_a_signing_key_the_rail_receives_but_cannot_send(pool: PgPool) {
    let cfg = config("http://127.0.0.1:1", &[]);

    let services = wallet(&cfg, pool.clone());
    let stellar = services.stellar.expect("the rail is on");

    assert!(
        stellar.dispatch_stellar_payouts.is_none(),
        "no key, no payout worker"
    );

    // And the withdrawal use case agrees: it was never told it may send.
    let user = insert_user(&pool).await;
    let refused = services
        .withdraw_funds
        .execute_stellar(
            kudicall_app::wallet::withdraw_funds::WithdrawToStellarCommand {
                user,
                amount: usd(dec!(10)),
                destination: StellarPayoutDestination::new(
                    StellarAddress::parse(SENDER).unwrap(),
                    StellarMemo::None,
                )
                .unwrap(),
                idempotency_key: IdempotencyKey::generate(),
                fingerprint: RequestFingerprint::new("x"),
            },
        )
        .await;
    assert!(
        refused.is_err(),
        "a deposit-only rail must not accept a withdrawal"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn with_a_key_and_a_fee_the_rail_can_send_and_the_timing_is_the_configured_one(pool: PgPool) {
    let cfg = config(
        "http://127.0.0.1:1",
        &[
            ("STELLAR_SIGNING_KEY", SEED),
            ("STELLAR_WITHDRAWAL_FEE_USD", "1.00"),
            ("STELLAR_DEPOSIT_POLL_INTERVAL_SECS", "7"),
            ("STELLAR_PAYOUT_BATCH_SIZE", "3"),
        ],
    );

    let stellar = wallet(&cfg, pool).stellar.expect("the rail is on");

    assert!(stellar.dispatch_stellar_payouts.is_some());
    assert_eq!(stellar.timing.deposit_poll_interval.as_secs(), 7);
    assert_eq!(stellar.timing.payout_batch_size, 3);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_deposit_on_the_mock_horizon_becomes_a_balance_in_the_real_database(pool: PgPool) {
    let horizon = MockServer::start().await;
    let cfg = config(&horizon.uri(), &[]);
    let services = wallet(&cfg, pool.clone());
    let stellar = services.stellar.expect("the rail is on");
    let user = insert_user(&pool).await;

    // 1. The user asks to deposit $50 and is told where to send it and with what memo.
    let instruction = stellar
        .start_stellar_funding
        .execute(
            kudicall_app::wallet::start_stellar_funding::StartStellarFundingCommand {
                user_id: user,
                amount: usd(dec!(50)),
            },
        )
        .await
        .expect("started");
    assert_eq!(instruction.platform_account.as_str(), PLATFORM);
    assert_eq!(instruction.asset_issuer.as_str(), ISSUER);

    // 2. Horizon reports a payment to the platform account carrying that memo.
    let id = ((100u64 << 32) | (1 << 12) | 1).to_string();
    Mock::given(method("GET"))
        .and(path_regex(format!("^/accounts/{PLATFORM}/payments$")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "_embedded": { "records": [{
                "id": id, "paging_token": id, "type": "payment",
                "created_at": chrono::Utc::now().to_rfc3339(),
                "transaction_hash": HASH, "transaction_successful": true,
                "from": SENDER, "to": PLATFORM, "amount": "50.0000000",
                "asset_type": "credit_alphanum4", "asset_code": "USDC", "asset_issuer": ISSUER,
                "transaction": { "memo_type": "id", "memo": instruction.memo.to_string() }
            }]}
        })))
        .mount(&horizon)
        .await;

    // 3. One poll later the wallet holds the money.
    let outcome = stellar
        .poll_stellar_deposits
        .execute()
        .await
        .expect("polled");
    assert_eq!(outcome.credited, 1, "{outcome:?}");
    assert_eq!(usd_balance(&pool, user).await, Some(dec!(50)));

    // 4. The watcher's place was saved, and a replay of the same page credits nothing.
    let cursor: Option<String> =
        sqlx::query_scalar("SELECT paging_token FROM stellar_watcher_cursors WHERE account = $1")
            .bind(PLATFORM)
            .fetch_optional(&pool)
            .await
            .unwrap();
    assert_eq!(cursor.as_deref(), Some(id.as_str()));

    let replay = stellar
        .poll_stellar_deposits
        .execute()
        .await
        .expect("polled again");
    assert_eq!(replay.credited, 0);
    assert_eq!(usd_balance(&pool, user).await, Some(dec!(50)), "not 100");

    // 5. The audit trail says what happened and points at the ledger entry.
    let (status, has_ledger_tx): (String, bool) = sqlx::query_as(
        "SELECT status, ledger_transaction_id IS NOT NULL FROM stellar_observed_payments",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!((status.as_str(), has_ledger_tx), ("credited", true));
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_three_background_jobs_have_their_own_locks(pool: PgPool) {
    let cfg = config("http://127.0.0.1:1", &[]);
    let stellar = wallet(&cfg, pool).stellar.expect("the rail is on");

    // Holding one must not block the other two, or a long reconciliation would
    // stop deposits being credited.
    let _deposit = stellar
        .deposit_lock
        .try_acquire()
        .await
        .unwrap()
        .expect("deposit");
    assert!(stellar.payout_lock.try_acquire().await.unwrap().is_some());
    assert!(stellar
        .reconciliation_lock
        .try_acquire()
        .await
        .unwrap()
        .is_some());
    // And each one excludes a second holder of itself.
    assert!(stellar.deposit_lock.try_acquire().await.unwrap().is_none());
}
