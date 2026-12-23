//! Wallet DTOs.
//!
//! **Money crosses this boundary as a decimal string, never a JSON number.**
//! A JSON number is an IEEE-754 double in most clients, and a double cannot
//! hold 0.1 — which is the exact class of bug the `Money` type removed from the
//! inside of this system. Amounts are therefore `String` here
//! and parsed explicitly, so nothing between the client's keyboard and the
//! ledger ever holds a balance in a float.
//!
//! Conversions run one way per direction: a request DTO becomes a command via
//! `into_command` (invalid input is a 422 naming the offending field), and a
//! use-case result becomes a response DTO via `From`. `into_command` takes the
//! caller's identity as an argument rather than reading it from the body, which
//! is what stops a client naming a different payer (mass assignment, OWASP
//! API3); domain entities are never serialised directly.

use std::str::FromStr;

use actix_web::body::BoxBody;
use actix_web::{HttpRequest, HttpResponse, Responder};
use kudicall_app::wallet::get_balance::WalletBalance;
use kudicall_app::wallet::start_funding::{FundingInstruction, StartFundingCommand};
use kudicall_app::wallet::start_stellar_funding::{
    StartStellarFundingCommand, StellarFundingInstruction,
};
use kudicall_app::wallet::transfer_funds::{TransferCommand, TransferContext, TransferReceipt};
use kudicall_app::wallet::withdraw_funds::{
    WithdrawFundsCommand, WithdrawToStellarCommand, WithdrawalReceipt,
};
use kudicall_common::{Currency, IdempotencyKey, Money, UserId};
use kudicall_domain::wallet::port::RequestFingerprint;
use kudicall_domain::wallet::service::withdrawal::PayoutDestination;
use kudicall_domain::wallet::value_object::{
    StellarAddress, StellarMemo, StellarPayoutDestination,
};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use validator::Validate;

use crate::error::{ApiError, FieldError};

/// Render an amount the way every wallet response renders one: a plain decimal
/// string, padded to the currency's minor-unit scale.
///
/// Padding is deliberate. `5000` and `5000.00` are the same number but not the
/// same string, and a client that string-compares two renderings of one balance
/// should not see them differ.
fn render_amount(money: Money) -> String {
    // `minor_units()` is 100 for a two-decimal currency, so its base-10 log is
    // the number of decimal places. Taken from the currency rather than
    // hardcoded, so a three-decimal currency renders correctly the day one is
    // added.
    let places = money.currency().minor_units().ilog10() as usize;
    format!("{:.*}", places, money.amount())
}

/// Parse a client-supplied amount and currency into `Money`.
///
/// Every failure mode is caught **here**, at the edge, rather than being left to
/// the domain: a zero amount or a five-decimal amount reaches the ledger as an
/// invariant violation, and an invariant violation is a 500 that pages somebody
///. The client typing `0` is not an incident.
fn parse_money(amount: &str, currency: &str) -> Result<Money, ApiError> {
    let currency: Currency = currency.trim().parse().map_err(|_| {
        ApiError::validation(vec![FieldError {
            field: "currency".to_string(),
            message: "must be a supported ISO 4217 code, such as NGN".to_string(),
        }])
    })?;

    let amount = Decimal::from_str(amount.trim()).map_err(|_| {
        ApiError::validation(vec![FieldError {
            field: "amount".to_string(),
            message: "must be a decimal string, such as \"5000.00\"".to_string(),
        }])
    })?;

    if amount <= Decimal::ZERO {
        return Err(ApiError::validation(vec![FieldError {
            field: "amount".to_string(),
            message: "must be greater than zero".to_string(),
        }]));
    }

    Money::new(amount, currency).map_err(|_| {
        ApiError::validation(vec![FieldError {
            field: "amount".to_string(),
            message: "must have at most four decimal places".to_string(),
        }])
    })
}

/// Move money from the caller's wallet to another user's.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct TransferRequest {
    /// The receiving user's id.
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    #[validate(length(min = 1, message = "is required"))]
    pub recipient_id: String,

    /// The amount to move, as a decimal string. Up to four decimal places.
    /// Sent as a string, not a number, so no client rounds it on the way out.
    #[schema(example = "5000.00", value_type = String)]
    #[validate(length(min = 1, message = "is required"))]
    pub amount: String,

    /// ISO 4217 code. Selects both wallets: money never crosses currencies
    /// without an explicit conversion.
    #[schema(example = "NGN")]
    #[validate(length(equal = 3, message = "must be a three-letter ISO 4217 code"))]
    pub currency: String,
}

