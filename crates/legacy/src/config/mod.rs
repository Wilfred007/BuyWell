use base64::{engine::general_purpose, Engine as _};
use serde::Deserialize;
use serde_json;
use std::env;
use std::fmt;
use std::fs;

/// Placeholder rendered in place of a secret field's value in `Debug` output.
/// Deriving `Debug` on a struct that holds a secret would print that secret the
/// moment anyone `{:?}`-logs the config, so the secret-bearing
/// structs below implement `Debug` by hand and substitute this marker.
const REDACTED: &str = "[REDACTED]";

#[derive(Debug, Clone)]
pub struct Config {
    pub server: ServerConfig,
    pub database: DatabaseConfig,
    pub redis: RedisConfig,
    pub auth: AuthConfig,
    pub termii: TermiiConfig,
    pub kyc: KycConfig,
    pub cloudflare: CloudflareConfig,
    pub google: GoogleConfig,
    pub typesense: TypesenseConfig,
    pub clip: ClipConfig,
    pub frontend: FrontendConfig,
    pub qdrant: QdrantConfig,
    pub firebase: FirebaseConfig,
    pub apns: ApnsConfig,
    pub direct_call: DirectCallConfig,
    pub monnify: MonnifyConfig,
}

#[derive(Debug, Deserialize, Clone)]
pub struct ServerConfig {
    pub host: String,
    pub port: u16,
}

#[derive(Deserialize, Clone)]
pub struct DatabaseConfig {
    pub url: String,
    pub max_connections: u32,
}

#[derive(Deserialize, Clone)]
pub struct RedisConfig {
    pub url: String,
}

#[derive(Deserialize, Clone)]
pub struct AuthConfig {
    pub session_duration_hours: u32,
    pub jwt_secret: String,
    pub otp_expiry_minutes: u32,
}

#[derive(Deserialize, Clone)]
pub struct TermiiConfig {
    pub api_key: String,
    pub base_url: String,
    pub message_type: String,
    pub from: String,
    pub channel: String,
    pub pin_attempts: u32,
    pub pin_length: u32,
    pub pin_placeholder: String,
    pub pin_type: String,
    pub email_configuration_id: String,
}

#[derive(Deserialize, Clone)]
pub struct KycConfig {
    pub paystack_base_url: String,
    pub paystack_secret_key: String,
}

#[derive(Clone)]
pub struct CloudflareConfig {
    pub account_id: String,
    pub api_token: String,
    pub delivery_url: String,
    pub email: String,
    pub upload_expiry_hours: Option<u32>,
    pub max_file_size_bytes: Option<usize>,
    pub allowed_mime_types: Option<Vec<String>>,
    // R2 Configuration
    pub r2_bucket_name: Option<String>,
    pub r2_access_key_id: Option<String>,
    pub r2_secret_access_key: Option<String>,
    pub r2_endpoint: Option<String>,
    pub r2_public_url: Option<String>,
}

#[derive(Deserialize, Clone)]
pub struct GoogleConfig {
    pub vision_api_key: Option<String>,
    pub gemini_api_key: Option<String>,
    // Service account fields
    pub service_account_type: Option<String>,
    pub project_id: Option<String>,
    pub private_key_id: Option<String>,
    pub private_key: Option<String>,
    pub client_email: Option<String>,
    pub client_id: Option<String>,
    pub auth_uri: Option<String>,
    pub token_uri: Option<String>,
    pub auth_provider_x509_cert_url: Option<String>,
    pub client_x509_cert_url: Option<String>,
    pub universe_domain: Option<String>,
}

#[derive(Deserialize, Clone)]
pub struct TypesenseConfig {
    pub host: String,
    pub api_key: String,
    pub model_name: String,
}

#[derive(Deserialize)]
struct GoogleServiceAccount {
    #[serde(rename = "type")]
    pub service_account_type: String,
    pub project_id: String,
    pub private_key_id: String,
    pub private_key: String,
    pub client_email: String,
    pub client_id: String,
    pub auth_uri: String,
    pub token_uri: String,
    pub auth_provider_x509_cert_url: String,
    pub client_x509_cert_url: String,
    pub universe_domain: String,
}

#[derive(Deserialize)]
struct FirebaseServiceAccount {
    #[serde(rename = "type")]
    pub service_account_type: String,
    pub project_id: String,
    pub private_key_id: String,
    pub private_key: String,
    pub client_email: String,
    pub client_id: String,
    pub auth_uri: String,
    pub token_uri: String,
    pub auth_provider_x509_cert_url: String,
    pub client_x509_cert_url: String,
    pub universe_domain: String,
}

#[derive(Debug, Deserialize, Clone)]
pub struct ClipConfig {
    pub model_name: String,
    pub model_revision: String,
    pub embedding_dimension: usize,
    pub batch_size: usize,
    pub device: String,        // "cpu" or "cuda"
    pub install_enabled: bool, // control installing/initializing CLIP model
}

