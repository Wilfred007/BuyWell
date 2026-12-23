//! Horizon payment records → [`StellarObservedPayment`].
//!
//! Shape verified against Horizon's own documentation for
//! `GET /accounts/{id}/payments` with `join=transactions`: a record carries
//! `id`, `paging_token`, `type`, `created_at`, `transaction_hash`,
//! `transaction_successful`, `from`, `to`, `amount`, the delivered asset as
//! `asset_type`/`asset_code`/`asset_issuer`, and — with the join — the whole
//! `transaction`, memo included.
//!
//! # What is and is not a deposit
//!
//! `/payments` is the account's whole operation history, not only what it
//! received: its own outgoing payments, account creations, merges and contract
//! calls are all in the list. Three operation types move an asset **to** an
//! account — `payment`, and the two path payments, whose `amount` and asset are
//! always what the **destination** got. Everything else is [`Parsed::NotADeposit`],
//! and so is a payment whose `to` is somebody else's.
//!
//! The distinction between that and an error is deliberate. A record that *is* a
//! payment to us but cannot be understood is an `Err`: skipping it would be a
//! deposit nobody sees, and the feed's contract is that this fails loudly.

use chrono::{DateTime, Utc};
use kudicall_domain::error::DomainError;
use kudicall_domain::wallet::entity::StellarObservedPayment;
use kudicall_domain::wallet::value_object::{
    StellarAddress, StellarAsset, StellarMemo, StellarTxHash,
};
use rust_decimal::Decimal;
use serde::Deserialize;
use std::str::FromStr;

/// One record from `_embedded.records`.
#[derive(Debug, Clone, Deserialize)]
pub(super) struct RawPayment {
    pub id: String,
    pub paging_token: String,
    #[serde(rename = "type")]
    pub kind: String,
    /// RFC 3339, e.g. `2026-07-01T10:00:00Z`. Kept as text and parsed by
    /// [`RawPayment::created_at`]: `chrono`'s serde support is not enabled
    /// workspace-wide and one adapter is not reason to turn it on for all.
    pub created_at: String,
    // Everything below is absent on operation types that are not payments, so all
    // optional here and required only once the type says it is one.
    pub transaction_hash: Option<String>,
    pub transaction_successful: Option<bool>,
    pub from: Option<String>,
    pub to: Option<String>,
    pub amount: Option<String>,
    pub asset_type: Option<String>,
    pub asset_code: Option<String>,
    pub asset_issuer: Option<String>,
    pub transaction: Option<RawTransaction>,
}

impl RawPayment {
    /// When the ledger that closed this operation closed.
    pub(super) fn created_at(&self) -> Result<DateTime<Utc>, DomainError> {
        DateTime::parse_from_rfc3339(&self.created_at)
            .map(|at| at.with_timezone(&Utc))
            .map_err(|_| {
                DomainError::Storage(format!(
                    "horizon payment {}: `created_at` is not a timestamp",
                    self.id
                ))
            })
    }
}

/// The `transaction` Horizon embeds when asked to `join=transactions`.
#[derive(Debug, Clone, Deserialize)]
pub(super) struct RawTransaction {
    pub memo_type: String,
    pub memo: Option<String>,
}

/// What a record turned out to be.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Parsed {
    /// A payment to the platform account.
    Deposit(Box<StellarObservedPayment>),
    /// Anything else: another operation type, or a payment to someone else.
    NotADeposit,
}

/// The operation types that deliver an asset to a destination account.
const PAYMENT_TYPES: [&str; 3] = [
    "payment",
    "path_payment_strict_receive",
    "path_payment_strict_send",
];

/// A Stellar operation id (a TOID) packs `ledger << 32 | transaction << 12 | op`,
/// the low 12 bits being the operation's 1-based position in its transaction.
const OP_ORDER_MASK: u64 = 0xFFF;

