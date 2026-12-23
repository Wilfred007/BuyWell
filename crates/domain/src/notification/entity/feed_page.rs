//! A validated, one-based page request and result page for the notification
//! feed. Offset-based, matching the already-shipped `geo::reference` pattern
//! (D20) and legacy's own `page`/`limit` shape — a feed-specific cursor
//! scheme is a bigger cross-cutting decision left to `common::pagination`
//! (currently an empty placeholder for exactly that), not decided here.

use crate::error::DomainError;

/// One page of notifications plus the caller's total/unread counts.
#[derive(Debug, Clone, PartialEq)]
pub struct FeedPage<T> {
    /// Rows on this page, newest first.
    pub items: Vec<T>,
    /// One-based page number.
    pub page: u32,
    /// Maximum rows requested for the page.
    pub per_page: u32,
    /// Total notifications matching the caller's filter.
    pub total: u64,
    /// Total unread notifications for the caller, independent of the current
    /// filter — always the caller's true unread count.
    pub unread_total: u64,
}

/// A validated, one-based page request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FeedPageRequest {
    page: u32,
    per_page: u32,
}

impl FeedPageRequest {
    /// Validate and construct a page request.
    pub fn new(page: u32, per_page: u32) -> Result<Self, DomainError> {
        if page == 0 || per_page == 0 || per_page > 100 {
            return Err(DomainError::InvalidNotificationPagination);
        }
        Ok(Self { page, per_page })
    }

    /// The one-based page number.
    pub const fn page(self) -> u32 {
        self.page
    }

    /// The maximum number of rows returned on this page.
    pub const fn per_page(self) -> u32 {
        self.per_page
    }

    /// The zero-based row offset used by persistence adapters.
    pub const fn offset(self) -> u32 {
        self.page.saturating_sub(1).saturating_mul(self.per_page)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_zero_and_more_than_one_hundred_rows() {
        assert!(FeedPageRequest::new(0, 50).is_err());
        assert!(FeedPageRequest::new(1, 0).is_err());
        assert!(FeedPageRequest::new(1, 101).is_err());
    }

    #[test]
    fn computes_a_stable_offset() {
        let page = FeedPageRequest::new(3, 25).unwrap();
        assert_eq!(page.offset(), 50);
    }

    #[test]
    fn offset_saturates_instead_of_panicking() {
        let page = FeedPageRequest::new(u32::MAX, 100).unwrap();
        assert_eq!(page.offset(), u32::MAX);
    }
}
