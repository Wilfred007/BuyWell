//! Building and signing a Stellar USDC payment transaction.
//!
//! Pure: no network, no clock, no storage. Everything that varies — sequence number,
//! time window, fee — is an input, so the same inputs produce the **same bytes**.
//! Ed25519 signatures are deterministic, which makes this a function: build it twice
//! and you have the same transaction with the same hash, not two payments.
//!
//! Nothing here serialises XDR by hand and nothing re-derives the hash that gets
//! signed. Encoding is `stellar-xdr`'s, and the signature payload — the network id,
//! the envelope-type tag and the transaction, in the network's own layout — is
//! `Transaction::hash`, from the same crate. The one calculation that has to be
//! exactly right is the one this file does not write.

use ed25519_dalek::Verifier as _;
use kudicall_common::Money;
use kudicall_domain::error::DomainError;
use kudicall_domain::wallet::value_object::{StellarMemo, StellarTxHash};
use rust_decimal::prelude::ToPrimitive;
use rust_decimal::Decimal;
use sha2::{Digest, Sha256};
use stellar_xdr::{
    AccountId, AlphaNum4, Asset, AssetCode4, DecoratedSignature, Limits, Memo, MuxedAccount,
    Operation, OperationBody, PaymentOp, Preconditions, PublicKey, SequenceNumber, Signature,
    SignatureHint, TimeBounds, TimePoint, Transaction, TransactionEnvelope, TransactionExt,
    TransactionV1Envelope, Uint256, VecM, WriteXdr,
};

use super::signer::TransactionSigner;

/// Stellar amounts are integers of 10⁻⁷ units ("stroops").
const STROOPS_PER_UNIT: i64 = 10_000_000;

/// Everything that determines the transaction.
pub(super) struct PaymentSpec<'a> {
    /// The paying account's sequence number **for this transaction** — one more than
    /// the account's current one.
    pub sequence: i64,
    /// The fee for the whole transaction, in stroops.
    pub fee_stroops: u32,
    /// The ledger close time after which this transaction can no longer apply, as a
    /// Unix timestamp. This is what turns "might still apply" into "never will".
    pub max_time: u64,
    /// The memo to send.
    pub memo: &'a StellarMemo,
    /// The recipient's 32-byte public key.
    pub destination: [u8; 32],
    /// The asset code. Only 4-character codes are supported (`USDC`).
    pub asset_code: &'a str,
    /// The asset issuer's 32-byte public key.
    pub asset_issuer: [u8; 32],
    /// How much to send, in USD (= USDC).
    pub amount: Money,
    /// The network's passphrase, which separates mainnet from testnet: a transaction
    /// signed for one is invalid on the other.
    pub network_passphrase: &'a str,
}

/// A signed transaction, ready to submit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SignedPayment {
    /// The transaction's hash — its identity on the ledger.
    pub hash: StellarTxHash,
    /// The signed envelope, base64 XDR.
    pub envelope_xdr: String,
}

/// Any encoding or signing failure is the same thing to the caller: this payment cannot
/// be built. Generic so it serves every error type the steps below produce.
fn invalid<E>(_: E) -> DomainError {
    DomainError::InvalidStellarPayment
}

/// Convert a USD amount to stroops.
///
/// # Errors
///
/// [`DomainError::InvalidStellarPayment`] if the amount is not positive, or does not
/// fit an `i64` of stroops.
pub(super) fn to_stroops(amount: Money) -> Result<i64, DomainError> {
    let stroops = amount.amount() * Decimal::from(STROOPS_PER_UNIT);
    // `Money` carries at most four decimal places, so this is always whole; a
    // fractional result would mean the scale bound was bypassed, and sending a
    // rounded amount of someone's money is not a way to find that out.
    if stroops <= Decimal::ZERO || stroops.fract() != Decimal::ZERO {
        return Err(DomainError::InvalidStellarPayment);
    }
    stroops.to_i64().ok_or(DomainError::InvalidStellarPayment)
}

