//! The [`LedgerTransactionId`] and [`IdempotencyKey`] newtypes.

use crate::id::macros::newtype_id;

newtype_id! {
    /// Unique identifier for a ledger transaction — one balanced set of entries.
    LedgerTransactionId
}

newtype_id! {
    /// A client-generated idempotency key (UUID v4) for a money-mutating
    /// request. The client sends it in the `Idempotency-Key` header; the server
    /// parses and stores it so a retried request does not move money twice.
    ///
    /// Provider-driven movements have no client to send one. For those, see
    /// [`IdempotencyKey::derive`].
    IdempotencyKey
}

/// The namespace for keys derived from a payment provider's own reference.
///
/// A fixed, arbitrary UUID: its only job is to keep derived keys from colliding
/// with anything else that might one day be hashed into a UUID v5. It must never
/// change — every previously derived key depends on it.
const PROVIDER_REFERENCE_NAMESPACE: uuid::Uuid =
    uuid::uuid!("6f9a1e2c-3b4d-5a6e-8f70-112233445566");

impl IdempotencyKey {
    /// Derive the key for a provider-driven movement from the provider's own
    /// reference.
    ///
    /// A webhook has no `Idempotency-Key` header — there is no client to send
    /// one — but a provider *does* redeliver, and every redelivery names the
    /// same reference. Hashing `(provider, reference)` into a UUID v5 makes the
    /// key deterministic, so a redelivered event produces the same key and the
    /// unique index on `ledger_transactions.idempotency_key` refuses the second
    /// credit on its own. That is the point: the ledger's guard does not depend
    /// on the webhook layer having claimed correctly first.
    ///
    /// The same reference from two different providers derives two different
    /// keys, because the provider name is part of the input.
    pub fn derive(provider: &str, reference: &str) -> Self {
        // A separator that cannot appear in either field would be better still,
        // but neither is free-form: providers issue references, and the provider
        // name comes from a closed set in our own code.
        let name = format!("{provider}:{reference}");
        Self::from_uuid(uuid::Uuid::new_v5(
            &PROVIDER_REFERENCE_NAMESPACE,
            name.as_bytes(),
        ))
    }
}

#[cfg(test)]
mod derive_tests {
    use super::*;

    #[test]
    fn the_same_reference_always_derives_the_same_key() {
        // The whole point: a redelivered webhook must not produce a second key.
        assert_eq!(
            IdempotencyKey::derive("paystack", "T123456789"),
            IdempotencyKey::derive("paystack", "T123456789")
        );
    }

    #[test]
    fn different_references_derive_different_keys() {
        assert_ne!(
            IdempotencyKey::derive("paystack", "T123456789"),
            IdempotencyKey::derive("paystack", "T987654321")
        );
    }

    #[test]
    fn the_provider_is_part_of_the_identity() {
        // Two providers can legitimately issue the same reference string.
        assert_ne!(
            IdempotencyKey::derive("paystack", "REF-1"),
            IdempotencyKey::derive("monnify", "REF-1")
        );
    }

    #[test]
    fn a_derived_key_is_stable_across_builds() {
        // Pinned so a refactor cannot silently change the namespace or the
        // input format: every key ever derived before that change would stop
        // matching, and a redelivery would credit a wallet twice.
        assert_eq!(
            IdempotencyKey::derive("paystack", "T123456789").to_string(),
            "fc3880ae-d092-5509-8d78-33890a129309"
        );
    }
}
