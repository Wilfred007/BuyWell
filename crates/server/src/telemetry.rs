//! Error tracking (P9-09). Sentry is entirely optional: with no
//! `SENTRY_DSN` set, [`init_sentry`] returns `None` and nothing is wired —
//! this is deliberately not a fail-fast secret like `JWT_SECRET` (fail-fast
//! governs credentials the system cannot run without; error tracking
//! is not one of those).

use sentry::ClientInitGuard;
use std::sync::Arc;

/// Initialise Sentry from `SENTRY_DSN` if it is set. The returned guard must
/// be held for the process lifetime — dropping it flushes and shuts down the
/// transport, so the caller binds it to a variable in `main` and lets it
/// live until the process exits.
///
/// # Panics
///
/// [`sentry::init`] panics if `SENTRY_DSN` is set but is not a valid DSN —
/// this is intentional: a malformed value is a misconfiguration, and this
/// runs at boot alongside the other fail-fast config checks, not in a
/// request path.
pub fn init_sentry() -> Option<ClientInitGuard> {
    let dsn = std::env::var("SENTRY_DSN").ok()?;
    // `ClientOptions` is `#[non_exhaustive]` — build via `Default` then set
    // fields, struct-literal construction isn't available from outside the
    // defining crate.
    let mut options = sentry::ClientOptions::default();
    // Never send the caller's IP or default-collected PII.
    // `scrub_sensitive_headers` below is the second layer.
    options.send_default_pii = false;
    options.before_send = Some(Arc::new(scrub_sensitive_headers));
    Some(sentry::init((dsn, options)))
}

/// Strips `Authorization` and `Cookie` headers from an event's captured
/// request before it leaves the process. Defense in depth alongside
/// `send_default_pii: false` — a JWT or admin session cookie must never
/// reach Sentry, regardless of what a future dependency
/// bump changes about what `send_default_pii` covers.
fn scrub_sensitive_headers(
    mut event: sentry::protocol::Event<'static>,
) -> Option<sentry::protocol::Event<'static>> {
    if let Some(request) = event.request.as_mut() {
        request.headers.retain(|name, _| {
            !matches!(
                name.to_ascii_lowercase().as_str(),
                "authorization" | "cookie"
            )
        });
    }
    Some(event)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sentry::protocol::{Event, Request};

    fn event_with_headers(headers: &[(&str, &str)]) -> Event<'static> {
        let mut request = Request::default();
        for (k, v) in headers {
            request.headers.insert((*k).to_string(), (*v).to_string());
        }
        Event {
            request: Some(request),
            ..Default::default()
        }
    }

    #[test]
    fn strips_authorization_and_cookie_case_insensitively() {
        let event = event_with_headers(&[
            ("Authorization", "Bearer secret.jwt.token"),
            ("cookie", "session=abc123"),
            ("Content-Type", "application/json"),
        ]);
        let scrubbed = scrub_sensitive_headers(event).unwrap();
        let headers = &scrubbed.request.unwrap().headers;
        assert!(!headers.contains_key("Authorization"));
        assert!(!headers.contains_key("cookie"));
        assert_eq!(headers.get("Content-Type").unwrap(), "application/json");
    }

    #[test]
    fn an_event_with_no_request_is_unchanged() {
        let event = Event::default();
        let scrubbed = scrub_sensitive_headers(event).unwrap();
        assert!(scrubbed.request.is_none());
    }

    #[test]
    fn no_dsn_means_no_client() {
        // SAFETY: test-only; no other test in this binary reads/writes
        // SENTRY_DSN concurrently.
        unsafe {
            std::env::remove_var("SENTRY_DSN");
        }
        assert!(init_sentry().is_none());
    }
}
