//! Adapters for the realtime WebSocket layer's domain ports
//! (`kudicall_domain::realtime`). [`RedisRealtimeAdapter`] is the real,
//! network-backed implementation; [`NoopRealtimePublisher`] remains as a
//! stand-in for the construction sites sub-step D has not yet rewired to it.

pub mod adapter;
pub mod noop;
mod wire;

pub use adapter::RedisRealtimeAdapter;
pub use noop::NoopRealtimePublisher;
