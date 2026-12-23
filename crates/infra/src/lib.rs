//! Infrastructure adapters: concrete implementations of the domain ports —
//! Postgres repositories, provider clients (Monnify, Paystack, LiveKit), Redis,
//! storage, push, search, and crypto — plus the background workers. Depends on
//! `common` and `domain`; never on `app` or `api`.
//!
//! Organised by technology, then by context. Adapters are stubs today; their
//! implementations and external dependencies arrive as each is built.

pub mod bootstrap;
pub mod calls;
pub mod cloudflare;
pub mod crypto;
pub mod livekit;
pub mod monnify;
pub mod paystack;
pub mod postgres;
pub mod push;
pub mod redis;
pub mod search;
pub mod stellar;
pub mod termii;
pub mod worker;
