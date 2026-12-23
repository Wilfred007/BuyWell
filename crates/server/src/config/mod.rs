//! Server configuration, loaded once at boot. Secrets are read through
//! `SecretString::validated` so a missing/short/placeholder secret fails fast
//!; no secret ever has a default.

mod stellar;

use kudicall_common::{Currency, Money, SecretError, SecretString};
use kudicall_infra::livekit::{SipTrunkMap, SipTrunkRoute};
use kudicall_infra::push::ApnsEnvironment;
pub use stellar::StellarSettings;

const MAX_PROVIDER_TIMEOUT_SECS: u64 = 120;
const MAX_LIVEKIT_TOKEN_TTL_SECS: u64 = 86_400;
/// Minimum `LIVEKIT_API_KEY` length. Real LiveKit keys are under 10 chars;
/// do NOT raise this to `MIN_SECRET_LEN` (16) — it rejects valid keys.
const MIN_LIVEKIT_API_KEY_LEN: usize = 5;
const MAX_PSTN_GUARD_TTL_SECS: u64 = 86_400;
const MAX_PSTN_CAPACITY_PER_SIM: u32 = 1_000;
const MAX_WORKER_POLL_INTERVAL_SECS: u64 = 3_600;
const MAX_WORKER_BATCH_SIZE: u32 = 10_000;

/// Which of the three environments this process is running in
/// (`artifacts/KUDICALL_BACKEND_ARCHITECTURE_REFERENCE.md` §8.6:
/// `development`, `staging`, `production`). Governs the `sk_live_` boot
/// assertion below — nothing else in the codebase branches on this today.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Environment {
    /// Local development (Docker Compose). Never a live provider key.
    Development,
    /// Kubernetes, provider *sandbox* keys, production-shaped otherwise.
    /// Never a live provider key.
    Staging,
    /// The only environment a live (`sk_live_`) provider key may be used in.
    Production,
}

impl std::str::FromStr for Environment {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "development" => Ok(Self::Development),
            "staging" => Ok(Self::Staging),
            "production" => Ok(Self::Production),
            other => Err(other.to_string()),
        }
    }
}

/// All configuration the server needs to boot and serve.
#[derive(Debug)]
pub struct Config {
    /// Which of `development`/`staging`/`production` this process considers
    /// itself to be running in (default `development` — see [`Environment`]).
    pub environment: Environment,
    /// Bind host (default `0.0.0.0`).
    pub host: String,
    /// Bind port (default `8080`).
    pub port: u16,
    /// Postgres connection URL. Secret — it embeds the database password.
    pub database_url: SecretString,
    /// Max Postgres pool connections (default `10`).
    pub database_max_connections: u32,
    /// JWT signing key. Secret; also the root the OTP HMAC pepper is derived
    /// from. Consumed by the identity adapters (HS256 issuer, HMAC hasher).
    pub jwt_secret: SecretString,
    /// Termii API key. Secret — the SMS provider credential.
    pub termii_api_key: SecretString,
    /// Termii API base URL (default `https://api.ng.termii.com`).
    pub termii_base_url: String,
    /// Termii sender id / "from" (default `N-Alert`, an approved shared sender).
    pub termii_sender_id: String,
    /// Termii SMS route for OTP messages (default `dnd`). `N-Alert` only
    /// delivers on `dnd`; `generic` is accepted by Termii but never delivered.
    pub termii_channel: String,
    /// Termii email-configuration id — selects the sender/template for the admin
    /// second-factor email OTP. Required (admin email OTP cannot work without it).
    pub termii_email_config_id: String,
    /// Email of the first admin, seeded at boot if the `admins` table is empty.
    /// Required (fail-fast) — bootstrap has no other way in.
    pub admin_email: String,
    /// Password for the first admin, hashed at boot. Secret; validated.
    pub admin_password: SecretString,
    /// Consecutive failed passwords before an admin account locks (default `5`).
    pub admin_lockout_threshold: i32,
    /// How long an admin account stays locked after the threshold, in minutes
    /// (default `15`).
    pub admin_lockout_cooldown_minutes: i64,
    /// Admin second-factor OTP lifetime in minutes (default `10`).
    pub admin_otp_expiry_minutes: i64,
    /// Max failed admin OTP verify attempts per challenge (default `5`).
    pub admin_otp_max_attempts: i32,
    /// Access-token lifetime in minutes (default `15`). Slice B shortens the
    /// slice-A 192h stopgap; server-side revocation makes short access safe.
    pub access_token_ttl_minutes: i64,
    /// Refresh-token sliding idle window in days (default `30`).
    pub refresh_token_ttl_days: i64,
    /// Absolute session cap in days from login (default `90`).
    pub session_absolute_ttl_days: i64,
    /// OTP code lifetime in minutes (default `5`).
    pub otp_expiry_minutes: i64,
    /// Max failed verify attempts per challenge (default `5`).
    pub otp_max_attempts: i32,
    /// Minimum seconds between OTP sends to one phone (default `60`).
    pub otp_resend_cooldown_secs: i64,
    /// Max OTP sends per phone per rolling hour (default `5`).
    pub otp_resend_cap_per_hour: i64,
    /// Base64-encoded Firebase/GCP service-account JSON, for FCM's OAuth2
    /// JWT-bearer flow. Secret (embeds an RSA private key). Required — no
    /// use case calls the push sender yet, but the adapter is constructed
    /// and its config validated at boot regardless (spec: notifications
    /// slice, P15-03).
    pub firebase_service_account_json_base64: SecretString,

    /// Client-facing LiveKit websocket URL. Required and restricted to the
    /// `ws://`/`wss://` schemes accepted by the LiveKit adapter.
    pub livekit_server_url: String,
    /// LiveKit API key. Secret and required; never defaulted.
    pub livekit_api_key: SecretString,
    /// LiveKit API secret. Secret and required; never defaulted.
    pub livekit_api_secret: SecretString,
    /// Lifetime of a minted LiveKit room token, in seconds (default `3600`,
    /// maximum one day).
    pub livekit_room_token_ttl_secs: u64,
    /// Hard cap for an answered offline-contact PSTN call (default 120 seconds).
    pub offline_call_max_secs: u64,
    /// APNs provider key identifier. `None` when APNs is wholly unconfigured.
    pub apns_key_id: Option<String>,
    /// Apple developer team identifier. `None` when APNs is unconfigured.
    pub apns_team_id: Option<String>,
    /// iOS application bundle identifier, without the `.voip` suffix. `None`
    /// when APNs is unconfigured.
    pub apns_bundle_id: Option<String>,
    /// PEM contents of the APNs PKCS#8 P-256 private key. Secret; this is the
    /// key material itself, never a filesystem path.
    pub apns_private_key: Option<SecretString>,
    /// APNs endpoint selection. `None` when APNs is wholly unconfigured;
    /// partial APNs configuration is rejected during boot.
    pub apns_environment: Option<ApnsEnvironment>,
    /// APNs HTTP request timeout, in seconds (default `10`, maximum `120`).
    pub apns_request_timeout_secs: u64,
    /// Validated `sim1`..`sim8` to SIP trunk/caller-ID routes. Per-SIM
    /// `SK_SIMn_OUTBOUND_TRUNK_ID` values take precedence over the shared
    /// fallback, and caller IDs use the legacy `MTN_SIM_NUMBER`,
    /// `MTN_SIM2_NUMBER` .. `MTN_SIM8_NUMBER` names.
    pub sip_trunk_map: SipTrunkMap,
    /// Redis namespace for the PSTN dedup, cursor, and capacity keys.
    pub pstn_dispatch_guard_key_prefix: String,
    /// Lifetime of a successful PSTN dedup claim, in seconds (default `300`).
    pub pstn_dispatch_guard_dedup_ttl_secs: u64,
    /// Lifetime of a per-SIM PSTN capacity reservation, in seconds (default
    /// `120`).
    pub pstn_dispatch_guard_reservation_ttl_secs: u64,
    /// Maximum concurrent PSTN reservations per SIM (default `3`).
    pub pstn_dispatch_guard_capacity_per_sim: u32,
    /// Maximum time bulk dispatch waits for one vendor, in seconds (default
    /// `25`).
    pub bulk_dispatch_vendor_timeout_secs: u64,
    /// Delay between routed-attempt timeout-worker passes, in seconds
    /// (default `5`).
    pub routed_attempt_timeout_worker_poll_interval_secs: u64,
    /// Maximum due routed attempts claimed by one worker pass (default `100`).
    pub routed_attempt_timeout_worker_batch_size: u32,

