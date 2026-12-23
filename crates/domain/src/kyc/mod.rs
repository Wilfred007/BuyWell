//! Know-your-customer identity verification entities and ports.
//!
//! This context models verification outcomes and persistence contracts only.
//! Provider HTTP calls, hashing, and database access are implemented by infra.

pub mod entity;
pub mod port;
pub mod value_object;

pub use entity::{BvnIdentity, KycVerification};
pub use port::{BvnVerifier, KycIdentifierHasher, KycRepository};
pub use value_object::{BvnVerificationOutcome, KycStatus};
