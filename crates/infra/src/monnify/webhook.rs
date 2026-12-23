//! `MonnifyWebhookGateway`: verifies a Monnify webhook's signature and reads
//! the disbursement (payout) event out of it (P7-11).
//!
//! The envelope shape (`eventType`/`eventData`), the header name
//! (`monnify-signature`), the HMAC scheme, and the disbursement event names
//! are transcribed from the legacy handler
//! (`crates/legacy/src/handlers/payment_handler.rs::monnify_webhook_handler`),
//! the only record of what Monnify actually sends — nothing here is inferred
//! from documentation never run against this merchant account. Legacy reads
//! `eventData.reference` (not `eventData.transactionReference`, which it uses
//! only for its own separate webhook-log idempotency key) to find the
//! withdrawal a disbursement event concerns; this gateway does the same,
//! since `MonnifyPayoutProvider` sends our idempotency key as exactly that
//! field on every dispatch attempt.

use hmac::{Hmac, Mac};
use kudicall_common::SecretString;
use kudicall_domain::error::DomainError;
use kudicall_domain::wallet::port::{
    PaymentProvider, PayoutEvent, PayoutEventKind, PayoutWebhookGateway,
};
use serde::Deserialize;
use sha2::Sha512;

type HmacSha512 = Hmac<Sha512>;

/// Verifies and reads Monnify disbursement webhooks.
///
/// The signature covers the **raw bytes** of the request body, so the caller
/// must hand over exactly what arrived — re-serialising a parsed body changes
/// key order and whitespace, and the signature stops matching for reasons that
/// look like an attack.
pub struct MonnifyWebhookGateway {
    secret_key: SecretString,
}

impl MonnifyWebhookGateway {
    /// Build the gateway from the Monnify secret key.
    pub fn new(secret_key: SecretString) -> Self {
        Self { secret_key }
    }
}

/// Decode a lowercase or uppercase hex string.
///
/// Hand-rolled rather than pulling in a crate for sixteen lines. The ASCII
/// guard matters: slicing a multi-byte character in half panics.
fn decode_hex(input: &str) -> Option<Vec<u8>> {
    if !input.is_ascii() || !input.len().is_multiple_of(2) || input.is_empty() {
        return None;
    }
    (0..input.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&input[index..index + 2], 16).ok())
        .collect()
}

#[derive(Deserialize)]
struct MonnifyEnvelope {
    #[serde(rename = "eventType")]
    event_type: String,
    #[serde(rename = "eventData")]
    event_data: MonnifyEventData,
}

#[derive(Deserialize)]
struct MonnifyEventData {
    reference: String,
}