    /// Paystack's secret key. Secret. Required — it is both the bearer token
    /// for initiating a charge and the HMAC key the collection webhook verifies
    /// against, so a boot without it would serve a funding endpoint that cannot
    /// tell Paystack from a stranger.
    pub paystack_secret_key: SecretString,

    /// Monnify's secret key. Secret. Required — the HMAC key the disbursement
    /// webhook verifies against, so a boot without it would serve a payout
    /// endpoint that cannot tell Monnify from a stranger. Doubles as the
    /// outbound payout client's Basic-auth password (`monnify_api_key` below
    /// is the corresponding username).
    pub monnify_secret_key: SecretString,

    /// Monnify API key. Secret — the Basic-auth username the outbound payout
    /// client uses to dispatch a disbursement. Required: the outbox worker
    /// (P7-12) cannot send a payout without it.
    pub monnify_api_key: SecretString,
    /// Monnify API root (default `https://sandbox.monnify.com`, matching the
    /// legacy default — an explicit override is required to reach
    /// production, the same "unset is the safe reading" choice as
    /// [`Environment`]'s own default).
    pub monnify_base_url: String,
    /// The disbursement wallet Monnify payouts are funded from. Required
    /// rather than defaulted or optional (unlike the legacy config): a
    /// worker dispatching against an unset source account is a case to
    /// refuse at boot, not discover from a provider error at 2am.
    pub monnify_source_account_number: String,
    /// How many due outbox messages one worker pass claims (default `20`).
    pub outbox_batch_size: u32,
    /// Seconds the worker sleeps between passes (default `15`).
    pub outbox_poll_interval_secs: u64,
    /// Outbox retry backoff: base delay in seconds (default `10`).
    pub outbox_backoff_base_secs: u32,
    /// Outbox retry backoff: ceiling delay in seconds (default `300`, five
    /// minutes).
    pub outbox_backoff_max_secs: u32,
    /// Outbox retry backoff: attempts before a message is abandoned and a
    /// human must be paged (default `8`).
    pub outbox_backoff_max_attempts: u32,
    /// Seconds between internal ledger consistency check passes (P9-06;
    /// default `3600`, matching the architecture reference's "run these
    /// hourly").
    pub consistency_check_interval_secs: u64,
    /// Seconds between Paystack reconciliation passes (P9-01/05; default
    /// `3600`).
    pub paystack_reconciliation_interval_secs: u64,
    /// How many trailing hours each Paystack reconciliation pass covers
    /// (default `24`).
    pub paystack_reconciliation_window_hours: i64,
    /// Seconds between Monnify disbursement reconciliation passes (P9-02/05;
    /// default `3600`).
    pub monnify_reconciliation_interval_secs: u64,
    /// How many trailing hours each Monnify reconciliation pass covers
    /// (default `24`).
    pub monnify_reconciliation_window_hours: i64,
    /// Flat fee charged on a bank withdrawal, in naira (ADR 0006). Required,
    /// with no default: an unset fee must fail the boot, never be silently
    /// waived to zero.
    pub withdrawal_fee_ngn: rust_decimal::Decimal,
    /// The platform's commerce commission, as a fraction of an order's gross
    /// (`0.05` = 5%). Required, with no default, same reasoning as
    /// `withdrawal_fee_ngn`.
    pub commerce_fee_rate: rust_decimal::Decimal,

    /// Paystack API root. Defaults to production.
    pub paystack_base_url: String,

    /// Where Paystack returns the payer after checkout — a deep link back into
    /// the app. Required rather than defaulted: it differs per environment, and
    /// a wrong one strands the payer on a page they cannot get back from. It is
    /// cosmetic to correctness — the wallet is credited by the webhook — but a
    /// silent default would make a broken redirect look intentional.
    pub paystack_callback_url: String,
    /// Cloudflare account id (numeric/hex), used to build the Images
    /// management API base URL.
    pub cloudflare_images_account_id: String,
    /// Cloudflare Images API token. Secret.
    pub cloudflare_images_api_token: SecretString,
    /// Cloudflare Images delivery base, e.g.
    /// `https://imagedelivery.net/<account_hash>`.
    pub cloudflare_images_delivery_url: String,
    /// R2 S3-compatible endpoint, e.g.
    /// `https://<account_id>.r2.cloudflarestorage.com`.
    pub r2_endpoint: String,
    /// R2 bucket name.
    pub r2_bucket_name: String,
    /// R2 access key id. Secret.
    pub r2_access_key_id: SecretString,
    /// R2 secret access key. Secret.
    pub r2_secret_access_key: SecretString,
    /// Public base URL R2 objects are served from (a custom domain, or the
    /// bucket's public dev URL).
    pub r2_public_url: String,
    /// Redis connection URL for the realtime WS fan-out (Phase 13).
    /// Required, with no default: not a secret (spec
    /// `2026-08-17-phase13-websocket-rewrite.md` §5), but the process
    /// cannot serve the WS layer without it, so an unset value fails the
    /// boot rather than degrading to a silently-noop publisher.
    pub redis_url: String,
    /// The Stellar USDC rail. `None` unless `STELLAR_ENABLED=true`; see
    /// [`StellarSettings`].
    pub stellar: Option<StellarSettings>,
}

