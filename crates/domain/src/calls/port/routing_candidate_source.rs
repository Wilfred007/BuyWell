//! The [`RoutingCandidateSource`] port: builds a stable, capped ranking
//! snapshot of callable stores for a bulk-routing target. Mirrors the
//! keyword/category eligibility and ordering queries at
//! `crates/legacy/src/services/call/batch_candidates_handler.rs:72-164`.

use kudicall_common::StoreId;
use rust_decimal::Decimal;

use crate::calls::value_object::BulkTarget;
use crate::error::DomainError;

/// One store's ranking snapshot, captured at preview time rather than read
/// live later — the same "snapshot, not a live re-read" reasoning as
/// `VendorQueueAttempt`'s own `rating_score`/`distance_km`/`response_rate`.
#[derive(Debug, Clone, PartialEq)]
pub struct RoutingCandidate {
    /// The store being proposed.
    pub store_id: StoreId,
    /// The store's rating at ranking time.
    pub rating_score: Option<Decimal>,
    /// The store's distance from the customer at ranking time.
    pub distance_km: Option<Decimal>,
    /// The store's response rate at ranking time.
    pub response_rate: Option<Decimal>,
    /// The store's display name at ranking time.
    pub snapshot_name: Option<String>,
    /// The store's display image URL at ranking time.
    pub snapshot_image_url: Option<String>,
}

/// Builds a ranked, capped candidate pool for a bulk-routing target.
#[async_trait::async_trait]
pub trait RoutingCandidateSource: Send + Sync {
    /// Return candidates in final ring order, capped at `limit`. The
    /// adapter must enforce active-store and at-least-one-callable-owner/
    /// team-member eligibility (`batch_candidates_handler.rs:72-164`); the
    /// use case assigns stable attempt ids and contiguous positions from
    /// whatever order this returns, it does not re-rank.
    async fn preview(
        &self,
        target: BulkTarget,
        limit: u32,
    ) -> Result<Vec<RoutingCandidate>, DomainError>;
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::{RoutingCandidate, RoutingCandidateSource};
    use crate::calls::value_object::BulkTarget;
    use crate::error::DomainError;
    use kudicall_common::StoreId;

    struct FixedSource {
        candidates: Vec<RoutingCandidate>,
        calls: Mutex<Vec<(BulkTarget, u32)>>,
    }

    #[async_trait::async_trait]
    impl RoutingCandidateSource for FixedSource {
        async fn preview(
            &self,
            target: BulkTarget,
            limit: u32,
        ) -> Result<Vec<RoutingCandidate>, DomainError> {
            self.calls.lock().unwrap().push((target, limit));
            Ok(self
                .candidates
                .iter()
                .take(limit as usize)
                .cloned()
                .collect())
        }
    }

    #[tokio::test]
    async fn a_source_is_usable_as_a_trait_object_and_respects_the_cap() {
        let candidate = RoutingCandidate {
            store_id: StoreId::generate(),
            rating_score: None,
            distance_km: None,
            response_rate: None,
            snapshot_name: Some("Store A".to_string()),
            snapshot_image_url: None,
        };
        let source: Arc<dyn RoutingCandidateSource> = Arc::new(FixedSource {
            candidates: vec![candidate.clone(), candidate.clone()],
            calls: Mutex::new(Vec::new()),
        });

        let result = source
            .preview(BulkTarget::Category(41), 1)
            .await
            .expect("preview succeeds");

        assert_eq!(result, [candidate]);
    }
}