#[derive(Debug, Deserialize, Clone)]
pub struct FrontendConfig {
    pub frontend_url: String,
}

#[derive(Deserialize, Clone)]
pub struct QdrantConfig {
    pub url: String,
    pub api_key: Option<String>,
    pub collection_name: String,
}

#[derive(Deserialize, Clone)]
pub struct FirebaseConfig {
    pub project_id: String,
    pub storage_bucket: String,
    // For HTTP v1 API - use service account or access token
    pub service_account_path: Option<String>, // Path to service account JSON file
    pub service_account_json: Option<String>, // Service account JSON content (from base64 env var)
    pub access_token: Option<String>,         // OAuth 2.0 access token (if provided directly)
}

#[derive(Deserialize, Clone)]
pub struct ApnsConfig {
    pub key_id: Option<String>,         // APNs Key ID (e.g., "YN9VVM8RWH")
    pub team_id: Option<String>,        // Apple Team ID (10 characters)
    pub bundle_id: Option<String>,      // App bundle ID (e.g., "com.kudicall.app")
    pub voip_key_path: Option<String>,  // Path to .p8 key file (e.g., "config/apns_voip_key.p8")
    pub voip_private_key: Option<String>, // Raw .p8 key contents (alternative to voip_key_path, preferred for cloud deployments)
}

#[derive(Deserialize, Clone)]
pub struct MonnifyConfig {
    pub base_url: String,
    pub api_key: String,
    pub secret_key: String,
    pub contract_code: String,
    pub source_account_number: Option<String>,
}

/// Direct Call / LiveKit SIP config for PSTN fallback (Online-to-Offline calls)
#[derive(Clone)]
pub struct DirectCallConfig {
    pub livekit_url: String,
    pub livekit_api_key: String,
    pub livekit_api_secret: String,
    pub sim_numbers: SimNumbers,
    /// Maximum candidates in a bulk dispatch queue (default 7)
    pub bulk_dispatch_pool_cap: usize,
    /// Seconds each vendor has to respond before the loop advances (default 25)
    pub bulk_dispatch_vendor_timeout_secs: u64,
    /// Hard cap on an offline (PSTN) contact call, from webhook-confirmed
    /// answer to forced hangup (default 120 — owner's "a minute or two",
    /// spec §5.3). Config-driven rather than hardcoded per the earlier
    /// decision to keep call-duration limits tunable without a redeploy.
    pub offline_call_max_secs: u64,
}

/// SIM numbers for multi-SIM outbound trunk selection
#[derive(Debug, Clone, Default)]
pub struct SimNumbers {
    pub sim1: Option<String>,
    pub sim2: Option<String>,
    pub sim3: Option<String>,
    pub sim4: Option<String>,
    pub sim5: Option<String>,
    pub sim6: Option<String>,
    pub sim7: Option<String>,
    pub sim8: Option<String>,
}

/// Read a required secret from the environment, failing fast at boot if it is
/// missing, too short, or a recognisable placeholder. The value
/// is never included in a panic message — only the setting name.
///
/// This is a dependency-free, legacy-local hardening: the `legacy` crate is
/// being dismantled and gains no new dependency. The rebuilt server uses
/// `common::SecretString` for the same guarantees.
fn required_secret(name: &str) -> String {
    let value = env::var(name)
        .unwrap_or_else(|_| panic!("{name} must be set — no default is allowed for a secret"));
    if value.len() < 16 {
        panic!("{name} is too short — a real secret is at least 16 characters");
    }
    const PLACEHOLDER_MARKERS: &[&str] = &[
        "change_in_production",
        "your_",
        "replace_with",
        "devkey",
        "devsecret",
        "sk_test_your",
        "changeme",
        "example",
    ];
    let lowered = value.to_lowercase();
    if PLACEHOLDER_MARKERS.iter().any(|m| lowered.contains(m)) {
        panic!("{name} looks like a placeholder, not a real secret");
    }
    value
}

/// Like `required_secret`, but scoped to LIVEKIT_API_KEY / LIVEKIT_API_SECRET
/// only. Every other secret in this file stays hard-required — this
/// carve-out exists because LiveKit gates exactly one feature (voice/video
/// calls; see `DirectCallConfig`'s callers) and nothing else in the API
/// depends on it.
///
/// `min_len` is caller-supplied rather than a fixed 16 like
/// `required_secret`: LiveKit Cloud issues `LIVEKIT_API_KEY` as `API` plus
/// 12 characters (15 total), shorter than every other secret in this file.
/// `LIVEKIT_API_SECRET` follows the longer, generic-secret format.
///
/// A missing or invalid value does NOT panic here. It logs a warning and
/// returns an empty string instead. This is not a bypass of the validation —
/// `LiveKitTokenService::create_token` takes the key/secret as plain
/// parameters and will still produce a JWT from an empty key, but LiveKit's
/// own server rejects that token as invalid the moment a client tries to
/// join a room with it. The failure still happens, honestly, at the actual
/// point of use — it just doesn't take down every other endpoint in the
/// process first. Once a real LiveKit key/secret is set, this behaves
/// identically to `required_secret` again (still enforces length and
/// placeholder checks on whatever value IS present).
fn optional_livekit_secret(name: &str, min_len: usize) -> String {
    match env::var(name) {
        Ok(value) if value.len() >= min_len => {
            let lowered = value.to_lowercase();
            const PLACEHOLDER_MARKERS: &[&str] = &[
                "change_in_production",
                "your_",
                "replace_with",
                "devkey",
                "devsecret",
                "sk_test_your",
                "changeme",
                "example",
            ];
            if PLACEHOLDER_MARKERS.iter().any(|m| lowered.contains(m)) {
                log::warn!("{name} looks like a placeholder — calls will fail until a real value is set");
                String::new()
            } else {
                value
            }
        }
        Ok(_) => {
            log::warn!("{name} is set but too short to be a real secret — calls will fail until it's replaced");
            String::new()
        }
        Err(_) => {
            log::warn!("{name} is not set — calls will fail until it's configured");
            String::new()
        }
    }
}

