//! Privacy ports: block repository and presence-settings repository.
//! Signatures speak domain types only.

pub mod block_repository;
pub mod presence_settings_repository;

pub use block_repository::BlockRepository;
pub use presence_settings_repository::PresenceSettingsRepository;