/// Parse `raw`, returning [`Parsed::Deposit`] only for a payment to `account`.
pub(super) fn parse(raw: &RawPayment, account: &StellarAddress) -> Result<Parsed, DomainError> {
    if !PAYMENT_TYPES.contains(&raw.kind.as_str()) {
        return Ok(Parsed::NotADeposit);
    }
    let fail = |what: &str| DomainError::Storage(format!("horizon payment {}: {what}", raw.id));

    // Whose it is comes first, and by plain string equality: `account` came from our
    // own configuration and was checksummed there. Verifying a *foreign* `to` would
    // make some other account's malformed address — our own outgoing payment's, say
    // — an error that blocks the whole feed.
    let to = raw.to.as_deref().ok_or_else(|| fail("no `to`"))?;
    if to != account.as_str() {
        return Ok(Parsed::NotADeposit);
    }

    let source = checked_address(raw.from.as_deref().ok_or_else(|| fail("no `from`"))?)?;
    let tx_hash = StellarTxHash::parse(
        raw.transaction_hash
            .as_deref()
            .ok_or_else(|| fail("no `transaction_hash`"))?,
    )?;

    let op_id: u64 = raw.id.parse().map_err(|_| fail("`id` is not a number"))?;
    let op_order = op_id & OP_ORDER_MASK;
    // Positions are 1-based; zero would mean the id is not an operation id.
    let op_index = op_order
        .checked_sub(1)
        .ok_or_else(|| fail("`id` has no operation position"))? as u32;

    let amount = Decimal::from_str(raw.amount.as_deref().ok_or_else(|| fail("no `amount`"))?)
        .map_err(|_| fail("`amount` is not a decimal"))?;

    let asset = match raw.asset_type.as_deref() {
        Some("native") => StellarAsset::Native,
        Some("credit_alphanum4" | "credit_alphanum12") => StellarAsset::credit(
            raw.asset_code
                .as_deref()
                .ok_or_else(|| fail("no `asset_code`"))?,
            checked_address(
                raw.asset_issuer
                    .as_deref()
                    .ok_or_else(|| fail("no `asset_issuer`"))?,
            )?,
        )?,
        _ => return Err(fail("unknown `asset_type`")),
    };

    let transaction = raw
        .transaction
        .as_ref()
        .ok_or_else(|| fail("no embedded `transaction` (was `join=transactions` sent?)"))?;
    let memo = StellarMemo::from_horizon(&transaction.memo_type, transaction.memo.as_deref())?;

    let successful = raw
        .transaction_successful
        .ok_or_else(|| fail("no `transaction_successful`"))?;

    Ok(Parsed::Deposit(Box::new(StellarObservedPayment::new(
        tx_hash,
        op_index,
        raw.paging_token.clone(),
        source,
        account.clone(),
        asset,
        amount,
        memo,
        raw.created_at()?,
        successful,
    )?)))
}

