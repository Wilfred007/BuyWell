//! Process-local calls adapters: coordination primitives with no external
//! I/O. Distinct from `postgres::calls`, `redis::calls`, `livekit`, and
//! `push`, which speak to an external system.

pub mod bulk_signal_registry;

pub use bulk_signal_registry::InMemoryBulkDispatchSignalRegistry;