/// Build the transaction and sign it.
///
/// # Errors
///
/// [`DomainError::InvalidStellarPayment`] for an amount that cannot be expressed, an
/// asset code that is not 4 characters, or a text memo that cannot be encoded.
pub(super) fn build_and_sign(
    spec: &PaymentSpec<'_>,
    signer: &dyn TransactionSigner,
) -> Result<SignedPayment, DomainError> {
    let asset_code: [u8; 4] = spec
        .asset_code
        .as_bytes()
        .try_into()
        .map_err(|_| DomainError::InvalidStellarPayment)?;

    let payment = PaymentOp {
        destination: MuxedAccount::Ed25519(Uint256(spec.destination)),
        asset: Asset::CreditAlphanum4(AlphaNum4 {
            asset_code: AssetCode4(asset_code),
            issuer: AccountId(PublicKey::PublicKeyTypeEd25519(Uint256(spec.asset_issuer))),
        }),
        amount: to_stroops(spec.amount)?,
    };

    let memo = match spec.memo {
        StellarMemo::None => Memo::None,
        StellarMemo::Id(id) => Memo::Id(*id),
        StellarMemo::Text(text) => Memo::Text(text.as_str().try_into().map_err(invalid)?),
        // A destination never carries these (see `StellarPayoutDestination`), so
        // reaching here means a caller bypassed it. Refuse rather than guess.
        StellarMemo::Hash(_) | StellarMemo::Return(_) => {
            return Err(DomainError::InvalidStellarPayment)
        }
    };

    let transaction = Transaction {
        source_account: MuxedAccount::Ed25519(Uint256(signer.public_key())),
        fee: spec.fee_stroops,
        seq_num: SequenceNumber(spec.sequence),
        cond: Preconditions::Time(TimeBounds {
            min_time: TimePoint(0),
            max_time: TimePoint(spec.max_time),
        }),
        memo,
        operations: vec![Operation {
            source_account: None,
            body: OperationBody::Payment(payment),
        }]
        .try_into()
        .map_err(invalid)?,
        ext: TransactionExt::V0,
    };

    sign_transaction(transaction, spec.network_passphrase, signer)
}

