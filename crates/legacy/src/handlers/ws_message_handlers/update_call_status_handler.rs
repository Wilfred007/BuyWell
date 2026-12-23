use crate::config::Config;
use crate::db::DbPool;
use crate::handlers::ws_handler::{CallRequestMap, UserConnMap};
use crate::services::call_service::CallService;
use log::warn;
use redis::Client as RedisClient;
use std::sync::Arc;

/// Legacy `update_call_status` WS message — retired in favor of the
/// `/v1/calls/{id}/{accept,decline,end}` HTTP endpoints, which are now the
/// single source of truth for terminal call state transitions and the
/// CallAccepted/CallDeclined/CallEnded WS broadcasts. Kept as a no-op so
/// stale client builds don't error, but it no longer mutates state or
/// broadcasts — doing so here as well as in the HTTP handlers would
/// double-broadcast to the other participant.
pub async fn handle_update_call_status(
    channel_id: String,
    status: String,
    user_id: String,
    _db_pool: DbPool,
    _redis: Arc<RedisClient>,
    _config: Arc<Config>,
    _call_service: Arc<CallService>,
    _user_map: UserConnMap,
    _call_request_map: CallRequestMap,
) {
    warn!(
        "Ignoring legacy update_call_status (channel_id={}, status={}, user_id={}) — \
         call state is now driven by /v1/calls/{{id}}/{{accept,decline,end}}",
        channel_id, status, user_id
    );
}
