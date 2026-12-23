//! The contacts bounded context: phone-based discovery and contact circles.
//! Membership only in this slice — messaging/conversation-creation,
//! end-to-end encryption key distribution, and store-linked ("business")
//! circles are later slices (see spec §2). Zero I/O; ports live in `port`,
//! implemented by `infra`.
//!
//! **Naming note:** the product/API term is "group" (`/v1/contact-groups`,
//! `GroupResponse`), but this domain layer calls the entity `ContactCircle`.
//! Legacy already defines identically-named `contact_groups`/
//! `contact_group_members` tables (with a different schema) on the same
//! physical database this workspace's `server` binary migrates — see spec §1
//! for the full investigation. Renaming the domain/infra concept removes
//! that collision risk entirely; the api layer's DTO conversion is the
//! (ordinary, already-established) boundary where the rename happens.

pub mod entity;
pub mod port;
pub mod value_object;

pub use entity::{
    CircleMembership, CircleRole, CircleType, ContactCircle, ContactDiscoveryProfile,
};
pub use port::{
    ContactCircleRepository, ContactDiscoveryRepository, MatchedUser, PhoneHashRegistrar,
};
pub use value_object::{CircleName, PhoneHash};