impl TransferRequest {
    /// Build the command, given the authenticated sender and their key.
    ///
    /// The sender comes from the access token and the key from the
    /// `Idempotency-Key` header — neither is taken from the body, so a client
    /// cannot name a different payer or reuse someone else's key.
    pub fn into_command(
        self,
        sender: UserId,
        idempotency_key: IdempotencyKey,
    ) -> Result<TransferCommand, ApiError> {
        let recipient = UserId::from_str(self.recipient_id.trim()).map_err(|_| {
            ApiError::validation(vec![FieldError {
                field: "recipient_id".to_string(),
                message: "must be a valid user id".to_string(),
            }])
        })?;
        let amount = parse_money(&self.amount, &self.currency)?;

        // What "the same request" means for this endpoint: the same payer, the
        // same recipient, the same figure. A key reused with any of these
        // changed is a conflict, not a retry, and the store refuses it rather
        // than replaying the first transfer's receipt for a second one.
        let fingerprint = RequestFingerprint::new(format!(
            "{}:{}:{}:{}",
            sender,
            recipient,
            amount.amount(),
            amount.currency().code()
        ));

        Ok(TransferCommand {
            sender,
            recipient,
            amount,
            idempotency_key,
            fingerprint,
            context: TransferContext::Wallet,
        })
    }
}

/// The receipt for a completed transfer.
///
/// A replayed retry renders **through this same conversion** from the stored
/// receipt, so the second answer is byte-identical to the first. A client
/// cannot tell a retry from the original, which is the property that makes
/// retrying safe to do blindly.
#[derive(Debug, Serialize, ToSchema)]
pub struct TransferAccepted {
    /// The ledger transaction that recorded the movement.
    #[schema(example = "7c9e6679-7425-40de-944b-e07fc1f90ae7")]
    pub transaction_id: String,
    /// The user who received the money.
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub recipient_id: String,
    /// The amount moved, as a decimal string.
    #[schema(example = "5000.00", value_type = String)]
    pub amount: String,
    /// ISO 4217 code of the amount and both balances.
    #[schema(example = "NGN")]
    pub currency: String,
    /// The sender's balance after the movement, as a decimal string.
    #[schema(example = "12500.00", value_type = String)]
    pub sender_balance: String,
}

impl From<TransferReceipt> for TransferAccepted {
    fn from(receipt: TransferReceipt) -> Self {
        Self {
            transaction_id: receipt.transaction_id.to_string(),
            recipient_id: receipt.recipient.to_string(),
            amount: render_amount(receipt.amount),
            currency: receipt.amount.currency().code().to_string(),
            sender_balance: render_amount(receipt.sender_balance),
        }
    }
}

impl Responder for TransferAccepted {
    type Body = BoxBody;

    /// **202 Accepted**, as required of every
    /// money-mutating endpoint.
    ///
    /// Worth knowing when reading the ledger: unlike a withdrawal, a transfer
    /// really is settled by the time this is written — it committed inside one
    /// transaction with no provider in the loop. The 202 describes the class of
    /// endpoint, not a movement still in flight.
    fn respond_to(self, _req: &HttpRequest) -> HttpResponse<Self::Body> {
        HttpResponse::Accepted().json(self)
    }
}

/// Start adding money to the caller's wallet.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct FundWalletRequest {
    /// The amount the caller intends to pay, as a decimal string.
    #[schema(example = "5000.00", value_type = String)]
    #[validate(length(min = 1, message = "is required"))]
    pub amount: String,

    /// ISO 4217 code of the wallet to credit.
    #[schema(example = "NGN")]
    #[validate(length(equal = 3, message = "must be a three-letter ISO 4217 code"))]
    pub currency: String,
}

impl FundWalletRequest {
    /// Build the command for the authenticated caller.
    pub fn into_command(self, user_id: UserId) -> Result<StartFundingCommand, ApiError> {
        Ok(StartFundingCommand {
            user_id,
            amount: parse_money(&self.amount, &self.currency)?,
        })
    }
}

