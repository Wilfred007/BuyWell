//! The single HTTP error type. `domain`/`app` errors convert into `ApiError`
//! at the handler boundary; only this module knows `StatusCode`.

use actix_web::http::StatusCode;
use actix_web::{HttpResponse, ResponseError};
use serde::Serialize;
use std::fmt;
use utoipa::ToSchema;

/// Stable, machine-readable error code. Clients switch on this, never the message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
pub enum ErrorCode {
    /// Request failed field validation.
    #[serde(rename = "request.validation")]
    Validation,
    /// Request body could not be parsed.
    #[serde(rename = "request.malformed")]
    Malformed,
    /// The `Idempotency-Key` header was absent, or was not a UUID.
    #[serde(rename = "request.idempotency_key")]
    IdempotencyKey,
    /// The requested resource does not exist.
    #[serde(rename = "resource.not_found")]
    NotFound,
    /// The `{subject_type}` path segment was not `user` or `store`.
    #[serde(rename = "favourites.invalid_subject_type")]
    FavouritesInvalidSubjectType,
    /// A user tried to favourite themselves.
    #[serde(rename = "favourites.cannot_favourite_self")]
    FavouritesCannotFavouriteSelf,
    /// The favourite target is missing or unavailable to the caller.
    #[serde(rename = "favourites.subject_not_found")]
    FavouritesSubjectNotFound,
    /// The caller may not favourite the target.
    #[serde(rename = "favourites.subject_not_visible")]
    FavouritesSubjectNotVisible,
    /// Too many favourite changes in a short time.
    #[serde(rename = "favourites.rate_limited")]
    FavouritesRateLimited,
    /// An idempotency key was reused for a different favourite request.
    #[serde(rename = "favourites.idempotency_key_reused")]
    FavouritesIdempotencyKeyReused,
    /// An unexpected server error occurred.
    #[serde(rename = "internal.error")]
    Internal,
    /// Auth request failed field validation.
    #[serde(rename = "auth.validation")]
    AuthValidation,
    /// The OTP was wrong, expired, consumed, or the challenge was unknown. One
    /// uniform code so verify is not an oracle for the specific cause.
    #[serde(rename = "auth.invalid_otp")]
    AuthInvalidOtp,
    /// Too many failed OTP attempts on this challenge.
    #[serde(rename = "auth.too_many_attempts")]
    AuthTooManyAttempts,
    /// Too many OTP requests for this phone.
    #[serde(rename = "auth.rate_limited")]
    AuthRateLimited,
    /// The OTP could not be delivered by the SMS provider.
    #[serde(rename = "auth.delivery_failed")]
    AuthDeliveryFailed,
    /// The media provider (Cloudflare Images or R2) failed; safe to retry.
    #[serde(rename = "media.provider_unavailable")]
    MediaProviderUnavailable,
    /// The refresh token was invalid, expired, revoked, or replayed. One uniform
    /// code so refresh is not an oracle for the specific cause.
    #[serde(rename = "auth.invalid_refresh")]
    AuthInvalidRefresh,
    /// The request lacked a valid access token.
    #[serde(rename = "auth.unauthenticated")]
    Unauthenticated,
    /// The transaction PIN was not exactly the required digits.
    #[serde(rename = "pin.invalid")]
    PinInvalid,
    /// The user has no transaction PIN yet.
    #[serde(rename = "pin.not_set")]
    PinNotSet,
    /// A PIN already exists; changing it needs the reset flow.
    #[serde(rename = "pin.already_set")]
    PinAlreadySet,
    /// The PIN was wrong.
    #[serde(rename = "pin.incorrect")]
    PinIncorrect,
    /// Too many wrong PINs; try again later.
    #[serde(rename = "pin.locked")]
    PinLocked,
    /// A PIN reset was attempted without a verified, unexpired reset code.
    #[serde(rename = "pin.reset_not_authorized")]
    PinResetNotAuthorized,
    /// The authenticated user lacks the permission the route requires.
    #[serde(rename = "auth.forbidden")]
    Forbidden,
    /// Image-similarity search is not configured for this deployment.
    #[serde(rename = "search.unavailable")]
    SearchUnavailable,
    /// The readiness probe could not reach a required downstream dependency.
    #[serde(rename = "system.not_ready")]
    NotReady,
    /// The wallet's available balance is too low for the requested movement.
    #[serde(rename = "wallet.insufficient_funds")]
    WalletInsufficientFunds,
    /// The wallet or ledger account is closed or suspended.
    #[serde(rename = "wallet.account_inactive")]
    WalletAccountInactive,
    /// The idempotency key was reused for a different request.
    #[serde(rename = "wallet.idempotency_conflict")]
    WalletIdempotencyConflict,
    /// An earlier request with this idempotency key is still running.
    #[serde(rename = "wallet.request_in_flight")]
    WalletRequestInFlight,
    /// The caller has no wallet in the requested currency.
    #[serde(rename = "wallet.not_found")]
    WalletNotFound,
    /// The caller has no email on file, which the payment provider requires.
    #[serde(rename = "wallet.email_required")]
    WalletEmailRequired,
    /// A provider webhook did not verify, or could not be read.
    #[serde(rename = "webhook.rejected")]
    WebhookRejected,
    /// The request conflicts with the resource's current state (e.g.
    /// confirming an already-confirmed upload).
    #[serde(rename = "resource.conflict")]
    Conflict,
    /// The acting user is neither the caller nor a callee on this call.
    #[serde(rename = "call.not_participant")]
    CallNotParticipant,
    /// The call (or this callee's row of it) is already in a terminal state.
    #[serde(rename = "call.already_terminal")]
    CallAlreadyTerminal,
    /// Calculator sharing requires an accepted call.
    #[serde(rename = "call.not_accepted")]
    CallNotAccepted,
    /// Someone else won the accept race on this call.
    #[serde(rename = "call.accept_race_lost")]
    CallAcceptRaceLost,
    /// A bulk-dispatch signal arrived for a candidate whose ring window has
    /// already moved on.
    #[serde(rename = "call.stale_dispatch")]
    CallStaleDispatch,
    /// Every configured PSTN trunk is at its concurrent-call cap.
    #[serde(rename = "call.no_sim_available")]
    CallNoSimAvailable,
    /// A user attempted to start a direct call to their own account.
    #[serde(rename = "call.cannot_call_self")]
    CallCannotCallSelf,
    /// Store and bulk call targets require a confirmed questionnaire.
    #[serde(rename = "call.questionnaire_required")]
    CallQuestionnaireRequired,
    /// A store fanout resolved no recipient other than the caller.
    #[serde(rename = "call.no_callable_recipients")]
    CallNoCallableRecipients,
    /// The store has no effective call-waiting configuration.
    #[serde(rename = "call.store_settings_not_found")]
    CallStoreSettingsNotFound,
    /// The store does not accept waiting calls while recipients are busy.
    #[serde(rename = "call.waiting_disabled")]
    CallWaitingDisabled,
    /// Call waiting is enabled, but the store's queue is disabled.
    #[serde(rename = "call.queue_disabled")]
    CallQueueDisabled,
    /// The store's call queue is at its configured capacity.
    #[serde(rename = "call.queue_full")]
    CallQueueFull,
    /// The referenced call queue entry does not exist.
    #[serde(rename = "call.queue_entry_not_found")]
    CallQueueEntryNotFound,
    /// The call queue entry expired before connection began.
    #[serde(rename = "call.queue_entry_expired")]
    CallQueueEntryExpired,
    /// The call queue entry is already in a terminal or incompatible state.
    #[serde(rename = "call.queue_entry_already_resolved")]
    CallQueueEntryAlreadyResolved,
    /// The acting caller does not own the call queue entry.
    #[serde(rename = "call.queue_entry_not_authorized")]
    CallQueueEntryNotAuthorized,
    /// The BVN was not exactly eleven ASCII decimal digits.
    #[serde(rename = "kyc.invalid_bvn")]
    KycInvalidBvn,
    /// The identity provider processed but rejected the BVN.
    #[serde(rename = "kyc.verification_failed")]
    KycVerificationFailed,
}

/// A single field-level validation failure.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct FieldError {
    /// The offending field's name.
    #[schema(example = "phone_number")]
    pub field: String,
    /// A human-readable, safe-to-display explanation.
    #[schema(example = "must be a valid E.164 phone number")]
    pub message: String,
}

