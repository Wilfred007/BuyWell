//! The signed, expiring cursor on `GET /v1/favourites`.
//!
//! The token is `base64url(payload) "." base64url(HMAC-SHA256(key, payload))`.
//! The payload carries the keyset position (`updated_at` to the microsecond and
//! the favourite id), the owner, the category and subject-type filters, and an
//! expiry. A cursor therefore only works for the account and filters it was
//! issued for, cannot be forged or edited, and stops working after
//! [`CURSOR_TTL`]. Anything else is a `400`, never a silent restart from page one.
//!
//! The key is derived from the server's JWT secret under a fixed label, so no
//! new secret has to be configured and a leaked cursor key never doubles as a
//! token key.

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use chrono::{DateTime, Duration, Utc};
use hmac::{Hmac, Mac};
use kudicall_common::{FavouriteId, UserId};
use kudicall_domain::favourites::{
    FavouriteCategory, FavouriteCursor, FavouriteFilter, SubjectType,
};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::error::ApiError;

type HmacSha256 = Hmac<Sha256>;

const VERSION: &str = "v1";
const KEY_LABEL: &[u8] = b"favourites-cursor-v1";

/// How long a cursor stays valid after it is issued.
pub const CURSOR_TTL: Duration = Duration::hours(24);

/// Issues and checks favourites cursors.
#[derive(Clone)]
pub struct FavouriteCursorSigner {
    key: [u8; 32],
}

impl FavouriteCursorSigner {
    /// Derive the signing key from the server secret (the JWT secret) under a
    /// fixed label.
    pub fn from_secret(secret: &[u8]) -> Self {
        let mut hasher = Sha256::new();
        hasher.update(KEY_LABEL);
        hasher.update(secret);
        Self {
            key: hasher.finalize().into(),
        }
    }

    fn mac(&self) -> HmacSha256 {
        // HMAC accepts a key of any length, so this cannot fail.
        HmacSha256::new_from_slice(&self.key).expect("HMAC accepts a key of any length")
    }

