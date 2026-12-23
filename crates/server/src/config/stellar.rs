//! Configuration for the Stellar USDC rail.
//!
//! Optional as a whole, strict in its parts. With `STELLAR_ENABLED` unset the rail does
//! not exist and nothing else changes. With it set, every value that moves money is
//! required and has no default, in the same way `WITHDRAWAL_FEE_NGN` has none: a
//! missing price or address must stop the boot, never quietly become a guess.
//!
//! # Two stages of go-live
//!
//! The signing key and the withdrawal fee come together or not at all. Without them the
//! rail **receives** deposits but cannot send anything — a useful first release, because
//! the part that can lose the platform's money by moving it out is the part left off.
//!
//! # What boot refuses
//!
//! - A half-configured rail (a stray `STELLAR_*` value with the rail not enabled, which
//!   is usually a typo in `STELLAR_ENABLED`).
//! - **Mainnet outside production, and testnet inside it.** The analogue of refusing
//!   an `sk_live_` Paystack key outside production: "tested with real money" is a
//!   failure worth closing at the door.
//! - An address that is not a Stellar account id, checksum included.
//! - A signing key that is not the platform account's. Found here, not on the first
//!   payout, after a user's money is already reserved against it.
//! - Outbox retry settings that give up on a payout before its transaction has provably
//!   expired. See [`outbox_budget_secs`].

use kudicall_common::{Currency, Money, SecretString};
use kudicall_domain::wallet::value_object::StellarAddress;
use kudicall_infra::stellar::{checked_address, SecretKeySigner};
use rust_decimal::Decimal;

use super::{parse_or, ConfigError, Environment};

/// Every setting this module reads. Used to catch a value set while the rail is off.
const ALL_KEYS: [&str; 14] = [
    "STELLAR_HORIZON_URL",
    "STELLAR_NETWORK",
    "STELLAR_PLATFORM_ACCOUNT",
    "STELLAR_USDC_ISSUER",
    "STELLAR_SIGNING_KEY",
    "STELLAR_WITHDRAWAL_FEE_USD",
    "STELLAR_NETWORK_FEE_STROOPS",
    "STELLAR_TX_VALIDITY_SECS",
    "STELLAR_DEPOSIT_POLL_INTERVAL_SECS",
    "STELLAR_PAYOUT_POLL_INTERVAL_SECS",
    "STELLAR_RECONCILIATION_INTERVAL_SECS",
    "STELLAR_RECONCILIATION_WINDOW_HOURS",
    "STELLAR_MAX_PAGES_PER_POLL",
    "STELLAR_PAYOUT_BATCH_SIZE",
];

/// How long Horizon may take to ingest past a transaction's expiry before we can say
/// it never applied. Padding on top of the transaction's own window.
const HORIZON_INGEST_MARGIN_SECS: u64 = 120;

/// Which Stellar network.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StellarNetwork {
    /// The test network. Worthless money; free to experiment on.
    Testnet,
    /// The public network. Real money.
    Public,
}

impl StellarNetwork {
    /// The network passphrase, which is part of every signed transaction: one signed for
    /// a network is invalid on the other.
    pub const fn passphrase(self) -> &'static str {
        match self {
            StellarNetwork::Testnet => "Test SDF Network ; September 2015",
            StellarNetwork::Public => "Public Global Stellar Network ; September 2015",
        }
    }
}

/// Settings for sending USDC. Present only when the rail may spend.
#[derive(Debug)]
pub struct StellarPayoutSettings {
    /// The platform account's secret seed. Secret: redacted from `Debug`, scrubbed on drop.
    pub signing_key: SecretString,
    /// What the platform charges to send USDC, on top of the amount. No default.
    pub withdrawal_fee_usd: Decimal,
}

