//! Identity domain services: pure operations spanning more than one value object
//! or entity. The authorization policies (role → permissions) for both
//! principal kinds — user and admin.

pub mod admin_authorization;
pub mod authorization;

pub use admin_authorization::admin_permissions_for;
pub use authorization::permissions_for;
