//! Contacts ports: discovery repository, phone-hash registrar, and circle
//! repository. Signatures speak domain types only.

pub mod contact_circle_repository;
pub mod contact_discovery_repository;
pub mod phone_hash_registrar;

pub use contact_circle_repository::ContactCircleRepository;
pub use contact_discovery_repository::{ContactDiscoveryRepository, MatchedUser};
pub use phone_hash_registrar::PhoneHashRegistrar;