// --- Redacting `Debug` impls -------------------------------------------------
//
// Every struct below carries at least one secret. Deriving `Debug` would leak
// that secret into any log line, panic message, or error chain that formats the
// config with `{:?}`. Each impl therefore prints all non-secret fields as usual
// and substitutes `REDACTED` for the secrets. `Option` secrets are rendered as
// `Some("[REDACTED]")` / `None` so presence is still visible without disclosure.

impl fmt::Debug for DatabaseConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The URL embeds the database password, so the whole value is redacted.
        f.debug_struct("DatabaseConfig")
            .field("url", &REDACTED)
            .field("max_connections", &self.max_connections)
            .finish()
    }
}

impl fmt::Debug for RedisConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The URL may embed credentials, so the whole value is redacted.
        f.debug_struct("RedisConfig")
            .field("url", &REDACTED)
            .finish()
    }
}

impl fmt::Debug for AuthConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AuthConfig")
            .field("session_duration_hours", &self.session_duration_hours)
            .field("jwt_secret", &REDACTED)
            .field("otp_expiry_minutes", &self.otp_expiry_minutes)
            .finish()
    }
}

impl fmt::Debug for TermiiConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TermiiConfig")
            .field("api_key", &REDACTED)
            .field("base_url", &self.base_url)
            .field("message_type", &self.message_type)
            .field("from", &self.from)
            .field("channel", &self.channel)
            .field("pin_attempts", &self.pin_attempts)
            .field("pin_length", &self.pin_length)
            .field("pin_placeholder", &self.pin_placeholder)
            .field("pin_type", &self.pin_type)
            .field("email_configuration_id", &self.email_configuration_id)
            .finish()
    }
}

impl fmt::Debug for KycConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("KycConfig")
            .field("paystack_base_url", &self.paystack_base_url)
            .field("paystack_secret_key", &REDACTED)
            .finish()
    }
}

impl fmt::Debug for CloudflareConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CloudflareConfig")
            .field("account_id", &self.account_id)
            .field("api_token", &REDACTED)
            .field("delivery_url", &self.delivery_url)
            .field("email", &self.email)
            .field("upload_expiry_hours", &self.upload_expiry_hours)
            .field("max_file_size_bytes", &self.max_file_size_bytes)
            .field("allowed_mime_types", &self.allowed_mime_types)
            .field("r2_bucket_name", &self.r2_bucket_name)
            .field(
                "r2_access_key_id",
                &self.r2_access_key_id.as_ref().map(|_| REDACTED),
            )
            .field(
                "r2_secret_access_key",
                &self.r2_secret_access_key.as_ref().map(|_| REDACTED),
            )
            .field("r2_endpoint", &self.r2_endpoint)
            .field("r2_public_url", &self.r2_public_url)
            .finish()
    }
}

impl fmt::Debug for GoogleConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GoogleConfig")
            .field(
                "vision_api_key",
                &self.vision_api_key.as_ref().map(|_| REDACTED),
            )
            .field(
                "gemini_api_key",
                &self.gemini_api_key.as_ref().map(|_| REDACTED),
            )
            .field("service_account_type", &self.service_account_type)
            .field("project_id", &self.project_id)
            .field(
                "private_key_id",
                &self.private_key_id.as_ref().map(|_| REDACTED),
            )
            .field("private_key", &self.private_key.as_ref().map(|_| REDACTED))
            .field("client_email", &self.client_email)
            .field("client_id", &self.client_id)
            .field("auth_uri", &self.auth_uri)
            .field("token_uri", &self.token_uri)
            .field(
                "auth_provider_x509_cert_url",
                &self.auth_provider_x509_cert_url,
            )
            .field("client_x509_cert_url", &self.client_x509_cert_url)
            .field("universe_domain", &self.universe_domain)
            .finish()
    }
}

