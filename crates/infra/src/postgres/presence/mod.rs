//! Presence Postgres adapters: stored last seen and the relationship reads
//! presence authorization is made from.

pub mod last_seen_repository;
pub mod presence_relations;

pub use last_seen_repository::PgLastSeenRepository;
pub use presence_relations::PgPresenceRelations;
