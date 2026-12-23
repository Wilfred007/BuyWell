//! The opaque cursor on `GET /v1/products/liked`.
//!
//! Same scheme as [`order_cursor`](super::order_cursor): the last row of the
//! previous page (`liked_at` to the microsecond, and the product id) plus the
//! scope it was issued for, hex-encoded so a client treats it as a token. The
//! scope names the list, the caller and the sort, so a cursor can't be replayed
//! by another user or against another ordering. Presenting the wrong one is a
//! `400`, never a silent restart from page one.
//!
//! A cursor is a position, not a credential, and does not expire: a keyset
//! position stays correct however long the client holds it, and the query it
//! feeds is still scoped to the authenticated caller.

use chrono::DateTime;
use kudicall_common::{ProductId, UserId};
use kudicall_domain::commerce::LikedProductCursor;

use crate::error::ApiError;

const VERSION: &str = "v1";

/// Which list, for whom, in which order a cursor belongs to. Anything that
/// changes the result set or its order must be in here.
pub struct LikedCursorScope(String);

impl LikedCursorScope {
    /// The caller's liked products, `liked_at DESC, product_id DESC`.
    pub fn for_user(user: UserId) -> Self {
        Self(format!("liked-products:{user}:liked_at_desc"))
    }
}

/// Encode the position after `cursor` for `scope`.
pub fn encode(scope: &LikedCursorScope, cursor: &LikedProductCursor) -> String {
    let raw = format!(
        "{VERSION}|{}|{}|{}",
        cursor.liked_at.timestamp_micros(),
        cursor.product_id,
        scope.0
    );
    raw.bytes().map(|b| format!("{b:02x}")).collect()
}

/// Decode a client-supplied cursor.
///
/// # Errors
/// `400` if it isn't a cursor this server issued, or was issued for a
/// different caller or sort.
pub fn decode(scope: &LikedCursorScope, raw: &str) -> Result<LikedProductCursor, ApiError> {
    let bad = ApiError::invalid_cursor;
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
    let liked_at = micros
        .and_then(|m| m.parse::<i64>().ok())
        .and_then(DateTime::from_timestamp_micros)
        .ok_or_else(bad)?;
    let product_id = id
        .and_then(|id| id.parse::<uuid::Uuid>().ok())
        .map(ProductId::from_uuid)
        .ok_or_else(bad)?;
    Ok(LikedProductCursor {
        liked_at,
        product_id,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use actix_web::ResponseError;

    fn cursor() -> LikedProductCursor {
        LikedProductCursor {
            liked_at: DateTime::from_timestamp_micros(1_700_000_123_456_789).unwrap(),
            product_id: ProductId::generate(),
        }
    }

    fn status(err: ApiError) -> u16 {
        err.status_code().as_u16()
    }

    #[test]
    fn a_cursor_round_trips_to_the_microsecond() {
        let scope = LikedCursorScope::for_user(UserId::generate());
        let original = cursor();
        assert_eq!(
            decode(&scope, &encode(&scope, &original)).unwrap(),
            original
        );
    }

    #[test]
    fn a_cursor_for_another_caller_is_refused() {
        let issued_to = LikedCursorScope::for_user(UserId::generate());
        let presented_by = LikedCursorScope::for_user(UserId::generate());
        let token = encode(&issued_to, &cursor());
        assert_eq!(status(decode(&presented_by, &token).unwrap_err()), 400);
    }

    #[test]
    fn an_order_list_cursor_is_not_a_liked_cursor() {
        let user = UserId::generate();
        let order_scope = super::super::order_cursor::CursorScope::buyer(user, None);
        let order_token = super::super::order_cursor::encode(
            &order_scope,
            &kudicall_domain::commerce::OrderCursor {
                created_at: DateTime::from_timestamp_micros(1_700_000_123_456_789).unwrap(),
                id: kudicall_common::OrderId::generate(),
            },
        );
        assert_eq!(
            status(decode(&LikedCursorScope::for_user(user), &order_token).unwrap_err()),
            400
        );
    }

    #[test]
    fn garbage_is_a_400_and_never_a_panic() {
        let scope = LikedCursorScope::for_user(UserId::generate());
        for junk in ["", "zz", "abc", "not a cursor", "é", "00", "7631"] {
            assert_eq!(status(decode(&scope, junk).unwrap_err()), 400, "{junk:?}");
        }
    }
}
