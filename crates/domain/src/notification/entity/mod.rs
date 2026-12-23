//! Notification entities: the device token, per-user preferences, and the
//! in-app feed.

pub mod device_token;
pub mod feed_page;
pub mod notification;
pub mod notification_preferences;

pub use device_token::{select_call_targets, DeviceToken};
pub use feed_page::{FeedPage, FeedPageRequest};
pub use notification::{Notification, NotificationCategory, PreferenceGate};
pub use notification_preferences::NotificationPreferences;