impl fmt::Debug for GoogleServiceAccount {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GoogleServiceAccount")
            .field("service_account_type", &self.service_account_type)
            .field("project_id", &self.project_id)
            .field("private_key_id", &REDACTED)
            .field("private_key", &REDACTED)
            .field("client_email", &self.client_email)
            .field("client_id", &self.client_id)
            .field("auth_uri", &self.auth_uri)
            .field("token_uri", &self.token_uri)
            .field(
                "auth_provider_x509_cert_url",
                &self.auth_provider_x509_cert_url,
            )
            .field("client_x509_cert_url", &self.client_x509_cert_url)
            .field("universe_domain", &self.universe_domain)
            .finish()
    }
}

impl fmt::Debug for FirebaseServiceAccount {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FirebaseServiceAccount")
            .field("service_account_type", &self.service_account_type)
            .field("project_id", &self.project_id)
            .field("private_key_id", &REDACTED)
            .field("private_key", &REDACTED)
            .field("client_email", &self.client_email)
            .field("client_id", &self.client_id)
            .field("auth_uri", &self.auth_uri)
            .field("token_uri", &self.token_uri)
            .field(
                "auth_provider_x509_cert_url",
                &self.auth_provider_x509_cert_url,
            )
            .field("client_x509_cert_url", &self.client_x509_cert_url)
            .field("universe_domain", &self.universe_domain)
            .finish()
    }
}

impl fmt::Debug for TypesenseConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TypesenseConfig")
            .field("host", &self.host)
            .field("api_key", &REDACTED)
            .field("model_name", &self.model_name)
            .finish()
    }
}

impl fmt::Debug for QdrantConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("QdrantConfig")
            .field("url", &self.url)
            .field("api_key", &self.api_key.as_ref().map(|_| REDACTED))
            .field("collection_name", &self.collection_name)
            .finish()
    }
}

impl fmt::Debug for FirebaseConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FirebaseConfig")
            .field("project_id", &self.project_id)
            .field("storage_bucket", &self.storage_bucket)
            .field("service_account_path", &self.service_account_path)
            .field(
                "service_account_json",
                &self.service_account_json.as_ref().map(|_| REDACTED),
            )
            .field("access_token", &self.access_token.as_ref().map(|_| REDACTED))
            .finish()
    }
}

impl fmt::Debug for ApnsConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ApnsConfig")
            .field("key_id", &self.key_id)
            .field("team_id", &self.team_id)
            .field("bundle_id", &self.bundle_id)
            .field("voip_key_path", &self.voip_key_path)
            .field(
                "voip_private_key",
                &self.voip_private_key.as_ref().map(|_| REDACTED),
            )
            .finish()
    }
}

impl fmt::Debug for MonnifyConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MonnifyConfig")
            .field("base_url", &self.base_url)
            .field("api_key", &REDACTED)
            .field("secret_key", &REDACTED)
            .field("contract_code", &self.contract_code)
            .field("source_account_number", &self.source_account_number)
            .finish()
    }
}

impl fmt::Debug for DirectCallConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DirectCallConfig")
            .field("livekit_url", &self.livekit_url)
            .field("livekit_api_key", &REDACTED)
            .field("livekit_api_secret", &REDACTED)
            .field("sim_numbers", &self.sim_numbers)
            .field("bulk_dispatch_pool_cap", &self.bulk_dispatch_pool_cap)
            .field(
                "bulk_dispatch_vendor_timeout_secs",
                &self.bulk_dispatch_vendor_timeout_secs,
            )
            .field("offline_call_max_secs", &self.offline_call_max_secs)
            .finish()
    }
}

