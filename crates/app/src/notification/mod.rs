//! Notification use cases: device-token registration/listing/revocation,
//! notification-preferences reads/writes, and the in-app feed.

pub mod create_notification;
pub mod get_notification_preferences;
pub mod list_device_tokens;
pub mod list_notifications;
pub mod mark_notification_read;
pub mod register_device_token;
pub mod testing;
pub mod unregister_device_by_identifier;
pub mod unregister_device_token;
pub mod update_notification_preferences;
