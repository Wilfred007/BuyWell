//! `PaystackWebhookGateway`: verifies a Paystack webhook's signature and reads
//! the charge event out of it (P7-11).

use hmac::{Hmac, Mac};
use kudicall_common::{Currency, Money, SecretString};
use kudicall_domain::error::DomainError;
use kudicall_domain::wallet::port::{
    ChargeEvent, ChargeEventKind, ChargeWebhookGateway, PaymentProvider,
};
use serde::Deserialize;
use sha2::Sha512;

type HmacSha512 = Hmac<Sha512>;

/// Verifies and reads Paystack collection webhooks.
///
/// The signature covers the **raw bytes** of the request body, so the caller
/// must hand over exactly what arrived — re-serialising a parsed body changes
/// key order and whitespace, and the signature stops matching for reasons that
/// look like an attack.
pub struct PaystackWebhookGateway {
    secret_key: SecretString,
}

impl PaystackWebhookGateway {
    /// Build the gateway from the Paystack secret key.
    pub fn new(secret_key: SecretString) -> Self {
        Self { secret_key }
    }
}

/// Decode a lowercase or uppercase hex string.
///
/// Hand-rolled rather than pulling in a crate for sixteen lines. The ASCII guard
/// matters: slicing a multi-byte character in half panics.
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
struct PaystackEnvelope {
    event: String,
    data: PaystackChargeData,
}

#[derive(Deserialize)]
struct PaystackChargeData {
    reference: String,
    /// Paystack reports money in **minor units** — kobo for naira.
    amount: i64,
    currency: String,
}

impl ChargeWebhookGateway for PaystackWebhookGateway {
    fn verify_and_read(
        &self,
        raw_body: &[u8],
        signature: &str,
    ) -> Result<ChargeEvent, DomainError> {
        let provided = decode_hex(signature).ok_or(DomainError::InvalidWebhookSignature)?;

        let mut mac = HmacSha512::new_from_slice(self.secret_key.expose_secret().as_bytes())
            .map_err(|_| DomainError::Storage("paystack webhook key rejected".to_string()))?;
        mac.update(raw_body);

        // Constant-time: the MAC does the comparison, so a wrong signature
        // cannot be walked byte by byte through timing.
        mac.verify_slice(&provided)
            .map_err(|_| DomainError::InvalidWebhookSignature)?;

        // Parsed only after the signature holds. An unverified body is not an
        // event, it is a string a stranger sent.
        let envelope: PaystackEnvelope =
            serde_json::from_slice(raw_body).map_err(|_| DomainError::MalformedWebhookPayload)?;

        let currency: Currency = envelope
            .data
            .currency
            .parse()
            .map_err(|_| DomainError::MalformedWebhookPayload)?;

        if envelope.data.amount <= 0 {
            return Err(DomainError::MalformedWebhookPayload);
        }

        let kind = match envelope.event.as_str() {
            "charge.success" => ChargeEventKind::Succeeded,
            "charge.failed" => ChargeEventKind::Failed,
            _ => ChargeEventKind::Other,
        };

        Ok(ChargeEvent {
            provider: PaymentProvider::Paystack,
            reference: envelope.data.reference,
            kind,
            event_type: envelope.event,
            // Minor units in, `Money` out: no float, no `as` cast.
            amount: Money::from_minor_units(envelope.data.amount, currency),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal::dec;

    const SECRET: &str = "sk_test_secret";

    fn gateway() -> PaystackWebhookGateway {
        PaystackWebhookGateway::new(SecretString::new(SECRET))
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

    fn body(event: &str, amount: i64) -> Vec<u8> {
        format!(
            r#"{{"event":"{event}","data":{{"reference":"kc_fund_1","amount":{amount},"currency":"NGN","status":"success"}}}}"#
        )
        .into_bytes()
    }

    #[test]
    fn a_correctly_signed_success_event_is_read() {
        let body = body("charge.success", 500_000);
        let event = gateway()
            .verify_and_read(&body, &sign(&body))
            .expect("a valid event");

        assert_eq!(event.provider, PaymentProvider::Paystack);
        assert_eq!(event.reference, "kc_fund_1");
        assert_eq!(event.kind, ChargeEventKind::Succeeded);
        // 500,000 kobo is ₦5,000 — not ₦500,000.
        assert_eq!(
            event.amount,
            Money::new(dec!(5000), Currency::Ngn).expect("valid")
        );
    }

    #[test]
    fn a_wrong_signature_is_refused_before_the_body_is_looked_at() {
        let body = body("charge.success", 500_000);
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
        // over a payload with a bigger number in it.
        let signed = body("charge.success", 500_000);
        let signature = sign(&signed);
        let swapped = body("charge.success", 50_000_000);

        assert!(matches!(
            gateway().verify_and_read(&swapped, &signature),
            Err(DomainError::InvalidWebhookSignature)
        ));
    }

    #[test]
    fn a_signature_that_is_not_hex_is_refused() {
        let body = body("charge.success", 500_000);
        for bad in ["not-hex", "", "abc", "ábc"] {
            assert!(matches!(
                gateway().verify_and_read(&body, bad),
                Err(DomainError::InvalidWebhookSignature)
            ));
        }
    }

    #[test]
    fn a_verified_but_unreadable_body_is_malformed_not_a_signature_failure() {
        // The distinction matters operationally: one means somebody is knocking,
        // the other means the provider changed their payload.
        let body = br#"{"event":"charge.success"}"#.to_vec();
        assert!(matches!(
            gateway().verify_and_read(&body, &sign(&body)),
            Err(DomainError::MalformedWebhookPayload)
        ));
    }

    #[test]
    fn an_unknown_event_type_is_read_but_marked_other() {
        let body = body("charge.dispute.create", 500_000);
        let event = gateway()
            .verify_and_read(&body, &sign(&body))
            .expect("still a valid event");
        assert_eq!(event.kind, ChargeEventKind::Other);
        assert_eq!(event.event_type, "charge.dispute.create");
    }

    #[test]
    fn a_non_positive_amount_is_malformed() {
        for amount in [0, -100] {
            let body = body("charge.success", amount);
            assert!(matches!(
                gateway().verify_and_read(&body, &sign(&body)),
                Err(DomainError::MalformedWebhookPayload)
            ));
        }
    }
}