/// Hash, sign and encode an already-built transaction.
///
/// Split out of [`build_and_sign`] so a test can sign transactions that are not
/// payments (a trustline, to set up a test network) with exactly the code path that
/// signs real ones.
///
/// # Errors
///
/// [`DomainError::InvalidStellarPayment`] if the transaction cannot be encoded or
/// the signer's signature does not verify.
pub(super) fn sign_transaction(
    transaction: Transaction,
    network_passphrase: &str,
    signer: &dyn TransactionSigner,
) -> Result<SignedPayment, DomainError> {
    let network_id: [u8; 32] = Sha256::digest(network_passphrase.as_bytes()).into();
    let hash = transaction.hash(network_id).map_err(invalid)?;

    let public_key = signer.public_key();
    let signature = DecoratedSignature {
        // The last four bytes of the public key tell the network which of an
        // account's signers made this signature.
        hint: SignatureHint([
            public_key[28],
            public_key[29],
            public_key[30],
            public_key[31],
        ]),
        signature: Signature(signer.sign(&hash).to_vec().try_into().map_err(invalid)?),
    };

    let envelope = TransactionEnvelope::Tx(TransactionV1Envelope {
        tx: transaction,
        signatures: VecM::try_from(vec![signature]).map_err(invalid)?,
    });

    // Verified before it is returned, not trusted: a signer that returns bytes that
    // do not verify (a bug, or a misbehaving KMS adapter) would otherwise be found out
    // by the network, after the payout is already reserved and persisted.
    let verifying = ed25519_dalek::VerifyingKey::from_bytes(&public_key).map_err(invalid)?;
    let produced = ed25519_dalek::Signature::from_bytes(&signer.sign(&hash));
    verifying.verify(&hash, &produced).map_err(invalid)?;

    Ok(SignedPayment {
        hash: StellarTxHash::parse(&hex::encode(hash))?,
        envelope_xdr: envelope.to_xdr_base64(Limits::none()).map_err(invalid)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stellar::signer::SecretKeySigner;
    use ed25519_dalek::SigningKey;
    use kudicall_common::{Currency, SecretString};
    use kudicall_domain::wallet::value_object::StellarAddress;
    use rust_decimal::dec;
    use stellar_xdr::ReadXdr;

    const TESTNET: &str = "Test SDF Network ; September 2015";
    const PUBLIC: &str = "Public Global Stellar Network ; September 2015";

    /// Throwaway, balance-free keys made up for these tests.
    fn signer(seed_byte: u8) -> SecretKeySigner {
        let seed = stellar_strkey::ed25519::PrivateKey([seed_byte; 32]);
        let public = SigningKey::from_bytes(&seed.0).verifying_key().to_bytes();
        let account =
            StellarAddress::parse(&stellar_strkey::ed25519::PublicKey(public).to_string()).unwrap();
        SecretKeySigner::from_seed(
            &SecretString::validated("K", seed.as_unredacted().to_string().as_str()).unwrap(),
            &account,
        )
        .unwrap()
    }

    fn usd(amount: Decimal) -> Money {
        Money::new(amount, Currency::Usd).unwrap()
    }

    fn spec<'a>(memo: &'a StellarMemo, passphrase: &'a str) -> PaymentSpec<'a> {
        PaymentSpec {
            sequence: 1_000,
            fee_stroops: 100,
            max_time: 1_786_000_120,
            memo,
            destination: [9; 32],
            asset_code: "USDC",
            asset_issuer: [5; 32],
            amount: usd(dec!(50.1234)),
            network_passphrase: passphrase,
        }
    }

    fn decode(signed: &SignedPayment) -> TransactionV1Envelope {
        match TransactionEnvelope::from_xdr_base64(&signed.envelope_xdr, Limits::none()).unwrap() {
            TransactionEnvelope::Tx(envelope) => envelope,
            other => panic!("expected a v1 envelope, got {other:?}"),
        }
    }

    #[test]
    fn the_envelope_says_exactly_what_was_asked() {
        let memo = StellarMemo::Id(555);
        let signed = build_and_sign(&spec(&memo, TESTNET), &signer(1)).unwrap();
        let tx = decode(&signed).tx;

        assert_eq!(tx.fee, 100);
        assert_eq!(tx.seq_num, SequenceNumber(1_000));
        assert_eq!(tx.memo, Memo::Id(555));
        assert_eq!(
            tx.source_account,
            MuxedAccount::Ed25519(Uint256(signer(1).public_key()))
        );
        assert_eq!(
            tx.cond,
            Preconditions::Time(TimeBounds {
                min_time: TimePoint(0),
                max_time: TimePoint(1_786_000_120)
            })
        );

        assert_eq!(tx.operations.len(), 1, "one payment and nothing else");
        let OperationBody::Payment(payment) = &tx.operations[0].body else {
            panic!("not a payment");
        };
        assert_eq!(payment.destination, MuxedAccount::Ed25519(Uint256([9; 32])));
        assert_eq!(payment.amount, 501_234_000, "50.1234 USDC in stroops");
        assert_eq!(
            payment.asset,
            Asset::CreditAlphanum4(AlphaNum4 {
                asset_code: AssetCode4(*b"USDC"),
                issuer: AccountId(PublicKey::PublicKeyTypeEd25519(Uint256([5; 32]))),
            })
        );
        assert_eq!(
            tx.operations[0].source_account, None,
            "paid from the transaction's source"
        );
    }

    #[test]
    fn the_signature_verifies_against_the_hash_we_report() {
        let memo = StellarMemo::None;
        let signer = signer(1);
        let signed = build_and_sign(&spec(&memo, TESTNET), &signer).unwrap();
        let envelope = decode(&signed);

        let signature = &envelope.signatures[0];
        let hash = hex::decode(signed.hash.as_str()).unwrap();
        let public = ed25519_dalek::VerifyingKey::from_bytes(&signer.public_key()).unwrap();
        let bytes: [u8; 64] = signature.signature.0.as_slice().try_into().unwrap();
        assert!(public
            .verify(&hash, &ed25519_dalek::Signature::from_bytes(&bytes))
            .is_ok());
        assert_eq!(
            signature.hint.0,
            signer.public_key()[28..32],
            "the hint names the signing key"
        );
        // And the hash is the crate's own, for this network.
        let network_id: [u8; 32] = Sha256::digest(TESTNET.as_bytes()).into();
        assert_eq!(hash, envelope.tx.hash(network_id).unwrap());
    }

    #[test]
    fn the_same_inputs_are_the_same_payment() {
        // The property the whole retry design rests on.
        let memo = StellarMemo::Id(1);
        let a = build_and_sign(&spec(&memo, TESTNET), &signer(1)).unwrap();
        let b = build_and_sign(&spec(&memo, TESTNET), &signer(1)).unwrap();
        assert_eq!(a, b);
    }

    #[test]
    fn any_change_is_a_different_payment() {
        let memo = StellarMemo::Id(1);
        let base = build_and_sign(&spec(&memo, TESTNET), &signer(1)).unwrap();

        let other_seq = PaymentSpec {
            sequence: 1_001,
            ..spec(&memo, TESTNET)
        };
        let other_amount = PaymentSpec {
            amount: usd(dec!(50.1235)),
            ..spec(&memo, TESTNET)
        };
        let other_dest = PaymentSpec {
            destination: [8; 32],
            ..spec(&memo, TESTNET)
        };
        let other_memo_value = StellarMemo::Id(2);
        let other_memo = spec(&other_memo_value, TESTNET);
        let other_time = PaymentSpec {
            max_time: 1_786_000_121,
            ..spec(&memo, TESTNET)
        };

        for (name, changed) in [
            ("sequence", other_seq),
            ("amount", other_amount),
            ("destination", other_dest),
            ("memo", other_memo),
            ("time window", other_time),
        ] {
            let signed = build_and_sign(&changed, &signer(1)).unwrap();
            assert_ne!(signed.hash, base.hash, "{name} must change the hash");
        }
    }

    #[test]
    fn a_transaction_for_one_network_is_not_valid_on_the_other() {
        let memo = StellarMemo::None;
        let testnet = build_and_sign(&spec(&memo, TESTNET), &signer(1)).unwrap();
        let mainnet = build_and_sign(&spec(&memo, PUBLIC), &signer(1)).unwrap();

        assert_ne!(
            testnet.hash, mainnet.hash,
            "the passphrase is part of what is signed"
        );
    }

    #[test]
    fn a_text_memo_is_carried_and_a_hash_memo_is_refused() {
        let text = StellarMemo::Text("order 42".into());
        let signed = build_and_sign(&spec(&text, TESTNET), &signer(1)).unwrap();
        assert_eq!(
            decode(&signed).tx.memo,
            Memo::Text("order 42".try_into().unwrap())
        );

        let hash = StellarMemo::Hash("ab".into());
        assert_eq!(
            build_and_sign(&spec(&hash, TESTNET), &signer(1)),
            Err(DomainError::InvalidStellarPayment)
        );
    }

    #[test]
    fn amounts_convert_to_exact_stroops() {
        assert_eq!(to_stroops(usd(dec!(1))).unwrap(), 10_000_000);
        assert_eq!(to_stroops(usd(dec!(0.0001))).unwrap(), 1_000);
        assert_eq!(to_stroops(usd(dec!(50.1234))).unwrap(), 501_234_000);
        assert_eq!(
            to_stroops(usd(dec!(1_000_000))).unwrap(),
            10_000_000_000_000
        );
    }

    #[test]
    fn nothing_that_is_not_a_positive_amount_becomes_a_payment() {
        assert!(to_stroops(usd(dec!(0))).is_err());
        assert!(to_stroops(usd(dec!(-1))).is_err());
    }

    #[test]
    fn only_four_character_asset_codes_are_supported() {
        let memo = StellarMemo::None;
        for code in ["USD", "USDCX", ""] {
            let bad = PaymentSpec {
                asset_code: code,
                ..spec(&memo, TESTNET)
            };
            assert!(build_and_sign(&bad, &signer(1)).is_err(), "{code:?}");
        }
    }
}