/// What the caller takes to the payment provider.
#[derive(Debug, Serialize, ToSchema)]
pub struct FundingInstructionResponse {
    /// **Our** reference for this funding attempt. The provider echoes it back
    /// on the webhook, which is how a payment finds the right wallet — so a
    /// payment made against any other reference cannot be attributed.
    #[schema(example = "kc_9f8e7d6c5b4a39281706f5e4d3c2b1a0")]
    pub reference: String,
    /// The amount the intent was opened for, as a decimal string. Paying a
    /// different figure against this reference is refused, not credited.
    #[schema(example = "5000.00", value_type = String)]
    pub amount: String,
    /// ISO 4217 code of the wallet to be credited.
    #[schema(example = "NGN")]
    pub currency: String,
    /// The provider's hosted checkout page. Open this in a browser or webview.
    #[schema(example = "https://checkout.paystack.com/abc123")]
    pub authorization_url: String,
    /// A short-lived code for the provider's in-app SDK, for a client that
    /// takes payment without leaving the app. Same charge as the URL above —
    /// use one or the other, not both.
    #[schema(example = "abc123")]
    pub access_code: String,
}

impl From<FundingInstruction> for FundingInstructionResponse {
    fn from(instruction: FundingInstruction) -> Self {
        Self {
            reference: instruction.reference,
            amount: render_amount(instruction.amount),
            currency: instruction.amount.currency().code().to_string(),
            authorization_url: instruction.authorization_url,
            access_code: instruction.access_code,
        }
    }
}

impl Responder for FundingInstructionResponse {
    type Body = BoxBody;

    /// **202 Accepted**: an intent has been recorded, and no money has moved.
    /// The wallet is credited only when the provider's signed webhook says the
    /// payment happened.
    fn respond_to(self, _req: &HttpRequest) -> HttpResponse<Self::Body> {
        HttpResponse::Accepted().json(self)
    }
}

/// Which wallet to read.
#[derive(Debug, Deserialize, Validate, ToSchema, utoipa::IntoParams)]
pub struct BalanceQuery {
    /// ISO 4217 code of the wallet.
    #[param(example = "NGN")]
    #[validate(length(equal = 3, message = "must be a three-letter ISO 4217 code"))]
    pub currency: String,
}

impl BalanceQuery {
    /// Parse the currency, refusing an unsupported code at the edge.
    pub fn currency(&self) -> Result<Currency, ApiError> {
        self.currency.trim().parse().map_err(|_| {
            ApiError::validation(vec![FieldError {
                field: "currency".to_string(),
                message: "must be a supported ISO 4217 code, such as NGN".to_string(),
            }])
        })
    }
}

/// A wallet's balances.
#[derive(Debug, Serialize, ToSchema)]
pub struct BalanceResponse {
    /// ISO 4217 code of both figures.
    #[schema(example = "NGN")]
    pub currency: String,
    /// Everything the ledger has recorded, as a decimal string.
    #[schema(example = "12500.00", value_type = String)]
    pub posted: String,
    /// What can actually be spent right now: `posted` minus anything a movement
    /// in flight has already claimed. **Display this one.** Offering to spend
    /// the posted figure will occasionally fail against a withdrawal the user
    /// started a moment ago.
    #[schema(example = "10500.00", value_type = String)]
    pub available: String,
}

impl From<WalletBalance> for BalanceResponse {
    fn from(balance: WalletBalance) -> Self {
        Self {
            currency: balance.posted.currency().code().to_string(),
            posted: render_amount(balance.posted),
            available: render_amount(balance.available),
        }
    }
}

/// Withdraw funds from the caller's wallet to a Nigerian bank account.
///
/// No `currency` field: the withdrawal fee is only configured for naira
/// today (ADR 0006), so a caller in another currency has nothing to ask for.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct WithdrawRequest {
    /// Amount to withdraw, in naira. The wallet is debited this **plus** the
    /// platform's withdrawal fee — the fee is never client-supplied.
    #[schema(example = "5000.00", value_type = String)]
    #[validate(length(min = 1, message = "is required"))]
    pub amount: String,

    /// Nigerian bank code (NIP), three digits.
    #[schema(example = "058")]
    #[validate(length(equal = 3, message = "must be a three-digit NIP bank code"))]
    pub bank_code: String,

    /// Ten-digit NUBAN account number.
    #[schema(example = "0123456789")]
    #[validate(length(equal = 10, message = "must be a ten-digit NUBAN account number"))]
    pub account_number: String,
}