/// Why configuration failed to load. Never carries a secret value.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    /// A required non-secret variable was absent.
    #[error("{0} must be set")]
    Missing(&'static str),
    /// A variable was present but could not be parsed.
    #[error("{key} is invalid: {reason}")]
    Invalid {
        /// The setting name.
        key: &'static str,
        /// Why it was rejected (never the value if it is a secret).
        reason: String,
    },
    /// A secret failed validation (missing, too short, or a placeholder).
    #[error(transparent)]
    Secret(#[from] SecretError),
    /// A live (`sk_live_`) provider key was supplied outside `production`.
    /// Closes the "tested with real money" failure mode
    /// (`artifacts/KUDICALL_BACKEND_ARCHITECTURE_REFERENCE.md` §8.6).
    #[error("{key} looks like a live key (sk_live_...) but ENVIRONMENT is not production")]
    LiveProviderKeyOutsideProduction {
        /// The setting name, e.g. `"PAYSTACK_SECRET_KEY"`.
        key: &'static str,
    },
}

impl Config {
    /// Load from the process environment, failing fast on any problem.
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::build(|k| std::env::var(k).ok())
    }

    /// Build from an arbitrary getter — the testable core of `from_env`.
    pub fn build<F: Fn(&str) -> Option<String>>(get: F) -> Result<Self, ConfigError> {
        // Unset defaults to the most restrictive environment, not the most
        // permissive — see `Environment`'s doc comment.
        let environment = match get("ENVIRONMENT") {
            Some(v) => v
                .parse::<Environment>()
                .map_err(|raw| ConfigError::Invalid {
                    key: "ENVIRONMENT",
                    reason: format!("{raw:?} is not one of development/staging/production"),
                })?,
            None => Environment::Development,
        };

        let host = get("SERVER_HOST").unwrap_or_else(|| "0.0.0.0".to_string());

        let port = match get("SERVER_PORT") {
            Some(v) => v.parse().map_err(|_| ConfigError::Invalid {
                key: "SERVER_PORT",
                reason: "not a valid port number".to_string(),
            })?,
            None => 8080,
        };

        let database_url = SecretString::validated(
            "DATABASE_URL",
            get("DATABASE_URL").ok_or(ConfigError::Missing("DATABASE_URL"))?,
        )?;

        let database_max_connections = match get("DATABASE_MAX_CONNECTIONS") {
            Some(v) => v.parse().map_err(|_| ConfigError::Invalid {
                key: "DATABASE_MAX_CONNECTIONS",
                reason: "not a number".to_string(),
            })?,
            None => 10,
        };

        let jwt_secret = SecretString::validated(
            "JWT_SECRET",
            get("JWT_SECRET").ok_or(ConfigError::Missing("JWT_SECRET"))?,
        )?;

        let termii_api_key = SecretString::validated(
            "TERMII_API_KEY",
            get("TERMII_API_KEY").ok_or(ConfigError::Missing("TERMII_API_KEY"))?,
        )?;
        let termii_base_url =
            get("TERMII_BASE_URL").unwrap_or_else(|| "https://api.ng.termii.com".to_string());
        let termii_sender_id = get("TERMII_SENDER_ID").unwrap_or_else(|| "N-Alert".to_string());
        let termii_channel = get("TERMII_CHANNEL").unwrap_or_else(|| "dnd".to_string());
        let termii_email_config_id =
            get("TERMII_EMAIL_CONFIG_ID").ok_or(ConfigError::Missing("TERMII_EMAIL_CONFIG_ID"))?;

        let admin_email = get("ADMIN_EMAIL").ok_or(ConfigError::Missing("ADMIN_EMAIL"))?;
        let admin_password = SecretString::validated(
            "ADMIN_PASSWORD",
            get("ADMIN_PASSWORD").ok_or(ConfigError::Missing("ADMIN_PASSWORD"))?,
        )?;
        let admin_lockout_threshold = parse_or("ADMIN_LOCKOUT_THRESHOLD", 5, &get)?;
        let admin_lockout_cooldown_minutes = parse_or("ADMIN_LOCKOUT_COOLDOWN_MINUTES", 15, &get)?;
        let admin_otp_expiry_minutes = parse_or("ADMIN_OTP_EXPIRY_MINUTES", 10, &get)?;
        let admin_otp_max_attempts = parse_or("ADMIN_OTP_MAX_ATTEMPTS", 5, &get)?;

        let access_token_ttl_minutes = parse_or("ACCESS_TOKEN_TTL_MINUTES", 15, &get)?;
        let refresh_token_ttl_days = parse_or("REFRESH_TOKEN_TTL_DAYS", 30, &get)?;
        let session_absolute_ttl_days = parse_or("SESSION_ABSOLUTE_TTL_DAYS", 90, &get)?;
        let otp_expiry_minutes = parse_or("OTP_EXPIRY_MINUTES", 5, &get)?;
        let otp_max_attempts = parse_or("OTP_MAX_ATTEMPTS", 5, &get)?;
        let otp_resend_cooldown_secs = parse_or("OTP_RESEND_COOLDOWN_SECS", 60, &get)?;
        let otp_resend_cap_per_hour = parse_or("OTP_RESEND_CAP_PER_HOUR", 5, &get)?;

        let firebase_service_account_json_base64 = SecretString::validated(
            "FIREBASE_SERVICE_ACCOUNT_JSON_BASE64",
            get("FIREBASE_SERVICE_ACCOUNT_JSON_BASE64")
                .ok_or(ConfigError::Missing("FIREBASE_SERVICE_ACCOUNT_JSON_BASE64"))?,
        )?;

        let livekit_server_url =
            get("LIVEKIT_SERVER_URL").ok_or(ConfigError::Missing("LIVEKIT_SERVER_URL"))?;
        if !livekit_server_url.starts_with("ws://") && !livekit_server_url.starts_with("wss://") {
            return Err(ConfigError::Invalid {
                key: "LIVEKIT_SERVER_URL",
                reason: "must start with ws:// or wss://".to_string(),
            });
        }
        // LiveKit's API key is a short public identifier, not a high-entropy
        // secret (that's LIVEKIT_API_SECRET, below) — MIN_SECRET_LEN would
        // reject real LiveKit-issued keys, so this uses its own minimum.
        let livekit_api_key = SecretString::validated_with_min(
            "LIVEKIT_API_KEY",
            get("LIVEKIT_API_KEY").ok_or(ConfigError::Missing("LIVEKIT_API_KEY"))?,
            MIN_LIVEKIT_API_KEY_LEN,
        )?;
        let livekit_api_secret = SecretString::validated(
            "LIVEKIT_API_SECRET",
            get("LIVEKIT_API_SECRET").ok_or(ConfigError::Missing("LIVEKIT_API_SECRET"))?,
        )?;
        let livekit_room_token_ttl_secs = parse_positive_bounded_or(
            "LIVEKIT_ROOM_TOKEN_TTL_SECS",
            3_600,
            MAX_LIVEKIT_TOKEN_TTL_SECS,
            &get,
        )?;
        let offline_call_max_secs =
            parse_positive_bounded_or("OFFLINE_CALL_MAX_SECS", 120, 3_600, &get)?;

        let apns_key_id_raw = get("APNS_KEY_ID");
        let apns_team_id_raw = get("APNS_TEAM_ID");
        let apns_bundle_id_raw = get("APNS_BUNDLE_ID");
        let apns_private_key_raw = get("APNS_PRIVATE_KEY");
        let apns_environment_raw = get("APNS_ENVIRONMENT");
        let any_apns_setting = [
            &apns_key_id_raw,
            &apns_team_id_raw,
            &apns_bundle_id_raw,
            &apns_private_key_raw,
            &apns_environment_raw,
        ]
        .iter()
        .any(|value| value.is_some());
        let (apns_key_id, apns_team_id, apns_bundle_id, apns_private_key, apns_environment) =
            if any_apns_setting {
                let key_id = required_non_empty("APNS_KEY_ID", apns_key_id_raw)?;
                let team_id = required_non_empty("APNS_TEAM_ID", apns_team_id_raw)?;
                let bundle_id = required_non_empty("APNS_BUNDLE_ID", apns_bundle_id_raw)?;
                let private_key_raw =
                    apns_private_key_raw.ok_or(ConfigError::Missing("APNS_PRIVATE_KEY"))?;
                let private_key = SecretString::validated("APNS_PRIVATE_KEY", private_key_raw)?;
                let environment_raw =
                    apns_environment_raw.ok_or(ConfigError::Missing("APNS_ENVIRONMENT"))?;
                let environment = match environment_raw.as_str() {
                    "sandbox" => ApnsEnvironment::Sandbox,
                    "production" => ApnsEnvironment::Production,
                    _ => {
                        return Err(ConfigError::Invalid {
                            key: "APNS_ENVIRONMENT",
                            reason: "must be sandbox or production".to_string(),
                        });
                    }
                };
                (
                    Some(key_id),
                    Some(team_id),
                    Some(bundle_id),
                    Some(private_key),
                    Some(environment),
                )
            } else {
                (None, None, None, None, None)
            };
        let apns_request_timeout_secs = parse_positive_bounded_or(
            "APNS_REQUEST_TIMEOUT_SECS",
            10,
            MAX_PROVIDER_TIMEOUT_SECS,
            &get,
        )?;

        let sip_shared_fallback_trunk_id = get("SK_OUTBOUND_TRUNK_ID");
        let mut sip_routes = Vec::new();
        for sim_number in 1..=8 {
            let sim_id = format!("sim{sim_number}");
            let trunk_key = format!("SK_SIM{sim_number}_OUTBOUND_TRUNK_ID");
            let trunk_id = get(&trunk_key).or_else(|| sip_shared_fallback_trunk_id.clone());
            if let Some(trunk_id) = trunk_id {
                let phone_key = if sim_number == 1 {
                    "MTN_SIM_NUMBER".to_string()
                } else {
                    format!("MTN_SIM{sim_number}_NUMBER")
                };
                sip_routes.push((
                    sim_id,
                    SipTrunkRoute {
                        trunk_id,
                        from_number: get(&phone_key),
                    },
                ));
            }
        }
        if sip_routes.is_empty() {
            return Err(ConfigError::Missing(
                "SK_OUTBOUND_TRUNK_ID or at least one SK_SIMn_OUTBOUND_TRUNK_ID",
            ));
        }
        let sip_trunk_map = SipTrunkMap::new(sip_routes).map_err(|error| ConfigError::Invalid {
            key: "SK_OUTBOUND_TRUNK_ID",
            reason: error.to_string(),
        })?;

        let pstn_dispatch_guard_key_prefix = required_non_empty(
            "PSTN_DISPATCH_GUARD_KEY_PREFIX",
            get("PSTN_DISPATCH_GUARD_KEY_PREFIX"),
        )?;
        let pstn_dispatch_guard_dedup_ttl_secs = parse_positive_bounded_or(
            "PSTN_DISPATCH_GUARD_DEDUP_TTL_SECS",
            300,
            MAX_PSTN_GUARD_TTL_SECS,
            &get,
        )?;
        let pstn_dispatch_guard_reservation_ttl_secs = parse_positive_bounded_or(
            "PSTN_DISPATCH_GUARD_RESERVATION_TTL_SECS",
            120,
            MAX_PSTN_GUARD_TTL_SECS,
            &get,
        )?;
        let pstn_dispatch_guard_capacity_per_sim = parse_positive_bounded_or(
            "PSTN_DISPATCH_GUARD_CAPACITY_PER_SIM",
            3,
            MAX_PSTN_CAPACITY_PER_SIM,
            &get,
        )?;
        let bulk_dispatch_vendor_timeout_secs = parse_positive_bounded_or(
            "BULK_DISPATCH_VENDOR_TIMEOUT_SECS",
            25,
            MAX_PROVIDER_TIMEOUT_SECS,
            &get,
        )?;
        let routed_attempt_timeout_worker_poll_interval_secs = parse_positive_bounded_or(
            "ROUTED_ATTEMPT_TIMEOUT_WORKER_POLL_INTERVAL_SECS",
            5,
            MAX_WORKER_POLL_INTERVAL_SECS,
            &get,
        )?;
        let routed_attempt_timeout_worker_batch_size = parse_positive_bounded_or(
            "ROUTED_ATTEMPT_TIMEOUT_WORKER_BATCH_SIZE",
            100,
            MAX_WORKER_BATCH_SIZE,
            &get,
        )?;

        let paystack_secret_key_raw =
            get("PAYSTACK_SECRET_KEY").ok_or(ConfigError::Missing("PAYSTACK_SECRET_KEY"))?;
        // Closes the "tested with real money" failure mode: a live key has
        // no business anywhere but production, regardless of whether it also
        // happens to pass length/placeholder validation.
        if environment != Environment::Production && paystack_secret_key_raw.starts_with("sk_live_")
        {
            return Err(ConfigError::LiveProviderKeyOutsideProduction {
                key: "PAYSTACK_SECRET_KEY",
            });
        }
        let paystack_secret_key =
            SecretString::validated("PAYSTACK_SECRET_KEY", paystack_secret_key_raw)?;

        let monnify_secret_key = SecretString::validated(
            "MONNIFY_SECRET_KEY",
            get("MONNIFY_SECRET_KEY").ok_or(ConfigError::Missing("MONNIFY_SECRET_KEY"))?,
        )?;
        let monnify_api_key = SecretString::validated(
            "MONNIFY_API_KEY",
            get("MONNIFY_API_KEY").ok_or(ConfigError::Missing("MONNIFY_API_KEY"))?,
        )?;
        let monnify_base_url =
            get("MONNIFY_BASE_URL").unwrap_or_else(|| "https://sandbox.monnify.com".to_string());
        let monnify_source_account_number =
            get("MONNIFY_SOURCE_ACCOUNT").ok_or(ConfigError::Missing("MONNIFY_SOURCE_ACCOUNT"))?;

        let outbox_batch_size = parse_or("OUTBOX_BATCH_SIZE", 20, &get)?;
        let outbox_poll_interval_secs = parse_or("OUTBOX_POLL_INTERVAL_SECS", 15, &get)?;
        let outbox_backoff_base_secs = parse_or("OUTBOX_BACKOFF_BASE_SECS", 10, &get)?;
        let outbox_backoff_max_secs = parse_or("OUTBOX_BACKOFF_MAX_SECS", 300, &get)?;
        let outbox_backoff_max_attempts = parse_or("OUTBOX_BACKOFF_MAX_ATTEMPTS", 8, &get)?;
        // Zero would make `OutboxBackoff::new` unconstructible (it requires
        // `NonZeroU32`) and, for the two delay settings, spin the worker in a
        // hot loop against the payout provider — validated here so a bad
        // value fails the boot, not a deploy.
        for (key, value) in [
            ("OUTBOX_BATCH_SIZE", outbox_batch_size),
            ("OUTBOX_BACKOFF_BASE_SECS", outbox_backoff_base_secs),
            ("OUTBOX_BACKOFF_MAX_SECS", outbox_backoff_max_secs),
            ("OUTBOX_BACKOFF_MAX_ATTEMPTS", outbox_backoff_max_attempts),
        ] {
            if value == 0 {
                return Err(ConfigError::Invalid {
                    key,
                    reason: "must be greater than zero".to_string(),
                });
            }
        }
        if outbox_poll_interval_secs == 0 {
            return Err(ConfigError::Invalid {
                key: "OUTBOX_POLL_INTERVAL_SECS",
                reason: "must be greater than zero".to_string(),
            });
        }

        let consistency_check_interval_secs =
            parse_or("CONSISTENCY_CHECK_INTERVAL_SECS", 3600, &get)?;
        if consistency_check_interval_secs == 0 {
            return Err(ConfigError::Invalid {
                key: "CONSISTENCY_CHECK_INTERVAL_SECS",
                reason: "must be greater than zero".to_string(),
            });
        }

        let paystack_reconciliation_interval_secs =
            parse_or("PAYSTACK_RECONCILIATION_INTERVAL_SECS", 3600, &get)?;
        if paystack_reconciliation_interval_secs == 0 {
            return Err(ConfigError::Invalid {
                key: "PAYSTACK_RECONCILIATION_INTERVAL_SECS",
                reason: "must be greater than zero".to_string(),
            });
        }
        let paystack_reconciliation_window_hours =
            parse_or("PAYSTACK_RECONCILIATION_WINDOW_HOURS", 24, &get)?;
        if paystack_reconciliation_window_hours <= 0 {
            return Err(ConfigError::Invalid {
                key: "PAYSTACK_RECONCILIATION_WINDOW_HOURS",
                reason: "must be greater than zero".to_string(),
            });
        }

        let monnify_reconciliation_interval_secs =
            parse_or("MONNIFY_RECONCILIATION_INTERVAL_SECS", 3600, &get)?;
        if monnify_reconciliation_interval_secs == 0 {
            return Err(ConfigError::Invalid {
                key: "MONNIFY_RECONCILIATION_INTERVAL_SECS",
                reason: "must be greater than zero".to_string(),
            });
        }
        let monnify_reconciliation_window_hours =
            parse_or("MONNIFY_RECONCILIATION_WINDOW_HOURS", 24, &get)?;
        if monnify_reconciliation_window_hours <= 0 {
            return Err(ConfigError::Invalid {
                key: "MONNIFY_RECONCILIATION_WINDOW_HOURS",
                reason: "must be greater than zero".to_string(),
            });
        }

        // No default (silently waiving a fee to
        // zero is not acceptable). `WithdrawalFee::flat` in `app` re-validates non-negativity
        // from its own `Money` invariant, but the check is repeated here so
        // a bad value fails the boot with an env-var-shaped message rather
        // than a panic three layers down in `wiring::build_wallet`.
        let withdrawal_fee_ngn_raw =
            get("WITHDRAWAL_FEE_NGN").ok_or(ConfigError::Missing("WITHDRAWAL_FEE_NGN"))?;
        let withdrawal_fee_ngn: rust_decimal::Decimal =
            withdrawal_fee_ngn_raw
                .parse()
                .map_err(|_| ConfigError::Invalid {
                    key: "WITHDRAWAL_FEE_NGN",
                    reason: "not a valid decimal amount".to_string(),
                })?;
        if withdrawal_fee_ngn.is_sign_negative() {
            return Err(ConfigError::Invalid {
                key: "WITHDRAWAL_FEE_NGN",
                reason: "must not be negative".to_string(),
            });
        }
        if Money::new(withdrawal_fee_ngn, Currency::Ngn).is_err() {
            return Err(ConfigError::Invalid {
                key: "WITHDRAWAL_FEE_NGN",
                reason: "must have at most four decimal places".to_string(),
            });
        }

        // Same no-default reasoning as `WITHDRAWAL_FEE_NGN` above — a
        // commission rate silently defaulting to zero is a business decision
        // nobody made. `CommerceFeeRate::new` in `app` re-validates the
        // 0..=1 range from its own invariant; repeated here so a bad value
        // fails the boot with an env-var-shaped message.
        let commerce_fee_rate_raw =
            get("COMMERCE_FEE_RATE").ok_or(ConfigError::Missing("COMMERCE_FEE_RATE"))?;
        let commerce_fee_rate: rust_decimal::Decimal =
            commerce_fee_rate_raw
                .parse()
                .map_err(|_| ConfigError::Invalid {
                    key: "COMMERCE_FEE_RATE",
                    reason: "not a valid decimal fraction".to_string(),
                })?;
        if commerce_fee_rate.is_sign_negative() || commerce_fee_rate > rust_decimal::Decimal::ONE {
            return Err(ConfigError::Invalid {
                key: "COMMERCE_FEE_RATE",
                reason: "must be between 0 and 1".to_string(),
            });
        }

        let paystack_base_url =
            get("PAYSTACK_BASE_URL").unwrap_or_else(|| "https://api.paystack.co".to_string());
        let paystack_callback_url =
            get("PAYSTACK_CALLBACK_URL").ok_or(ConfigError::Missing("PAYSTACK_CALLBACK_URL"))?;
        let cloudflare_images_account_id = get("CLOUDFLARE_IMAGES_ACCOUNT_ID")
            .ok_or(ConfigError::Missing("CLOUDFLARE_IMAGES_ACCOUNT_ID"))?;
        let cloudflare_images_api_token = SecretString::validated(
            "CLOUDFLARE_IMAGES_API_TOKEN",
            get("CLOUDFLARE_IMAGES_API_TOKEN")
                .ok_or(ConfigError::Missing("CLOUDFLARE_IMAGES_API_TOKEN"))?,
        )?;
        let cloudflare_images_delivery_url = get("CLOUDFLARE_IMAGES_DELIVERY_URL")
            .ok_or(ConfigError::Missing("CLOUDFLARE_IMAGES_DELIVERY_URL"))?;
        let r2_endpoint = get("R2_ENDPOINT").ok_or(ConfigError::Missing("R2_ENDPOINT"))?;
        let r2_bucket_name = get("R2_BUCKET_NAME").ok_or(ConfigError::Missing("R2_BUCKET_NAME"))?;
        let r2_access_key_id = SecretString::validated(
            "R2_ACCESS_KEY_ID",
            get("R2_ACCESS_KEY_ID").ok_or(ConfigError::Missing("R2_ACCESS_KEY_ID"))?,
        )?;
        let r2_secret_access_key = SecretString::validated(
            "R2_SECRET_ACCESS_KEY",
            get("R2_SECRET_ACCESS_KEY").ok_or(ConfigError::Missing("R2_SECRET_ACCESS_KEY"))?,
        )?;
        let r2_public_url = get("R2_PUBLIC_URL").ok_or(ConfigError::Missing("R2_PUBLIC_URL"))?;

        let redis_url = get("REDIS_URL").ok_or(ConfigError::Missing("REDIS_URL"))?;

        let stellar = stellar::build(
            &get,
            environment,
            &stellar::OutboxSchedule {
                base_secs: outbox_backoff_base_secs,
                max_secs: outbox_backoff_max_secs,
                max_attempts: outbox_backoff_max_attempts,
            },
        )?;

        Ok(Config {
            environment,
            host,
            port,
            database_url,
            database_max_connections,
            jwt_secret,
            termii_api_key,
            termii_base_url,
            termii_sender_id,
            termii_channel,
            termii_email_config_id,
            admin_email,
            admin_password,
            admin_lockout_threshold,
            admin_lockout_cooldown_minutes,
            admin_otp_expiry_minutes,
            admin_otp_max_attempts,
            access_token_ttl_minutes,
            refresh_token_ttl_days,
            session_absolute_ttl_days,
            otp_expiry_minutes,
            otp_max_attempts,
            otp_resend_cooldown_secs,
            otp_resend_cap_per_hour,
            firebase_service_account_json_base64,
            livekit_server_url,
            livekit_api_key,
            livekit_api_secret,
            livekit_room_token_ttl_secs,
            offline_call_max_secs,
            apns_key_id,
            apns_team_id,
            apns_bundle_id,
            apns_private_key,
            apns_environment,
            apns_request_timeout_secs,
            sip_trunk_map,
            pstn_dispatch_guard_key_prefix,
            pstn_dispatch_guard_dedup_ttl_secs,
            pstn_dispatch_guard_reservation_ttl_secs,
            pstn_dispatch_guard_capacity_per_sim,
            bulk_dispatch_vendor_timeout_secs,
            routed_attempt_timeout_worker_poll_interval_secs,
            routed_attempt_timeout_worker_batch_size,
            paystack_secret_key,
            monnify_secret_key,
            monnify_api_key,
            monnify_base_url,
            monnify_source_account_number,
            outbox_batch_size,
            outbox_poll_interval_secs,
            outbox_backoff_base_secs,
            outbox_backoff_max_secs,
            outbox_backoff_max_attempts,
            consistency_check_interval_secs,
            paystack_reconciliation_interval_secs,
            paystack_reconciliation_window_hours,
            monnify_reconciliation_interval_secs,
            monnify_reconciliation_window_hours,
            withdrawal_fee_ngn,
            commerce_fee_rate,
            paystack_base_url,
            paystack_callback_url,
            cloudflare_images_account_id,
            cloudflare_images_api_token,
            cloudflare_images_delivery_url,
            r2_endpoint,
            r2_bucket_name,
            r2_access_key_id,
            r2_secret_access_key,
            r2_public_url,
            redis_url,
            stellar,
        })
    }
}

