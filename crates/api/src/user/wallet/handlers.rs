//! Wallet handlers: `/v1/wallet/*`.
//!
//! Every one of these is thin by rule — extract, convert, call one use case,
//! convert back. The transaction boundaries, the locking, and
//! the idempotency semantics all live in `app`; nothing here knows that a
//! balance is a row or that a transfer takes a lock.

use std::sync::Arc;

use actix_web::web;

use kudicall_app::error::UseCaseError;
use kudicall_app::wallet::get_balance::{GetBalance, GetBalanceQuery};
use kudicall_app::wallet::start_funding::StartFunding;
use kudicall_app::wallet::start_stellar_funding::StartStellarFunding;
use kudicall_app::wallet::transfer_funds::{TransferFunds, TransferOutcome};
use kudicall_app::wallet::withdraw_funds::{WithdrawFunds, WithdrawalOutcome};
use kudicall_domain::error::DomainError;

use crate::authz::{Authorized, UseWallet};
use crate::error::ApiError;
use crate::extractor::{Idempotent, ValidatedJson};
use crate::openapi::tags;
use crate::user::wallet::dto::{
    BalanceQuery, BalanceResponse, FundStellarRequest, FundWalletRequest,
    FundingInstructionResponse, StellarFundingInstructionResponse, TransferAccepted,
    TransferRequest, WithdrawAccepted, WithdrawRequest, WithdrawStellarRequest,
};