impl WithdrawRequest {
    /// Build the command, given the authenticated caller and their key.
    ///
    /// The caller comes from the access token, never the body, for the same
    /// mass-assignment reason as [`TransferRequest::into_command`].
    pub fn into_command(
        self,
        user: UserId,
        idempotency_key: IdempotencyKey,
    ) -> Result<WithdrawFundsCommand, ApiError> {
        let amount = parse_money(&self.amount, "NGN")?;
        let destination = PayoutDestination::new(self.bank_code.trim(), self.account_number.trim())
            .map_err(|_| {
                ApiError::validation(vec![FieldError {
                    field: "account_number".to_string(),
                    message: "must be a ten-digit NUBAN with a three-digit bank code".to_string(),
                }])
            })?;

        // What "the same request" means for this endpoint: the same caller,
        // the same figure, the same destination. A key reused with any of
        // these changed is a conflict, not a retry (same reasoning as
        // `TransferRequest`'s fingerprint).
        let fingerprint = RequestFingerprint::new(format!(
            "{}:{}:{}:{}:{}",
            user,
            amount.amount(),
            amount.currency().code(),
            destination.bank_code(),
            destination.account_number(),
        ));

        Ok(WithdrawFundsCommand {
            user,
            amount,
            destination,
            idempotency_key,
            fingerprint,
        })
    }
}

/// The receipt for an accepted (queued) withdrawal.
///
/// A replayed retry renders through this same conversion from the stored
/// receipt, so the second answer is byte-identical to the first.
#[derive(Debug, Serialize, ToSchema)]
pub struct WithdrawAccepted {
    /// The pending ledger transaction that reserved the money.
    #[schema(example = "7c9e6679-7425-40de-944b-e07fc1f90ae7")]
    pub transaction_id: String,
    /// What the user will receive, as a decimal string.
    #[schema(example = "5000.00", value_type = String)]
    pub amount: String,
    /// What the platform charged, as a decimal string.
    #[schema(example = "10.00", value_type = String)]
    pub fee: String,
    /// What left the wallet: `amount + fee`, as a decimal string.
    #[schema(example = "5010.00", value_type = String)]
    pub total_debited: String,
    /// ISO 4217 code of every amount above.
    #[schema(example = "NGN")]
    pub currency: String,
    /// What the caller can still spend, with this withdrawal already
    /// reserved, as a decimal string.
    #[schema(example = "7490.00", value_type = String)]
    pub available_balance: String,
}

impl From<WithdrawalReceipt> for WithdrawAccepted {
    fn from(receipt: WithdrawalReceipt) -> Self {
        Self {
            transaction_id: receipt.transaction_id.to_string(),
            amount: render_amount(receipt.amount),
            fee: render_amount(receipt.fee),
            total_debited: render_amount(receipt.total_debited),
            currency: receipt.amount.currency().code().to_string(),
            available_balance: render_amount(receipt.available_balance),
        }
    }
}

impl Responder for WithdrawAccepted {
    type Body = BoxBody;

