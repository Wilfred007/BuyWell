//! Pure domain model: entities, value objects, invariants, domain services, and
//! ports (traits). Zero I/O — no database, no network, no framework. Depends
//! only on `common`.
//!
//! Every bounded context follows the same layout: `entity`, `value_object`,
//! `invariant`, `service`, `port`, and `event`. The `wallet` context — the
//! correctness core — is scaffolded in full; the other contexts carry a
//! documented module and grow their subfolders as they are built.
#![warn(missing_docs)]

pub mod error;

pub use error::DomainError;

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
pub mod realtime;
pub mod rewards;
pub mod wallet;