/// The Stellar rail's settings.
#[derive(Debug)]
pub struct StellarSettings {
    /// Horizon's base URL.
    pub horizon_url: String,
    /// Which network.
    pub network: StellarNetwork,
    /// The account deposits are sent to and payouts are sent from.
    pub platform_account: StellarAddress,
    /// The issuer whose `USDC` is accepted and sent.
    pub usdc_issuer: StellarAddress,
    /// Present only if the rail may send.
    pub payouts: Option<StellarPayoutSettings>,
    /// The fee paid to the network per transaction, in stroops.
    pub network_fee_stroops: u32,
    /// How long a payout transaction stays valid, in seconds.
    pub tx_validity_secs: u32,
    /// How often to poll Horizon for deposits.
    pub deposit_poll_interval_secs: u64,
    /// How often to look for payouts to send.
    pub payout_poll_interval_secs: u64,
    /// How often to reconcile against the ledger.
    pub reconciliation_interval_secs: u64,
    /// How far back each reconciliation looks.
    pub reconciliation_window_hours: i64,
    /// How many pages one deposit poll may read before yielding.
    pub max_pages_per_poll: usize,
    /// How many payouts one pass may send.
    pub payout_batch_size: u32,
}

/// The outbox retry schedule, needed to check it covers a Stellar payout's window.
pub(super) struct OutboxSchedule {
    pub base_secs: u32,
    pub max_secs: u32,
    pub max_attempts: u32,
}

/// Read and validate the Stellar settings.
///
/// `Ok(None)` means the rail is off, which is not an error.
pub(super) fn build<F: Fn(&str) -> Option<String>>(
    get: &F,
    environment: Environment,
    outbox: &OutboxSchedule,
) -> Result<Option<StellarSettings>, ConfigError> {
    let enabled = match get("STELLAR_ENABLED").as_deref() {
        None | Some("false") => false,
        Some("true") => true,
        Some(_) => {
            return Err(invalid(
                "STELLAR_ENABLED",
                "must be exactly `true` or `false`",
            ));
        }
    };

    if !enabled {
        // A value set with the rail off is almost always a typo'd or forgotten
        // `STELLAR_ENABLED`, and the quiet alternative is a deployment that believes it
        // has Stellar and does not.
        for key in ALL_KEYS {
            if get(key).is_some_and(|value| !value.is_empty()) {
                return Err(invalid(key, "is set but STELLAR_ENABLED is not `true`"));
            }
        }
        return Ok(None);
    }

    let horizon_url = require(get, "STELLAR_HORIZON_URL")?;
    if !(horizon_url.starts_with("https://") || horizon_url.starts_with("http://")) {
        return Err(invalid("STELLAR_HORIZON_URL", "must be an http(s) URL"));
    }

    let network = match require(get, "STELLAR_NETWORK")?.as_str() {
        "testnet" => StellarNetwork::Testnet,
        "public" => StellarNetwork::Public,
        _ => return Err(invalid("STELLAR_NETWORK", "must be `testnet` or `public`")),
    };
    // Two-way, deliberately. Mainnet outside production is real money in a test
    // environment; testnet in production is a production that silently credits nothing.
    match (network, environment) {
        (StellarNetwork::Public, Environment::Production)
        | (StellarNetwork::Testnet, Environment::Development | Environment::Staging) => {}
        (StellarNetwork::Public, _) => {
            return Err(invalid(
                "STELLAR_NETWORK",
                "`public` (real money) is only allowed when ENVIRONMENT is production",
            ));
        }
        (StellarNetwork::Testnet, Environment::Production) => {
            return Err(invalid(
                "STELLAR_NETWORK",
                "`testnet` is not allowed when ENVIRONMENT is production",
            ));
        }
    }
    if environment == Environment::Production && !horizon_url.starts_with("https://") {
        return Err(invalid(
            "STELLAR_HORIZON_URL",
            "must be https in production",
        ));
    }

    let platform_account = address(get, "STELLAR_PLATFORM_ACCOUNT")?;
    let usdc_issuer = address(get, "STELLAR_USDC_ISSUER")?;
    if platform_account == usdc_issuer {
        return Err(invalid(
            "STELLAR_USDC_ISSUER",
            "must not be the platform account: an issuer cannot hold a balance of its own asset",
        ));
    }

    let network_fee_stroops = ranged("STELLAR_NETWORK_FEE_STROOPS", 100u32, 100, 1_000_000, get)?;
    let tx_validity_secs = ranged("STELLAR_TX_VALIDITY_SECS", 120u32, 30, 600, get)?;

    let payouts = payouts(get, &platform_account)?;
    if payouts.is_some() {
        // The outbox retries a payout whose outcome is unknown on this schedule and
        // abandons it when the schedule ends. If that comes before the transaction has
        // provably expired, a payment that may still apply is given up on.
        let budget = outbox_budget_secs(outbox);
        let needed = u64::from(tx_validity_secs) + HORIZON_INGEST_MARGIN_SECS;
        if budget < needed {
            return Err(invalid(
                "OUTBOX_BACKOFF_MAX_ATTEMPTS",
                &format!(
                    "OUTBOX_BACKOFF_* retry for {budget}s in total, but a Stellar payout can still \
                     apply for {needed}s ({tx_validity_secs}s validity + {HORIZON_INGEST_MARGIN_SECS}s \
                     for Horizon to catch up); a payout abandoned in that gap may still land"
                ),
            ));
        }
    }

    Ok(Some(StellarSettings {
        horizon_url,
        network,
        platform_account,
        usdc_issuer,
        payouts,
        network_fee_stroops,
        tx_validity_secs,
        deposit_poll_interval_secs: ranged(
            "STELLAR_DEPOSIT_POLL_INTERVAL_SECS",
            5u64,
            1,
            3_600,
            get,
        )?,
        payout_poll_interval_secs: ranged(
            "STELLAR_PAYOUT_POLL_INTERVAL_SECS",
            5u64,
            1,
            3_600,
            get,
        )?,
        reconciliation_interval_secs: ranged(
            "STELLAR_RECONCILIATION_INTERVAL_SECS",
            3_600u64,
            60,
            86_400,
            get,
        )?,
        reconciliation_window_hours: ranged(
            "STELLAR_RECONCILIATION_WINDOW_HOURS",
            24i64,
            1,
            720,
            get,
        )?,
        max_pages_per_poll: ranged("STELLAR_MAX_PAGES_PER_POLL", 20usize, 1, 1_000, get)?,
        payout_batch_size: ranged("STELLAR_PAYOUT_BATCH_SIZE", 10u32, 1, 1_000, get)?,
    }))
}