impl Config {
    pub fn from_env() -> Self {
        let server = ServerConfig {
            host: env::var("SERVER_HOST").unwrap_or_else(|_| "0.0.0.0".to_string()),
            port: env::var("SERVER_PORT")
                .unwrap_or_else(|_| "8080".to_string())
                .parse()
                .expect("SERVER_PORT must be a number"),
        };

        let database = DatabaseConfig {
            url: env::var("DATABASE_URL").expect("DATABASE_URL must be set"),
            max_connections: env::var("DATABASE_MAX_CONNECTIONS")
                .unwrap_or_else(|_| "10".to_string())
                .parse()
                .expect("DATABASE_MAX_CONNECTIONS must be a number"),
        };

        let redis = RedisConfig {
            url: env::var("REDIS_URL").expect("REDIS_URL must be set"),
        };

        let auth = AuthConfig {
            session_duration_hours: env::var("SESSION_DURATION_HOURS")
                .unwrap_or_else(|_| "192".to_string())
                .parse()
                .expect("SESSION_DURATION_HOURS must be a number"),
            jwt_secret: required_secret("JWT_SECRET"),
            otp_expiry_minutes: env::var("OTP_EXPIRY_MINUTES")
                .unwrap_or_else(|_| "5".to_string())
                .parse()
                .expect("OTP_EXPIRY_MINUTES must be a number"),
        };

        let termii = TermiiConfig {
            api_key: required_secret("TERMII_API_KEY"),
            base_url: env::var("TERMII_BASE_URL")
                .unwrap_or_else(|_| "https://v3.api.termii.com".to_string()),
            message_type: env::var("TERMII_MESSAGE_TYPE")
                .unwrap_or_else(|_| "ALPHANUMERIC".to_string()),
            from: env::var("TERMII_FROM").unwrap_or_else(|_| "N-Alert".to_string()),
            channel: env::var("TERMII_CHANNEL").unwrap_or_else(|_| "dnd".to_string()),
            pin_attempts: env::var("TERMII_PIN_ATTEMPTS")
                .unwrap_or_else(|_| "10".to_string())
                .parse()
                .unwrap_or(10),
            pin_length: env::var("TERMII_PIN_LENGTH")
                .unwrap_or_else(|_| "6".to_string())
                .parse()
                .unwrap_or(6),
            pin_placeholder: env::var("TERMII_PIN_PLACEHOLDER")
                .unwrap_or_else(|_| "< 1234 >".to_string()),
            pin_type: env::var("TERMII_PIN_TYPE").unwrap_or_else(|_| "NUMERIC".to_string()),
            email_configuration_id: env::var("TERMII_EMAIL_CONFIG_ID")
                .unwrap_or_else(|_| "247d1d1f-85b2-43e1-b991-68ab69351537".to_string()),
        };

        let kyc = KycConfig {
            paystack_base_url: env::var("PAYSTACK_BASE_URL")
                .unwrap_or_else(|_| "https://api.paystack.co".to_string()),
            paystack_secret_key: required_secret("PAYSTACK_SECRET_KEY"),
        };

        let cloudflare = CloudflareConfig {
            account_id: env::var("CLOUDFLARE_ACCOUNT_ID")
                .expect("CLOUDFLARE_ACCOUNT_ID must be set"),
            api_token: env::var("CLOUDFLARE_API_TOKEN").expect("CLOUDFLARE_API_TOKEN must be set"),
            email: env::var("CLOUDFLARE_EMAIL").expect("CLOUDFLARE_EMAIL must be set"),
            delivery_url: env::var("CLOUDFLARE_DELIVERY_URL")
                .unwrap_or_else(|_| "https://imagedelivery.net/Cqu-eMglnJ-Y8eiFxgQPgQ".to_string()),
            upload_expiry_hours: env::var("CLOUDFLARE_UPLOAD_EXPIRY_HOURS")
                .ok()
                .and_then(|v| v.parse::<u32>().ok()),
            max_file_size_bytes: env::var("CLOUDFLARE_MAX_FILE_SIZE")
                .ok()
                .and_then(|v| v.parse::<usize>().ok()),
            allowed_mime_types: env::var("CLOUDFLARE_ALLOWED_MIME_TYPES")
                .ok()
                .map(|v| v.split(',').map(|s| s.trim().to_string()).collect()),
            // R2 Configuration
            r2_bucket_name: env::var("CLOUDFLARE_R2_BUCKET_NAME").ok(),
            r2_access_key_id: env::var("CLOUDFLARE_R2_ACCESS_KEY_ID").ok(),
            r2_secret_access_key: env::var("CLOUDFLARE_R2_SECRET_ACCESS_KEY").ok(),
            r2_endpoint: env::var("CLOUDFLARE_R2_ENDPOINT").ok(),
            r2_public_url: env::var("CLOUDFLARE_R2_PUBLIC_URL").ok(),
        };

        let google = GoogleConfig::load_config();

        let typesense = TypesenseConfig {
            host: env::var("TYPESENSE_HOST")
                .unwrap_or_else(|_| "http://localhost:8108".to_string()),
            api_key: env::var("TYPESENSE_API_KEY").expect("TYPESENSE_API_KEY must be set"),
            model_name: env::var("TYPESENSE_MODEL_NAME")
                .unwrap_or_else(|_| "ts/clip-vit-b-p32".to_string()),
        };

        let clip = ClipConfig {
            model_name: env::var("CLIP_MODEL_NAME")
                .unwrap_or_else(|_| "openai/clip-vit-base-patch32".to_string()),
            model_revision: env::var("CLIP_MODEL_REVISION").unwrap_or_else(|_| "main".to_string()),
            embedding_dimension: env::var("CLIP_EMBEDDING_DIMENSION")
                .unwrap_or_else(|_| "512".to_string())
                .parse()
                .unwrap_or(512),
            batch_size: env::var("CLIP_BATCH_SIZE")
                .unwrap_or_else(|_| "4".to_string())
                .parse()
                .unwrap_or(4),
            device: env::var("CLIP_DEVICE").unwrap_or_else(|_| "cpu".to_string()),
            install_enabled: env::var("CLIP_INSTALL_ENABLED")
                .map(|v| {
                    matches!(
                        v.to_lowercase().as_str(),
                        "1" | "true" | "yes" | "on" | "enable" | "enabled" | "force"
                    )
                })
                .unwrap_or(false),
        };

        let frontend = FrontendConfig {
            frontend_url: env::var("FRONTEND_URL")
                .unwrap_or_else(|_| "https://api.kudicall.com".to_string()),
        };

        let qdrant = QdrantConfig {
            url: env::var("QDRANT_URL").unwrap_or_else(|_| "http://localhost:6334".to_string()),
            api_key: env::var("QDRANT_API_KEY").ok(),
            collection_name: env::var("QDRANT_COLLECTION_NAME")
                .unwrap_or_else(|_| "clip_embeddings".to_string()),
        };

        let firebase = FirebaseConfig::load_config();

        let apns = ApnsConfig {
            key_id: env::var("APNS_KEY_ID").ok(),
            team_id: env::var("APNS_TEAM_ID").ok(),
            bundle_id: env::var("APNS_BUNDLE_ID").ok(),
            voip_key_path: Some(
                env::var("APNS_VOIP_KEY_PATH")
                    .unwrap_or_else(|_| "config/apns_voip_key.p8".to_string()),
            ),
            // Raw .p8 key contents — preferred for cloud/container deployments where
            // mounting a file is inconvenient. Takes precedence over voip_key_path.
            // In Coolify: set APNS_VOIP_PRIVATE_KEY to the full contents of the .p8 file.
            voip_private_key: env::var("APNS_VOIP_PRIVATE_KEY").ok(),
        };

        let direct_call = DirectCallConfig {
            livekit_url: env::var("LIVEKIT_URL")
                .or_else(|_| env::var("LIVEKIT_SERVER_URL"))
                .or_else(|_| env::var("LIVEKIT_API_URL"))
                .unwrap_or_else(|_| "https://kudicall-3r6swjf5.livekit.cloud".to_string())
                .replace("wss://", "https://")
                .replace("ws://", "http://"),
            livekit_api_key: optional_livekit_secret("LIVEKIT_API_KEY", 8),
            livekit_api_secret: optional_livekit_secret("LIVEKIT_API_SECRET", 16),
            sim_numbers: SimNumbers {
                sim1: env::var("MTN_SIM_NUMBER").ok(),
                sim2: env::var("MTN_SIM2_NUMBER").ok(),
                sim3: env::var("MTN_SIM3_NUMBER").ok(),
                sim4: env::var("MTN_SIM4_NUMBER").ok(),
                sim5: env::var("MTN_SIM5_NUMBER").ok(),
                sim6: env::var("MTN_SIM6_NUMBER").ok(),
                sim7: env::var("MTN_SIM7_NUMBER").ok(),
                sim8: env::var("MTN_SIM8_NUMBER").ok(),
            },
            bulk_dispatch_pool_cap: env::var("BULK_DISPATCH_POOL_CAP")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(20),
            bulk_dispatch_vendor_timeout_secs: env::var("BULK_DISPATCH_VENDOR_TIMEOUT_SECS")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(25),
            offline_call_max_secs: env::var("OFFLINE_CALL_MAX_SECS")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(120),
        };

        let monnify = MonnifyConfig {
            base_url: env::var("MONNIFY_BASE_URL")
                .unwrap_or_else(|_| "https://sandbox.monnify.com".to_string()),
            api_key: required_secret("MONNIFY_API_KEY"),
            secret_key: required_secret("MONNIFY_SECRET_KEY"),
            contract_code: env::var("MONNIFY_CONTRACT_CODE").unwrap_or_else(|_| "".to_string()),
            source_account_number: env::var("MONNIFY_SOURCE_ACCOUNT").ok(),
        };

        Config {
            server,
            database,
            redis,
            auth,
            termii,
            kyc,
            cloudflare,
            google,
            typesense,
            clip,
            frontend,
            qdrant,
            firebase,
            apns,
            direct_call,
            monnify,
        }
    }
}

