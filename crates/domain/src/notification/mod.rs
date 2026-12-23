//! The notification bounded context: device tokens and delivery preferences.
//! Zero I/O; ports live in `port`, implemented by `infra`. Nothing in this
//! slice sends a push yet — `PushSender` exists so a later phase (calls,
//! chat, wallet) can inject it without further plumbing.

pub mod entity;
pub mod port;
pub mod value_object;

pub use entity::{
    select_call_targets, DeviceToken, FeedPage, FeedPageRequest, Notification,
    NotificationCategory, NotificationPreferences, PreferenceGate,
};
pub use port::{
    DeviceTokenRepository, FeedFilter, NotificationPreferencesRepository, NotificationRepository,
    PushPayload, PushSender,
};
pub use value_object::{DeviceIdentifier, Platform, PushToken, TokenKind};