/// The uniform API error body plus its HTTP status. Serialises to the stable
/// shape; `status` is transport-only and never serialised.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ApiError {
    /// Stable machine-readable code.
    #[schema(example = "request.validation")]
    pub code: ErrorCode,
    /// Human-readable explanation. Safe to display; never internal detail.
    #[schema(example = "Your request could not be processed.")]
    pub message: String,
    /// Field-level detail for validation failures.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fields: Option<Vec<FieldError>>,
    /// Correlation id to quote when reporting a problem.
    pub request_id: String,
    #[serde(skip)]
    #[schema(ignore)]
    status: StatusCode,
}

impl ApiError {
    fn new(status: StatusCode, code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            fields: None,
            request_id: uuid::Uuid::new_v4().to_string(),
            status,
        }
    }

    /// 422 — the BVN does not have the required eleven-digit shape.
    pub fn invalid_bvn() -> Self {
        Self::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            ErrorCode::KycInvalidBvn,
            "BVN must be exactly 11 numeric digits.",
        )
    }

    /// 422 — the provider could not verify the supplied BVN.
    pub fn bvn_verification_failed() -> Self {
        Self::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            ErrorCode::KycVerificationFailed,
            "The BVN could not be verified.",
        )
    }

    /// 422 — request failed field validation; `fields` carries the detail.
    pub fn validation(fields: Vec<FieldError>) -> Self {
        let mut e = Self::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            ErrorCode::Validation,
            "One or more fields are invalid.",
        );
        e.fields = Some(fields);
        e
    }

    /// 400 — the request body could not be parsed.
    pub fn malformed(_detail: impl Into<String>) -> Self {
        // Detail is intentionally dropped from the client-facing message; the
        // caller logs it. We keep a generic message.
        Self::new(
            StatusCode::BAD_REQUEST,
            ErrorCode::Malformed,
            "The request body could not be parsed.",
        )
    }

    /// A pagination cursor that isn't one this server issued for this list.
    /// A `400`, never a silent restart from the first page.
    pub fn invalid_cursor() -> Self {
        Self::new(
            StatusCode::BAD_REQUEST,
            ErrorCode::Malformed,
            "The cursor is invalid or does not belong to this list.",
        )
    }

    /// 400 — the `Idempotency-Key` header was absent, or was not a UUID.
    ///
    /// One code for both causes, because the client's remedy is the same: send
    /// a fresh UUID and retry. Refusing here rather than defaulting to a
    /// server-generated key is deliberate — a generated key is different on
    /// every retry, which is exactly the property idempotency must not have.
    pub fn idempotency_key_invalid() -> Self {
        Self::new(
            StatusCode::BAD_REQUEST,
            ErrorCode::IdempotencyKey,
            "The Idempotency-Key header is required and must be a UUID.",
        )
    }

    /// 404 — the requested resource does not exist.
    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, ErrorCode::NotFound, message)
    }

    /// 409 — the request conflicts with the resource's current state.
    pub fn conflict(message: impl Into<String>) -> Self {
        Self::new(StatusCode::CONFLICT, ErrorCode::Conflict, message)
    }

    /// 500 — an unexpected server error. Detail is logged by the caller.
    pub fn internal() -> Self {
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            ErrorCode::Internal,
            "An unexpected error occurred. Please try again.",
        )
    }

    /// 422 — an auth field failed validation.
    pub fn auth_validation(message: impl Into<String>) -> Self {
        Self::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            ErrorCode::AuthValidation,
            message,
        )
    }

    /// 401 — wrong/expired/consumed code or unknown challenge. Uniform message
    /// so verify is not an oracle for which of the four causes occurred.
    pub fn invalid_otp() -> Self {
        Self::new(
            StatusCode::UNAUTHORIZED,
            ErrorCode::AuthInvalidOtp,
            "Invalid or expired code.",
        )
    }

    /// 429 — the OTP challenge is locked after too many attempts.
    pub fn too_many_attempts() -> Self {
        Self::new(
            StatusCode::TOO_MANY_REQUESTS,
            ErrorCode::AuthTooManyAttempts,
            "Too many incorrect attempts. Request a new code.",
        )
    }

    /// 429 — too many OTP requests for this phone. `retry_after_secs` is logged
    /// context; the client-facing message stays generic.
    pub fn rate_limited(_retry_after_secs: i64) -> Self {
        Self::new(
            StatusCode::TOO_MANY_REQUESTS,
            ErrorCode::AuthRateLimited,
            "Too many requests. Please wait before trying again.",
        )
    }

    /// 502 — the SMS provider could not deliver the code.
    pub fn delivery_failed() -> Self {
        Self::new(
            StatusCode::BAD_GATEWAY,
            ErrorCode::AuthDeliveryFailed,
            "We could not send your code. Please try again shortly.",
        )
    }

    /// 502 — the media provider (Cloudflare Images or R2) failed. Retryable.
    pub fn media_provider_unavailable() -> Self {
        Self::new(
            StatusCode::BAD_GATEWAY,
            ErrorCode::MediaProviderUnavailable,
            "Media storage is temporarily unavailable. Please try again shortly.",
        )
    }

    /// 401 — the refresh token was invalid, expired, revoked, or replayed.
    /// Uniform message so refresh is not an oracle for which cause occurred.
    pub fn invalid_refresh() -> Self {
        Self::new(
            StatusCode::UNAUTHORIZED,
            ErrorCode::AuthInvalidRefresh,
            "Your session has expired. Please sign in again.",
        )
    }

    /// 422 — the PIN was not the required number of digits.
    pub fn pin_invalid() -> Self {
        Self::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            ErrorCode::PinInvalid,
            "Your PIN must be exactly 6 digits.",
        )
    }

    /// 409 — no PIN has been set yet.
    pub fn pin_not_set() -> Self {
        Self::new(
            StatusCode::CONFLICT,
            ErrorCode::PinNotSet,
            "You have not set a transaction PIN yet.",
        )
    }

    /// 409 — a PIN already exists.
    pub fn pin_already_set() -> Self {
        Self::new(
            StatusCode::CONFLICT,
            ErrorCode::PinAlreadySet,
            "A transaction PIN is already set. Use PIN reset to change it.",
        )
    }

    /// 403, not 401: mobile clients commonly treat any 401 as an expired session
    /// and sign the user out, which a mistyped PIN must not do.
    pub fn pin_incorrect() -> Self {
        Self::new(
            StatusCode::FORBIDDEN,
            ErrorCode::PinIncorrect,
            "That PIN is incorrect.",
        )
    }

    /// 429 — too many wrong PINs.
    pub fn pin_locked() -> Self {
        Self::new(
            StatusCode::TOO_MANY_REQUESTS,
            ErrorCode::PinLocked,
            "Too many incorrect PIN attempts. Please try again later.",
        )
    }

    /// 403 — the reset code was not verified, or its window expired.
    pub fn pin_reset_not_authorized() -> Self {
        Self::new(
            StatusCode::FORBIDDEN,
            ErrorCode::PinResetNotAuthorized,
            "Verify the code sent to your phone before resetting your PIN.",
        )
    }

    /// 401 — the request had no valid access token (missing, malformed, or the
    /// token failed verification). Uniform message; never says which.
    pub fn unauthenticated() -> Self {
        Self::new(
            StatusCode::UNAUTHORIZED,
            ErrorCode::Unauthenticated,
            "Authentication is required.",
        )
    }

    /// 403 — the caller is authenticated but lacks the required permission.
    pub fn forbidden() -> Self {
        Self::new(
            StatusCode::FORBIDDEN,
            ErrorCode::Forbidden,
            "You do not have permission to perform this action.",
        )
    }

    /// 400 — the favourite `subject_type` was not `user` or `store`.
    pub fn invalid_subject_type() -> Self {
        Self::new(
            StatusCode::BAD_REQUEST,
            ErrorCode::FavouritesInvalidSubjectType,
            "subject_type must be user or store.",
        )
    }

    /// 422 — a user tried to favourite their own account.
    pub fn cannot_favourite_self() -> Self {
        Self::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            ErrorCode::FavouritesCannotFavouriteSelf,
            "You cannot favourite yourself.",
        )
    }

    /// 404 — the favourite target is missing, or not available to the caller.
    /// One response for every ineligible case so nothing about the target leaks.
    pub fn favourite_subject_not_found() -> Self {
        Self::new(
            StatusCode::NOT_FOUND,
            ErrorCode::FavouritesSubjectNotFound,
            "No such user or store.",
        )
    }

    /// 403 — the caller may not favourite the target.
    pub fn favourite_subject_not_visible() -> Self {
        Self::new(
            StatusCode::FORBIDDEN,
            ErrorCode::FavouritesSubjectNotVisible,
            "You cannot favourite this user or store.",
        )
    }

    /// 429 — too many favourite changes in the last minute.
    pub fn favourites_rate_limited() -> Self {
        Self::new(
            StatusCode::TOO_MANY_REQUESTS,
            ErrorCode::FavouritesRateLimited,
            "Too many changes. Please wait a moment and try again.",
        )
    }

    /// 409 — the `Idempotency-Key` was already used for a different request.
    pub fn favourites_idempotency_key_reused() -> Self {
        Self::new(
            StatusCode::CONFLICT,
            ErrorCode::FavouritesIdempotencyKeyReused,
            "This Idempotency-Key was already used for a different request.",
        )
    }

    /// 503 — visual search infrastructure is not configured.
    pub fn search_unavailable() -> Self {
        Self::new(
            StatusCode::SERVICE_UNAVAILABLE,
            ErrorCode::SearchUnavailable,
            "Image search is temporarily unavailable.",
        )
    }

    /// 422 — the wallet's available balance is too low. The balance itself is
    /// deliberately **not** echoed: the caller reads it from the balance
    /// endpoint, and an error body is not the place to disclose it.
    pub fn insufficient_funds() -> Self {
        Self::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            ErrorCode::WalletInsufficientFunds,
            "Your balance is too low for this transaction.",
        )
    }

    /// 422 — the wallet or ledger account is closed or suspended.
    pub fn account_inactive() -> Self {
        Self::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            ErrorCode::WalletAccountInactive,
            "This wallet is not active.",
        )
    }

    /// 401 — a provider webhook failed signature verification. The body is not
    /// evidence of anything, so the message says nothing about it.
    pub fn webhook_rejected() -> Self {
        Self::new(
            StatusCode::UNAUTHORIZED,
            ErrorCode::WebhookRejected,
            "Webhook rejected.",
        )
    }

    /// 409 — the idempotency key was reused with different parameters. Neither
    /// replaying the first response nor executing the second is right.
    pub fn idempotency_conflict() -> Self {
        Self::new(
            StatusCode::CONFLICT,
            ErrorCode::WalletIdempotencyConflict,
            "This idempotency key was already used for a different request.",
        )
    }

    /// 409 — an earlier attempt with this key is still running. The client
    /// should retry the same key shortly rather than issuing a new one, which
    /// would be a second movement.
    pub fn request_in_flight() -> Self {
        Self::new(
            StatusCode::CONFLICT,
            ErrorCode::WalletRequestInFlight,
            "An earlier request with this key is still being processed. Retry shortly.",
        )
    }

    /// 404 — the caller has no wallet in the requested currency.
    pub fn wallet_not_found() -> Self {
        Self::new(
            StatusCode::NOT_FOUND,
            ErrorCode::WalletNotFound,
            "You do not have a wallet in this currency.",
        )
    }

    /// 422 — funding needs an email the account does not have. Client-fixable:
    /// accounts here are phone-first and an email is optional until the moment
    /// a payment provider needs somewhere to send a receipt.
    pub fn wallet_email_required() -> Self {
        Self::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            ErrorCode::WalletEmailRequired,
            "Add an email address to your profile before funding your wallet.",
        )
    }

    /// 503 — the readiness probe could not reach the database. Detail is
    /// logged by the caller; the client-facing message stays generic.
    pub fn not_ready() -> Self {
        Self::new(
            StatusCode::SERVICE_UNAVAILABLE,
            ErrorCode::NotReady,
            "The service is not ready to accept traffic.",
        )
    }

    /// 403 — the acting user is not a participant on this call.
    pub fn call_not_participant() -> Self {
        Self::new(
            StatusCode::FORBIDDEN,
            ErrorCode::CallNotParticipant,
            "You are not a participant on this call.",
        )
    }

    /// 409 — the call already reached a terminal state.
    pub fn call_already_terminal(status: kudicall_domain::calls::CallStatus) -> Self {
        Self::new(
            StatusCode::CONFLICT,
            ErrorCode::CallAlreadyTerminal,
            format!("This call is already {}.", status.as_str()),
        )
    }

    /// 409 — someone else won the accept race on this call.
    pub fn call_accept_race_lost() -> Self {
        Self::new(
            StatusCode::CONFLICT,
            ErrorCode::CallAcceptRaceLost,
            "Another recipient already accepted this call.",
        )
    }

    /// 409 — this ring window has already moved on.
    pub fn call_stale_dispatch() -> Self {
        Self::new(
            StatusCode::CONFLICT,
            ErrorCode::CallStaleDispatch,
            "This ring window has already expired.",
        )
    }

    /// 503 — every configured PSTN trunk is at capacity.
    pub fn call_no_sim_available() -> Self {
        Self::new(
            StatusCode::SERVICE_UNAVAILABLE,
            ErrorCode::CallNoSimAvailable,
            "No PSTN trunk is currently available. Try again shortly.",
        )
    }

    /// 422 — a user attempted to call themselves.
    pub fn call_cannot_call_self() -> Self {
        Self::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            ErrorCode::CallCannotCallSelf,
            "You cannot call yourself.",
        )
    }

    /// 422 — this call target requires a confirmed questionnaire.
    pub fn call_questionnaire_required() -> Self {
        Self::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            ErrorCode::CallQuestionnaireRequired,
            "A questionnaire is required for this call target.",
        )
    }

    /// 422 — the call target has no callable recipients.
    pub fn call_no_callable_recipients() -> Self {
        Self::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            ErrorCode::CallNoCallableRecipients,
            "This call target has no callable recipients.",
        )
    }

    /// 404 — the store has no effective call-waiting configuration.
    pub fn call_store_settings_not_found() -> Self {
        Self::new(
            StatusCode::NOT_FOUND,
            ErrorCode::CallStoreSettingsNotFound,
            "Call settings were not found for this store.",
        )
    }

    /// 422 — the store does not accept waiting calls while recipients are busy.
    pub fn call_waiting_disabled() -> Self {
        Self::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            ErrorCode::CallWaitingDisabled,
            "This store does not accept waiting calls.",
        )
    }

    /// 422 — call waiting is enabled, but the store's queue is disabled.
    pub fn call_queue_disabled() -> Self {
        Self::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            ErrorCode::CallQueueDisabled,
            "The call queue is disabled for this store.",
        )
    }

    /// 422 — the store's call queue is at its configured capacity.
    pub fn call_queue_full() -> Self {
        Self::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            ErrorCode::CallQueueFull,
            "This store's call queue is full.",
        )
    }

    /// 404 — the referenced call queue entry does not exist.
    pub fn call_queue_entry_not_found() -> Self {
        Self::new(
            StatusCode::NOT_FOUND,
            ErrorCode::CallQueueEntryNotFound,
            "No such call queue entry.",
        )
    }

    /// 409 — the call queue entry expired before connection began.
    pub fn call_queue_entry_expired() -> Self {
        Self::new(
            StatusCode::CONFLICT,
            ErrorCode::CallQueueEntryExpired,
            "This call queue entry has expired.",
        )
    }

    /// 409 — the call queue entry is already in a terminal or incompatible state.
    pub fn call_queue_entry_already_resolved() -> Self {
        Self::new(
            StatusCode::CONFLICT,
            ErrorCode::CallQueueEntryAlreadyResolved,
            "This call queue entry has already been resolved.",
        )
    }

    /// 403 — the acting caller does not own the call queue entry.
    pub fn call_queue_entry_not_authorized() -> Self {
        Self::new(
            StatusCode::FORBIDDEN,
            ErrorCode::CallQueueEntryNotAuthorized,
            "You do not have permission to manage this call queue entry.",
        )
    }
}

