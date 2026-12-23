//! Contacts entities: discovery profile, circle, and circle membership.

pub mod circle;
pub mod circle_membership;
pub mod discovery_profile;

pub use circle::{CircleType, ContactCircle};
pub use circle_membership::{CircleMembership, CircleRole};
pub use discovery_profile::ContactDiscoveryProfile;
