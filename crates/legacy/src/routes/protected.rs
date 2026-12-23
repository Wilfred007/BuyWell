use actix_web::web::ServiceConfig;

/// No-op: sample authenticated-user/admin routes were removed as unreachable
/// (`handlers::protected_sample` was never mounted). Kept as an explicit
/// composition-root entry point rather than deleting the `.configure(...)`
/// call site in `routes::configure`.
pub fn configure(_cfg: &mut ServiceConfig) {}