impl From<kudicall_app::error::UseCaseError> for ApiError {
    fn from(error: kudicall_app::error::UseCaseError) -> Self {
        use kudicall_app::error::UseCaseError as U;
        use kudicall_domain::DomainError as D;
        match error {
            U::Domain(D::InvalidPhoneNumber)
            | U::Domain(D::InvalidOtpFormat)
            | U::Domain(D::InvalidEmail)
            | U::Domain(D::WeakPassword) => {
                // Field-shape failures from the caller's own input (phone, OTP
                // format, admin email/password) — 422, one uniform code.
                ApiError::auth_validation("One or more fields are invalid.")
            }
            U::Domain(D::OtpMismatch)
            | U::Domain(D::OtpExpired)
            | U::Domain(D::OtpConsumed)
            | U::OtpChallengeNotFound => ApiError::invalid_otp(),
            U::Domain(D::OtpMaxAttempts) => ApiError::too_many_attempts(),
            U::Domain(D::InvalidPin) => ApiError::pin_invalid(),
            U::Domain(D::PinNotSet) => ApiError::pin_not_set(),
            U::Domain(D::PinAlreadySet) => ApiError::pin_already_set(),
            U::Domain(D::PinIncorrect) => ApiError::pin_incorrect(),
            U::Domain(D::PinLocked { .. }) => ApiError::pin_locked(),
            U::Domain(D::PinResetNotAuthorized) => ApiError::pin_reset_not_authorized(),
            // Verification failures are enforced by the auth extractors, not use
            // cases, but the mapping stays exhaustive: a token failure is a 401.
            U::Domain(D::InvalidAccessToken) => ApiError::unauthenticated(),
            U::RefreshInvalid | U::RefreshReuseDetected => ApiError::invalid_refresh(),
            U::RateLimited { retry_after_secs } => ApiError::rate_limited(retry_after_secs),
            U::ProviderUnavailable(source) => {
                tracing::warn!("otp delivery failed: {source:#}");
                ApiError::delivery_failed()
            }
            U::InvalidBvn => ApiError::invalid_bvn(),
            U::BvnVerificationFailed => ApiError::bvn_verification_failed(),
            U::Domain(D::Storage(detail)) => {
                tracing::error!("identity storage error: {detail}");
                ApiError::internal()
            }
            U::Domain(D::MediaProviderUnavailable(detail)) => {
                tracing::error!("media provider error: {detail}");
                ApiError::media_provider_unavailable()
            }
            // These two exist only to keep this match exhaustive over
            // DomainError — the profile flow catches both failure modes
            // earlier, in the api-layer DTO-to-command conversion
            // (crate::user::profile::dto::to_update_profile_command), so a
            // UseCaseError never actually carries them in practice.
            U::Domain(D::InvalidUrl) => ApiError::validation(vec![FieldError {
                field: "website".to_string(),
                message: "must be a valid http(s) URL".to_string(),
            }]),
            U::Domain(D::InvalidDateOfBirth) => ApiError::validation(vec![FieldError {
                field: "date_of_birth".to_string(),
                message: "must be a valid date, not in the future".to_string(),
            }]),
            U::UserNotFound => {
                tracing::error!("acting user's own record not found — data inconsistency");
                ApiError::internal()
            }
            U::Domain(D::InvalidCircleName) => ApiError::validation(vec![FieldError {
                field: "name".to_string(),
                message: "must be 1 to 255 characters".to_string(),
            }]),
            U::Domain(D::CircleCapacityExceeded) => ApiError::validation(vec![FieldError {
                field: "group".to_string(),
                message: "this group already has the maximum number of members".to_string(),
            }]),
            U::Domain(D::NotCircleMember) | U::Domain(D::InsufficientCircleRole) => {
                ApiError::forbidden()
            }
            U::Domain(D::CircleNotFound) => ApiError::not_found("No such contact group."),
            U::TargetUserNotFound { .. } => {
                ApiError::not_found("The specified user does not exist.")
            }
            // A webhook that does not verify gets nothing back but a 401: any
            // detail would help someone calibrate their next attempt.
            U::Domain(D::InvalidWebhookSignature) | U::Domain(D::MalformedWebhookPayload) => {
                ApiError::webhook_rejected()
            }
            // The provider *is* who they say they are, and money may really have
            // moved — these are ours to investigate, not the caller's to fix, so
            // they are 500s that page rather than 4xx that get retried forever.
            U::Domain(D::UnknownFundingReference { reference }) => {
                tracing::error!(%reference, "payment against a reference we never issued");
                ApiError::internal()
            }
            U::Domain(D::FundingAmountMismatch { expected, reported }) => {
                tracing::error!(%expected, %reported, "provider reported an amount nobody asked for");
                ApiError::internal()
            }
            U::Domain(D::InvalidFundingReference) => {
                tracing::error!("a funding reference we generated was empty");
                ApiError::internal()
            }
            // Only ever produced while reading a payment off Horizon, or a
            // stored Stellar value back out of the database — never from client
            // input — so a 500 that pages, not a 4xx the caller could fix.
            U::Domain(
                D::InvalidStellarAddress
                | D::InvalidStellarTxHash
                | D::InvalidStellarMemo
                | D::InvalidStellarAsset
                | D::InvalidStellarPayment,
            ) => {
                tracing::error!("a stellar value read from the network or storage was malformed");
                ApiError::internal()
            }
            // Same reasoning as UnknownFundingReference above, for the payout
            // side: the provider is real, but a reference we never dispatched
            // is ours to investigate.
            U::Domain(D::UnknownPayoutReference { reference }) => {
                tracing::error!(%reference, "payout outcome against a reference we never dispatched");
                ApiError::internal()
            }
            U::IdempotencyConflict => ApiError::idempotency_conflict(),
            U::IdempotencyInFlight => ApiError::request_in_flight(),
            U::WalletNotFound { .. } => ApiError::wallet_not_found(),
            U::ProfileEmailRequired => ApiError::wallet_email_required(),
            // Only ever produced by parsing a stored value back out of the
            // database (PhoneHash::parse on a corrupt row) — never from
            // client input, so this is a 500 like Storage/UserNotFound.
            U::Domain(D::InvalidPhoneHash) => {
                tracing::error!("stored phone hash failed to parse — data corruption");
                ApiError::internal()
            }
            U::ContactDiscoveryProfileNotFound => {
                tracing::error!(
                    "caller's contact discovery profile not found — data inconsistency"
                );
                ApiError::internal()
            }
            U::Domain(D::InvalidPushToken) => ApiError::validation(vec![FieldError {
                field: "token".to_string(),
                message: "must not be empty and at most 4096 characters".to_string(),
            }]),
            U::Domain(D::InvalidDeviceIdentifier) => ApiError::validation(vec![FieldError {
                field: "device_identifier".to_string(),
                message: "must not be empty and at most 255 characters".to_string(),
            }]),
            U::Domain(D::DeviceTokenNotFound) => ApiError::not_found("No such device."),
            U::Domain(D::AddressNotFound) => ApiError::not_found("No such address."),
            U::Domain(D::UserCategoryNotFound) => ApiError::not_found("No such category."),
            // No use case in this slice calls `PushSender` yet (nothing sends
            // a push), so this arm exists only to keep the match exhaustive
            // over `DomainError` — same reasoning as `InvalidUrl`/
            // `InvalidDateOfBirth` above.
            U::Domain(D::PushDeliveryFailed(detail)) => {
                tracing::error!("push delivery failed: {detail}");
                ApiError::internal()
            }
            U::Domain(D::InvalidConversationName) => ApiError::validation(vec![FieldError {
                field: "name".to_string(),
                message: "must be 1 to 255 characters".to_string(),
            }]),
            U::Domain(D::InvalidMessageBody) => ApiError::validation(vec![FieldError {
                field: "body".to_string(),
                message: "must not be empty and at most 4096 characters".to_string(),
            }]),
            U::Domain(D::MessageNotFound) => ApiError::not_found("No such message."),
            U::Domain(D::FavouriteSelf) => ApiError::cannot_favourite_self(),
            U::Domain(D::FavouriteSubjectNotFound) => ApiError::favourite_subject_not_found(),
            U::Domain(D::FavouriteSubjectNotVisible) => ApiError::favourite_subject_not_visible(),
            U::Domain(D::FavouriteRateLimited) => ApiError::favourites_rate_limited(),
            U::Domain(D::FavouriteIdempotencyKeyReused) => {
                ApiError::favourites_idempotency_key_reused()
            }
            // Presence lookups run over the WebSocket, which answers with a
            // CommandError; this arm only keeps the match exhaustive.
            U::Domain(D::PresenceNotPermitted) => ApiError::forbidden(),
            U::Domain(D::CannotBlockSelf) => ApiError::validation(vec![FieldError {
                field: "user_id".to_string(),
                message: "you cannot block yourself".to_string(),
            }]),
            U::InvalidReceiptBatch => ApiError::validation(vec![FieldError {
                field: "message_ids".to_string(),
                message: "must contain between 1 and 100 ids".to_string(),
            }]),
            // Receipts are acknowledged over the WebSocket only; if this ever
            // surfaces over HTTP it is the same uniform no-oracle refusal.
            U::Domain(D::ReceiptRejected) => ApiError::forbidden(),
            U::Domain(D::InvalidMessageKind) => ApiError::validation(vec![FieldError {
                field: "type".to_string(),
                message: "is not a supported message type".to_string(),
            }]),
            U::Domain(D::InvalidCaption) => ApiError::validation(vec![FieldError {
                field: "caption".to_string(),
                message: "must be at most 1024 characters".to_string(),
            }]),
            U::Domain(D::InvalidWaveform) => ApiError::validation(vec![FieldError {
                field: "waveform".to_string(),
                message: "must have 1 to 128 samples, each 0 to 255".to_string(),
            }]),
            U::Domain(D::InvalidImageDimensions) => ApiError::validation(vec![FieldError {
                field: "width".to_string(),
                message: "width and height must each be between 1 and 16384".to_string(),
            }]),
            U::Domain(D::InvalidMessageRelation) => ApiError::validation(vec![FieldError {
                field: "message_id".to_string(),
                message: "must reference a visible compatible message".to_string(),
            }]),
            U::Domain(D::InvalidReaction) => ApiError::validation(vec![FieldError {
                field: "reaction".to_string(),
                message: "must be non-empty and within the supported length".to_string(),
            }]),
            U::Domain(D::MessageEditWindowExpired) => {
                ApiError::conflict("This message can no longer be edited.")
            }
            U::Domain(D::MessageDeleted) => {
                ApiError::conflict("This message has already been deleted.")
            }
            U::Domain(D::MediaNotReady) => {
                ApiError::conflict("This media object is not ready to send.")
            }
            U::Domain(D::InvalidParticipants) => ApiError::validation(vec![FieldError {
                field: "participant_ids".to_string(),
                message: "invalid participants for this conversation".to_string(),
            }]),
            U::Domain(D::GroupCapacityExceeded) => ApiError::validation(vec![FieldError {
                field: "participant_ids".to_string(),
                message: "this conversation already has the maximum number of participants"
                    .to_string(),
            }]),
            U::Domain(D::ConversationNotFound) => ApiError::not_found("No such conversation."),
            U::Domain(D::CannotRequestMoneyFromSelf) => {
                ApiError::validation(vec![FieldError {
                    field: "payer_id".to_string(),
                    message: "must identify another conversation participant".to_string(),
                }])
            }
            U::Domain(D::NonPositivePaymentRequestAmount) => {
                ApiError::validation(vec![FieldError {
                    field: "amount".to_string(),
                    message: "must be greater than zero".to_string(),
                }])
            }
            U::Domain(D::InvalidChatAssignmentTransition { .. }) => {
                ApiError::conflict("This chat assignment can no longer be changed.")
            }
            U::Domain(D::ChatNotAssigned) => {
                ApiError::not_found("This conversation is not currently assigned.")
            }
            U::Domain(D::ChatAlreadyAssigned) => {
                ApiError::conflict("This conversation is already assigned — transfer it instead.")
            }
            U::Domain(D::InsufficientChatManagementRole) => ApiError::forbidden(),
            U::Domain(D::NotAStoreTeamMember) => ApiError::validation(vec![FieldError {
                field: "assign_to_user_id".to_string(),
                message: "must be a member of this store's team".to_string(),
            }]),
            U::Domain(D::InvalidCoordinate) => ApiError::validation(vec![FieldError {
                field: "latitude".to_string(),
                message: "latitude must be -90..=90 and longitude -180..=180".to_string(),
            }]),
            U::Domain(D::CannotShareLocationWithSelf) => {
                ApiError::validation(vec![FieldError {
                    field: "recipient_id".to_string(),
                    message: "cannot share your location with yourself".to_string(),
                }])
            }
            U::Domain(D::LocationSharingSessionNotFound) => {
                ApiError::not_found("No such location sharing session.")
            }
            U::Domain(D::InvalidLocationSharingTransition { .. }) => {
                ApiError::conflict("This location sharing session can no longer be changed.")
            }
            U::Domain(D::LocationSharingSessionExpired) => {
                ApiError::conflict("This location sharing session has expired.")
            }
            U::Domain(D::LocationSharingSessionNotActive) => {
                ApiError::conflict("This location sharing session is not currently active.")
            }
            // Shared by both instant-product and instant-service offers —
            // the variant carries no field name, so this uses the generic
            // "name" rather than guessing which of product_name/service_name
            // the caller sent.
            U::Domain(D::InvalidInstantOfferName) => ApiError::validation(vec![FieldError {
                field: "name".to_string(),
                message: "must be 1-200 characters".to_string(),
            }]),
            U::Domain(D::InstantProductOfferNotFound) => {
                ApiError::not_found("No such instant product offer.")
            }
            U::Domain(D::InstantServiceOfferNotFound) => {
                ApiError::not_found("No such instant service offer.")
            }
            U::Domain(D::InvalidInstantOfferTransition { .. }) => {
                ApiError::conflict("This offer has already been responded to.")
            }
            U::Domain(D::InstantOfferNotAccepted) => {
                ApiError::conflict("This offer has not been accepted.")
            }
            U::Domain(D::ChatRequestTargetSelectorRequired) => {
                ApiError::validation(vec![FieldError {
                    field: "keyword_id".to_string(),
                    message: "provide either a keyword_id or a category_id".to_string(),
                }])
            }
            U::Domain(D::ChatRequestTargetSelectorConflict) => {
                ApiError::validation(vec![FieldError {
                    field: "keyword_id".to_string(),
                    message: "provide only one of keyword_id or category_id, not both"
                        .to_string(),
                }])
            }
            U::Domain(D::ChatRequestNotFound) => ApiError::not_found("No such chat request."),
            U::Domain(D::ChatRequestNotPending) => {
                ApiError::conflict("This chat request is no longer pending.")
            }
            U::Domain(D::ChatRequestExpired) => {
                ApiError::conflict("This chat request has expired.")
            }
            U::Domain(D::ChatRequestTargetNotEligible) => ApiError::conflict(
                "This request is no longer available, or your store was not one of the notified vendors.",
            ),
            U::Domain(D::ChatRequestTargetNotPending) => {
                ApiError::conflict("Your store has already responded to this chat request.")
            }
            U::Domain(D::InstantProductSelfOffer) => ApiError::validation(vec![FieldError {
                field: "recipient_id".to_string(),
                message: "must be another call participant".to_string(),
            }]),
            U::Domain(D::InstantProductRecipientOnly) => ApiError::forbidden(),
            U::Domain(D::InvalidInstantProductResponse) => ApiError::validation(vec![FieldError {
                field: "action".to_string(),
                message: "must be accept or decline".to_string(),
            }]),
            U::Domain(D::InstantProductAlreadyResponded) => {
                ApiError::conflict("This product offer was already answered.")
            }
            U::Domain(D::CallInstantProductOfferNotFound) => {
                ApiError::not_found("No such product offer.")
            }
            U::Domain(D::InvalidLiveKitWebhook) => ApiError::webhook_rejected(),

            // ── Calls ──────────────────────────────────────────────────────
            // No call endpoint exists yet (D1), so like the wallet arms below
            // these exist to keep the match exhaustive ahead of the handlers
            // that will produce them.
            U::NotACallParticipant => ApiError::call_not_participant(),
            U::QuestionnaireUnsupportedDispatch => ApiError::validation(vec![FieldError {
                field: "questionnaire".into(),
                message: "This call does not support questionnaire replacement.".into(),
            }]),
            U::InvalidCalculatorShare => ApiError::validation(vec![FieldError {
                field: "calculator".into(),
                message: "Expression and result must be nonblank and within their length limits.".into(),
            }]),
            U::CallNotAccepted => ApiError::new(
                StatusCode::CONFLICT,
                ErrorCode::CallNotAccepted,
                "Calculator sharing requires an accepted call with an identified peer.",
            ),
            U::CallParticipantNotConnected => {
                ApiError::not_found("No connected presence exists for this user in the call.")
            }
            U::CallAlreadyTerminal { status } => ApiError::call_already_terminal(status),
            U::AcceptRaceLost { .. } => ApiError::call_accept_race_lost(),
            U::StaleDispatchAttempt => ApiError::call_stale_dispatch(),
            U::NoSimAvailable => ApiError::call_no_sim_available(),
            U::OfflineContactIsOnApp => ApiError::conflict(
                "This number belongs to an active KudiCall user; place an app call instead.",
            ),
            U::OfflineCallDuplicate => {
                ApiError::conflict("This offline-contact call attempt was already submitted.")
            }
            U::OfflineCallerRateLimited | U::OfflineTargetRateLimited => {
                ApiError::rate_limited(86_400)
            }
            U::CannotCallSelf => ApiError::call_cannot_call_self(),
            U::CallQuestionnaireRequired => ApiError::call_questionnaire_required(),
            U::NoCallableRecipients => ApiError::call_no_callable_recipients(),
            U::StoreCallSettingsNotFound => ApiError::call_store_settings_not_found(),
            U::CallWaitingDisabled => ApiError::call_waiting_disabled(),
            U::CallQueueDisabled => ApiError::call_queue_disabled(),
            U::CallQueueFull => ApiError::call_queue_full(),
            U::CallQueueEntryNotFound => ApiError::call_queue_entry_not_found(),
            U::CallQueueEntryExpired { .. } => ApiError::call_queue_entry_expired(),
            U::CallQueueEntryAlreadyResolved { .. } => {
                ApiError::call_queue_entry_already_resolved()
            }
            U::CallQueueEntryNotAuthorized => ApiError::call_queue_entry_not_authorized(),

            // ── Wallet / ledger ────────────────────────────────────────────
            // No wallet endpoint exists yet (that is O3), so like `InvalidUrl`
            // and `PushDeliveryFailed` above these arms exist to keep the match
            // exhaustive. They are written now, with the ledger, because the
            // status choice is a correctness decision and not a later guess.
            U::Domain(D::InsufficientFunds { .. }) => ApiError::insufficient_funds(),
            U::Domain(D::InactiveAccount) => ApiError::account_inactive(),
            U::Domain(D::SelfTransfer) => ApiError::validation(vec![FieldError {
                field: "recipient_id".to_string(),
                message: "cannot transfer to your own wallet".to_string(),
            }]),
            U::Domain(D::CurrencyMismatch { .. }) => ApiError::validation(vec![FieldError {
                field: "currency".to_string(),
                message: "does not match the wallet's currency".to_string(),
            }]),
            U::Domain(D::AccountNotFound) => ApiError::not_found("No such wallet."),
            U::Domain(D::InvalidPayoutDestination) => ApiError::validation(vec![FieldError {
                field: "account_number".to_string(),
                message: "must be a ten-digit NUBAN with a three-digit bank code".to_string(),
            }]),
            // Everything below is a defect on our side, never something the
            // caller can cause or fix: the legs are assembled by our own domain
            // services. `UnbalancedTransaction`
            // is a 500 and should page — a 4xx would blame the client for our
            // bug and would hide a ledger fault behind a validation message.
            U::Domain(e @ D::UnbalancedTransaction { .. })
            | U::Domain(e @ D::NonPositiveEntryAmount)
            | U::Domain(e @ D::TooFewEntries)
            | U::Domain(e @ D::MoneyScaleExceeded)
            | U::Domain(e @ D::AccountCurrencyMismatch)
            | U::Domain(e @ D::UnexpectedAccountKind)
            | U::Domain(e @ D::FeeExceedsGross)
            | U::Domain(e @ D::CannotReverseUnposted)
            | U::Domain(e @ D::StaleSnapshotSequence)
            | U::Domain(e @ D::InvalidStatusTransition)
            | U::Domain(e @ D::MoneyDivideByZero) => {
                tracing::error!("ledger invariant violated: {e}");
                ApiError::internal()
            }

            // ── Catalog / media ────────────────────────────────────────────
            U::Domain(D::KeywordNotFound) => ApiError::not_found("No such keyword."),
            U::Domain(D::KeywordSuggestionCategoryNotFound) => {
                ApiError::not_found("No such store category.")
            }
            U::Domain(D::ImageSearchUnavailable) => ApiError::search_unavailable(),
            U::RecommendationOwnerMismatch => ApiError::forbidden(),
            U::Domain(D::UnsupportedContentType) => ApiError::validation(vec![FieldError {
                field: "content_type".to_string(),
                message: "not an accepted content type for this media kind".to_string(),
            }]),
            U::Domain(D::MediaNotFound) => ApiError::not_found("No such media object."),
            U::Domain(D::MediaNotPending) => {
                ApiError::conflict("This media object was already confirmed.")
            }
            U::Domain(D::UploadNotFound) => {
                ApiError::conflict("The upload has not been received by the provider yet.")
            }

            // ── Commerce: Store, team, Product (Phase 11, slice 1) ──────────
            U::Domain(D::StoreNotFound) => ApiError::not_found("No such store."),
            U::Domain(D::ProductNotFound) => ApiError::not_found("No such product."),
            U::Domain(D::ServiceNotFound) => ApiError::not_found("No such service listing."),
            U::Domain(D::CatalogCategoryNotFound) => ApiError::not_found("No such catalog category."),
            U::Domain(D::TeamMemberNotFound) => {
                ApiError::not_found("No such team member.")
            }
            U::Domain(D::StoreInactive) => ApiError::validation(vec![FieldError {
                field: "store_id".to_string(),
                message: "this store is suspended".to_string(),
            }]),
            U::Domain(D::StoreIsNotMaster) => ApiError::validation(vec![FieldError {
                field: "master_store_id".to_string(),
                message: "must identify an active root store".to_string(),
            }]),
            U::Domain(D::ProductInactive) => ApiError::validation(vec![FieldError {
                field: "product_id".to_string(),
                message: "this product is deactivated".to_string(),
            }]),
            U::Domain(D::ServiceInactive) => ApiError::validation(vec![FieldError {
                field: "service_id".to_string(),
                message: "this service is deactivated".to_string(),
            }]),
            U::Domain(D::NonPositivePrice) => ApiError::validation(vec![FieldError {
                field: "price".to_string(),
                message: "must be a positive amount".to_string(),
            }]),
            U::Domain(D::TooManyServiceImages) => ApiError::validation(vec![FieldError {
                field: "image_ids".to_string(),
                message: "must contain at most five images".to_string(),
            }]),
            U::Domain(D::DuplicateServiceImage) => ApiError::validation(vec![FieldError {
                field: "image_ids".to_string(),
                message: "must not contain duplicates".to_string(),
            }]),
            U::Domain(D::InvalidServiceImage) => ApiError::validation(vec![FieldError {
                field: "image_ids".to_string(),
                message: "must reference your own confirmed image media".to_string(),
            }]),
            U::Domain(D::InvalidServicePagination) => ApiError::validation(vec![FieldError {
                field: "pagination".to_string(),
                message: "page must be at least 1 and limit must be between 1 and 100".to_string(),
            }]),
            U::Domain(D::InvalidRating) => ApiError::validation(vec![FieldError {
                field: "rating".to_string(),
                message: "must be between 1 and 5".to_string(),
            }]),
            U::Domain(D::StoreReviewNotFound) => ApiError::not_found("No such review."),
            U::Domain(D::NotAuthorizedForReview) => ApiError::forbidden(),
            U::Domain(D::ProductGroupNotFound) => ApiError::not_found("No such product group."),
            U::Domain(D::InvalidSelectionRange { .. }) => ApiError::validation(vec![FieldError {
                field: "selection_range".to_string(),
                message: "max_selections must be at least 1 and not less than min_selections"
                    .to_string(),
            }]),
            U::Domain(D::ServicePackageNotFound) => ApiError::not_found("No such service package."),
            U::Domain(D::InvalidItemsPagination) => ApiError::validation(vec![FieldError {
                field: "pagination".to_string(),
                message: "page must be at least 1 and limit must be between 1 and 100".to_string(),
            }]),
            U::Domain(D::TooManyProductImages) => ApiError::validation(vec![FieldError {
                field: "position".to_string(),
                message: "product cannot have more than five images".to_string(),
            }]),
            U::Domain(D::DuplicateProductImage) => ApiError::validation(vec![FieldError {
                field: "product_image".to_string(),
                message: "media_id and position must be unique for this product".to_string(),
            }]),
            U::Domain(D::InvalidProductImage) => ApiError::validation(vec![FieldError {
                field: "media_id".to_string(),
                message: "must reference your own confirmed image media".to_string(),
            }]),
            U::Domain(D::StoreCategoryNotFound) => ApiError::not_found("No such store category."),
            U::Domain(D::DuplicateTeamMember) => ApiError::validation(vec![FieldError {
                field: "target_user_id".to_string(),
                message: "already a member of this store's team".to_string(),
            }]),
            // Not in spec §7's table — commerce-a added this domain variant
            // without a corresponding api-layer mapping. Same 422 shape as
            // the other store/product validation failures above; it is the
            // same class of "caller sent a malformed request body" error.
            U::Domain(D::InvalidStoreHours) => ApiError::validation(vec![FieldError {
                field: "hours".to_string(),
                message: "must have exactly one entry per weekday, no duplicates, and matching open/close times".to_string(),
            }]),
            U::Domain(D::CannotRemoveLastOwner) => {
                ApiError::conflict("Cannot remove the store's last owner.")
            }
            U::Domain(D::NotAuthorizedForStore) => ApiError::forbidden(),

            // ── Commerce: Order, Cart, Escrow (Phase 11, slice 2) ────────────
            U::Domain(D::CartItemNotFound) => ApiError::not_found("No such cart item."),
            U::Domain(D::OrderNotFound) => ApiError::not_found("No such order."),
            U::Domain(D::EmptyCart) => ApiError::validation(vec![FieldError {
                field: "cart".to_string(),
                message: "your cart is empty".to_string(),
            }]),
            U::Domain(D::NonPositiveQuantity) => ApiError::validation(vec![FieldError {
                field: "quantity".to_string(),
                message: "must be a positive whole number".to_string(),
            }]),
            // 409, not 422 -- the request is well-formed, the order just
            // isn't in a state that permits it. Same reasoning
            // `CannotRemoveLastOwner` above uses for the same shape of
            // conflict (a spec correction: the written table originally said
            // 422, inconsistent with that existing precedent).
            U::Domain(D::InvalidOrderTransition { .. }) => {
                ApiError::conflict("This order cannot be changed from its current status.")
            }
            U::Domain(D::OrderNotAuthorized) => ApiError::forbidden(),
            // ── Geo reference data (D20) ─────────────────────────────────
            U::Domain(D::InvalidReferencePagination) => ApiError::validation(vec![FieldError {
                field: "pagination".to_string(),
                message: "page must be at least 1 and per_page must be between 1 and 100"
                    .to_string(),
            }]),
            U::Domain(D::RegionNotFound) => ApiError::not_found("No such region."),
            U::Domain(D::StateNotFound) => ApiError::not_found("No such state."),
            U::Domain(D::LgaNotFound) => ApiError::not_found("No such local government area."),
            U::Domain(D::CityNotFound) => ApiError::not_found("No such city."),
            // ── Notification feed (D21) ──────────────────────────────────
            U::Domain(D::InvalidNotificationPagination) => ApiError::validation(vec![FieldError {
                field: "pagination".to_string(),
                message: "page must be at least 1 and per_page must be between 1 and 100"
                    .to_string(),
            }]),
            U::Domain(D::NotificationNotFound) => ApiError::not_found("No such notification."),
            // ── Calls (Phase 14, sub-step A) ──────────────────────────────
            // Added ahead of the api-layer sub-step (D1/D2) purely to keep
            // the exhaustive match total — DomainError is matched here, so
            // a new domain variant breaks the whole workspace's build the
            // moment it lands, not just this crate's. Status codes mirror
            // the exact precedent already set for the structurally
            // identical commerce variants above: NotFound -> 404,
            // InvalidXTransition -> 409 (not 422 - that decision was made
            // and recorded for InvalidOrderTransition already, same shape
            // of error, same answer here).
            U::Domain(D::CallNotFound) => ApiError::not_found("No such call."),
            U::Domain(D::InvalidCallTransition { .. }) => {
                ApiError::conflict("This call cannot be changed from its current status.")
            }
            U::Domain(D::RoutingSessionNotFound) => {
                ApiError::not_found("No such routing session.")
            }
            U::Domain(D::InvalidRoutingSessionTransition { .. }) => ApiError::conflict(
                "This routing session cannot be changed from its current status.",
            ),
            U::Domain(D::VendorQueueAttemptNotFound) => {
                ApiError::not_found("No such vendor queue attempt.")
            }
            U::Domain(D::InvalidVendorQueueAttemptTransition { .. }) => ApiError::conflict(
                "This vendor queue attempt cannot be changed from its current status.",
            ),
        }
    }
}