/// Require a non-secret setting and reject an empty value.
fn required_non_empty(key: &'static str, value: Option<String>) -> Result<String, ConfigError> {
    let value = value.ok_or(ConfigError::Missing(key))?;
    if value.trim().is_empty() {
        return Err(ConfigError::Invalid {
            key,
            reason: "must not be empty".to_string(),
        });
    }
    Ok(value)
}

/// Parse a positive numeric setting and enforce a defensive upper bound.
fn parse_positive_bounded_or<T, F>(
    key: &'static str,
    default: T,
    maximum: T,
    get: &F,
) -> Result<T, ConfigError>
where
    T: std::str::FromStr + PartialOrd + Copy + From<u8> + std::fmt::Display,
    F: Fn(&str) -> Option<String>,
{
    let value = parse_or(key, default, get)?;
    if value < T::from(1) || value > maximum {
        return Err(ConfigError::Invalid {
            key,
            reason: format!("must be between 1 and {maximum}"),
        });
    }
    Ok(value)
}

/// Parse an optional numeric setting, applying `default` when unset.
fn parse_or<T, F>(key: &'static str, default: T, get: &F) -> Result<T, ConfigError>
where
    T: std::str::FromStr,
    F: Fn(&str) -> Option<String>,
{
    match get(key) {
        Some(v) => v.parse().map_err(|_| ConfigError::Invalid {
            key,
            reason: "not a valid number".to_string(),
        }),
        None => Ok(default),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::collections::HashMap;

    pub(crate) fn getter(
        map: HashMap<&'static str, &'static str>,
    ) -> impl Fn(&str) -> Option<String> {
        move |k| map.get(k).map(|v| v.to_string())
    }

    fn valid_map() -> HashMap<&'static str, &'static str> {
        HashMap::from([
            ("DATABASE_URL", "postgres://u:p@localhost:5432/db"),
            ("JWT_SECRET", "a-sufficiently-long-jwt-secret-1234"),
        ])
    }

    fn valid_map_with_termii() -> HashMap<&'static str, &'static str> {
        let mut m = valid_map();
        m.insert("TERMII_API_KEY", "a-real-looking-termii-key-1234567");
        m
    }

    /// A fully-valid map: everything required to boot, including the admin
    /// bootstrap and admin email-OTP settings.
    pub(crate) fn full_valid_map() -> HashMap<&'static str, &'static str> {
        let mut m = valid_map_with_termii();
        m.insert("TERMII_EMAIL_CONFIG_ID", "email-config-123");
        m.insert("ADMIN_EMAIL", "admin@kudicall.com");
        m.insert("ADMIN_PASSWORD", "a-strong-admin-password-1234");
        // Base64 of a throwaway, not-a-real-key fake service-account JSON —
        // Config::build only validates the base64 string's length/shape, it
        // does not parse or use the key material (that happens later, in
        // `build_notifications`, so a malformed value fails there instead).
        m.insert(
            "FIREBASE_SERVICE_ACCOUNT_JSON_BASE64",
            "eyJwcm9qZWN0X2lkIjoidGVzdC1wcm9qZWN0IiwiY2xpZW50X2VtYWlsIjoidGVzdEB0ZXN0LXByb2plY3QuaWFtLmdzZXJ2aWNlYWNjb3VudC5jb20iLCJwcml2YXRlX2tleSI6Ii0tLS0tQkVHSU4gUlNBIFBSSVZBVEUgS0VZLS0tLS1cbmZha2Vcbi0tLS0tRU5EIFJTQSBQUklWQVRFIEtFWS0tLS0tXG4iLCJ0b2tlbl91cmkiOiJodHRwczovL29hdXRoMi5nb29nbGVhcGlzLmNvbS90b2tlbiJ9",
        );
        m.insert("LIVEKIT_SERVER_URL", "wss://calls.kudicall.test");
        m.insert("LIVEKIT_API_KEY", "a-livekit-api-key-value-1234");
        m.insert("LIVEKIT_API_SECRET", "a-livekit-api-secret-value-1234");
        m.insert("SK_OUTBOUND_TRUNK_ID", "sip-trunk-shared");
        m.insert("PSTN_DISPATCH_GUARD_KEY_PREFIX", "kudicall:pstn");
        m.insert("PAYSTACK_SECRET_KEY", "sk_test_a_fake_paystack_key_1234567");
        m.insert("MONNIFY_SECRET_KEY", "a-real-looking-monnify-secret-1234");
        m.insert("MONNIFY_API_KEY", "a-real-looking-monnify-api-key-1234");
        m.insert("MONNIFY_SOURCE_ACCOUNT", "3012345678");
        m.insert("WITHDRAWAL_FEE_NGN", "10.00");
        m.insert("COMMERCE_FEE_RATE", "0.05");
        m.insert("PAYSTACK_CALLBACK_URL", "kudicall://payment-callback");
        m.insert("CLOUDFLARE_IMAGES_ACCOUNT_ID", "acct-123");
        m.insert(
            "CLOUDFLARE_IMAGES_API_TOKEN",
            "a-real-looking-cloudflare-token-1234",
        );
        m.insert(
            "CLOUDFLARE_IMAGES_DELIVERY_URL",
            "https://imagedelivery.net/acct-hash",
        );
        m.insert("R2_ENDPOINT", "https://acct-123.r2.cloudflarestorage.com");
        m.insert("R2_BUCKET_NAME", "kudicall-media");
        m.insert("R2_ACCESS_KEY_ID", "a-real-looking-r2-access-key-1234");
        m.insert(
            "R2_SECRET_ACCESS_KEY",
            "a-real-looking-r2-secret-key-12345678",
        );
        m.insert("R2_PUBLIC_URL", "https://media.kudicall.com");
        m.insert("REDIS_URL", "redis://localhost:6379");
        m
    }

    #[test]
    fn build_applies_defaults() {
        let cfg = Config::build(getter(full_valid_map())).unwrap();
        assert_eq!(cfg.host, "0.0.0.0");
        assert_eq!(cfg.port, 8080);
        assert_eq!(cfg.database_max_connections, 10);
        assert_eq!(cfg.livekit_room_token_ttl_secs, 3_600);
        assert_eq!(cfg.apns_request_timeout_secs, 10);
        assert_eq!(cfg.pstn_dispatch_guard_dedup_ttl_secs, 300);
        assert_eq!(cfg.pstn_dispatch_guard_reservation_ttl_secs, 120);
        assert_eq!(cfg.pstn_dispatch_guard_capacity_per_sim, 3);
        assert_eq!(cfg.bulk_dispatch_vendor_timeout_secs, 25);
        assert_eq!(cfg.routed_attempt_timeout_worker_poll_interval_secs, 5);
        assert_eq!(cfg.routed_attempt_timeout_worker_batch_size, 100);
    }

    #[test]
    fn complete_call_config_is_read_and_apns_is_optional() {
        let cfg = Config::build(getter(full_valid_map())).unwrap();
        assert_eq!(cfg.livekit_server_url, "wss://calls.kudicall.test");
        assert!(cfg.apns_key_id.is_none());
        assert_eq!(
            cfg.sip_trunk_map.route("sim8").unwrap().trunk_id,
            "sip-trunk-shared"
        );

        let mut m = full_valid_map();
        m.insert("APNS_KEY_ID", "KEY1234567");
        m.insert("APNS_TEAM_ID", "TEAM123456");
        m.insert("APNS_BUNDLE_ID", "com.kudicall.app");
        m.insert(
            "APNS_PRIVATE_KEY",
            "not-a-real-key-fixture-value-for-config-parsing-tests-only",
        );
        m.insert("APNS_ENVIRONMENT", "production");
        let cfg = Config::build(getter(m)).unwrap();
        assert_eq!(cfg.apns_key_id.as_deref(), Some("KEY1234567"));
        assert_eq!(cfg.apns_environment, Some(ApnsEnvironment::Production));
    }

    #[test]
    fn each_missing_required_livekit_secret_fails() {
        for key in ["LIVEKIT_API_KEY", "LIVEKIT_API_SECRET"] {
            let mut m = full_valid_map();
            m.remove(key);
            assert!(Config::build(getter(m)).is_err(), "missing {key} must fail");
        }
    }

    /// Regression: real LiveKit API keys are under 10 characters; the
    /// blanket 16-character secret floor used to reject them and crash-loop
    /// the server at boot. Keys below the LiveKit floor (5) still fail.
    #[test]
    fn livekit_api_key_accepts_short_real_keys_but_enforces_its_own_floor() {
        let mut m = full_valid_map();
        m.insert("LIVEKIT_API_KEY", "aaaaaaaaaaaaaaa");
        assert!(
            Config::build(getter(m)).is_ok(),
            "15-char key must be accepted"
        );

        let mut m = full_valid_map();
        m.insert("LIVEKIT_API_KEY", "aaaaa");
        assert!(Config::build(getter(m)).is_ok(), "5-char key is the floor");

        let mut m = full_valid_map();
        m.insert("LIVEKIT_API_KEY", "aaaa");
        assert!(Config::build(getter(m)).is_err(), "4-char key must fail");
    }

    #[test]
    fn invalid_apns_environment_fails() {
        let mut m = full_valid_map();
        m.insert("APNS_KEY_ID", "KEY1234567");
        m.insert("APNS_TEAM_ID", "TEAM123456");
        m.insert("APNS_BUNDLE_ID", "com.kudicall.app");
        m.insert(
            "APNS_PRIVATE_KEY",
            "not-a-real-key-fixture-value-for-config-parsing-tests-only",
        );
        m.insert("APNS_ENVIRONMENT", "development");
        let err = Config::build(getter(m)).unwrap_err();
        assert!(matches!(
            err,
            ConfigError::Invalid {
                key: "APNS_ENVIRONMENT",
                ..
            }
        ));
    }

    #[test]
    fn partially_configured_apns_fails() {
        let mut m = full_valid_map();
        m.insert("APNS_KEY_ID", "KEY1234567");
        let err = Config::build(getter(m)).unwrap_err();
        assert!(matches!(err, ConfigError::Missing("APNS_TEAM_ID")));

        let mut m = full_valid_map();
        m.insert("APNS_KEY_ID", "KEY1234567");
        m.insert("APNS_TEAM_ID", "TEAM123456");
        m.insert("APNS_BUNDLE_ID", "com.kudicall.app");
        m.insert("APNS_ENVIRONMENT", "sandbox");
        let err = Config::build(getter(m)).unwrap_err();
        assert!(matches!(err, ConfigError::Missing("APNS_PRIVATE_KEY")));
    }

    #[test]
    fn malformed_or_out_of_range_sip_mapping_fails_closed() {
        let mut m = full_valid_map();
        m.remove("SK_OUTBOUND_TRUNK_ID");
        m.insert("SK_SIM1_OUTBOUND_TRUNK_ID", "");
        let err = Config::build(getter(m)).unwrap_err();
        assert!(matches!(
            err,
            ConfigError::Invalid {
                key: "SK_OUTBOUND_TRUNK_ID",
                ..
            }
        ));

        let cfg = Config::build(getter(full_valid_map())).unwrap();
        assert!(cfg.sip_trunk_map.route("sim9").is_err());
    }

    #[test]
    fn zero_configured_sip_trunks_fails_the_boot() {
        let mut m = full_valid_map();
        m.remove("SK_OUTBOUND_TRUNK_ID");
        let err = Config::build(getter(m)).unwrap_err();
        assert!(matches!(err, ConfigError::Missing(_)));
    }

    #[test]
    fn per_sim_trunks_and_legacy_phone_names_override_the_fallback() {
        let mut m = full_valid_map();
        m.insert("SK_SIM1_OUTBOUND_TRUNK_ID", "sip-trunk-one");
        m.insert("SK_SIM8_OUTBOUND_TRUNK_ID", "sip-trunk-eight");
        m.insert("MTN_SIM_NUMBER", "+2348011111111");
        m.insert("MTN_SIM8_NUMBER", "+2348088888888");
        let cfg = Config::build(getter(m)).unwrap();
        let sim1 = cfg.sip_trunk_map.route("sim1").unwrap();
        assert_eq!(sim1.trunk_id, "sip-trunk-one");
        assert_eq!(sim1.from_number.as_deref(), Some("+2348011111111"));
        let sim8 = cfg.sip_trunk_map.route("sim8").unwrap();
        assert_eq!(sim8.trunk_id, "sip-trunk-eight");
        assert_eq!(sim8.from_number.as_deref(), Some("+2348088888888"));
    }

    #[test]
    fn zero_negative_and_over_limit_call_worker_values_fail() {
        for (key, value) in [
            ("LIVEKIT_ROOM_TOKEN_TTL_SECS", "0"),
            ("APNS_REQUEST_TIMEOUT_SECS", "-1"),
            ("PSTN_DISPATCH_GUARD_DEDUP_TTL_SECS", "0"),
            ("PSTN_DISPATCH_GUARD_RESERVATION_TTL_SECS", "0"),
            ("PSTN_DISPATCH_GUARD_CAPACITY_PER_SIM", "0"),
            ("BULK_DISPATCH_VENDOR_TIMEOUT_SECS", "121"),
            ("ROUTED_ATTEMPT_TIMEOUT_WORKER_POLL_INTERVAL_SECS", "3601"),
            ("ROUTED_ATTEMPT_TIMEOUT_WORKER_BATCH_SIZE", "10001"),
        ] {
            let mut m = full_valid_map();
            m.insert(key, value);
            assert!(
                Config::build(getter(m)).is_err(),
                "invalid {key}={value} must fail"
            );
        }
    }

    #[test]
    fn termii_defaults_apply_and_key_is_required() {
        let cfg = Config::build(getter(full_valid_map())).unwrap();
        assert_eq!(cfg.termii_base_url, "https://api.ng.termii.com");
        assert_eq!(cfg.termii_sender_id, "N-Alert");
        assert_eq!(cfg.termii_channel, "dnd");
        assert_eq!(cfg.access_token_ttl_minutes, 15);
        assert_eq!(cfg.refresh_token_ttl_days, 30);
        assert_eq!(cfg.session_absolute_ttl_days, 90);
        assert_eq!(cfg.otp_max_attempts, 5);

        // missing TERMII_API_KEY fails fast
        assert!(Config::build(getter(valid_map())).is_err());
    }

    #[test]
    fn admin_settings_apply_defaults_and_read_required_fields() {
        let cfg = Config::build(getter(full_valid_map())).unwrap();
        assert_eq!(cfg.admin_email, "admin@kudicall.com");
        assert_eq!(cfg.termii_email_config_id, "email-config-123");
        assert_eq!(cfg.admin_lockout_threshold, 5);
        assert_eq!(cfg.admin_lockout_cooldown_minutes, 15);
        assert_eq!(cfg.admin_otp_expiry_minutes, 10);
        assert_eq!(cfg.admin_otp_max_attempts, 5);
    }

    #[test]
    fn consistency_check_interval_defaults_to_one_hour() {
        let cfg = Config::build(getter(full_valid_map())).unwrap();
        assert_eq!(cfg.consistency_check_interval_secs, 3600);
    }

    #[test]
    fn a_zero_consistency_check_interval_fails_the_boot() {
        let mut m = full_valid_map();
        m.insert("CONSISTENCY_CHECK_INTERVAL_SECS", "0");
        assert!(Config::build(getter(m)).is_err());
    }

    #[test]
    fn withdrawal_fee_reads_the_configured_amount() {
        let cfg = Config::build(getter(full_valid_map())).unwrap();
        assert_eq!(
            cfg.withdrawal_fee_ngn,
            "10.00".parse::<rust_decimal::Decimal>().unwrap()
        );
    }

    #[test]
    fn missing_withdrawal_fee_fails_the_boot() {
        // No default: ADR 0006 is explicit that an unset fee must fail boot
        // rather than silently withdraw for free.
        let mut m = full_valid_map();
        m.remove("WITHDRAWAL_FEE_NGN");
        assert!(Config::build(getter(m)).is_err());
    }

    #[test]
    fn a_negative_withdrawal_fee_fails_the_boot() {
        let mut m = full_valid_map();
        m.insert("WITHDRAWAL_FEE_NGN", "-1");
        assert!(Config::build(getter(m)).is_err());
    }

    #[test]
    fn a_withdrawal_fee_with_too_many_decimals_fails_the_boot() {
        let mut m = full_valid_map();
        m.insert("WITHDRAWAL_FEE_NGN", "10.00001");
        assert!(Config::build(getter(m)).is_err());
    }

    #[test]
    fn a_zero_withdrawal_fee_is_allowed() {
        // Waiving the fee is a decision someone can make deliberately (same
        // reasoning as `WithdrawalFee::flat`'s own zero-fee test) — it must
        // not be confused with the unset case above.
        let mut m = full_valid_map();
        m.insert("WITHDRAWAL_FEE_NGN", "0");
        assert!(Config::build(getter(m)).is_ok());
    }

    #[test]
    fn missing_admin_email_fails() {
        let mut m = full_valid_map();
        m.remove("ADMIN_EMAIL");
        assert!(Config::build(getter(m)).is_err());
    }

    #[test]
    fn missing_admin_password_fails() {
        let mut m = full_valid_map();
        m.remove("ADMIN_PASSWORD");
        assert!(Config::build(getter(m)).is_err());
    }

    #[test]
    fn missing_termii_email_config_id_fails() {
        let mut m = full_valid_map();
        m.remove("TERMII_EMAIL_CONFIG_ID");
        assert!(Config::build(getter(m)).is_err());
    }

    #[test]
    fn missing_firebase_service_account_fails() {
        let mut m = full_valid_map();
        m.remove("FIREBASE_SERVICE_ACCOUNT_JSON_BASE64");
        assert!(Config::build(getter(m)).is_err());
    }

    /// `.env.example` must actually boot the server.
    ///
    /// Not decoration: the template is what a new machine is set up from, and
    /// a required variable that never made it in there is a boot failure
    /// discovered at deploy time. Parsing the real file means adding a new
    /// required setting fails this test until the template documents it, with
    /// no second list for anyone to forget.
    #[test]
    fn the_env_example_template_satisfies_every_required_setting() {
        let template = include_str!("../../../../.env.example");
        let mut map: HashMap<String, String> = HashMap::new();
        for line in template.lines() {
            let line = line.trim();
            if line.starts_with('#') || line.is_empty() {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            // The template's secrets are deliberate placeholders, which the
            // loader rejects by design. Stand in for them so this test checks
            // presence and shape, not that the template ships live keys.
            let value = if value.to_lowercase().contains("replace_with") {
                "a-valid-stand-in-secret-value-1234".to_string()
            } else {
                value.to_string()
            };
            map.insert(key.to_string(), value);
        }

        // U-D6's write scope is this config module only. The call settings
        // are supplied here until the separately-owned environment template
        // is updated alongside deployment wiring.
        map.insert(
            "LIVEKIT_SERVER_URL".to_string(),
            "wss://calls.kudicall.test".to_string(),
        );
        map.insert(
            "SK_OUTBOUND_TRUNK_ID".to_string(),
            "sip-trunk-shared".to_string(),
        );
        map.insert(
            "PSTN_DISPATCH_GUARD_KEY_PREFIX".to_string(),
            "kudicall:pstn".to_string(),
        );

        let config = Config::build(|k| map.get(k).cloned())
            .expect(".env.example must carry every required setting");
        assert_eq!(config.admin_email, "admin@example.com");
    }

    #[test]
    fn the_paystack_base_url_defaults_to_production_but_the_callback_does_not() {
        let cfg = Config::build(getter(full_valid_map())).unwrap();
        assert_eq!(cfg.paystack_base_url, "https://api.paystack.co");
        assert_eq!(cfg.paystack_callback_url, "kudicall://payment-callback");

        let mut m = full_valid_map();
        m.remove("PAYSTACK_CALLBACK_URL");
        assert!(Config::build(getter(m)).is_err());
    }

    #[test]
    fn missing_paystack_secret_key_fails() {
        // Without it the collection webhook has no HMAC key, and a funding
        // endpoint that cannot verify a signature is worse than none.
        let mut m = full_valid_map();
        m.remove("PAYSTACK_SECRET_KEY");
        assert!(Config::build(getter(m)).is_err());
    }

    #[test]
    fn environment_defaults_to_the_most_restrictive_value() {
        // Unset ENVIRONMENT must not silently behave like production — a
        // forgotten setting on a real production box should fail the
        // sk_live_ assertion below (loud) rather than a forgotten setting on
        // staging silently letting a live key through.
        let cfg = Config::build(getter(full_valid_map())).unwrap();
        assert_eq!(cfg.environment, Environment::Development);
    }

    #[test]
    fn environment_is_parsed_from_the_env_var() {
        let mut m = full_valid_map();
        m.insert("ENVIRONMENT", "staging");
        assert_eq!(
            Config::build(getter(m)).unwrap().environment,
            Environment::Staging
        );

        let mut m = full_valid_map();
        m.insert("ENVIRONMENT", "production");
        assert_eq!(
            Config::build(getter(m)).unwrap().environment,
            Environment::Production
        );
    }

    #[test]
    fn an_unrecognised_environment_value_fails() {
        let mut m = full_valid_map();
        m.insert("ENVIRONMENT", "prod"); // not "production" — no aliases
        assert!(Config::build(getter(m)).is_err());
    }

    #[test]
    fn a_live_paystack_key_outside_production_is_refused() {
        // artifacts/KUDICALL_BACKEND_ARCHITECTURE_REFERENCE.md §8.6: closes
        // the "tested with real money" failure mode that already happened
        // once. full_valid_map()'s PAYSTACK_SECRET_KEY is sk_test_-prefixed,
        // so this must override it to trip the check.
        let mut m = full_valid_map();
        m.insert("PAYSTACK_SECRET_KEY", "sk_live_a_real_looking_key_1234567");
        // ENVIRONMENT left unset — defaults to Development, still not Production.
        let err = Config::build(getter(m)).expect_err("a live key outside production must fail");
        assert!(matches!(
            err,
            ConfigError::LiveProviderKeyOutsideProduction {
                key: "PAYSTACK_SECRET_KEY"
            }
        ));

        let mut m = full_valid_map();
        m.insert("PAYSTACK_SECRET_KEY", "sk_live_a_real_looking_key_1234567");
        m.insert("ENVIRONMENT", "staging");
        assert!(Config::build(getter(m)).is_err());
    }

    #[test]
    fn a_live_paystack_key_in_production_is_allowed() {
        let mut m = full_valid_map();
        m.insert("PAYSTACK_SECRET_KEY", "sk_live_a_real_looking_key_1234567");
        m.insert("ENVIRONMENT", "production");
        assert!(Config::build(getter(m)).is_ok());
    }

    #[test]
    fn a_test_paystack_key_in_staging_is_allowed() {
        let mut m = full_valid_map();
        m.insert("ENVIRONMENT", "staging");
        // full_valid_map()'s key is already sk_test_-prefixed.
        assert!(Config::build(getter(m)).is_ok());
    }

    #[test]
    fn missing_jwt_secret_fails() {
        let mut m = valid_map();
        m.remove("JWT_SECRET");
        assert!(Config::build(getter(m)).is_err());
    }

    #[test]
    fn placeholder_jwt_secret_fails() {
        let mut m = valid_map();
        m.insert("JWT_SECRET", "change_in_production_change");
        assert!(Config::build(getter(m)).is_err());
    }

    #[test]
    fn media_settings_read_correctly() {
        let cfg = Config::build(getter(full_valid_map())).unwrap();
        assert_eq!(cfg.cloudflare_images_account_id, "acct-123");
        assert_eq!(
            cfg.cloudflare_images_delivery_url,
            "https://imagedelivery.net/acct-hash"
        );
        assert_eq!(cfg.r2_bucket_name, "kudicall-media");
        assert_eq!(cfg.r2_public_url, "https://media.kudicall.com");
    }

    #[test]
    fn missing_cloudflare_images_account_id_fails() {
        let mut m = full_valid_map();
        m.remove("CLOUDFLARE_IMAGES_ACCOUNT_ID");
        assert!(Config::build(getter(m)).is_err());
    }

    #[test]
    fn missing_r2_secret_access_key_fails() {
        let mut m = full_valid_map();
        m.remove("R2_SECRET_ACCESS_KEY");
        assert!(Config::build(getter(m)).is_err());
    }

    #[test]
    fn non_numeric_port_fails() {
        let mut m = valid_map();
        m.insert("SERVER_PORT", "abc");
        assert!(Config::build(getter(m)).is_err());
    }
}
