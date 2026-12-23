//! The [`Media`] entity and its [`MediaStatus`].

use chrono::{DateTime, Utc};
use kudicall_common::{MediaId, UserId};

use crate::error::DomainError;
use crate::media::value_object::{ContentType, MediaKind};

/// A media object's lifecycle state. Starts `Pending` when an upload ticket
/// is issued; the client uploads directly to the provider, then calls
/// confirm, which — if the provider confirms the object exists — flips it to
/// `Ready`. There is no `Failed`/`Deleted` state: an unconfirmed `Pending` row
/// just sits (see spec §2 non-goals — a TTL sweep is a follow-up, not this
/// slice), and delete removes the row outright.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaStatus {
    /// An upload ticket was issued; the client has not yet confirmed a
    /// successful upload.
    Pending,
    /// The provider confirmed the object exists; `url` is populated.
    Ready,
}

impl MediaStatus {
    /// The stable text form persisted in the `status` column.
    pub fn as_str(&self) -> &'static str {
        match self {
            MediaStatus::Pending => "pending",
            MediaStatus::Ready => "ready",
        }
    }

    /// Parse the persisted text form. Unknown text → `None`.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "pending" => Some(MediaStatus::Pending),
            "ready" => Some(MediaStatus::Ready),
            _ => None,
        }
    }
}

/// An owner-scoped media object, backed by either Cloudflare Images (`kind ==
/// Image`) or R2 (`kind == File`). Callers hold this record's [`MediaId`] to
/// attach meaning from their own domain (a profile photo, a chat attachment,
/// ...) — `Media` itself carries no purpose/context tag (spec §2 non-goal).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Media {
    /// This media object's id.
    pub id: MediaId,
    /// The user who created this media object.
    pub owner_id: UserId,
    /// Which provider this object is stored with.
    pub kind: MediaKind,
    /// The validated MIME type supplied at creation.
    pub content_type: ContentType,
    /// Lifecycle state.
    pub status: MediaStatus,
    /// Opaque provider-specific reference: a Cloudflare image id, or an R2
    /// object key.
    pub provider_ref: String,
    /// The public delivery URL. `None` until `status == Ready`.
    pub url: Option<String>,
    /// When this row was created.
    pub created_at: DateTime<Utc>,
}

impl Media {
    /// Build a freshly issued, not-yet-confirmed media object. `content_type`
    /// arrives already validated ([`ContentType::parse`]) — this constructor
    /// is infallible. `now` comes from the caller's injected `Clock`.
    pub fn new_pending(
        id: MediaId,
        owner_id: UserId,
        kind: MediaKind,
        content_type: ContentType,
        provider_ref: String,
        now: DateTime<Utc>,
    ) -> Self {
        Self {
            id,
            owner_id,
            kind,
            content_type,
            status: MediaStatus::Pending,
            provider_ref,
            url: None,
            created_at: now,
        }
    }

    /// Transition `Pending` → `Ready`, recording the provider's public URL.
    ///
    /// # Errors
    /// [`DomainError::MediaNotPending`] if this object is already `Ready` —
    /// confirm is not idempotent-by-design; a second confirm on an already
    /// confirmed object is a caller bug, not a benign no-op.
    pub fn mark_ready(&mut self, url: String) -> Result<(), DomainError> {
        if self.status != MediaStatus::Pending {
            return Err(DomainError::MediaNotPending);
        }
        self.status = MediaStatus::Ready;
        self.url = Some(url);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn t0() -> DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn pending() -> Media {
        Media::new_pending(
            MediaId::generate(),
            UserId::generate(),
            MediaKind::Image,
            ContentType::parse(MediaKind::Image, "image/png").unwrap(),
            "cf-image-id".to_string(),
            t0(),
        )
    }

    #[test]
    fn new_pending_starts_pending_with_no_url() {
        let m = pending();
        assert_eq!(m.status, MediaStatus::Pending);
        assert_eq!(m.url, None);
        assert_eq!(m.created_at, t0());
    }

    #[test]
    fn mark_ready_sets_status_and_url() {
        let mut m = pending();
        m.mark_ready("https://imagedelivery.net/acct/cf-image-id/public".to_string())
            .unwrap();
        assert_eq!(m.status, MediaStatus::Ready);
        assert_eq!(
            m.url,
            Some("https://imagedelivery.net/acct/cf-image-id/public".to_string())
        );
    }

    #[test]
    fn mark_ready_twice_fails() {
        let mut m = pending();
        m.mark_ready("https://example.com/1".to_string()).unwrap();
        let err = m
            .mark_ready("https://example.com/2".to_string())
            .unwrap_err();
        assert_eq!(err, DomainError::MediaNotPending);
    }

    #[test]
    fn status_round_trips_through_text() {
        for s in [MediaStatus::Pending, MediaStatus::Ready] {
            assert_eq!(MediaStatus::parse(s.as_str()), Some(s));
        }
        assert_eq!(MediaStatus::parse("???"), None);
    }
}