impl From<validator::ValidationErrors> for ApiError {
    fn from(errors: validator::ValidationErrors) -> Self {
        let fields = errors
            .field_errors()
            .into_iter()
            .flat_map(|(field, errs)| {
                errs.iter().map(move |e| FieldError {
                    field: field.to_string(),
                    message: e
                        .message
                        .as_ref()
                        .map(|m| m.to_string())
                        .unwrap_or_else(|| format!("failed the '{}' rule", e.code)),
                })
            })
            .collect();
        ApiError::validation(fields)
    }
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}: {}", self.code, self.message)
    }
}

impl std::error::Error for ApiError {}

impl ResponseError for ApiError {
    fn status_code(&self) -> StatusCode {
        self.status
    }

    fn error_response(&self) -> HttpResponse {
        HttpResponse::build(self.status).json(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use actix_web::http::StatusCode;
    use actix_web::ResponseError;
    use kudicall_app::error::UseCaseError;
    use kudicall_domain::DomainError;
    use validator::Validate;

    #[test]
    fn all_four_401_causes_map_to_one_uniform_code_and_message() {
        let causes = [
            UseCaseError::Domain(DomainError::OtpMismatch),
            UseCaseError::Domain(DomainError::OtpExpired),
            UseCaseError::Domain(DomainError::OtpConsumed),
            UseCaseError::OtpChallengeNotFound,
        ];
        let mut messages = std::collections::HashSet::new();
        for cause in causes {
            let api: ApiError = cause.into();
            assert_eq!(api.status_code(), StatusCode::UNAUTHORIZED);
            let json = serde_json::to_value(&api).unwrap();
            assert_eq!(json["code"], "auth.invalid_otp");
            messages.insert(api.message.clone());
        }
        // exactly one message across all four causes — not an oracle
        assert_eq!(messages.len(), 1);
    }

    #[test]
    fn pin_errors_map_to_their_statuses_and_a_wrong_pin_is_never_a_401() {
        let cases = [
            (
                DomainError::InvalidPin,
                StatusCode::UNPROCESSABLE_ENTITY,
                "pin.invalid",
            ),
            (DomainError::PinNotSet, StatusCode::CONFLICT, "pin.not_set"),
            (
                DomainError::PinAlreadySet,
                StatusCode::CONFLICT,
                "pin.already_set",
            ),
            (
                DomainError::PinIncorrect,
                StatusCode::FORBIDDEN,
                "pin.incorrect",
            ),
            (
                DomainError::PinLocked {
                    until: chrono::DateTime::UNIX_EPOCH,
                },
                StatusCode::TOO_MANY_REQUESTS,
                "pin.locked",
            ),
            (
                DomainError::PinResetNotAuthorized,
                StatusCode::FORBIDDEN,
                "pin.reset_not_authorized",
            ),
        ];
        for (cause, status, code) in cases {
            let api: ApiError = UseCaseError::Domain(cause).into();
            assert_eq!(api.status_code(), status);
            assert_ne!(api.status_code(), StatusCode::UNAUTHORIZED);
            assert_eq!(serde_json::to_value(&api).unwrap()["code"], code);
        }
    }

    #[test]
    fn both_refresh_failures_map_to_one_uniform_401() {
        let causes = [
            UseCaseError::RefreshInvalid,
            UseCaseError::RefreshReuseDetected,
        ];
        let mut messages = std::collections::HashSet::new();
        for cause in causes {
            let api: ApiError = cause.into();
            assert_eq!(api.status_code(), StatusCode::UNAUTHORIZED);
            assert_eq!(
                serde_json::to_value(&api).unwrap()["code"],
                "auth.invalid_refresh"
            );
            messages.insert(api.message.clone());
        }
        // one message across both causes — not an oracle
        assert_eq!(messages.len(), 1);
    }

    #[test]
    fn maps_the_other_use_case_errors() {
        let cases = [
            (
                UseCaseError::Domain(DomainError::InvalidPhoneNumber),
                StatusCode::UNPROCESSABLE_ENTITY,
                "auth.validation",
            ),
            (
                UseCaseError::Domain(DomainError::OtpMaxAttempts),
                StatusCode::TOO_MANY_REQUESTS,
                "auth.too_many_attempts",
            ),
            (
                UseCaseError::RateLimited {
                    retry_after_secs: 60,
                },
                StatusCode::TOO_MANY_REQUESTS,
                "auth.rate_limited",
            ),
            (
                UseCaseError::ProviderUnavailable(anyhow::anyhow!("boom")),
                StatusCode::BAD_GATEWAY,
                "auth.delivery_failed",
            ),
            (
                UseCaseError::Domain(DomainError::Storage("db".into())),
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal.error",
            ),
            (
                UseCaseError::Domain(DomainError::MediaProviderUnavailable("cf 500".into())),
                StatusCode::BAD_GATEWAY,
                "media.provider_unavailable",
            ),
            (
                UseCaseError::Domain(DomainError::InvalidCaption),
                StatusCode::UNPROCESSABLE_ENTITY,
                "request.validation",
            ),
            (
                UseCaseError::Domain(DomainError::InvalidImageDimensions),
                StatusCode::UNPROCESSABLE_ENTITY,
                "request.validation",
            ),
            (
                UseCaseError::Domain(DomainError::InvalidWaveform),
                StatusCode::UNPROCESSABLE_ENTITY,
                "request.validation",
            ),
        ];
        for (err, status, code) in cases {
            let api: ApiError = err.into();
            assert_eq!(api.status_code(), status, "for code {code}");
            assert_eq!(serde_json::to_value(&api).unwrap()["code"], code);
        }
    }

    #[test]
    fn admin_field_errors_map_to_422_auth_validation() {
        // The admin-login/verify path adds InvalidEmail/WeakPassword; both are
        // the caller's own field input → 422, and share the auth.validation code.
        for cause in [
            UseCaseError::Domain(DomainError::InvalidEmail),
            UseCaseError::Domain(DomainError::WeakPassword),
        ] {
            let api: ApiError = cause.into();
            assert_eq!(api.status_code(), StatusCode::UNPROCESSABLE_ENTITY);
            assert_eq!(
                serde_json::to_value(&api).unwrap()["code"],
                "auth.validation"
            );
        }
    }

    #[test]
    fn unauthenticated_is_401_and_forbidden_is_403() {
        let un = ApiError::unauthenticated();
        assert_eq!(un.status_code(), StatusCode::UNAUTHORIZED);
        assert_eq!(
            serde_json::to_value(&un).unwrap()["code"],
            "auth.unauthenticated"
        );
        let fb = ApiError::forbidden();
        assert_eq!(fb.status_code(), StatusCode::FORBIDDEN);
        assert_eq!(serde_json::to_value(&fb).unwrap()["code"], "auth.forbidden");
    }

    #[test]
    fn validation_error_serialises_to_the_stable_shape() {
        let err = ApiError::validation(vec![FieldError {
            field: "phone".into(),
            message: "must be E.164".into(),
        }]);
        let json = serde_json::to_value(&err).unwrap();
        assert_eq!(json["code"], "request.validation");
        assert!(json["fields"][0]["field"] == "phone");
        assert!(json["request_id"].is_string());
        assert_eq!(err.status_code(), StatusCode::UNPROCESSABLE_ENTITY);
    }

    #[test]
    fn internal_error_hides_detail_and_is_500() {
        let err = ApiError::internal();
        let json = serde_json::to_value(&err).unwrap();
        assert_eq!(json["code"], "internal.error");
        // message is safe/generic, never internal detail
        assert!(!json["message"].as_str().unwrap().is_empty());
        assert!(json["fields"].is_null());
        assert_eq!(err.status_code(), StatusCode::INTERNAL_SERVER_ERROR);
    }

    #[test]
    fn circle_permission_failures_map_to_403() {
        for cause in [
            UseCaseError::Domain(DomainError::NotCircleMember),
            UseCaseError::Domain(DomainError::InsufficientCircleRole),
        ] {
            let api: ApiError = cause.into();
            assert_eq!(api.status_code(), StatusCode::FORBIDDEN);
        }
    }

    #[test]
    fn circle_not_found_and_target_user_not_found_map_to_404() {
        for cause in [
            UseCaseError::Domain(DomainError::CircleNotFound),
            UseCaseError::TargetUserNotFound {
                user_id: kudicall_common::UserId::generate(),
            },
        ] {
            let api: ApiError = cause.into();
            assert_eq!(api.status_code(), StatusCode::NOT_FOUND);
        }
    }

    #[test]
    fn circle_capacity_and_invalid_name_map_to_422() {
        for cause in [
            UseCaseError::Domain(DomainError::CircleCapacityExceeded),
            UseCaseError::Domain(DomainError::InvalidCircleName),
        ] {
            let api: ApiError = cause.into();
            assert_eq!(api.status_code(), StatusCode::UNPROCESSABLE_ENTITY);
        }
    }

    #[test]
    fn contacts_internal_errors_map_to_500_and_hide_detail() {
        for cause in [
            UseCaseError::Domain(DomainError::InvalidPhoneHash),
            UseCaseError::ContactDiscoveryProfileNotFound,
        ] {
            let api: ApiError = cause.into();
            assert_eq!(api.status_code(), StatusCode::INTERNAL_SERVER_ERROR);
            assert_eq!(
                serde_json::to_value(&api).unwrap()["code"],
                "internal.error"
            );
        }
    }

    #[test]
    fn call_queue_errors_have_stable_statuses_and_codes() {
        let cases = [
            (
                UseCaseError::StoreCallSettingsNotFound,
                StatusCode::NOT_FOUND,
                "call.store_settings_not_found",
            ),
            (
                UseCaseError::CallWaitingDisabled,
                StatusCode::UNPROCESSABLE_ENTITY,
                "call.waiting_disabled",
            ),
            (
                UseCaseError::CallQueueDisabled,
                StatusCode::UNPROCESSABLE_ENTITY,
                "call.queue_disabled",
            ),
            (
                UseCaseError::CallQueueFull,
                StatusCode::UNPROCESSABLE_ENTITY,
                "call.queue_full",
            ),
            (
                UseCaseError::CallQueueEntryNotFound,
                StatusCode::NOT_FOUND,
                "call.queue_entry_not_found",
            ),
            (
                UseCaseError::CallQueueEntryExpired {
                    queue_id: uuid::Uuid::new_v4(),
                },
                StatusCode::CONFLICT,
                "call.queue_entry_expired",
            ),
            (
                UseCaseError::CallQueueEntryAlreadyResolved {
                    status: kudicall_domain::calls::CallQueueStatus::Cancelled,
                },
                StatusCode::CONFLICT,
                "call.queue_entry_already_resolved",
            ),
            (
                UseCaseError::CallQueueEntryNotAuthorized,
                StatusCode::FORBIDDEN,
                "call.queue_entry_not_authorized",
            ),
        ];

        for (error, status, code) in cases {
            let api: ApiError = error.into();
            assert_eq!(api.status_code(), status, "for code {code}");
            assert_eq!(serde_json::to_value(&api).unwrap()["code"], code);
        }
    }

    #[test]
    fn from_validation_errors_maps_field_names() {
        #[derive(validator::Validate)]
        struct Demo {
            #[validate(length(min = 3))]
            name: String,
        }
        let errs = Demo { name: "a".into() }.validate().unwrap_err();
        let api: ApiError = errs.into();
        assert_eq!(api.status_code(), StatusCode::UNPROCESSABLE_ENTITY);
        assert!(api
            .fields
            .as_ref()
            .unwrap()
            .iter()
            .any(|f| f.field == "name"));
    }

    #[test]
    fn favourite_errors_map_to_their_status_and_code() {
        let cases = [
            (
                DomainError::FavouriteSelf,
                StatusCode::UNPROCESSABLE_ENTITY,
                "favourites.cannot_favourite_self",
            ),
            (
                DomainError::FavouriteSubjectNotFound,
                StatusCode::NOT_FOUND,
                "favourites.subject_not_found",
            ),
            (
                DomainError::FavouriteSubjectNotVisible,
                StatusCode::FORBIDDEN,
                "favourites.subject_not_visible",
            ),
            (
                DomainError::FavouriteRateLimited,
                StatusCode::TOO_MANY_REQUESTS,
                "favourites.rate_limited",
            ),
            (
                DomainError::FavouriteIdempotencyKeyReused,
                StatusCode::CONFLICT,
                "favourites.idempotency_key_reused",
            ),
        ];
        for (domain, status, code) in cases {
            let api: ApiError = UseCaseError::Domain(domain).into();
            assert_eq!(api.status_code(), status, "for code {code}");
            assert_eq!(serde_json::to_value(&api).unwrap()["code"], code);
        }
    }
}
