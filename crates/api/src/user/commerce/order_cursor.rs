//! The opaque cursor on the order lists.
//!
//! A cursor is the last row of the previous page (`created_at` to the
//! microsecond, and `id`) plus the scope it was issued for, hex-encoded so a
//! client treats it as a token and not as something to edit. The scope names
//! the list, the caller (or store) and the contact filter, so a cursor from
//! one list can't be replayed against another. Presenting the wrong one is a
//! `400`, never a silent restart from page one.
//!
//! This is a position, not a credential: it carries no authority, and the
//! query it feeds is still scoped to the authenticated caller. Editing one can
//! only change where the caller's own list resumes.

use chrono::DateTime;
use kudicall_common::{OrderId, StoreId, UserId};
use kudicall_domain::commerce::OrderCursor;

use crate::error::ApiError;

const VERSION: &str = "v1";

/// Which list a cursor belongs to. Anything that changes the result set must
/// be in here.
pub struct CursorScope(String);

impl CursorScope {
    /// The caller's own orders, optionally narrowed to one store owner.
    pub fn buyer(buyer: UserId, store_owner: Option<UserId>) -> Self {
        Self(format!("buyer:{buyer}:{}", opt(store_owner)))
    }

    /// A store's order queue, optionally narrowed to one buyer.
    pub fn store(store: StoreId, buyer: Option<UserId>) -> Self {
        Self(format!("store:{store}:{}", opt(buyer)))
    }
}

fn opt(id: Option<UserId>) -> String {
    id.map_or_else(|| "-".to_string(), |id| id.to_string())
}

/// Encode the position after `cursor` for `scope`.
pub fn encode(scope: &CursorScope, cursor: &OrderCursor) -> String {
    let raw = format!(
        "{VERSION}|{}|{}|{}",
        cursor.created_at.timestamp_micros(),
        cursor.id,
        scope.0
    );
    raw.bytes().map(|b| format!("{b:02x}")).collect()
}

/// Decode a client-supplied cursor.
///
/// # Errors
/// `400` if it isn't a cursor this server issued, or was issued for a
/// different list, caller or filter.
pub fn decode(scope: &CursorScope, raw: &str) -> Result<OrderCursor, ApiError> {
    let bad = || ApiError::invalid_cursor();
    if !raw.len().is_multiple_of(2) || !raw.is_ascii() {
        return Err(bad());
    }
    let bytes = (0..raw.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&raw[i..i + 2], 16))
        .collect::<Result<Vec<u8>, _>>()
        .map_err(|_| bad())?;
    let text = String::from_utf8(bytes).map_err(|_| bad())?;
    let mut parts = text.splitn(4, '|');
    let (version, micros, id, cursor_scope) =
        (parts.next(), parts.next(), parts.next(), parts.next());
    if version != Some(VERSION) || cursor_scope != Some(scope.0.as_str()) {
        return Err(bad());
    }
    let created_at = micros
        .and_then(|m| m.parse::<i64>().ok())
        .and_then(DateTime::from_timestamp_micros)
        .ok_or_else(bad)?;
    let id = id
        .and_then(|id| id.parse::<uuid::Uuid>().ok())
        .map(OrderId::from_uuid)
        .ok_or_else(bad)?;
    Ok(OrderCursor { created_at, id })
}

#[cfg(test)]
mod tests {
    use super::*;
    use actix_web::ResponseError;

    fn cursor() -> OrderCursor {
        OrderCursor {
            created_at: DateTime::from_timestamp_micros(1_700_000_123_456_789).unwrap(),
            id: OrderId::generate(),
        }
    }

    fn status(err: ApiError) -> u16 {
        err.status_code().as_u16()
    }

    #[test]
    fn a_cursor_round_trips_to_the_microsecond() {
        let scope = CursorScope::buyer(UserId::generate(), None);
        let original = cursor();
        assert_eq!(
            decode(&scope, &encode(&scope, &original)).unwrap(),
            original
        );
    }

    #[test]
    fn a_cursor_for_another_caller_is_refused() {
        let issued_to = CursorScope::buyer(UserId::generate(), None);
        let presented_by = CursorScope::buyer(UserId::generate(), None);
        let token = encode(&issued_to, &cursor());
        assert_eq!(status(decode(&presented_by, &token).unwrap_err()), 400);
    }

    #[test]
    fn a_cursor_is_bound_to_its_contact_filter() {
        let me = UserId::generate();
        let unfiltered = CursorScope::buyer(me, None);
        let filtered = CursorScope::buyer(me, Some(UserId::generate()));
        let token = encode(&unfiltered, &cursor());
        assert_eq!(status(decode(&filtered, &token).unwrap_err()), 400);
    }

    #[test]
    fn a_buyer_cursor_is_not_a_store_cursor() {
        let user = UserId::generate();
        let store = StoreId::generate();
        let token = encode(&CursorScope::buyer(user, None), &cursor());
        assert_eq!(
            status(decode(&CursorScope::store(store, None), &token).unwrap_err()),
            400
        );
    }

    #[test]
    fn garbage_is_a_400_and_never_a_panic() {
        let scope = CursorScope::store(StoreId::generate(), None);
        for junk in ["", "zz", "abc", "not a cursor", "é", "00", "7631"] {
            assert_eq!(status(decode(&scope, junk).unwrap_err()), 400, "{junk:?}");
        }
    }
}