impl GoogleConfig {
    fn load_config() -> Self {
        // Try to load from service account JSON file first
        let service_account_path = env::var("GOOGLE_SERVICE_ACCOUNT_PATH")
            .unwrap_or_else(|_| "kudicall-56b9d30ec44b.json".to_string());

        if let Ok(service_account_content) = fs::read_to_string(&service_account_path) {
            if let Ok(service_account) =
                serde_json::from_str::<GoogleServiceAccount>(&service_account_content)
            {
                return GoogleConfig {
                    vision_api_key: env::var("GOOGLE_VISION_API_KEY").ok(),
                    gemini_api_key: env::var("GOOGLE_GEMINI_API_KEY").ok(),
                    service_account_type: Some(service_account.service_account_type),
                    project_id: Some(service_account.project_id),
                    private_key_id: Some(service_account.private_key_id),
                    private_key: Some(service_account.private_key),
                    client_email: Some(service_account.client_email),
                    client_id: Some(service_account.client_id),
                    auth_uri: Some(service_account.auth_uri),
                    token_uri: Some(service_account.token_uri),
                    auth_provider_x509_cert_url: Some(service_account.auth_provider_x509_cert_url),
                    client_x509_cert_url: Some(service_account.client_x509_cert_url),
                    universe_domain: Some(service_account.universe_domain),
                };
            }
        }

        // Fallback to environment variables if JSON file is not available or invalid
        GoogleConfig {
            vision_api_key: env::var("GOOGLE_VISION_API_KEY").ok(),
            gemini_api_key: env::var("GOOGLE_GEMINI_API_KEY").ok(),
            service_account_type: env::var("GOOGLE_SERVICE_ACCOUNT_TYPE").ok(),
            project_id: env::var("GOOGLE_PROJECT_ID").ok(),
            private_key_id: env::var("GOOGLE_PRIVATE_KEY_ID").ok(),
            private_key: env::var("GOOGLE_PRIVATE_KEY").ok(),
            client_email: env::var("GOOGLE_CLIENT_EMAIL").ok(),
            client_id: env::var("GOOGLE_CLIENT_ID").ok(),
            auth_uri: env::var("GOOGLE_AUTH_URI").ok(),
            token_uri: env::var("GOOGLE_TOKEN_URI").ok(),
            auth_provider_x509_cert_url: env::var("GOOGLE_AUTH_PROVIDER_CERT_URL").ok(),
            client_x509_cert_url: env::var("GOOGLE_CLIENT_CERT_URL").ok(),
            universe_domain: env::var("GOOGLE_UNIVERSE_DOMAIN").ok(),
        }
    }
}