    /// **202 Accepted**: the money is reserved and the
    /// payout instruction is queued, but settlement is a later, separate
    /// event reported by the payout provider's webhook.
    fn respond_to(self, _req: &HttpRequest) -> HttpResponse<Self::Body> {
        HttpResponse::Accepted().json(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal::dec;

    fn naira(amount: Decimal) -> Money {
        Money::new(amount, Currency::Ngn).expect("within the scale bound")
    }

    #[test]
    fn an_amount_renders_padded_to_the_currency_scale() {
        assert_eq!(render_amount(naira(dec!(5000))), "5000.00");
        assert_eq!(render_amount(naira(dec!(5000.5))), "5000.50");
        assert_eq!(render_amount(naira(dec!(0))), "0.00");
    }

    #[test]
    fn a_valid_amount_and_currency_parse() {
        assert_eq!(
            parse_money("5000.00", "NGN").expect("valid"),
            naira(dec!(5000))
        );
    }

    #[test]
    fn a_zero_amount_is_a_422_not_a_ledger_invariant() {
        // Left to the domain this is NonPositiveEntryAmount, which is a 500.
        let refused = parse_money("0", "NGN").expect_err("refused");
        assert_eq!(refused.code, crate::error::ErrorCode::Validation);
    }

    #[test]
    fn a_negative_amount_is_refused() {
        assert!(parse_money("-1", "NGN").is_err());
    }

    #[test]
    fn an_amount_with_too_many_decimals_is_refused() {
        // Five places exceeds the money scale; the domain would call this an
        // invariant violation and page somebody.
        assert!(parse_money("1.00001", "NGN").is_err());
        assert!(parse_money("1.0001", "NGN").is_ok());
    }

    #[test]
    fn a_non_numeric_amount_is_refused() {
        assert!(parse_money("five thousand", "NGN").is_err());
        assert!(parse_money("", "NGN").is_err());
    }

    #[test]
    fn an_unsupported_currency_is_refused() {
        assert!(parse_money("100", "XYZ").is_err());
        assert!(parse_money("100", "ngn").is_err());
    }

    #[test]
    fn a_transfer_command_takes_its_payer_from_the_token_not_the_body() {
        let sender = UserId::generate();
        let recipient = UserId::generate();
        let command = TransferRequest {
            recipient_id: recipient.to_string(),
            amount: "5000.00".to_string(),
            currency: "NGN".to_string(),
        }
        .into_command(sender, IdempotencyKey::generate())
        .expect("a valid command");

        assert_eq!(command.sender, sender);
        assert_eq!(command.recipient, recipient);
        assert_eq!(command.amount, naira(dec!(5000)));
    }

    #[test]
    fn the_same_transfer_fingerprints_the_same_way() {
        let sender = UserId::generate();
        let recipient = UserId::generate();
        let request = || TransferRequest {
            recipient_id: recipient.to_string(),
            amount: "5000.00".to_string(),
            currency: "NGN".to_string(),
        };

        let first = request()
            .into_command(sender, IdempotencyKey::generate())
            .expect("valid");
        let second = request()
            .into_command(sender, IdempotencyKey::generate())
            .expect("valid");

        assert_eq!(first.fingerprint, second.fingerprint);
    }

    #[test]
    fn a_different_amount_fingerprints_differently() {
        // The whole point: a key reused for a different figure must be refused
        // rather than answered with the first transfer's receipt.
        let sender = UserId::generate();
        let recipient = UserId::generate();
        let five_thousand = TransferRequest {
            recipient_id: recipient.to_string(),
            amount: "5000.00".to_string(),
            currency: "NGN".to_string(),
        }
        .into_command(sender, IdempotencyKey::generate())
        .expect("valid");
        let fifty_thousand = TransferRequest {
            recipient_id: recipient.to_string(),
            amount: "50000.00".to_string(),
            currency: "NGN".to_string(),
        }
        .into_command(sender, IdempotencyKey::generate())
        .expect("valid");

        assert_ne!(five_thousand.fingerprint, fifty_thousand.fingerprint);
    }

    #[test]
    fn a_different_recipient_fingerprints_differently() {
        let sender = UserId::generate();
        let command = |recipient: UserId| {
            TransferRequest {
                recipient_id: recipient.to_string(),
                amount: "5000.00".to_string(),
                currency: "NGN".to_string(),
            }
            .into_command(sender, IdempotencyKey::generate())
            .expect("valid")
        };

        assert_ne!(
            command(UserId::generate()).fingerprint,
            command(UserId::generate()).fingerprint
        );
    }

    #[test]
    fn a_malformed_recipient_id_is_refused() {
        let refused = TransferRequest {
            recipient_id: "not-a-uuid".to_string(),
            amount: "5000.00".to_string(),
            currency: "NGN".to_string(),
        }
        .into_command(UserId::generate(), IdempotencyKey::generate());

        assert!(refused.is_err());
    }

    #[test]
    fn a_receipt_renders_both_figures_as_padded_strings() {
        use kudicall_common::LedgerTransactionId;

        let recipient = UserId::generate();
        let rendered: TransferAccepted = TransferReceipt {
            transaction_id: LedgerTransactionId::generate(),
            recipient,
            amount: naira(dec!(5000)),
            sender_balance: naira(dec!(12500.5)),
            recipient_balance: naira(dec!(5000)),
        }
        .into();

        assert_eq!(rendered.amount, "5000.00");
        assert_eq!(rendered.sender_balance, "12500.50");
        assert_eq!(rendered.currency, "NGN");
        assert_eq!(rendered.recipient_id, recipient.to_string());
    }

    #[test]
    fn a_balance_reports_both_figures() {
        let rendered: BalanceResponse = WalletBalance {
            posted: naira(dec!(12500)),
            available: naira(dec!(10500)),
        }
        .into();

        assert_eq!(rendered.posted, "12500.00");
        assert_eq!(rendered.available, "10500.00");
        assert_eq!(rendered.currency, "NGN");
    }

    #[test]
    fn a_funding_instruction_carries_the_reference_verbatim() {
        let rendered: FundingInstructionResponse = FundingInstruction {
            reference: "kc_9f8e7d6c5b4a39281706f5e4d3c2b1a0".to_string(),
            amount: naira(dec!(5000)),
            authorization_url: "https://checkout.paystack.com/abc123".to_string(),
            access_code: "abc123".to_string(),
        }
        .into();

        assert_eq!(rendered.reference, "kc_9f8e7d6c5b4a39281706f5e4d3c2b1a0");
        assert_eq!(rendered.amount, "5000.00");
        assert_eq!(
            rendered.authorization_url,
            "https://checkout.paystack.com/abc123"
        );
        assert_eq!(rendered.access_code, "abc123");
    }

    #[test]
    fn a_withdraw_command_takes_its_caller_from_the_token_not_the_body() {
        let user = UserId::generate();
        let command = WithdrawRequest {
            amount: "5000.00".to_string(),
            bank_code: "058".to_string(),
            account_number: "0123456789".to_string(),
        }
        .into_command(user, IdempotencyKey::generate())
        .expect("a valid command");

        assert_eq!(command.user, user);
        assert_eq!(command.amount, naira(dec!(5000)));
        assert_eq!(command.destination.bank_code(), "058");
        assert_eq!(command.destination.account_number(), "0123456789");
    }

    #[test]
    fn a_malformed_bank_destination_is_refused_as_validation_not_a_panic() {
        let refused = WithdrawRequest {
            amount: "5000.00".to_string(),
            bank_code: "not-3-digits".to_string(),
            account_number: "0123456789".to_string(),
        }
        .into_command(UserId::generate(), IdempotencyKey::generate());

        assert!(refused.is_err());
    }

    #[test]
    fn the_same_withdrawal_fingerprints_the_same_way() {
        let user = UserId::generate();
        let request = || WithdrawRequest {
            amount: "5000.00".to_string(),
            bank_code: "058".to_string(),
            account_number: "0123456789".to_string(),
        };

        let first = request()
            .into_command(user, IdempotencyKey::generate())
            .expect("valid");
        let second = request()
            .into_command(user, IdempotencyKey::generate())
            .expect("valid");

        assert_eq!(first.fingerprint, second.fingerprint);
    }

    #[test]
    fn a_different_destination_fingerprints_differently() {
        // The whole point: a key reused for a different bank account must be
        // refused rather than answered with the first withdrawal's receipt.
        let user = UserId::generate();
        let first = WithdrawRequest {
            amount: "5000.00".to_string(),
            bank_code: "058".to_string(),
            account_number: "0123456789".to_string(),
        }
        .into_command(user, IdempotencyKey::generate())
        .expect("valid");
        let second = WithdrawRequest {
            amount: "5000.00".to_string(),
            bank_code: "058".to_string(),
            account_number: "9876543210".to_string(),
        }
        .into_command(user, IdempotencyKey::generate())
        .expect("valid");

        assert_ne!(first.fingerprint, second.fingerprint);
    }

    #[test]
    fn a_withdrawal_receipt_renders_every_figure_as_a_padded_string() {
        use kudicall_common::LedgerTransactionId;

        let rendered: WithdrawAccepted = WithdrawalReceipt {
            transaction_id: LedgerTransactionId::generate(),
            amount: naira(dec!(5000)),
            fee: naira(dec!(10)),
            total_debited: naira(dec!(5010)),
            available_balance: naira(dec!(2490.5)),
        }
        .into();

        assert_eq!(rendered.amount, "5000.00");
        assert_eq!(rendered.fee, "10.00");
        assert_eq!(rendered.total_debited, "5010.00");
        assert_eq!(rendered.available_balance, "2490.50");
        assert_eq!(rendered.currency, "NGN");
    }
}

// ── Stellar (USDC) ────────────────────────────────────────────────────────

/// Start adding money to the caller's wallet by sending USDC on Stellar.
///
/// No `currency`: USDC is a dollar asset and is credited as a USD balance, so there is
/// nothing to choose.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct FundStellarRequest {
    /// How much USDC the caller intends to send, as a decimal string.
    #[schema(example = "50.00", value_type = String)]
    #[validate(length(min = 1, message = "is required"))]
    pub amount: String,
}

impl FundStellarRequest {
    /// Build the command for the authenticated caller.
    pub fn into_command(self, user_id: UserId) -> Result<StartStellarFundingCommand, ApiError> {
        Ok(StartStellarFundingCommand {
            user_id,
            amount: parse_money(&self.amount, "USD")?,
        })
    }
}

/// Where and how to send the USDC.
///
/// **All four of address, asset, issuer and memo must be exactly as given.** A payment
/// to any other address is not ours; one in another asset, or from a lookalike issuer, is
/// never credited; and one without the memo cannot be matched to anyone.
#[derive(Debug, Serialize, ToSchema)]
pub struct StellarFundingInstructionResponse {
    /// **Our** reference for this deposit.
    #[schema(example = "kc_9f8e7d6c5b4a39281706f5e4d3c2b1a0")]
    pub reference: String,
    /// The amount the deposit was opened for. Sending a different figure holds the
    /// payment for review instead of crediting it.
    #[schema(example = "50.00", value_type = String)]
    pub amount: String,
    /// ISO 4217 code of the wallet to be credited. Always `USD`.
    #[schema(example = "USD")]
    pub currency: String,
    /// The Stellar account to send to.
    #[schema(example = "GAMX62ZD4FWIKMWGVPEDR6WNL2TYTPQMO2ZJEAZUAON7VCZ5G2GWDF7W")]
    pub platform_account: String,
    /// The asset to send: always `USDC`.
    #[schema(example = "USDC")]
    pub asset_code: String,
    /// The account that issued the `USDC` to send. Anyone can issue a token called
    /// USDC; only this issuer's is accepted.
    #[schema(example = "GA5ZSEJYB37JRC5AVCIA5MOP4RHTM335X2KGX3IHOJAPP5RE34K4KZVN")]
    pub asset_issuer: String,
    /// The memo type to attach: always `id`.
    #[schema(example = "id")]
    pub memo_type: String,
    /// The memo to attach, **as a string**. It can be up to 2⁶³, which a JSON number
    /// cannot carry without losing digits in a JavaScript client. Without it the
    /// payment cannot be matched to this deposit.
    #[schema(example = "6841020353178215873")]
    pub memo: String,
    /// After this instant a payment is held for review instead of credited, as an
    /// RFC 3339 timestamp.
    #[schema(example = "2026-12-24T10:00:00+00:00")]
    pub expires_at: String,
}

impl From<StellarFundingInstruction> for StellarFundingInstructionResponse {
    fn from(instruction: StellarFundingInstruction) -> Self {
        Self {
            reference: instruction.reference,
            amount: render_amount(instruction.amount),
            currency: instruction.amount.currency().code().to_string(),
            platform_account: instruction.platform_account.as_str().to_string(),
            asset_code: instruction.asset_code,
            asset_issuer: instruction.asset_issuer.as_str().to_string(),
            memo_type: "id".to_string(),
            memo: instruction.memo.to_string(),
            expires_at: instruction.expires_at.to_rfc3339(),
        }
    }
}

impl Responder for StellarFundingInstructionResponse {
    type Body = BoxBody;

