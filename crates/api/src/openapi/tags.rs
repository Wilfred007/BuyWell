//! OpenAPI tag names as constants. Never write a tag as an inline string in a
//! `#[utoipa::path]` — a typo makes an endpoint vanish from its group
//!. Extend as slices add endpoints.

/// Health, readiness, and operational endpoints.
pub const SYSTEM: &str = "System";
/// Registration, login, tokens, and OTP.
pub const AUTH: &str = "Auth";
/// Admin login, second-factor verification, and tokens (AdminApiDoc only).
pub const ADMIN_AUTH: &str = "Admin · Auth";

// --- UserApiDoc ---

/// User profile, settings, and preferences.
pub const PROFILE: &str = "Profile";
/// Nigeria region, state, LGA, and city reference data.
pub const REGIONS: &str = "Regions";
/// Identity verification (BVN/NIN) and tiering.
pub const KYC: &str = "KYC";
/// Balance, funding, withdrawal, and transfers.
pub const WALLET: &str = "Wallet";
/// Checkout, cards, and payment requests.
pub const PAYMENTS: &str = "Payments";
/// Transaction history and receipts.
pub const TRANSACTIONS: &str = "Transactions";
/// Storefronts, hours, and vendor profiles.
pub const STORE: &str = "Store";
/// Products, services, and search.
pub const CATALOG: &str = "Catalog";
/// Cart contents and checkout preparation.
pub const CART: &str = "Cart";
/// Order lifecycle, escrow, and delivery.
pub const ORDERS: &str = "Orders";
/// Conversations, messages, and encryption keys.
pub const CHAT: &str = "Chat";
/// Call initiation, control, and history.
pub const CALLS: &str = "Calls";
/// Contacts, groups, and matching.
pub const CONTACTS: &str = "Contacts";
/// Push tokens and notification settings.
pub const NOTIFICATIONS: &str = "Notifications";
/// Loyalty points and referrals.
pub const REWARDS: &str = "Rewards";
/// Uploads and media delivery.
pub const MEDIA: &str = "Media";
/// Blocking users and the presence-sharing setting.
pub const PRIVACY: &str = "Privacy";
pub const FAVOURITES: &str = "Favourites";
/// The WebSocket upgrade for cart/wallet/chat realtime push.
pub const REALTIME: &str = "Realtime";
/// Provider callbacks. Not for client use.
pub const WEBHOOKS: &str = "Webhooks";

// --- AdminApiDoc ---

/// User lookup, suspension, and verification.
pub const ADMIN_USERS: &str = "Admin · Users";
/// Vendor onboarding, approval, and payouts.
pub const ADMIN_VENDORS: &str = "Admin · Vendors";
/// Balances, manual adjustments, disbursement float.
pub const ADMIN_WALLET: &str = "Admin · Wallet & Payouts";
/// Ledger inspection and journal export.
pub const ADMIN_LEDGER: &str = "Admin · Ledger";
/// Reconciliation runs, drift, and issue resolution.
pub const ADMIN_RECON: &str = "Admin · Reconciliation";
/// Refunds, reversals, and dispute handling.
pub const ADMIN_REFUNDS: &str = "Admin · Refunds & Disputes";
/// Order intervention and escrow release.
pub const ADMIN_ORDERS: &str = "Admin · Orders";
/// Content and listing moderation.
pub const ADMIN_MODERATION: &str = "Admin · Moderation";
/// Admin roles, permissions, and audit.
pub const ADMIN_RBAC: &str = "Admin · Roles & Permissions";
/// Platform metrics and reporting.
pub const ADMIN_ANALYTICS: &str = "Admin · Analytics";
/// Feature flags, jobs, and operational controls.
pub const ADMIN_SYSTEM: &str = "Admin · System";
