//! WebSocket layer (actix-ws): session, local registry, Redis fan-out, and
//! protocol handlers.
//!
//! The transport carries chat, cart, wallet, call-lifecycle, and routed-call
//! realtime events. Call and routing events use the same `actix-ws` session,
//! registry, and fan-out path as the other outgoing messages.

pub mod fanout;
pub mod message;
pub(crate) mod presence;
pub(crate) mod receipts;
pub mod registry;
pub mod session;

#[cfg(test)]
mod docs_tests;

pub use fanout::spawn_fanout_listener;
pub use message::{WsClientMessage, WsOutgoingMessage};
pub use registry::{ConnectionId, Registry};
pub use session::ws_route;