    /// **202 Accepted**: an intent is recorded and no money has moved. The wallet is
    /// credited when the payment is seen on the network.
    fn respond_to(self, _req: &HttpRequest) -> HttpResponse<Self::Body> {
        HttpResponse::Accepted().json(self)
    }
}

/// Withdraw USDC from the caller's wallet to a Stellar account.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct WithdrawStellarRequest {
    /// Amount to receive, in USD (= USDC). The wallet is debited this **plus** the
    /// platform's withdrawal fee, which the client cannot set.
    #[schema(example = "50.00", value_type = String)]
    #[validate(length(min = 1, message = "is required"))]
    pub amount: String,

    /// The destination Stellar account: `G` followed by 55 characters. The checksum is
    /// verified, so a mistyped address is refused here, before any money is reserved.
    /// The account must already exist and hold a USDC trustline.
    #[schema(example = "GBRPYHIL2CI3FNQ4BXLFMNDLFJUNPU2HY3ZMFSHONUCEOASW7QC7OX2H")]
    #[validate(length(equal = 56, message = "must be a 56-character Stellar account id"))]
    pub address: String,

    /// `none` (the default), `id` or `text`. **Exchanges and custodial wallets share
    /// one address among all their customers and need their memo**; without it the
    /// money arrives and cannot be credited to you.
    #[serde(default)]
    #[schema(example = "id")]
    pub memo_type: Option<String>,