/// Send money to another user.
///
/// Moves the amount from the caller's wallet to the recipient's, settling
/// immediately — there is no provider in the loop. A wallet is opened for the
/// recipient if they have none.
///
/// Retrying with the same `Idempotency-Key` returns the original receipt and
/// moves nothing. Reusing that key for a *different* transfer is refused with
/// 409 rather than answered with the first one's result.
#[utoipa::path(
    post,
    path = "/v1/wallet/transfer",
    tag = tags::WALLET,
    request_body = TransferRequest,
    params(
        ("Idempotency-Key" = String, Header, description = "Client-generated UUID. Required. Reuse it verbatim when retrying."),
    ),
    responses(
        (status = 202, description = "Transfer recorded", body = TransferAccepted),
        (status = 400, description = "Idempotency-Key header missing or not a UUID", body = ApiError),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "The caller may not use a wallet", body = ApiError),
        (status = 404, description = "The caller has no wallet in this currency", body = ApiError),
        (status = 409, description = "The key was reused for a different transfer, or an earlier attempt is still running", body = ApiError),
        (status = 422, description = "Validation failed, or the balance is too low", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn transfer_handler(
    actor: Authorized<UseWallet>,
    idem: Idempotent,
    body: ValidatedJson<TransferRequest>,
    uc: web::Data<Arc<TransferFunds>>,
) -> Result<TransferAccepted, ApiError> {
    let command = body.into_inner().into_command(actor.user_id(), idem.key)?;
    // Both arms render through the same conversion, so a replayed answer is
    // byte-identical to the original one. A client cannot tell a retry from the
    // first attempt, which is what makes retrying safe to do blindly.
    let receipt = match uc.execute(command).await? {
        TransferOutcome::Executed(receipt) => receipt,
        TransferOutcome::Replayed(receipt) => {
            tracing::info!("transfer replayed from an idempotency record");
            receipt
        }
    };
    Ok(receipt.into())
}

/// Start adding money to your wallet.
///
/// Records what the caller intends to pay, opens a charge with the payment
/// provider against **our** reference, and returns both ways to pay it: a
/// hosted checkout URL and an SDK access code. Use one or the other.
///
/// No money moves here and no balance changes. The wallet is credited only when
/// the provider's signed webhook reports the payment against this reference, and
/// paying a different amount against it is refused rather than credited — which
/// is why the intent is written down before any money exists.
///
/// Requires an email on the caller's profile: the provider sends the payer's
/// receipt there and will not open a charge without one.
#[utoipa::path(
    post,
    path = "/v1/wallet/fund",
    tag = tags::WALLET,
    request_body = FundWalletRequest,
    responses(
        (status = 202, description = "Charge opened; pay against the returned reference", body = FundingInstructionResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "The caller may not use a wallet", body = ApiError),
        (status = 422, description = "Validation failed, or the profile has no email to send a receipt to", body = ApiError),
        (status = 500, description = "The payment provider could not be reached, or refused", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn fund_handler(
    actor: Authorized<UseWallet>,
    body: ValidatedJson<FundWalletRequest>,
    uc: web::Data<Arc<StartFunding>>,
) -> Result<FundingInstructionResponse, ApiError> {
    // No `Idempotent` here, and deliberately so: this writes an intent and
    // opens a charge, neither of which is a ledger entry. A retry produces a
    // second reference, and only the one actually paid against is ever
    // credited — that credit is guarded by a key derived from the provider's
    // reference, inside `FundWallet`.
    let instruction = uc
        .execute(body.into_inner().into_command(actor.user_id())?)
        .await?;
    Ok(instruction.into())
}

/// Your wallet balance.
///
/// Returns both the posted balance and the spendable one. Display the
/// spendable figure: the posted balance includes money a movement already in
/// flight has claimed, so offering to spend it will sometimes fail.
#[utoipa::path(
    get,
    path = "/v1/wallet/balance",
    tag = tags::WALLET,
    params(BalanceQuery),
    responses(
        (status = 200, description = "The wallet's balances", body = BalanceResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "The caller may not use a wallet", body = ApiError),
        (status = 404, description = "The caller has no wallet in this currency", body = ApiError),
        (status = 422, description = "Unsupported or malformed currency", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn balance_handler(
    actor: Authorized<UseWallet>,
    query: web::Query<BalanceQuery>,
    uc: web::Data<Arc<GetBalance>>,
) -> Result<web::Json<BalanceResponse>, ApiError> {
    let balance = uc
        .execute(GetBalanceQuery {
            // From the token, never the query string: there is no shape of this
            // request that reads somebody else's balance.
            user_id: actor.user_id(),
            currency: query.currency()?,
        })
        .await?;
    Ok(web::Json(balance.into()))
}

/// Withdraw funds from your wallet to a Nigerian bank account.
///
/// Reserves the amount plus the platform's withdrawal fee and queues the
/// payout — the money has not left yet. The reservation debits the wallet
/// immediately (so it cannot be spent twice), but the ledger transaction
/// stays pending until the payout provider settles it, which happens
/// asynchronously and is reported by a webhook, not by this response.
///
/// Retrying with the same `Idempotency-Key` returns the original receipt and
/// reserves nothing a second time. Reusing that key for a *different*
/// withdrawal is refused with 409 rather than answered with the first one's
/// result.
#[utoipa::path(
    post,
    path = "/v1/wallet/withdraw",
    tag = tags::WALLET,
    request_body = WithdrawRequest,
    params(
        ("Idempotency-Key" = String, Header, description = "Client-generated UUID. Required. Reuse it verbatim when retrying."),
    ),
    responses(
        (status = 202, description = "Withdrawal accepted and queued", body = WithdrawAccepted),
        (status = 400, description = "Idempotency-Key header missing or not a UUID", body = ApiError),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "The caller may not use a wallet", body = ApiError),
        (status = 404, description = "The caller has no wallet in this currency", body = ApiError),
        (status = 409, description = "The key was reused for a different withdrawal, or an earlier attempt is still running", body = ApiError),
        (status = 422, description = "Validation failed, or the balance (amount plus fee) is too low", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn withdraw_handler(
    actor: Authorized<UseWallet>,
    idem: Idempotent,
    body: ValidatedJson<WithdrawRequest>,
    uc: web::Data<Arc<WithdrawFunds>>,
) -> Result<WithdrawAccepted, ApiError> {
    let command = body.into_inner().into_command(actor.user_id(), idem.key)?;
    // Both arms render through the same conversion, so a replayed answer is
    // byte-identical to the original one (same reasoning as `transfer_handler`).
    let receipt = match uc.execute(command).await? {
        WithdrawalOutcome::Accepted(receipt) => receipt,
        WithdrawalOutcome::Replayed(receipt) => {
            tracing::info!("withdrawal replayed from an idempotency record");
            receipt
        }
    };
    Ok(receipt.into())
}

/// Marker registered as application data only when the Stellar rail may **send**
/// USDC (a signing key and a fee are configured).
///
/// A marker, not the use case, because `WithdrawFunds` is registered for every
/// deployment; what differs is whether this rail is switched on.
#[derive(Debug, Clone, Copy)]
pub struct StellarWithdrawalsEnabled;

/// The rail is not switched on in this deployment. 404, as for a route that does not
/// exist, rather than the framework's 500 for missing application data.
fn stellar_not_enabled() -> ApiError {
    ApiError::not_found("Stellar deposits and withdrawals are not available.")
}

/// Start a USDC deposit over Stellar.
///
/// Returns the account to send to, the asset and its issuer, and a **memo**. Send exactly
/// that asset to exactly that account with exactly that memo: the memo is the only thing
/// that says the payment is yours. A payment without it, in a different asset, or from a
/// lookalike issuer is never credited to anyone.
///
/// No money moves here. The wallet is credited, as a USD balance, when the payment is
/// seen on the network — usually within seconds. A payment of a different amount than
/// requested, or one that arrives after `expires_at`, is held for review rather than
/// credited.
///
/// 404 when the deployment has not enabled Stellar.
#[utoipa::path(
    post,
    path = "/v1/wallet/fund/stellar",
    tag = tags::WALLET,
    request_body = FundStellarRequest,
    responses(
        (status = 202, description = "Deposit opened; send the USDC as instructed", body = StellarFundingInstructionResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "The caller may not use a wallet", body = ApiError),
        (status = 404, description = "Stellar is not enabled in this deployment", body = ApiError),
        (status = 422, description = "Validation failed", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn fund_stellar_handler(
    actor: Authorized<UseWallet>,
    body: ValidatedJson<FundStellarRequest>,
    uc: Option<web::Data<Arc<StartStellarFunding>>>,
) -> Result<StellarFundingInstructionResponse, ApiError> {
    let uc = uc.ok_or_else(stellar_not_enabled)?;
    // No `Idempotent`, as with `fund_handler`: this writes an intent, not a ledger entry.
    // A retry opens a second one, and only an intent actually paid against is credited —
    // by a key derived from the transaction, inside `CreditStellarDeposit`.
    let instruction = uc
        .execute(body.into_inner().into_command(actor.user_id())?)
        .await?;
    Ok(instruction.into())
}

/// Withdraw USDC to a Stellar account.
///
/// Reserves the amount plus the platform's withdrawal fee and queues the payment. The
/// money has not left yet: the wallet is debited immediately so it cannot be spent
/// twice, but the transaction stays pending until the payment is confirmed on the
/// network, which a worker does within moments.
///
/// The destination must already exist and hold a USDC trustline to the accepted issuer;
/// otherwise the reservation is released and the withdrawal fails. The address checksum
/// is verified here, so a typo is refused before anything is reserved. **If the
/// destination is an exchange or custodial wallet, send its memo**, or the money
/// arrives and cannot be credited to you.
///
/// Retrying with the same `Idempotency-Key` returns the original receipt and reserves
/// nothing a second time. Reusing it for a *different* withdrawal is refused with 409.
///
/// 404 when the deployment has not enabled Stellar withdrawals.
#[utoipa::path(
    post,
    path = "/v1/wallet/withdraw/stellar",
    tag = tags::WALLET,
    request_body = WithdrawStellarRequest,
    params(
        ("Idempotency-Key" = String, Header, description = "Client-generated UUID. Required. Reuse it verbatim when retrying."),
    ),
    responses(
        (status = 202, description = "Withdrawal accepted and queued", body = WithdrawAccepted),
        (status = 400, description = "Idempotency-Key header missing or not a UUID", body = ApiError),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "The caller may not use a wallet", body = ApiError),
        (status = 404, description = "The caller has no USD wallet, or Stellar withdrawals are not enabled in this deployment", body = ApiError),
        (status = 409, description = "The key was reused for a different withdrawal, or an earlier attempt is still running", body = ApiError),
        (status = 422, description = "Validation failed (including a mistyped address), or the balance (amount plus fee) is too low", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn withdraw_stellar_handler(
    actor: Authorized<UseWallet>,
    idem: Idempotent,
    body: ValidatedJson<WithdrawStellarRequest>,
    enabled: Option<web::Data<StellarWithdrawalsEnabled>>,
    uc: web::Data<Arc<WithdrawFunds>>,
) -> Result<WithdrawAccepted, ApiError> {
    enabled.ok_or_else(stellar_not_enabled)?;
    let command = body.into_inner().into_command(actor.user_id(), idem.key)?;

    let outcome = uc
        .execute_stellar(command)
        .await
        .map_err(|error| match error {
            // The shared mapping for this error talks about bank account numbers. Here it
            // can only mean one thing: the platform's own deposit account.
            UseCaseError::Domain(DomainError::InvalidPayoutDestination) => {
                ApiError::validation(vec![crate::error::FieldError {
                    field: "address".to_string(),
                    message: "cannot be this platform's own deposit account".to_string(),
                }])
            }
            other => other.into(),
        })?;

    let receipt = match outcome {
        WithdrawalOutcome::Accepted(receipt) => receipt,
        WithdrawalOutcome::Replayed(receipt) => {
            tracing::info!("stellar withdrawal replayed from an idempotency record");
            receipt
        }
    };
    Ok(receipt.into())
}
