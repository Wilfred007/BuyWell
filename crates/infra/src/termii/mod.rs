//! `TermiiOtpSender`: delivers OTP codes over Termii's Messaging API
//! (`POST /api/sms/send`). We own the OTP; Termii is a dumb SMS transport (not
//! its Token API), so verification stays pure domain/app logic. Failures map to
//! `DomainError::Storage`; the app surfaces them as provider-unavailable.

use async_trait::async_trait;
use kudicall_domain::calls::port::OfflineCallInviteSender;
use kudicall_domain::error::DomainError;
use kudicall_domain::identity::{Email, EmailOtpSender, OtpCode, OtpSender, PhoneNumber};
use serde::{Deserialize, Serialize};

/// Termii Messaging-API SMS sender.
pub struct TermiiOtpSender {
    http: reqwest::Client,
    base_url: String,
    api_key: String,
    sender_id: String,
    otp_channel: String,
}

impl TermiiOtpSender {
    /// Build the sender. `base_url` is the Termii API root
    /// (e.g. `https://api.ng.termii.com`); `sender_id` is the approved "from".
    /// `otp_channel` is the Termii route for OTP SMS (`dnd` or `generic`): the
    /// approved shared sender `N-Alert` only delivers on `dnd`, and `generic`
    /// is accepted by Termii (`status: Sent`) but never reaches the handset.
    pub fn new(
        http: reqwest::Client,
        base_url: String,
        api_key: String,
        sender_id: String,
        otp_channel: String,
    ) -> Self {
        Self {
            http,
            base_url,
            api_key,
            sender_id,
            otp_channel,
        }
    }
}

#[derive(Serialize)]
struct SmsRequest<'a> {
    api_key: &'a str,
    to: String,
    from: &'a str,
    sms: String,
    channel: &'a str,
}

#[derive(Deserialize)]
struct SmsResponse {
    code: Option<String>,
}

#[async_trait]
impl OtpSender for TermiiOtpSender {
    async fn send(&self, phone: &PhoneNumber, code: &OtpCode) -> Result<(), DomainError> {
        // Termii wants the number without the leading '+'.
        let to = phone.as_str().trim_start_matches('+').to_string();
        let sms = format!(
            "Your KudiCall verification code is {}. It expires shortly. Do not share it.",
            code.as_str()
        );
        let request = SmsRequest {
            api_key: &self.api_key,
            to,
            from: &self.sender_id,
            sms,
            channel: &self.otp_channel,
        };

        let response = self
            .http
            .post(format!("{}/api/sms/send", self.base_url))
            .json(&request)
            .send()
            .await
            .map_err(|e| DomainError::Storage(format!("termii request failed: {e}")))?;

        if !response.status().is_success() {
            return Err(DomainError::Storage(format!(
                "termii returned status {}",
                response.status()
            )));
        }

        // A 200 with a non-"ok" code is still a delivery failure.
        let body: SmsResponse = response
            .json()
            .await
            .map_err(|e| DomainError::Storage(format!("termii response parse failed: {e}")))?;
        if let Some(code) = body.code {
            if code != "ok" {
                return Err(DomainError::Storage(format!("termii code: {code}")));
            }
        }
        Ok(())
    }
}

#[async_trait]
impl OfflineCallInviteSender for TermiiOtpSender {
    async fn send_invite(&self, phone: &PhoneNumber, caller_name: &str) -> Result<(), DomainError> {
        let request = SmsRequest { api_key:&self.api_key, to:phone.as_str().trim_start_matches('+').to_string(), from:&self.sender_id, sms:format!("{caller_name} tried to reach you on KudiCall. Download the app to talk for free: https://kudicall.com/download"), channel:"dnd" };
        let response = self
            .http
            .post(format!("{}/api/sms/send", self.base_url))
            .json(&request)
            .send()
            .await
            .map_err(|e| DomainError::Storage(format!("termii invite request failed: {e}")))?;
        if !response.status().is_success() {
            return Err(DomainError::Storage(format!(
                "termii invite returned status {}",
                response.status()
            )));
        }
        let body: SmsResponse = response.json().await.map_err(|e| {
            DomainError::Storage(format!("termii invite response parse failed: {e}"))
        })?;
        if body.code.as_deref().is_some_and(|code| code != "ok") {
            return Err(DomainError::Storage("termii invite was rejected".into()));
        }
        Ok(())
    }
}

/// Termii Email-Token sender: delivers a second-factor OTP to an admin's email
/// via `POST /api/email/otp/send`. As with SMS, we own the code and Termii is a
/// dumb transport; verification stays pure domain/app logic. The
/// `email_configuration_id` selects the Termii-side sender/template.
pub struct TermiiEmailOtpSender {
    http: reqwest::Client,
    base_url: String,
    api_key: String,
    email_configuration_id: String,
}