impl PayoutWebhookGateway for MonnifyWebhookGateway {
    fn verify_and_read(
        &self,
        raw_body: &[u8],
        signature: &str,
    ) -> Result<PayoutEvent, DomainError> {
        let provided = decode_hex(signature).ok_or(DomainError::InvalidWebhookSignature)?;

        let mut mac = HmacSha512::new_from_slice(self.secret_key.expose_secret().as_bytes())
            .map_err(|_| DomainError::Storage("monnify webhook key rejected".to_string()))?;
        mac.update(raw_body);

        // Constant-time: the MAC does the comparison, so a wrong signature
        // cannot be walked byte by byte through timing.
        mac.verify_slice(&provided)
            .map_err(|_| DomainError::InvalidWebhookSignature)?;

        // Parsed only after the signature holds. An unverified body is not an
        // event, it is a string a stranger sent.
        let envelope: MonnifyEnvelope =
            serde_json::from_slice(raw_body).map_err(|_| DomainError::MalformedWebhookPayload)?;

        if envelope.event_data.reference.is_empty() {
            return Err(DomainError::MalformedWebhookPayload);
        }

        let kind = match envelope.event_type.as_str() {
            "SUCCESSFUL_DISBURSEMENT" => PayoutEventKind::Succeeded,
            "FAILED_DISBURSEMENT" => PayoutEventKind::Failed,
            _ => PayoutEventKind::Other,
        };

        Ok(PayoutEvent {
            provider: PaymentProvider::Monnify,
            reference: envelope.event_data.reference,
            kind,
            event_type: envelope.event_type,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &str = "monnify_test_secret";

    fn gateway() -> MonnifyWebhookGateway {
        MonnifyWebhookGateway::new(SecretString::new(SECRET))
    }

    fn sign(body: &[u8]) -> String {
        let mut mac = HmacSha512::new_from_slice(SECRET.as_bytes()).expect("any key size");
        mac.update(body);
        mac.finalize()
            .into_bytes()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    fn body(event_type: &str, reference: &str) -> Vec<u8> {
        format!(
            r#"{{"eventType":"{event_type}","eventData":{{"reference":"{reference}","transactionReference":"MFY|999"}}}}"#
        )
        .into_bytes()
    }

    #[test]
    fn a_correctly_signed_success_event_is_read() {
        let body = body("SUCCESSFUL_DISBURSEMENT", "kc_withdraw_1");
        let event = gateway()
            .verify_and_read(&body, &sign(&body))
            .expect("a valid event");

        assert_eq!(event.provider, PaymentProvider::Monnify);
        assert_eq!(event.reference, "kc_withdraw_1");
        assert_eq!(event.kind, PayoutEventKind::Succeeded);
        assert_eq!(event.event_type, "SUCCESSFUL_DISBURSEMENT");
    }

    #[test]
    fn a_failed_disbursement_is_read_as_failed() {
        let body = body("FAILED_DISBURSEMENT", "kc_withdraw_2");
        let event = gateway()
            .verify_and_read(&body, &sign(&body))
            .expect("a valid event");
        assert_eq!(event.kind, PayoutEventKind::Failed);
    }

    #[test]
    fn a_wrong_signature_is_refused_before_the_body_is_looked_at() {
        let body = body("SUCCESSFUL_DISBURSEMENT", "kc_withdraw_1");
        let mut tampered = sign(&body);
        // Flip the last hex digit.
        tampered.pop();
        tampered.push('0');

        assert!(matches!(
            gateway().verify_and_read(&body, &tampered),
            Err(DomainError::InvalidWebhookSignature)
        ));
    }

    #[test]
    fn a_body_that_changed_after_signing_is_refused() {
        // The realistic attack: a valid signature from one payload, replayed
        // over a payload naming a different withdrawal.
        let signed = body("SUCCESSFUL_DISBURSEMENT", "kc_withdraw_1");
        let signature = sign(&signed);
        let swapped = body("SUCCESSFUL_DISBURSEMENT", "kc_withdraw_999");

        assert!(matches!(
            gateway().verify_and_read(&swapped, &signature),
            Err(DomainError::InvalidWebhookSignature)
        ));
    }

    #[test]
    fn a_signature_that_is_not_hex_is_refused() {
        let body = body("SUCCESSFUL_DISBURSEMENT", "kc_withdraw_1");
        for bad in ["not-hex", "", "abc", "ábc"] {
            assert!(matches!(
                gateway().verify_and_read(&body, bad),
                Err(DomainError::InvalidWebhookSignature)
            ));
        }
    }

    #[test]
    fn a_verified_but_unreadable_body_is_malformed_not_a_signature_failure() {
        // The distinction matters operationally: one means somebody is
        // knocking, the other means the provider changed their payload.
        let body = br#"{"eventType":"SUCCESSFUL_DISBURSEMENT"}"#.to_vec();
        assert!(matches!(
            gateway().verify_and_read(&body, &sign(&body)),
            Err(DomainError::MalformedWebhookPayload)
        ));
    }

    #[test]
    fn an_empty_reference_is_malformed() {
        let body = body("SUCCESSFUL_DISBURSEMENT", "");
        assert!(matches!(
            gateway().verify_and_read(&body, &sign(&body)),
            Err(DomainError::MalformedWebhookPayload)
        ));
    }

    #[test]
    fn an_unknown_event_type_is_read_but_marked_other() {
        let body = body("SUCCESSFUL_TRANSACTION", "kc_withdraw_1");
        let event = gateway()
            .verify_and_read(&body, &sign(&body))
            .expect("still a valid event");
        assert_eq!(event.kind, PayoutEventKind::Other);
        assert_eq!(event.event_type, "SUCCESSFUL_TRANSACTION");
    }
}
