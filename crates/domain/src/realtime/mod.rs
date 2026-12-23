//! The realtime bounded context: the closed set of events the WebSocket layer
//! can push to a user, and the publish/subscribe ports that carry them across
//! replicas. No `entity`/`invariant`/`service` submodule — this context has
//! no aggregate and protects no business rule, unlike `wallet` or `commerce`.

pub mod event;
pub mod port;

pub use event::RealtimeEvent;
pub use port::{RealtimePublisher, RealtimeSubscriber};
