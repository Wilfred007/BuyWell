//! The [`BulkCandidateRanker`] port: builds a ranked candidate pool for a
//! direct category/keyword call. Wraps `bulk_dispatch.rs`'s
//! `build_keyword_candidates`/`build_category_candidates` (stage1
//! eligibility SQL, stage2 availability filter, stage3 scoring) — a
//! read-only, non-money, non-identity reporting-shaped query per CLAUDE.md
//! §4.3, so this port exists only because `app` cannot reach `infra`'s SQL
//! directly, not because it needs repository-pattern rigor.

use kudicall_common::KeywordId;
use rust_decimal::Decimal;

use crate::calls::value_object::BulkDispatchCandidate;
use crate::error::DomainError;

/// Inputs to a ranking pass, mirroring `build_keyword_candidates`/
/// `build_category_candidates`'s shared parameter list.
#[derive(Debug, Clone)]
pub struct BulkRankingContext {
    /// The caller's free-text request — scored against each candidate
    /// store's catalog for text relevance.
    pub request_description: String,
    /// The caller's latitude, if known (distance scoring).
    pub caller_latitude: Option<Decimal>,
    /// The caller's longitude, if known.
    pub caller_longitude: Option<Decimal>,
    /// Whether the caller's request requires escrow support.
    pub requires_escrow: bool,
    /// Maximum candidates to return.
    pub pool_cap: u32,
}

/// Ranks eligible stores for a direct category/keyword call.
#[async_trait::async_trait]
pub trait BulkCandidateRanker: Send + Sync {
    /// Rank candidates for a keyword call.
    async fn rank_for_keyword(
        &self,
        keyword_id: KeywordId,
        ctx: &BulkRankingContext,
    ) -> Result<Vec<BulkDispatchCandidate>, DomainError>;

    /// Rank candidates for a category call. `category_id` is a raw `i32` —
    /// see `BulkTarget::Category`'s own doc note on why it stays untyped.
    async fn rank_for_category(
        &self,
        category_id: i32,
        ctx: &BulkRankingContext,
    ) -> Result<Vec<BulkDispatchCandidate>, DomainError>;
}