/// The signing key and the fee: both, or neither.
fn payouts<F: Fn(&str) -> Option<String>>(
    get: &F,
    platform_account: &StellarAddress,
) -> Result<Option<StellarPayoutSettings>, ConfigError> {
    let key = get("STELLAR_SIGNING_KEY").filter(|value| !value.is_empty());
    let fee = get("STELLAR_WITHDRAWAL_FEE_USD").filter(|value| !value.is_empty());

    let (key, fee) = match (key, fee) {
        (None, None) => return Ok(None),
        (Some(key), Some(fee)) => (key, fee),
        (Some(_), None) => {
            return Err(ConfigError::Missing("STELLAR_WITHDRAWAL_FEE_USD"));
        }
        (None, Some(_)) => {
            return Err(ConfigError::Missing("STELLAR_SIGNING_KEY"));
        }
    };

    let signing_key = SecretString::validated("STELLAR_SIGNING_KEY", key)?;
    // Proves the key controls the platform account, so a mismatch is a boot failure.
    SecretKeySigner::from_seed(&signing_key, platform_account)
        .map_err(|error| invalid("STELLAR_SIGNING_KEY", &error.to_string()))?;

    let withdrawal_fee_usd: Decimal = fee
        .parse()
        .map_err(|_| invalid("STELLAR_WITHDRAWAL_FEE_USD", "not a valid decimal amount"))?;
    if withdrawal_fee_usd.is_sign_negative() {
        return Err(invalid(
            "STELLAR_WITHDRAWAL_FEE_USD",
            "must not be negative",
        ));
    }
    if Money::new(withdrawal_fee_usd, Currency::Usd).is_err() {
        return Err(invalid(
            "STELLAR_WITHDRAWAL_FEE_USD",
            "must have at most four decimal places",
        ));
    }

    Ok(Some(StellarPayoutSettings {
        signing_key,
        withdrawal_fee_usd,
    }))
}

/// The total time an outbox message is retried for before it goes dead: the sum of the
/// delays after attempts `1 ..= max_attempts - 1`, each `base × 2^(n-1)` capped at `max`.
///
/// Mirrors `OutboxBackoff`: it schedules a retry after every failed attempt except the
/// last, and gives up when `attempts >= max_attempts`.
pub(super) fn outbox_budget_secs(schedule: &OutboxSchedule) -> u64 {
    (1..schedule.max_attempts)
        .map(|attempt| {
            let exponent = (attempt - 1).min(31);
            let delay = u64::from(schedule.base_secs).saturating_mul(1u64 << exponent);
            delay.min(u64::from(schedule.max_secs))
        })
        .sum()
}

