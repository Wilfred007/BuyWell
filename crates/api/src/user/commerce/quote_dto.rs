//! Money-safe wire contracts for service quotes.

use actix_web::{body::BoxBody, HttpRequest, HttpResponse, Responder};
use kudicall_app::commerce::submit_quote::SubmitQuoteCommand;
use kudicall_common::{Currency, Money, ServiceId, UserId};
use kudicall_domain::commerce::ServiceQuote;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use validator::Validate;

use crate::error::{ApiError, FieldError};

/// A manager's proposed NGN price for one customer. Resubmission replaces
/// the existing service/customer quote and renews its 24-hour validity.
#[derive(Debug, Deserialize, Validate, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SubmitQuoteRequest {
    /// The registered customer receiving the quote; cannot be the vendor.
    #[schema(value_type = String, format = "uuid", example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub customer_user_id: uuid::Uuid,
    /// Positive NGN decimal string, at most four fractional and sixteen
    /// integral digits. Numeric JSON prices are rejected.
    #[validate(length(min = 1, max = 32))]
    #[schema(example = "25000.1234")]
    pub quoted_price: String,
}

impl SubmitQuoteRequest {
    /// Bind the vendor to the authenticated actor and the service to the path.
    pub fn into_command(
        self,
        actor_user_id: UserId,
        service_id: ServiceId,
    ) -> Result<SubmitQuoteCommand, ApiError> {
        let invalid = || {
            ApiError::validation(vec![FieldError {
            field: "quoted_price".into(),
            message: "must be a positive NGN decimal with at most four fractional and sixteen integral digits".into(),
        }])
        };
        let amount = Decimal::from_str_exact(self.quoted_price.trim()).map_err(|_| invalid())?;
        if amount <= Decimal::ZERO || amount >= Decimal::from(10_000_000_000_000_000_u64) {
            return Err(invalid());
        }
        let quoted_price = Money::new(amount, Currency::Ngn).map_err(|_| invalid())?;
        Ok(SubmitQuoteCommand {
            actor_user_id,
            service_id,
            customer_user_id: UserId::from_uuid(self.customer_user_id),
            quoted_price,
        })
    }
}

/// A service/customer quote. Prices retain their stored decimal precision;
/// timestamps are RFC 3339 UTC strings. Quotes do not charge the customer.
#[derive(Debug, Serialize, ToSchema)]
pub struct ServiceQuoteResponse {
    /// Stable quote identifier, preserved on resubmission.
    #[schema(format = "uuid", example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub id: String,
    /// Service being quoted.
    #[schema(format = "uuid", example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub service_id: String,
    /// Store offering the service.
    #[schema(format = "uuid", example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub store_id: String,
    /// Authenticated manager who last submitted the quote.
    #[schema(format = "uuid", example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub vendor_user_id: String,
    /// Customer entitled to read this quote.
    #[schema(format = "uuid", example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub customer_user_id: String,
    /// Proposed price as a decimal string, without floating-point conversion.
    #[schema(example = "25000.1234")]
    pub quoted_price: String,
    /// Currency of the proposed price.
    #[schema(example = "NGN")]
    pub currency: String,
    /// Exclusive end of the 24-hour validity window.
    #[schema(format = "date-time", example = "2026-09-29T04:00:00Z")]
    pub expires_at: String,
    /// Original creation time, preserved on resubmission.
    #[schema(format = "date-time", example = "2026-09-28T04:00:00Z")]
    pub created_at: String,
    /// Latest submission time.
    #[schema(format = "date-time", example = "2026-09-28T04:00:00Z")]
    pub updated_at: String,
}

impl From<ServiceQuote> for ServiceQuoteResponse {
    fn from(quote: ServiceQuote) -> Self {
        let amount = quote.quoted_price.money().amount().normalize();
        Self {
            id: quote.id.to_string(),
            service_id: quote.service_id.to_string(),
            store_id: quote.store_id.to_string(),
            vendor_user_id: quote.vendor_user_id.to_string(),
            customer_user_id: quote.customer_user_id.to_string(),
            quoted_price: format!("{:.*}", amount.scale().max(2) as usize, amount),
            currency: quote.quoted_price.money().currency().to_string(),
            expires_at: quote.expires_at.to_rfc3339(),
            created_at: quote.created_at.to_rfc3339(),
            updated_at: quote.updated_at.to_rfc3339(),
        }
    }
}

impl Responder for ServiceQuoteResponse {
    type Body = BoxBody;
    fn respond_to(self, _: &HttpRequest) -> HttpResponse<Self::Body> {
        HttpResponse::Ok().json(self)
    }
}

/// The authenticated customer's active quotes, newest update first.
#[derive(Debug, Serialize, ToSchema)]
pub struct ServiceQuoteListResponse {
    /// Quotes addressed to the caller; expired quotes are excluded.
    pub quotes: Vec<ServiceQuoteResponse>,
}

impl Responder for ServiceQuoteListResponse {
    type Body = BoxBody;
    fn respond_to(self, _: &HttpRequest) -> HttpResponse<Self::Body> {
        HttpResponse::Ok().json(self)
    }
}
