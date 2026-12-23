//! Notification value objects: platform, push token, token kind, and device
//! identifier.

pub mod device_identifier;
pub mod platform;
pub mod push_token;
pub mod token_kind;

pub use device_identifier::DeviceIdentifier;
pub use platform::Platform;
pub use push_token::PushToken;
pub use token_kind::TokenKind;