    /// The memo. A whole number for `id`; up to 28 bytes of text for `text`; omitted
    /// for `none`.
    #[serde(default)]
    #[schema(example = "123456789")]
    pub memo: Option<String>,
}

impl WithdrawStellarRequest {
    /// Build the command, given the authenticated caller and their key.
    pub fn into_command(
        self,
        user: UserId,
        idempotency_key: IdempotencyKey,
    ) -> Result<WithdrawToStellarCommand, ApiError> {
        let amount = parse_money(&self.amount, "USD")?;

        let address = StellarAddress::parse_verified(self.address.trim()).map_err(|_| {
            field_error(
                "address",
                "must be a valid Stellar account id (G…, 56 characters, checksum included)",
            )
        })?;

        let memo = parse_memo(self.memo_type.as_deref(), self.memo.as_deref())?;
        let destination = StellarPayoutDestination::new(address, memo.clone())
            .map_err(|_| field_error("memo", "is not an acceptable memo"))?;

        // The same caller, figure, address and memo is "the same request"; a key reused
        // with any of them changed is a conflict, not a retry.
        let fingerprint = RequestFingerprint::new(format!(
            "{}:{}:{}:{}:{}:{}",
            user,
            amount.amount(),
            amount.currency().code(),
            destination.address(),
            memo.memo_type(),
            memo.value().unwrap_or_default(),
        ));

        Ok(WithdrawToStellarCommand {
            user,
            amount,
            destination,
            idempotency_key,
            fingerprint,
        })
    }
}

