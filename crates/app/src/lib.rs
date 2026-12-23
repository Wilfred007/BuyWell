//! Application layer: use cases that orchestrate the domain and own the
//! transaction boundaries. Depends on `common` and `domain` only — never on
//! `infra` or `api`, and never on sqlx or actix. I/O is
//! reached through domain ports injected as `Arc<dyn Trait>`.
//!
//! One file per use case, named after the use case. The `wallet` use cases are
//! scaffolded in full; other contexts grow as they are built.
#![warn(missing_docs)]

pub mod error;
pub mod shared;

pub mod admin;
pub mod calls;
pub mod catalog;
pub mod commerce;
pub mod contacts;
pub mod favourites;
pub mod geo;
pub mod identity;
pub mod kyc;
pub mod media;
pub mod messaging;
pub mod notification;
pub mod payment;
pub mod presence;
pub mod privacy;
pub mod promotion;
pub mod rewards;
pub mod routing;
pub mod wallet;