impl TermiiEmailOtpSender {
    /// Build the sender. `base_url` is the Termii API root; `api_key` and
    /// `email_configuration_id` come from Termii config.
    pub fn new(
        http: reqwest::Client,
        base_url: String,
        api_key: String,
        email_configuration_id: String,
    ) -> Self {
        Self {
            http,
            base_url,
            api_key,
            email_configuration_id,
        }
    }
}

#[derive(Serialize)]
struct EmailOtpRequest<'a> {
    api_key: &'a str,
    email_address: &'a str,
    code: &'a str,
    email_configuration_id: &'a str,
}

#[derive(Deserialize)]
struct EmailOtpResponse {
    code: Option<String>,
}

#[async_trait]
impl EmailOtpSender for TermiiEmailOtpSender {
    async fn send(&self, email: &Email, code: &OtpCode) -> Result<(), DomainError> {
        let request = EmailOtpRequest {
            api_key: &self.api_key,
            email_address: email.as_str(),
            code: code.as_str(),
            email_configuration_id: &self.email_configuration_id,
        };

        let response = self
            .http
            .post(format!("{}/api/email/otp/send", self.base_url))
            .json(&request)
            .send()
            .await
            .map_err(|e| DomainError::Storage(format!("termii email request failed: {e}")))?;

        if !response.status().is_success() {
            return Err(DomainError::Storage(format!(
                "termii email returned status {}",
                response.status()
            )));
        }

        // A 200 with a non-"ok" code is still a delivery failure.
        let body: EmailOtpResponse = response.json().await.map_err(|e| {
            DomainError::Storage(format!("termii email response parse failed: {e}"))
        })?;
        if let Some(code) = body.code {
            if code != "ok" {
                return Err(DomainError::Storage(format!("termii email code: {code}")));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kudicall_domain::identity::{Email, OtpCode, PhoneNumber};
    use wiremock::matchers::{body_string_contains, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn sender(base_url: String) -> TermiiOtpSender {
        TermiiOtpSender::new(
            reqwest::Client::new(),
            base_url,
            "test-api-key".to_string(),
            "KudiCall".to_string(),
            "dnd".to_string(),
        )
    }

    #[tokio::test]
    async fn posts_the_sms_to_termii() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/sms/send"))
            // phone must be sent WITHOUT the leading '+', on the configured channel
            .and(body_string_contains("2348012345678"))
            .and(body_string_contains("\"channel\":\"dnd\""))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "code": "ok",
                "message_id": "abc123",
                "message": "Successfully Sent"
            })))
            .expect(1)
            .mount(&server)
            .await;

        sender(server.uri())
            .send(
                &PhoneNumber::parse("+2348012345678").unwrap(),
                &OtpCode::parse("135790").unwrap(),
            )
            .await
            .unwrap();
        // `expect(1)` is verified on drop of `server`.
    }

    #[tokio::test]
    async fn a_5xx_is_a_storage_error() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/sms/send"))
            .respond_with(ResponseTemplate::new(500))
            .mount(&server)
            .await;

        let err = sender(server.uri())
            .send(
                &PhoneNumber::parse("+2348012345678").unwrap(),
                &OtpCode::parse("135790").unwrap(),
            )
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            kudicall_domain::error::DomainError::Storage(_)
        ));
    }

    fn email_sender(base_url: String) -> TermiiEmailOtpSender {
        TermiiEmailOtpSender::new(
            reqwest::Client::new(),
            base_url,
            "test-api-key".to_string(),
            "email-config-123".to_string(),
        )
    }

    #[tokio::test]
    async fn posts_the_otp_to_the_termii_email_endpoint() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/email/otp/send"))
            .and(body_string_contains("admin@kudicall.com"))
            .and(body_string_contains("135790"))
            .and(body_string_contains("email-config-123"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "code": "ok",
                "message_id": "abc123",
                "message": "Successfully Sent"
            })))
            .expect(1)
            .mount(&server)
            .await;

        email_sender(server.uri())
            .send(
                &Email::parse("admin@kudicall.com").unwrap(),
                &OtpCode::parse("135790").unwrap(),
            )
            .await
            .unwrap();
        // `expect(1)` is verified on drop of `server`.
    }

    #[tokio::test]
    async fn an_email_5xx_is_a_storage_error() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/email/otp/send"))
            .respond_with(ResponseTemplate::new(500))
            .mount(&server)
            .await;

        let err = email_sender(server.uri())
            .send(
                &Email::parse("admin@kudicall.com").unwrap(),
                &OtpCode::parse("135790").unwrap(),
            )
            .await
            .unwrap_err();
        assert!(matches!(err, DomainError::Storage(_)));
    }

    #[tokio::test]
    async fn a_200_with_a_non_ok_code_is_a_storage_error() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/email/otp/send"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "code": "rejected",
                "message": "Delivery failed"
            })))
            .mount(&server)
            .await;

        let err = email_sender(server.uri())
            .send(
                &Email::parse("admin@kudicall.com").unwrap(),
                &OtpCode::parse("135790").unwrap(),
            )
            .await
            .unwrap_err();
        assert!(matches!(err, DomainError::Storage(_)));
    }
}
