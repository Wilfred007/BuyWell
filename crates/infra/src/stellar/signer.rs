//! Signing for Stellar transactions.
//!
//! A trait, so the key's custody is a decision the composition root makes and not
//! one baked into the sender. Today's implementation holds an Ed25519 seed in memory
//! ([`SecretKeySigner`]); a KMS- or HSM-backed one slots in behind the same two
//! methods without touching anything that builds or sends a transaction.

use ed25519_dalek::{Signer as _, SigningKey};
use kudicall_common::SecretString;
use kudicall_domain::wallet::value_object::StellarAddress;

/// Signs transaction hashes for one account.
pub trait TransactionSigner: Send + Sync {
    /// The 32-byte Ed25519 public key whose signatures this produces.
    fn public_key(&self) -> [u8; 32];

    /// Sign `message` — for Stellar, the 32-byte transaction hash.
    fn sign(&self, message: &[u8]) -> [u8; 64];
}

/// Why a signer could not be built.
///
/// Never carries the seed, or any part of it: these messages reach logs.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum SignerError {
    /// The configured value is not a Stellar secret seed (`S…`, with a valid checksum).
    #[error("the stellar signing key is not a valid secret seed")]
    InvalidSeed,
    /// The seed is valid but belongs to a different account than the platform's.
    ///
    /// Caught at startup because the alternative is discovering it on the first
    /// payout: a transaction signed by the wrong key is rejected by the network, and
    /// by then a user's money is reserved against it.
    #[error("the stellar signing key does not belong to the configured platform account")]
    WrongAccount,
}

/// A signer holding an Ed25519 key in memory.
///
/// # Custody
///
/// This is the weakest arrangement offered and the simplest: the seed is configuration,
/// loaded once, and lives in this process. Anyone who can read the process's memory or
/// its environment can spend the platform's USDC. It is acceptable for a first release
/// with a limited float, and the account should hold only what a day or two of
/// withdrawals needs, topped up from cold storage. A KMS-backed [`TransactionSigner`]
/// is the upgrade when the float outgrows that.
///
/// The key material is scrubbed when this is dropped (`ed25519-dalek`'s `zeroize`
/// support), and the type has no `Debug` that could print it.
pub struct SecretKeySigner {
    key: SigningKey,
}

impl SecretKeySigner {
    /// Build a signer from a configured secret seed, checking it belongs to `account`.
    ///
    /// # Errors
    ///
    /// - [`SignerError::InvalidSeed`] if `seed` is not a well-formed `S…` secret seed.
    /// - [`SignerError::WrongAccount`] if its public key is not `account`.
    pub fn from_seed(seed: &SecretString, account: &StellarAddress) -> Result<Self, SignerError> {
        let private = stellar_strkey::ed25519::PrivateKey::from_string(seed.expose_secret())
            .map_err(|_| SignerError::InvalidSeed)?;
        let key = SigningKey::from_bytes(&private.0);

        let derived =
            stellar_strkey::ed25519::PublicKey(key.verifying_key().to_bytes()).to_string();
        if derived != account.as_str() {
            return Err(SignerError::WrongAccount);
        }
        Ok(Self { key })
    }
}

impl TransactionSigner for SecretKeySigner {
    fn public_key(&self) -> [u8; 32] {
        self.key.verifying_key().to_bytes()
    }

    fn sign(&self, message: &[u8]) -> [u8; 64] {
        self.key.sign(message).to_bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signature, Verifier};

    /// A throwaway keypair, generated for these tests and holding nothing.
    fn keypair(seed_byte: u8) -> (SecretString, StellarAddress) {
        let seed = stellar_strkey::ed25519::PrivateKey([seed_byte; 32]);
        let public = SigningKey::from_bytes(&seed.0).verifying_key().to_bytes();
        (
            SecretString::validated(
                "STELLAR_SIGNING_KEY",
                seed.as_unredacted().to_string().as_str(),
            )
            .expect("a long enough, non-placeholder value"),
            StellarAddress::parse(&stellar_strkey::ed25519::PublicKey(public).to_string()).unwrap(),
        )
    }

    #[test]
    fn a_seed_for_the_configured_account_builds_a_signer_that_signs_verifiably() {
        let (seed, account) = keypair(7);

        let signer = SecretKeySigner::from_seed(&seed, &account).expect("matches");
        let signature = Signature::from_bytes(&signer.sign(b"a transaction hash"));

        let public = ed25519_dalek::VerifyingKey::from_bytes(&signer.public_key()).unwrap();
        assert!(public.verify(b"a transaction hash", &signature).is_ok());
        assert!(public.verify(b"something else", &signature).is_err());
    }

    #[test]
    fn a_seed_for_a_different_account_is_refused_at_startup() {
        let (seed, _) = keypair(7);
        let (_, other_account) = keypair(8);

        assert_eq!(
            SecretKeySigner::from_seed(&seed, &other_account).err(),
            Some(SignerError::WrongAccount)
        );
    }

    #[test]
    fn anything_that_is_not_a_secret_seed_is_refused_without_echoing_it() {
        let (_, account) = keypair(7);
        for bad in [
            // A public key pasted where the seed belongs.
            account.as_str().to_string(),
            // Right shape, wrong checksum.
            format!("S{}", "A".repeat(55)),
            "this is definitely not a stellar seed at all".to_string(),
        ] {
            let seed = SecretString::validated("STELLAR_SIGNING_KEY", &bad)
                .expect("long enough to pass the secret-handling gate");
            let error = SecretKeySigner::from_seed(&seed, &account)
                .err()
                .expect("refused");

            assert_eq!(error, SignerError::InvalidSeed, "{bad}");
            assert!(
                !error.to_string().contains(&bad),
                "the message must not echo the value"
            );
        }
    }
}