fn field_error(field: &str, message: &str) -> ApiError {
    ApiError::validation(vec![FieldError {
        field: field.to_string(),
        message: message.to_string(),
    }])
}

/// Read the client's `memo_type` and `memo` into a memo, refusing a combination that
/// makes no sense instead of guessing: a `memo` with no type is more likely a client
/// that forgot `memo_type` than one that wants no memo, and guessing wrong sends money
/// the recipient cannot attribute.
fn parse_memo(memo_type: Option<&str>, memo: Option<&str>) -> Result<StellarMemo, ApiError> {
    match (memo_type.map(str::trim).unwrap_or("none"), memo) {
        ("none", None) => Ok(StellarMemo::None),
        ("none", Some(_)) => Err(field_error(
            "memo",
            "must be omitted when memo_type is none; set memo_type to id or text to send a memo",
        )),
        ("id", Some(value)) => value
            .trim()
            .parse::<u64>()
            .map(StellarMemo::Id)
            .map_err(|_| {
                field_error(
                    "memo",
                    "must be a whole number from 0 to 18446744073709551615",
                )
            }),
        ("text", Some(value)) if !value.is_empty() && value.len() <= 28 => {
            Ok(StellarMemo::Text(value.to_string()))
        }
        ("text", Some(_)) => Err(field_error("memo", "must be 1 to 28 bytes of text")),
        ("id" | "text", None) => Err(field_error("memo", "is required for this memo_type")),
        _ => Err(field_error("memo_type", "must be none, id or text")),
    }
}
