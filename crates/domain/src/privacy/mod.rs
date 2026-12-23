//! The privacy bounded context: which users a user has blocked, and whether
//! they share their last-seen/online status. Zero I/O; the ports here are
//! implemented by `infra`. Blocking is only consulted by presence for now —
//! nothing else in the system reads it.

pub mod entity;
pub mod port;

pub use entity::{PresenceSettings, UserBlock};
pub use port::{BlockRepository, PresenceSettingsRepository};