/// An address whose strkey checksum has been verified.
///
/// Only the G-account form is accepted. A muxed (`M…`) destination is refused
/// rather than unwrapped: unwrapping would credit a payment sent to a sub-account
/// we never issued.
pub fn checked_address(raw: &str) -> Result<StellarAddress, DomainError> {
    stellar_strkey::ed25519::PublicKey::from_string(raw)
        .map_err(|_| DomainError::InvalidStellarAddress)?;
    StellarAddress::parse(raw)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    // Real, checksum-valid account ids.
    const PLATFORM: &str = "GAAZI4TCR3TY5OJHCTJC2A4QSY6CJWJH5IAJTGKIN2ER7LBNVKOCCWN7";
    const SENDER: &str = "GBRPYHIL2CI3FNQ4BXLFMNDLFJUNPU2HY3ZMFSHONUCEOASW7QC7OX2H";
    const ISSUER: &str = "GA5ZSEJYB37JRC5AVCIA5MOP4RHTM335X2KGX3IHOJAPP5RE34K4KZVN";
    const HASH: &str = "3389e9f0f1a65f19736cacf544c2e825313e8447f569233bb8db39aa607c8889";

    fn platform() -> StellarAddress {
        StellarAddress::parse(PLATFORM).unwrap()
    }

    /// Operation id for ledger 100, transaction 1, 1-based operation `op`.
    fn op_id(op: u64) -> String {
        ((100u64 << 32) | (1 << 12) | op).to_string()
    }

    fn record(overrides: serde_json::Value) -> RawPayment {
        let mut base = json!({
            "id": op_id(1),
            "paging_token": op_id(1),
            "type": "payment",
            "type_i": 1,
            "created_at": "2026-07-01T10:00:00Z",
            "transaction_hash": HASH,
            "transaction_successful": true,
            "from": SENDER,
            "to": PLATFORM,
            "amount": "50.0000000",
            "asset_type": "credit_alphanum4",
            "asset_code": "USDC",
            "asset_issuer": ISSUER,
            "transaction": { "memo_type": "id", "memo": "4242", "successful": true }
        });
        for (k, v) in overrides.as_object().unwrap() {
            base[k] = v.clone();
        }
        serde_json::from_value(base).expect("a well-formed fixture")
    }

    fn deposit(raw: &RawPayment) -> StellarObservedPayment {
        match parse(raw, &platform()).expect("parsed") {
            Parsed::Deposit(payment) => *payment,
            Parsed::NotADeposit => panic!("expected a deposit"),
        }
    }

    #[test]
    fn a_usdc_payment_to_the_platform_account_is_a_deposit_with_everything_carried_over() {
        let payment = deposit(&record(json!({})));

        assert_eq!(payment.tx_hash().as_str(), HASH);
        assert_eq!(payment.op_index(), 0, "the first operation is index 0");
        assert_eq!(payment.paging_token(), op_id(1));
        assert_eq!(payment.source().as_str(), SENDER);
        assert_eq!(payment.destination().as_str(), PLATFORM);
        assert!(payment
            .asset()
            .is("USDC", &StellarAddress::parse(ISSUER).unwrap()));
        assert_eq!(payment.amount(), rust_decimal::dec!(50));
        assert_eq!(payment.memo(), &StellarMemo::Id(4242));
        assert!(payment.successful());
    }

    #[test]
    fn the_operation_index_is_the_operation_position_minus_one() {
        assert_eq!(deposit(&record(json!({ "id": op_id(1) }))).op_index(), 0);
        assert_eq!(deposit(&record(json!({ "id": op_id(3) }))).op_index(), 2);
        // Two payments in one transaction are two distinct operations.
        assert_ne!(
            deposit(&record(json!({ "id": op_id(1) }))).reference(),
            deposit(&record(json!({ "id": op_id(2) }))).reference()
        );
    }

    #[test]
    fn a_path_payment_is_a_deposit_of_what_the_destination_received() {
        let payment = deposit(&record(json!({ "type": "path_payment_strict_send" })));
        assert_eq!(payment.amount(), rust_decimal::dec!(50));
    }

    #[test]
    fn lumens_parse_as_native_so_decide_can_refuse_them_with_a_reason() {
        let payment = deposit(&record(json!({
            "asset_type": "native", "asset_code": null, "asset_issuer": null
        })));
        assert_eq!(payment.asset(), &StellarAsset::Native);
    }

    #[test]
    fn a_failed_transaction_is_still_parsed_so_it_can_be_recorded() {
        let payment = deposit(&record(json!({ "transaction_successful": false })));
        assert!(!payment.successful());
    }

    #[test]
    fn a_missing_or_text_memo_is_carried_faithfully() {
        let none = deposit(&record(json!({
            "transaction": { "memo_type": "none" }
        })));
        assert_eq!(none.memo(), &StellarMemo::None);

        let text = deposit(&record(json!({
            "transaction": { "memo_type": "text", "memo": "hello" }
        })));
        assert_eq!(text.memo(), &StellarMemo::Text("hello".into()));
    }

    #[test]
    fn our_own_outgoing_payment_is_not_a_deposit() {
        let outgoing = record(json!({ "from": PLATFORM, "to": SENDER }));
        assert_eq!(parse(&outgoing, &platform()).unwrap(), Parsed::NotADeposit);
    }

    #[test]
    fn operations_that_are_not_payments_are_skipped_whatever_else_they_carry() {
        for kind in [
            "create_account",
            "account_merge",
            "invoke_host_function",
            "change_trust",
        ] {
            let raw = record(json!({ "type": kind }));
            assert_eq!(
                parse(&raw, &platform()).unwrap(),
                Parsed::NotADeposit,
                "{kind}"
            );
        }
        // A minimal non-payment record, with none of the payment fields at all.
        let bare: RawPayment = serde_json::from_value(json!({
            "id": op_id(1), "paging_token": op_id(1),
            "type": "bump_sequence", "created_at": "2026-07-01T10:00:00Z"
        }))
        .unwrap();
        assert_eq!(parse(&bare, &platform()).unwrap(), Parsed::NotADeposit);
    }

    #[test]
    fn a_payment_to_us_that_cannot_be_understood_is_an_error_not_a_skip() {
        let cases = [
            json!({ "amount": "lots" }),
            json!({ "amount": null }),
            json!({ "transaction_hash": "nope" }),
            json!({ "transaction": null }),
            json!({ "asset_type": "credit_alphanum4", "asset_issuer": null }),
            json!({ "asset_type": "wat" }),
            json!({ "id": "not-a-number" }),
            json!({ "transaction": { "memo_type": "id", "memo": "abc" } }),
            json!({ "amount": "0.0000000" }),
        ];
        for overrides in cases {
            let raw = record(overrides.clone());
            assert!(parse(&raw, &platform()).is_err(), "{overrides}");
        }
    }

    #[test]
    fn an_address_with_a_bad_checksum_is_refused_even_if_well_shaped() {
        // Last character changed: right shape, wrong CRC.
        let forged = format!("{}A", &SENDER[..55]);
        assert!(StellarAddress::parse(&forged).is_ok(), "shape alone passes");
        assert!(parse(&record(json!({ "from": forged })), &platform()).is_err());
    }

    #[test]
    fn a_muxed_destination_is_never_mistaken_for_ours() {
        // Horizon reports `to` as the plain G-account and the muxed form separately,
        // so this should not occur — but if it does, an `M…` string is not our
        // address and must not be unwrapped into one and credited.
        let muxed = "MA7QYNF7SOWQ3GLR2BGMZEHXAVIRZA4KVWLTJJFC7MGXUA74P7UJVAAAAAAAAAAAAAJLK";
        let raw = record(json!({ "to": muxed }));
        assert_eq!(parse(&raw, &platform()).unwrap(), Parsed::NotADeposit);
    }
}