fn invalid(key: &'static str, reason: &str) -> ConfigError {
    ConfigError::Invalid {
        key,
        reason: reason.to_string(),
    }
}

fn require<F: Fn(&str) -> Option<String>>(
    get: &F,
    key: &'static str,
) -> Result<String, ConfigError> {
    get(key)
        .filter(|value| !value.is_empty())
        .ok_or(ConfigError::Missing(key))
}

fn address<F: Fn(&str) -> Option<String>>(
    get: &F,
    key: &'static str,
) -> Result<StellarAddress, ConfigError> {
    checked_address(&require(get, key)?).map_err(|_| {
        invalid(
            key,
            "is not a valid Stellar account id (G…, checksum included)",
        )
    })
}

fn ranged<T, F>(key: &'static str, default: T, min: T, max: T, get: &F) -> Result<T, ConfigError>
where
    T: std::str::FromStr + PartialOrd + std::fmt::Display + Copy,
    F: Fn(&str) -> Option<String>,
{
    let value = parse_or(key, default, get)?;
    if value < min || value > max {
        return Err(invalid(key, &format!("must be between {min} and {max}")));
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    // Throwaway keys, generated for tests; they hold nothing anywhere.
    const SEED: &str = "SAVCUKRKFIVCUKRKFIVCUKRKFIVCUKRKFIVCUKRKFIVCUKRKFIVCVLG5";
    const ACCOUNT: &str = "GAMX62ZD4FWIKMWGVPEDR6WNL2TYTPQMO2ZJEAZUAON7VCZ5G2GWDF7W";
    const OTHER_ACCOUNT: &str = "GBCQRID2VFAXA7Z6WLNZJSEJPKALFQIZOR3LNXRBHLBHHX35Q3CP6J7I";
    const ISSUER: &str = "GA5ZSEJYB37JRC5AVCIA5MOP4RHTM335X2KGX3IHOJAPP5RE34K4KZVN";

    /// The shipped outbox defaults: 10s base, 300s cap, 8 attempts.
    const DEFAULT_OUTBOX: OutboxSchedule = OutboxSchedule {
        base_secs: 10,
        max_secs: 300,
        max_attempts: 8,
    };

    fn base() -> HashMap<&'static str, &'static str> {
        HashMap::from([
            ("STELLAR_ENABLED", "true"),
            ("STELLAR_HORIZON_URL", "https://horizon-testnet.stellar.org"),
            ("STELLAR_NETWORK", "testnet"),
            ("STELLAR_PLATFORM_ACCOUNT", ACCOUNT),
            ("STELLAR_USDC_ISSUER", ISSUER),
        ])
    }

    fn with_payouts() -> HashMap<&'static str, &'static str> {
        let mut map = base();
        map.insert("STELLAR_SIGNING_KEY", SEED);
        map.insert("STELLAR_WITHDRAWAL_FEE_USD", "1.00");
        map
    }

    fn run(
        map: HashMap<&'static str, &'static str>,
        environment: Environment,
    ) -> Result<Option<StellarSettings>, ConfigError> {
        build(
            &|key: &str| map.get(key).map(|v| v.to_string()),
            environment,
            &DEFAULT_OUTBOX,
        )
    }

    fn error_of(map: HashMap<&'static str, &'static str>, environment: Environment) -> String {
        run(map, environment).expect_err("refused").to_string()
    }

    #[test]
    fn the_rail_is_off_unless_enabled_and_that_is_not_an_error() {
        assert!(run(HashMap::new(), Environment::Development)
            .unwrap()
            .is_none());
        let off = HashMap::from([("STELLAR_ENABLED", "false")]);
        assert!(run(off, Environment::Production).unwrap().is_none());
    }

    #[test]
    fn a_value_set_while_the_rail_is_off_is_refused_as_a_probable_typo() {
        let mut map = HashMap::from([("STELLAR_PLATFORM_ACCOUNT", ACCOUNT)]);
        assert!(error_of(map.clone(), Environment::Development).contains("STELLAR_ENABLED"));

        // The classic: enabled with a typo, so everything else is "stray".
        map.insert("STELLAR_ENABLED", "ture");
        assert!(error_of(map, Environment::Development).contains("STELLAR_ENABLED"));
    }

    #[test]
    fn a_deposit_only_rail_needs_no_key_and_no_fee() {
        let settings = run(base(), Environment::Development).unwrap().unwrap();

        assert!(settings.payouts.is_none(), "it can receive but not send");
        assert_eq!(settings.network, StellarNetwork::Testnet);
        assert_eq!(settings.network_fee_stroops, 100);
        assert_eq!(settings.tx_validity_secs, 120);
        assert_eq!(settings.deposit_poll_interval_secs, 5);
    }

    #[test]
    fn a_full_rail_carries_the_key_and_the_fee() {
        let settings = run(with_payouts(), Environment::Development)
            .unwrap()
            .unwrap();
        let payouts = settings.payouts.expect("payouts on");

        assert_eq!(payouts.withdrawal_fee_usd, rust_decimal::dec!(1.00));
        assert_eq!(payouts.signing_key.expose_secret(), SEED);
    }

    #[test]
    fn the_signing_key_never_reaches_a_log_through_debug() {
        let settings = run(with_payouts(), Environment::Development)
            .unwrap()
            .unwrap();
        let printed = format!("{settings:?}");

        assert!(!printed.contains(SEED), "{printed}");
        assert!(printed.contains("REDACTED"));
    }

    #[test]
    fn the_key_and_the_fee_come_together_or_not_at_all() {
        let mut key_only = base();
        key_only.insert("STELLAR_SIGNING_KEY", SEED);
        assert!(error_of(key_only, Environment::Development).contains("STELLAR_WITHDRAWAL_FEE_USD"));

        let mut fee_only = base();
        fee_only.insert("STELLAR_WITHDRAWAL_FEE_USD", "1.00");
        assert!(error_of(fee_only, Environment::Development).contains("STELLAR_SIGNING_KEY"));
    }

    #[test]
    fn every_value_that_moves_money_is_required() {
        for key in [
            "STELLAR_HORIZON_URL",
            "STELLAR_NETWORK",
            "STELLAR_PLATFORM_ACCOUNT",
            "STELLAR_USDC_ISSUER",
        ] {
            let mut map = base();
            map.remove(key);
            assert!(
                error_of(map, Environment::Development).contains(key),
                "{key}"
            );
        }
    }

    #[test]
    fn a_key_for_a_different_account_fails_the_boot() {
        let mut map = with_payouts();
        map.insert("STELLAR_PLATFORM_ACCOUNT", OTHER_ACCOUNT);

        let message = error_of(map, Environment::Development);

        assert!(message.contains("STELLAR_SIGNING_KEY"), "{message}");
        assert!(!message.contains(SEED), "the error must not echo the seed");
    }

    #[test]
    fn something_that_is_not_a_seed_is_refused_without_echoing_it() {
        let mut map = with_payouts();
        map.insert("STELLAR_SIGNING_KEY", ACCOUNT); // a public key pasted into the secret field

        let message = error_of(map, Environment::Development);

        assert!(message.contains("STELLAR_SIGNING_KEY"));
    }

    #[test]
    fn a_placeholder_signing_key_is_refused_like_every_other_secret() {
        let mut map = with_payouts();
        map.insert(
            "STELLAR_SIGNING_KEY",
            "REPLACE_WITH_THE_REAL_STELLAR_SEED_HERE",
        );
        assert!(error_of(map, Environment::Development).contains("STELLAR_SIGNING_KEY"));
    }

    #[test]
    fn mainnet_is_only_for_production_and_testnet_never_is() {
        let mut mainnet = base();
        mainnet.insert("STELLAR_NETWORK", "public");
        mainnet.insert("STELLAR_HORIZON_URL", "https://horizon.stellar.org");
        for environment in [Environment::Development, Environment::Staging] {
            assert!(error_of(mainnet.clone(), environment).contains("production"));
        }
        let settings = run(mainnet, Environment::Production).unwrap().unwrap();
        assert_eq!(settings.network, StellarNetwork::Public);

        assert!(error_of(base(), Environment::Production).contains("testnet"));
    }

    #[test]
    fn production_requires_https() {
        let mut map = base();
        map.insert("STELLAR_NETWORK", "public");
        map.insert("STELLAR_HORIZON_URL", "http://horizon.stellar.org");
        assert!(error_of(map, Environment::Production).contains("https"));
    }

    #[test]
    fn an_address_must_be_a_real_account_id_checksum_included() {
        let mut bad_shape = base();
        bad_shape.insert("STELLAR_PLATFORM_ACCOUNT", "not-an-address");
        assert!(error_of(bad_shape, Environment::Development).contains("STELLAR_PLATFORM_ACCOUNT"));

        // Right shape, wrong checksum.
        let mut bad_checksum = base();
        bad_checksum.insert(
            "STELLAR_USDC_ISSUER",
            "GA5ZSEJYB37JRC5AVCIA5MOP4RHTM335X2KGX3IHOJAPP5RE34K4KZVA",
        );
        assert!(error_of(bad_checksum, Environment::Development).contains("STELLAR_USDC_ISSUER"));
    }

    #[test]
    fn the_issuer_cannot_be_the_platform_account() {
        let mut map = base();
        map.insert("STELLAR_USDC_ISSUER", ACCOUNT);
        assert!(error_of(map, Environment::Development).contains("STELLAR_USDC_ISSUER"));
    }

    #[test]
    fn a_bad_fee_fails_the_boot() {
        for (fee, expect) in [
            ("-1", "negative"),
            ("abc", "decimal"),
            ("1.00001", "four decimal"),
        ] {
            let mut map = with_payouts();
            map.insert("STELLAR_WITHDRAWAL_FEE_USD", fee);
            assert!(
                error_of(map, Environment::Development).contains(expect),
                "{fee}"
            );
        }
        // Zero is allowed: a free tier is a decision, and it has to be written down.
        let mut free = with_payouts();
        free.insert("STELLAR_WITHDRAWAL_FEE_USD", "0");
        assert!(run(free, Environment::Development).is_ok());
    }

    #[test]
    fn numeric_settings_are_range_checked() {
        for (key, value) in [
            ("STELLAR_TX_VALIDITY_SECS", "5"),
            ("STELLAR_TX_VALIDITY_SECS", "100000"),
            ("STELLAR_NETWORK_FEE_STROOPS", "10"),
            ("STELLAR_DEPOSIT_POLL_INTERVAL_SECS", "0"),
            ("STELLAR_MAX_PAGES_PER_POLL", "0"),
        ] {
            let mut map = base();
            map.insert(key, value);
            assert!(
                error_of(map, Environment::Development).contains(key),
                "{key}={value}"
            );
        }
    }

    #[test]
    fn the_shipped_outbox_defaults_outlast_a_payouts_window() {
        // 10 + 20 + 40 + 80 + 160 + 300 + 300 = 910s against 120 + 120.
        assert_eq!(outbox_budget_secs(&DEFAULT_OUTBOX), 910);
        assert!(run(with_payouts(), Environment::Development).is_ok());
    }

    #[test]
    fn retry_settings_that_give_up_inside_the_window_are_refused_when_sending_is_on() {
        let impatient = OutboxSchedule {
            base_secs: 5,
            max_secs: 20,
            max_attempts: 3, // 5 + 10 = 15s
        };
        let get = |key: &str| with_payouts().get(key).map(|v| v.to_string());

        let refused = build(&get, Environment::Development, &impatient).expect_err("refused");

        assert!(refused.to_string().contains("OUTBOX_BACKOFF"), "{refused}");
    }

    #[test]
    fn the_same_impatient_retry_settings_are_fine_when_nothing_is_sent() {
        let impatient = OutboxSchedule {
            base_secs: 5,
            max_secs: 20,
            max_attempts: 3,
        };
        let get = |key: &str| base().get(key).map(|v| v.to_string());

        assert!(build(&get, Environment::Development, &impatient).is_ok());
    }

    #[test]
    fn the_budget_mirrors_how_the_backoff_actually_schedules() {
        // One attempt: no retry at all. Two: one retry after `base`.
        let sched = |attempts| OutboxSchedule {
            base_secs: 10,
            max_secs: 300,
            max_attempts: attempts,
        };
        assert_eq!(outbox_budget_secs(&sched(1)), 0);
        assert_eq!(outbox_budget_secs(&sched(2)), 10);
        assert_eq!(outbox_budget_secs(&sched(3)), 30);
        // The cap bites: 10, 20, 40, 80, 160, 300, 300, 300.
        assert_eq!(outbox_budget_secs(&sched(9)), 1_210);
    }
}
