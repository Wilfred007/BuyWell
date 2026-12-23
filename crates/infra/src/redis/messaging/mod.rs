//! Redis-backed adapters for the messaging bounded context.

mod location_update_store;
mod noop_location_update_store;

pub use location_update_store::RedisLocationUpdateStore;
pub use noop_location_update_store::NoopLocationUpdateStore;