impl FirebaseConfig {
    fn load_config() -> Self {
        // Priority 1: Try to load from base64-encoded environment variable (best for deployment)
        if let Ok(base64_json) = env::var("FIREBASE_SERVICE_ACCOUNT_JSON_BASE64") {
            match general_purpose::STANDARD.decode(base64_json.trim()) {
                Ok(decoded_bytes) => {
                    match String::from_utf8(decoded_bytes) {
                        Ok(json_content) => {
                            if let Ok(service_account) =
                                serde_json::from_str::<FirebaseServiceAccount>(&json_content)
                            {
                                log::debug!(
                                    "Loaded Firebase service account from base64 environment variable (project_id: {})",
                                    service_account.project_id
                                );
                                return FirebaseConfig {
                                    project_id: service_account.project_id.clone(),
                                    storage_bucket: env::var("FIREBASE_STORAGE_BUCKET")
                                        .unwrap_or_else(|_| format!("{}.firebasestorage.app", service_account.project_id)),
                                    service_account_path: None,
                                    service_account_json: Some(json_content),
                                    access_token: None, // Will be generated automatically
                                };
                            } else {
                                log::warn!(
                                    "Failed to parse Firebase service account JSON from base64"
                                );
                            }
                        }
                        Err(e) => {
                            log::warn!("Failed to decode base64 to UTF-8 string: {}", e);
                        }
                    }
                }
                Err(e) => {
                    log::warn!("Failed to decode base64 Firebase service account: {}", e);
                }
            }
        }

        // Priority 2: Try to load from service account JSON file
        let service_account_path = env::var("FIREBASE_SERVICE_ACCOUNT_PATH").ok().or_else(|| {
            // Try to find Firebase service account JSON files in the project root
            if let Ok(entries) = fs::read_dir(".") {
                for entry in entries.flatten() {
                    if let Some(name) = entry.file_name().to_str() {
                        if name.contains("firebase-adminsdk") && name.ends_with(".json") {
                            return Some(name.to_string());
                        }
                    }
                }
            }
            None
        });

        if let Some(path) = service_account_path {
            if let Ok(service_account_content) = fs::read_to_string(&path) {
                if let Ok(service_account) =
                    serde_json::from_str::<FirebaseServiceAccount>(&service_account_content)
                {
                    log::debug!("Loaded Firebase service account from: {}", path);
                    return FirebaseConfig {
                        project_id: service_account.project_id.clone(),
                        storage_bucket: env::var("FIREBASE_STORAGE_BUCKET")
                            .unwrap_or_else(|_| format!("{}.firebasestorage.app", service_account.project_id)),
                        service_account_path: Some(path),
                        service_account_json: None,
                        access_token: None, // Will be generated automatically
                    };
                } else {
                    log::warn!(
                        "Failed to parse Firebase service account JSON from: {}",
                        path
                    );
                }
            } else {
                log::warn!("Failed to read Firebase service account file: {}", path);
            }
        }

        // Fallback to environment variables
        let project_id = env::var("FIREBASE_PROJECT_ID").unwrap_or_else(|_| "".to_string());
        FirebaseConfig {
            project_id: project_id.clone(),
            storage_bucket: env::var("FIREBASE_STORAGE_BUCKET")
                .unwrap_or_else(|_| format!("{}.firebasestorage.app", project_id)),
            service_account_path: None,
            service_account_json: None,
            access_token: env::var("FIREBASE_ACCESS_TOKEN").ok(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A value distinctive enough that finding it anywhere in a `Debug` string
    /// unambiguously means a secret leaked.
    const SENTINEL: &str = "SENTINEL_SECRET_VALUE_MUST_NOT_LEAK";

    /// Every secret-bearing config must redact its secrets in `Debug`. This is
    /// the regression test for the leak fixed here: before the manual `Debug`
    /// impls, `#[derive(Debug)]` printed every secret verbatim, so any
    /// `{:?}`-log of the config disclosed the JWT key, provider keys, and
 /// database password.
    fn assert_redacted(rendered: &str) {
        assert!(
            !rendered.contains(SENTINEL),
            "secret leaked into Debug output: {rendered}"
        );
        assert!(
            rendered.contains(REDACTED),
            "expected a redaction marker in Debug output: {rendered}"
        );
    }

    #[test]
    fn auth_config_redacts_jwt_secret() {
        let cfg = AuthConfig {
            session_duration_hours: 192,
            jwt_secret: SENTINEL.to_string(),
            otp_expiry_minutes: 5,
        };
        let rendered = format!("{cfg:?}");
        assert_redacted(&rendered);
        // Non-secret fields must still be visible for the log to be useful.
        assert!(rendered.contains("192"));
    }

    #[test]
    fn database_config_redacts_url_with_embedded_password() {
        let cfg = DatabaseConfig {
            url: format!("postgres://user:{SENTINEL}@db:5432/kudicall"),
            max_connections: 10,
        };
        assert_redacted(&format!("{cfg:?}"));
    }

    #[test]
    fn monnify_config_redacts_both_secrets() {
        let cfg = MonnifyConfig {
            base_url: "https://sandbox.monnify.com".to_string(),
            api_key: SENTINEL.to_string(),
            secret_key: SENTINEL.to_string(),
            contract_code: "123456".to_string(),
            source_account_number: None,
        };
        let rendered = format!("{cfg:?}");
        assert_redacted(&rendered);
        // Non-secret field still visible.
        assert!(rendered.contains("123456"));
    }

    #[test]
    fn cloudflare_config_redacts_token_and_present_r2_secrets() {
        let cfg = CloudflareConfig {
            account_id: "acct-123".to_string(),
            api_token: SENTINEL.to_string(),
            delivery_url: "https://imagedelivery.net/x".to_string(),
            email: "ops@kudicall.com".to_string(),
            upload_expiry_hours: None,
            max_file_size_bytes: None,
            allowed_mime_types: None,
            r2_bucket_name: Some("bucket".to_string()),
            r2_access_key_id: Some(SENTINEL.to_string()),
            r2_secret_access_key: Some(SENTINEL.to_string()),
            r2_endpoint: None,
            r2_public_url: None,
        };
        let rendered = format!("{cfg:?}");
        assert_redacted(&rendered);
        // Presence of an Option secret is still observable, its value is not.
        assert!(rendered.contains("Some(\"[REDACTED]\")"));
    }

    #[test]
    fn firebase_config_shows_option_presence_without_leaking() {
        let cfg = FirebaseConfig {
            project_id: "proj".to_string(),
            storage_bucket: "proj.firebasestorage.app".to_string(),
            service_account_path: None,
            service_account_json: Some(format!("{{\"private_key\":\"{SENTINEL}\"}}")),
            access_token: None,
        };
        let rendered = format!("{cfg:?}");
        assert_redacted(&rendered);
        // An absent secret reads as None, a present one as the redaction marker.
        assert!(rendered.contains("access_token: None"));
        assert!(rendered.contains("Some(\"[REDACTED]\")"));
    }

    #[test]
    fn direct_call_config_redacts_livekit_secrets() {
        let cfg = DirectCallConfig {
            livekit_url: "https://x.livekit.cloud".to_string(),
            livekit_api_key: SENTINEL.to_string(),
            livekit_api_secret: SENTINEL.to_string(),
            sim_numbers: SimNumbers::default(),
            bulk_dispatch_pool_cap: 20,
            bulk_dispatch_vendor_timeout_secs: 25,
            offline_call_max_secs: 120,
        };
        assert_redacted(&format!("{cfg:?}"));
    }

    #[test]
    fn google_service_account_redacts_private_key() {
        let sa = GoogleServiceAccount {
            service_account_type: "service_account".to_string(),
            project_id: "proj".to_string(),
            private_key_id: SENTINEL.to_string(),
            private_key: SENTINEL.to_string(),
            client_email: "sa@proj.iam.gserviceaccount.com".to_string(),
            client_id: "cid".to_string(),
            auth_uri: "https://accounts.google.com/o/oauth2/auth".to_string(),
            token_uri: "https://oauth2.googleapis.com/token".to_string(),
            auth_provider_x509_cert_url: "https://www.googleapis.com/oauth2/v1/certs".to_string(),
            client_x509_cert_url: "https://www.googleapis.com/robot/v1/metadata/x509/sa".to_string(),
            universe_domain: "googleapis.com".to_string(),
        };
        assert_redacted(&format!("{sa:?}"));
    }
}