    /// Encode the position after `position` for this owner and filter, valid
    /// until `now + CURSOR_TTL`.
    pub fn encode(
        &self,
        owner: UserId,
        filter: &FavouriteFilter,
        position: &FavouriteCursor,
        now: DateTime<Utc>,
    ) -> String {
        let payload = format!(
            "{VERSION}|{}|{}|{}|{}|{}|{}",
            position.updated_at.timestamp_micros(),
            position.id,
            owner,
            filter.category.map_or("-", FavouriteCategory::as_str),
            filter.subject_type.map_or("-", SubjectType::as_str),
            (now + CURSOR_TTL).timestamp(),
        );
        let mut mac = self.mac();
        mac.update(payload.as_bytes());
        format!(
            "{}.{}",
            URL_SAFE_NO_PAD.encode(payload.as_bytes()),
            URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes())
        )
    }

    /// Check a client-supplied cursor and return its position.
    ///
    /// # Errors
    ///
    /// `400` if it is malformed, its signature does not verify, it has expired,
    /// or it was issued to a different owner or for different filters.
    pub fn decode(
        &self,
        raw: &str,
        owner: UserId,
        filter: &FavouriteFilter,
        now: DateTime<Utc>,
    ) -> Result<FavouriteCursor, ApiError> {
        let bad = ApiError::invalid_cursor;
        let (payload_b64, sig_b64) = raw.split_once('.').ok_or_else(bad)?;
        let payload = URL_SAFE_NO_PAD.decode(payload_b64).map_err(|_| bad())?;
        let sig = URL_SAFE_NO_PAD.decode(sig_b64).map_err(|_| bad())?;

        // Constant-time comparison, before the payload is trusted at all.
        let mut mac = self.mac();
        mac.update(&payload);
        mac.verify_slice(&sig).map_err(|_| bad())?;

        let text = String::from_utf8(payload).map_err(|_| bad())?;
        let mut parts = text.splitn(7, '|');
        let (version, micros, id, cursor_owner, category, subject_type, expires) = (
            parts.next().ok_or_else(bad)?,
            parts.next().ok_or_else(bad)?,
            parts.next().ok_or_else(bad)?,
            parts.next().ok_or_else(bad)?,
            parts.next().ok_or_else(bad)?,
            parts.next().ok_or_else(bad)?,
            parts.next().ok_or_else(bad)?,
        );
        if version != VERSION {
            return Err(bad());
        }
        let expires: i64 = expires.parse().map_err(|_| bad())?;
        if now.timestamp() > expires {
            return Err(bad());
        }
        if cursor_owner != owner.to_string()
            || category != filter.category.map_or("-", FavouriteCategory::as_str)
            || subject_type != filter.subject_type.map_or("-", SubjectType::as_str)
        {
            return Err(bad());
        }
        let micros: i64 = micros.parse().map_err(|_| bad())?;
        let updated_at = DateTime::from_timestamp_micros(micros).ok_or_else(bad)?;
        let id: Uuid = id.parse().map_err(|_| bad())?;
        Ok(FavouriteCursor {
            updated_at,
            id: FavouriteId::from_uuid(id),
        })
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;

    fn signer() -> FavouriteCursorSigner {
        FavouriteCursorSigner::from_secret(b"a-sufficiently-long-test-secret-1234")
    }

    fn now() -> DateTime<Utc> {
        Utc.timestamp_opt(1_800_000_000, 0).unwrap()
    }

    fn position() -> FavouriteCursor {
        FavouriteCursor {
            updated_at: DateTime::from_timestamp_micros(1_799_999_999_123_456).unwrap(),
            id: FavouriteId::generate(),
        }
    }

    fn filter(category: Option<FavouriteCategory>) -> FavouriteFilter {
        FavouriteFilter {
            category,
            subject_type: None,
        }
    }

    #[test]
    fn a_cursor_round_trips_to_the_same_position() {
        let (owner, pos) = (UserId::generate(), position());
        for f in [
            filter(None),
            filter(Some(FavouriteCategory::Customers)),
            FavouriteFilter {
                category: Some(FavouriteCategory::Kudibook),
                subject_type: Some(SubjectType::Store),
            },
        ] {
            let token = signer().encode(owner, &f, &pos, now());
            assert_eq!(signer().decode(&token, owner, &f, now()).unwrap(), pos);
        }
    }

    #[test]
    fn another_owner_or_other_filters_are_refused() {
        let (owner, pos) = (UserId::generate(), position());
        let token = signer().encode(owner, &filter(None), &pos, now());
        assert!(signer()
            .decode(&token, UserId::generate(), &filter(None), now())
            .is_err());
        assert!(signer()
            .decode(
                &token,
                owner,
                &filter(Some(FavouriteCategory::Contacts)),
                now()
            )
            .is_err());
        let by_type = FavouriteFilter {
            category: None,
            subject_type: Some(SubjectType::User),
        };
        assert!(signer().decode(&token, owner, &by_type, now()).is_err());
    }

    #[test]
    fn an_expired_cursor_is_refused_but_the_last_second_is_not() {
        let (owner, pos) = (UserId::generate(), position());
        let token = signer().encode(owner, &filter(None), &pos, now());
        assert!(signer()
            .decode(&token, owner, &filter(None), now() + CURSOR_TTL)
            .is_ok());
        assert!(signer()
            .decode(
                &token,
                owner,
                &filter(None),
                now() + CURSOR_TTL + Duration::seconds(1)
            )
            .is_err());
    }

    #[test]
    fn tampering_with_any_part_is_refused() {
        let (owner, pos) = (UserId::generate(), position());
        let token = signer().encode(owner, &filter(None), &pos, now());
        let (payload, sig) = token.split_once('.').unwrap();

        // flip one character of the payload, then of the signature
        let flip = |s: &str| {
            let mut c: Vec<char> = s.chars().collect();
            c[0] = if c[0] == 'A' { 'B' } else { 'A' };
            c.into_iter().collect::<String>()
        };
        for bad in [
            format!("{}.{}", flip(payload), sig),
            format!("{}.{}", payload, flip(sig)),
            payload.to_string(),
            format!("{payload}."),
            ".".to_string(),
            String::new(),
            "not a cursor".to_string(),
        ] {
            assert!(signer().decode(&bad, owner, &filter(None), now()).is_err());
        }
    }

    #[test]
    fn a_cursor_signed_with_another_secret_is_refused() {
        let (owner, pos) = (UserId::generate(), position());
        let other = FavouriteCursorSigner::from_secret(b"a-completely-different-secret-9999");
        let token = other.encode(owner, &filter(None), &pos, now());
        assert!(signer()
            .decode(&token, owner, &filter(None), now())
            .is_err());
    }
}
