//! Graceful shutdown coordination for the WS layer (P17-07): on SIGTERM,
//! every session registered on this replica gets a close frame before the
//! process exits, so a connected client sees a clean disconnect and
//! reconnects against another replica instead of the TCP connection just
//! vanishing.
//!
//! This runs *alongside* actix-web's own default SIGTERM handling (which
//! stops accepting new connections and drains in-flight HTTP requests
//! within `shutdown_timeout`) — once a connection is upgraded to a
//! WebSocket, actix-ws hands its read/write loop off to an independently
//! spawned task, so it is no longer tracked as an in-flight HTTP request
//! actix's own shutdown path would wait on or close. Nothing else in the
//! process proactively closes a WS session; this is that "nothing else."

use std::sync::Arc;

use kudicall_api::ws::Registry;

/// Spawn the SIGTERM listener onto the actix runtime. Detached, not
/// joined — the process exits shortly after this fires anyway, and nothing
/// downstream needs to wait on it.
///
/// Multiple `signal()` calls for the same `SignalKind` each get their own
/// independent notification stream (this is a property of
/// `tokio::signal::unix`, not something actix layers on) — installing this
/// listener does not steal or interfere with actix-web's own internal
/// SIGTERM handling.
pub fn spawn_ws_shutdown_listener(registry: Arc<Registry>) {
    actix_web::rt::spawn(async move {
        let mut sigterm = match actix_web::rt::signal::unix::signal(
            actix_web::rt::signal::unix::SignalKind::terminate(),
        ) {
            Ok(stream) => stream,
            Err(error) => {
                tracing::error!(
                    %error,
                    "could not install the SIGTERM handler for WS graceful shutdown \
                     — sessions on this replica will not receive a close frame on exit"
                );
                return;
            }
        };

        sigterm.recv().await;
        tracing::info!("SIGTERM received, closing every WS session on this replica");
        registry.close_all().await;
    });
}
