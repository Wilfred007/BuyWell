//! Strict conversions between call_sessions-domain values and their PostgreSQL forms.

use std::num::NonZeroU32;

use chrono::{DateTime, Utc};
use kudicall_common::{CallId, KeywordId, RoutingSessionId, StoreId, UserId, VendorQueueAttemptId};
use kudicall_domain::calls::port::StoreCallSettings;
use kudicall_domain::calls::{
    BulkDispatchCandidate, BulkDispatchOutcome, BulkDispatchState, BulkTarget, Call,
    CallIntentType, CallQueueEntry, CallQueueRequest, CallQueueStatus, CallStatus, CallType,
    DispatchKind, FrequencyType, LocationType, Questionnaire, RoutingSession, RoutingSessionStatus,
    TerminalReason, UrgencyLevel, VendorQueueAttempt, VendorQueueStatus,
};
use kudicall_domain::error::DomainError;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

fn corrupt(detail: impl Into<String>) -> DomainError {
    DomainError::Storage(detail.into())
}

macro_rules! text_codec {
    ($decode:ident, $encode:ident, $ty:ty, $parse:path, $description:literal) => {
        #[doc = concat!("Decode a persisted ", $description, ", rejecting unknown labels.")]
        pub fn $decode(raw: &str) -> Result<$ty, DomainError> {
            $parse(raw).ok_or_else(|| corrupt(concat!("unknown stored ", $description)))
        }

        #[doc = concat!("Return the stable persisted label for a ", $description, ".")]
        pub fn $encode(value: $ty) -> &'static str {
            value.as_str()
        }
    };
}

text_codec!(
    decode_call_status,
    encode_call_status,
    CallStatus,
    CallStatus::parse,
    "call status"
);
text_codec!(
    decode_call_type,
    encode_call_type,
    CallType,
    CallType::parse,
    "call type"
);
text_codec!(
    decode_routing_status,
    encode_routing_status,
    RoutingSessionStatus,
    RoutingSessionStatus::parse,
    "routing status"
);
text_codec!(
    decode_vendor_status,
    encode_vendor_status,
    VendorQueueStatus,
    VendorQueueStatus::parse,
    "vendor queue status"
);
text_codec!(
    decode_queue_status,
    encode_queue_status,
    CallQueueStatus,
    CallQueueStatus::parse,
    "call queue status"
);
text_codec!(
    decode_terminal_reason,
    encode_terminal_reason,
    TerminalReason,
    TerminalReason::parse,
    "terminal reason"
);
text_codec!(
    decode_intent,
    encode_intent,
    CallIntentType,
    CallIntentType::parse,
    "call intent"
);
text_codec!(
    decode_urgency,
    encode_urgency,
    UrgencyLevel,
    UrgencyLevel::parse,
    "urgency level"
);
text_codec!(
    decode_location,
    encode_location,
    LocationType,
    LocationType::parse,
    "location type"
);
text_codec!(
    decode_frequency,
    encode_frequency,
    FrequencyType,
    FrequencyType::parse,
    "frequency type"
);
text_codec!(
    decode_bulk_outcome,
    encode_bulk_outcome,
    BulkDispatchOutcome,
    BulkDispatchOutcome::parse,
    "bulk dispatch outcome"
);

/// Convert a signed database integer to a non-negative domain integer.
pub fn non_negative_u32(value: i32, field: &str) -> Result<u32, DomainError> {
    u32::try_from(value).map_err(|_| corrupt(format!("negative stored {field}")))
}

/// Convert a database position to a positive, non-zero domain position.
pub fn positive_position(value: i32, field: &str) -> Result<NonZeroU32, DomainError> {
    NonZeroU32::new(non_negative_u32(value, field)?)
        .ok_or_else(|| corrupt(format!("zero stored {field}")))
}

/// Reject a negative persisted duration while retaining a nullable duration.
pub fn duration_seconds(value: Option<i32>) -> Result<Option<i32>, DomainError> {
    if value.is_some_and(|duration| duration < 0) {
        return Err(corrupt("negative stored call duration"));
    }
    Ok(value)
}

/// Convert a domain integer to the checked range of a Postgres `INTEGER`.
pub fn u32_to_i32(value: u32, field: &str) -> Result<i32, DomainError> {
    i32::try_from(value).map_err(|_| corrupt(format!("{field} exceeds the database range")))
}

/// Nullable questionnaire columns shared by call_sessions, routing, and queue rows.
#[derive(Debug, Clone, Default)]
pub struct QuestionnaireColumns {
    pub(super) intent_type: Option<String>,
    pub(super) request_description: Option<String>,
    pub(super) urgency_level: Option<String>,
    pub(super) is_one_time: Option<bool>,
    pub(super) location_type: Option<String>,
    pub(super) frequency_type: Option<String>,
    pub(super) images: Option<Vec<String>>,
}

impl QuestionnaireColumns {
    /// Flatten an optional questionnaire for database writes.
    pub fn from_questionnaire(value: Option<&Questionnaire>) -> Self {
        value.map_or_else(Self::default, |questionnaire| Self {
            intent_type: Some(encode_intent(questionnaire.intent_type).to_string()),
            request_description: Some(questionnaire.request_description.clone()),
            urgency_level: Some(encode_urgency(questionnaire.urgency_level).to_string()),
            is_one_time: Some(questionnaire.is_one_time),
            location_type: questionnaire
                .location_type
                .map(encode_location)
                .map(str::to_string),
            frequency_type: Some(encode_frequency(questionnaire.frequency_type).to_string()),
            images: Some(questionnaire.images.clone()),
        })
    }
}

/// Hydrate nullable questionnaire columns, rejecting every partial shape.
pub fn decode_questionnaire(
    columns: QuestionnaireColumns,
) -> Result<Option<Questionnaire>, DomainError> {
    let required_are_absent = columns.intent_type.is_none()
        && columns.request_description.is_none()
        && columns.urgency_level.is_none()
        && columns.is_one_time.is_none()
        && columns.frequency_type.is_none()
        && columns.images.is_none();
    if required_are_absent {
        if columns.location_type.is_some() {
            return Err(corrupt("questionnaire has only a location"));
        }
        return Ok(None);
    }

    let intent_type = columns
        .intent_type
        .ok_or_else(|| corrupt("questionnaire is missing intent"))?;
    let request_description = columns
        .request_description
        .ok_or_else(|| corrupt("questionnaire is missing description"))?;
    let urgency_level = columns
        .urgency_level
        .ok_or_else(|| corrupt("questionnaire is missing urgency"))?;
    let is_one_time = columns
        .is_one_time
        .ok_or_else(|| corrupt("questionnaire is missing one-time flag"))?;
    let frequency_type = columns
        .frequency_type
        .ok_or_else(|| corrupt("questionnaire is missing frequency"))?;
    let images = columns
        .images
        .ok_or_else(|| corrupt("questionnaire is missing image list"))?;

    Ok(Some(Questionnaire {
        intent_type: decode_intent(&intent_type)?,
        request_description,
        urgency_level: decode_urgency(&urgency_level)?,
        is_one_time,
        location_type: columns
            .location_type
            .as_deref()
            .map(decode_location)
            .transpose()?,
        frequency_type: decode_frequency(&frequency_type)?,
        images,
    }))
}

#[derive(Debug, Serialize, Deserialize)]
struct BulkCandidateWire {
    store_id: Uuid,
    user_ids: Vec<Uuid>,
    relevance_score: Decimal,
    outcome: Option<String>,
    ring_started_at: Option<String>,
    ring_ended_at: Option<String>,
}

/// Encode the ranked bulk queue as JSON without converting decimals to floats.
pub fn encode_bulk_queue(state: &BulkDispatchState) -> Result<Value, DomainError> {
    let queue = state
        .queue
        .iter()
        .map(|candidate| BulkCandidateWire {
            store_id: candidate.store_id.as_uuid(),
            user_ids: candidate.user_ids.iter().map(UserId::as_uuid).collect(),
            relevance_score: candidate.relevance_score,
            outcome: candidate
                .outcome
                .map(|outcome| outcome.as_str().to_string()),
            ring_started_at: candidate.ring_started_at.map(|value| value.to_rfc3339()),
            ring_ended_at: candidate.ring_ended_at.map(|value| value.to_rfc3339()),
        })
        .collect::<Vec<_>>();
    serde_json::to_value(queue).map_err(|_| corrupt("bulk dispatch queue could not serialize"))
}

/// Decode a ranked bulk queue and its checked cursor from persisted values.
pub fn decode_bulk_state(
    queue: Value,
    current_attempt_index: i32,
) -> Result<BulkDispatchState, DomainError> {
    let wire: Vec<BulkCandidateWire> = serde_json::from_value(queue)
        .map_err(|_| corrupt("malformed stored bulk dispatch queue"))?;
    let current_attempt_index = non_negative_u32(current_attempt_index, "bulk attempt index")?;
    let queue = wire
        .into_iter()
        .map(|candidate| {
            if candidate.user_ids.is_empty() {
                return Err(corrupt("bulk candidate has no recipients"));
            }
            let outcome = candidate
                .outcome
                .as_deref()
                .map(|raw| {
                    BulkDispatchOutcome::parse(raw)
                        .ok_or_else(|| corrupt("unknown stored bulk outcome"))
                })
                .transpose()?;
            let ring_started_at = candidate
                .ring_started_at
                .as_deref()
                .map(parse_datetime)
                .transpose()?;
            let ring_ended_at = candidate
                .ring_ended_at
                .as_deref()
                .map(parse_datetime)
                .transpose()?;
            match (outcome, ring_started_at, ring_ended_at) {
                (Some(_), Some(started), Some(ended)) if ended >= started => {}
                (None, Some(_), None) | (None, None, None) => {}
                _ => return Err(corrupt("inconsistent bulk attempt timing")),
            }
            Ok(BulkDispatchCandidate {
                store_id: StoreId::from_uuid(candidate.store_id),
                user_ids: candidate
                    .user_ids
                    .into_iter()
                    .map(UserId::from_uuid)
                    .collect(),
                relevance_score: candidate.relevance_score,
                outcome,
                ring_started_at,
                ring_ended_at,
            })
        })
        .collect::<Result<Vec<_>, DomainError>>()?;
    if current_attempt_index as usize > queue.len() {
        return Err(corrupt("bulk attempt index exceeds queue length"));
    }
    Ok(BulkDispatchState {
        queue,
        current_attempt_index,
    })
}

fn parse_datetime(raw: &str) -> Result<DateTime<Utc>, DomainError> {
    DateTime::parse_from_rfc3339(raw)
        .map(|value| value.with_timezone(&Utc))
        .map_err(|_| corrupt("malformed stored bulk attempt timestamp"))
}

/// A standalone [`BulkTarget`] in its own mutually exclusive columns, for
/// adapters (e.g. a routing-session repository) that persist a target
/// without the rest of a [`DispatchKind::Bulk`]'s embedded state.
#[derive(Debug, Clone)]
pub struct BulkTargetColumns {
    pub kind: String,
    pub category_id: Option<i32>,
    pub keyword_id: Option<Uuid>,
}

/// Flatten a bulk target into its mutually exclusive database columns.
pub fn encode_bulk_target(target: BulkTarget) -> BulkTargetColumns {
    match target {
        BulkTarget::Category(id) => BulkTargetColumns {
            kind: "category".to_string(),
            category_id: Some(id),
            keyword_id: None,
        },
        BulkTarget::Keyword(id) => BulkTargetColumns {
            kind: "keyword".to_string(),
            category_id: None,
            keyword_id: Some(id.as_uuid()),
        },
    }
}

/// Hydrate a bulk target, rejecting a kind tag inconsistent with which
/// column is actually populated.
pub fn decode_bulk_target(columns: BulkTargetColumns) -> Result<BulkTarget, DomainError> {
    match (
        columns.kind.as_str(),
        columns.category_id,
        columns.keyword_id,
    ) {
        ("category", Some(id), None) => Ok(BulkTarget::Category(id)),
        ("keyword", None, Some(id)) => Ok(BulkTarget::Keyword(KeywordId::from_uuid(id))),
        _ => Err(corrupt("inconsistent bulk target columns")),
    }
}

/// Nullable dispatch columns whose consistency determines a [`DispatchKind`].
#[derive(Debug, Clone)]
pub struct DispatchColumns {
    pub(super) kind: String,
    pub(super) callee_user_id: Option<Uuid>,
    pub(super) store_id: Option<Uuid>,
    pub(super) category_id: Option<i32>,
    pub(super) keyword_id: Option<Uuid>,
    pub(super) dispatch_queue: Option<Value>,
    pub(super) current_attempt_index: Option<i32>,
}

impl DispatchColumns {
    fn empty() -> Self {
        Self {
            kind: String::new(),
            callee_user_id: None,
            store_id: None,
            category_id: None,
            keyword_id: None,
            dispatch_queue: None,
            current_attempt_index: None,
        }
    }

    #[cfg(test)]
    fn direct(callee: UserId) -> Self {
        Self {
            kind: "direct".to_string(),
            callee_user_id: Some(callee.as_uuid()),
            ..Self::empty()
        }
    }

    #[cfg(test)]
    fn store_fanout(store: StoreId, callee: UserId) -> Self {
        Self {
            kind: "store_fanout".to_string(),
            callee_user_id: Some(callee.as_uuid()),
            store_id: Some(store.as_uuid()),
            ..Self::empty()
        }
    }
}

/// Flatten a dispatch value into its mutually exclusive database columns.
pub fn encode_dispatch(dispatch: &DispatchKind) -> Result<DispatchColumns, DomainError> {
    let columns = match dispatch {
        DispatchKind::Direct { callee_user_id } => DispatchColumns {
            kind: "direct".to_string(),
            callee_user_id: Some(callee_user_id.as_uuid()),
            ..DispatchColumns::empty()
        },
        DispatchKind::StoreFanout {
            store_id,
            callee_user_id,
        } => DispatchColumns {
            kind: "store_fanout".to_string(),
            callee_user_id: Some(callee_user_id.as_uuid()),
            store_id: Some(store_id.as_uuid()),
            ..DispatchColumns::empty()
        },
        DispatchKind::Bulk { target, state } => {
            let (category_id, keyword_id) = match target {
                BulkTarget::Category(id) => (Some(*id), None),
                BulkTarget::Keyword(id) => (None, Some(id.as_uuid())),
            };
            DispatchColumns {
                kind: "bulk".to_string(),
                category_id,
                keyword_id,
                dispatch_queue: Some(encode_bulk_queue(state)?),
                current_attempt_index: Some(u32_to_i32(
                    state.current_attempt_index,
                    "bulk attempt index",
                )?),
                ..DispatchColumns::empty()
            }
        }
        DispatchKind::Routed => DispatchColumns {
            kind: "routed".to_string(),
            ..DispatchColumns::empty()
        },
    };
    Ok(columns)
}

/// Hydrate dispatch columns, rejecting inconsistent nullable combinations.
pub fn decode_dispatch(columns: DispatchColumns) -> Result<DispatchKind, DomainError> {
    let DispatchColumns {
        kind,
        callee_user_id,
        store_id,
        category_id,
        keyword_id,
        dispatch_queue,
        current_attempt_index,
    } = columns;
    match kind.as_str() {
        "direct" => match (
            callee_user_id,
            store_id,
            category_id,
            keyword_id,
            dispatch_queue,
            current_attempt_index,
        ) {
            (Some(callee), None, None, None, None, None) => Ok(DispatchKind::Direct {
                callee_user_id: UserId::from_uuid(callee),
            }),
            _ => Err(corrupt("inconsistent direct dispatch columns")),
        },
        "store_fanout" => match (
            callee_user_id,
            store_id,
            category_id,
            keyword_id,
            dispatch_queue,
            current_attempt_index,
        ) {
            (Some(callee), Some(store), None, None, None, None) => Ok(DispatchKind::StoreFanout {
                store_id: StoreId::from_uuid(store),
                callee_user_id: UserId::from_uuid(callee),
            }),
            _ => Err(corrupt("inconsistent store fanout dispatch columns")),
        },
        "bulk" => {
            if callee_user_id.is_some() || store_id.is_some() {
                return Err(corrupt("bulk dispatch carries fixed recipient columns"));
            }
            let target = match (category_id, keyword_id) {
                (Some(id), None) => BulkTarget::Category(id),
                (None, Some(id)) => BulkTarget::Keyword(KeywordId::from_uuid(id)),
                _ => return Err(corrupt("bulk dispatch has inconsistent target columns")),
            };
            let state = decode_bulk_state(
                dispatch_queue.ok_or_else(|| corrupt("bulk dispatch is missing queue JSON"))?,
                current_attempt_index.ok_or_else(|| corrupt("bulk dispatch is missing cursor"))?,
            )?;
            Ok(DispatchKind::Bulk { target, state })
        }
        "routed" => match (
            callee_user_id,
            store_id,
            category_id,
            keyword_id,
            dispatch_queue,
            current_attempt_index,
        ) {
            (None, None, None, None, None, None) => Ok(DispatchKind::Routed),
            _ => Err(corrupt("routed dispatch carries unexpected columns")),
        },
        _ => Err(corrupt("unknown stored dispatch kind")),
    }
}

/// Raw columns required to hydrate a call aggregate.
#[derive(Debug, Clone)]
pub struct CallRow {
    pub(super) id: Uuid,
    pub(super) caller_id: Uuid,
    pub(super) dispatch: DispatchColumns,
    pub(super) call_type: String,
    pub(super) channel_id: String,
    pub(super) status: String,
    pub(super) questionnaire: QuestionnaireColumns,
    pub(super) accepted_at: Option<DateTime<Utc>>,
    pub(super) declined_at: Option<DateTime<Utc>>,
    pub(super) decline_reason: Option<String>,
    pub(super) other_reason: Option<String>,
    pub(super) ended_at: Option<DateTime<Utc>>,
    pub(super) ended_by: Option<Uuid>,
    pub(super) duration_seconds: Option<i32>,
    pub(super) terminal_reason: Option<String>,
    pub(super) created_at: DateTime<Utc>,
}

/// Hydrate a call row and enforce cross-column lifecycle invariants.
pub fn hydrate_call(row: CallRow) -> Result<Call, DomainError> {
    let status = decode_call_status(&row.status)?;
    let dispatch = decode_dispatch(row.dispatch)?;
    let questionnaire = decode_questionnaire(row.questionnaire)?;
    let duration_seconds = duration_seconds(row.duration_seconds)?;
    let terminal_reason = row
        .terminal_reason
        .as_deref()
        .map(decode_terminal_reason)
        .transpose()?;

    let valid = match status {
        CallStatus::Ringing => {
            row.accepted_at.is_none()
                && row.declined_at.is_none()
                && row.ended_at.is_none()
                && row.ended_by.is_none()
                && duration_seconds.is_none()
                && terminal_reason.is_none()
        }
        CallStatus::Accepted => {
            row.accepted_at.is_some()
                && row.declined_at.is_none()
                && row.ended_at.is_none()
                && row.ended_by.is_none()
                && duration_seconds.is_none()
                && terminal_reason.is_none()
        }
        CallStatus::Declined => {
            row.accepted_at.is_none()
                && row.declined_at.is_some()
                && row.ended_at.is_none()
                && row.ended_by.is_none()
                && duration_seconds.is_none()
                && terminal_reason.is_none()
        }
        CallStatus::Missed => {
            row.accepted_at.is_none()
                && row.declined_at.is_none()
                && row.ended_at.is_some()
                && row.ended_by.is_none()
                && duration_seconds.is_none()
                && !matches!(terminal_reason, Some(TerminalReason::Accepted))
        }
        CallStatus::Ended => {
            row.accepted_at.is_some()
                && row.declined_at.is_none()
                && row.ended_at.is_some()
                && row.ended_by.is_some()
                && terminal_reason.is_none()
        }
    };
    if !valid || matches!(dispatch, DispatchKind::Direct { .. }) && questionnaire.is_some() {
        return Err(corrupt("impossible stored call aggregate"));
    }
    if row
        .accepted_at
        .zip(row.ended_at)
        .is_some_and(|(accepted, ended)| ended < accepted)
    {
        return Err(corrupt("call ended before it was accepted"));
    }

    Ok(Call {
        id: CallId::from_uuid(row.id),
        caller_id: UserId::from_uuid(row.caller_id),
        dispatch,
        call_type: decode_call_type(&row.call_type)?,
        channel_id: row.channel_id,
        status,
        questionnaire,
        accepted_at: row.accepted_at,
        declined_at: row.declined_at,
        decline_reason: row.decline_reason,
        other_reason: row.other_reason,
        ended_at: row.ended_at,
        ended_by: row.ended_by.map(UserId::from_uuid),
        duration_seconds,
        terminal_reason,
        created_at: row.created_at,
    })
}

/// Raw columns required to hydrate one routed vendor attempt.
#[derive(Debug, Clone)]
pub struct VendorQueueAttemptRow {
    pub(super) id: Uuid,
    pub(super) store_id: Uuid,
    pub(super) position: i32,
    pub(super) status: String,
    pub(super) rating_score: Option<Decimal>,
    pub(super) distance_km: Option<Decimal>,
    pub(super) response_rate: Option<Decimal>,
    pub(super) ring_started_at: Option<DateTime<Utc>>,
    pub(super) ring_ended_at: Option<DateTime<Utc>>,
    pub(super) timeout_expires_at: Option<DateTime<Utc>>,
    pub(super) snapshot_name: Option<String>,
    pub(super) snapshot_image_url: Option<String>,
    pub(super) accepted_by_user_id: Option<Uuid>,
    pub(super) reason: Option<String>,
}

/// Hydrate a routed vendor attempt and enforce its status-specific shape.
pub fn hydrate_vendor_attempt(
    row: VendorQueueAttemptRow,
) -> Result<VendorQueueAttempt, DomainError> {
    let status = decode_vendor_status(&row.status)?;
    let valid = match status {
        VendorQueueStatus::Pending => {
            row.ring_started_at.is_none()
                && row.ring_ended_at.is_none()
                && row.timeout_expires_at.is_none()
                && row.accepted_by_user_id.is_none()
                && row.reason.is_none()
        }
        VendorQueueStatus::Ringing | VendorQueueStatus::Reviewing => {
            row.ring_started_at.is_some()
                && row.ring_ended_at.is_none()
                && row.timeout_expires_at.is_some()
                && row.accepted_by_user_id.is_none()
                && row.reason.is_none()
        }
        VendorQueueStatus::Accepted => {
            row.ring_started_at.is_some()
                && row.ring_ended_at.is_some()
                && row.timeout_expires_at.is_none()
                && row.accepted_by_user_id.is_some()
                && row.reason.is_none()
        }
        VendorQueueStatus::Rejected => {
            row.ring_started_at.is_some()
                && row.ring_ended_at.is_some()
                && row.timeout_expires_at.is_none()
                && row.accepted_by_user_id.is_none()
        }
        VendorQueueStatus::Timeout => {
            row.ring_started_at.is_some()
                && row.ring_ended_at.is_some()
                && row.timeout_expires_at.is_none()
                && row.accepted_by_user_id.is_none()
                && row.reason.is_none()
        }
        VendorQueueStatus::Skipped => {
            row.ring_started_at.is_none()
                && row.ring_ended_at.is_some()
                && row.timeout_expires_at.is_none()
                && row.accepted_by_user_id.is_none()
        }
    };
    if !valid
        || row
            .ring_started_at
            .zip(row.ring_ended_at)
            .is_some_and(|(started, ended)| ended < started)
        || row
            .ring_started_at
            .zip(row.timeout_expires_at)
            .is_some_and(|(started, expires)| expires <= started)
    {
        return Err(corrupt("impossible stored vendor attempt"));
    }
    Ok(VendorQueueAttempt {
        id: VendorQueueAttemptId::from_uuid(row.id),
        store_id: StoreId::from_uuid(row.store_id),
        position: non_negative_u32(row.position, "vendor position")?,
        status,
        rating_score: row.rating_score,
        distance_km: row.distance_km,
        response_rate: row.response_rate,
        ring_started_at: row.ring_started_at,
        ring_ended_at: row.ring_ended_at,
        timeout_expires_at: row.timeout_expires_at,
        snapshot_name: row.snapshot_name,
        snapshot_image_url: row.snapshot_image_url,
        accepted_by_user_id: row.accepted_by_user_id.map(UserId::from_uuid),
        reason: row.reason,
    })
}

/// Raw columns required to hydrate a routing session and its owned attempts.
#[derive(Debug, Clone)]
pub struct RoutingSessionRow {
    pub(super) id: Uuid,
    pub(super) customer_id: Uuid,
    pub(super) channel_id: Option<String>,
    pub(super) batch_id: Uuid,
    pub(super) target_kind: String,
    pub(super) category_id: Option<i32>,
    pub(super) keyword_id: Option<Uuid>,
    pub(super) status: String,
    pub(super) current_vendor_position: i32,
    pub(super) questionnaire: QuestionnaireColumns,
    pub(super) revision: i32,
    pub(super) questionnaire_revision: i32,
    pub(super) accepted_attempt_id: Option<Uuid>,
    pub(super) terminal_reason: Option<String>,
    pub(super) call_type: String,
    pub(super) expires_at: DateTime<Utc>,
    pub(super) created_at: DateTime<Utc>,
    pub(super) updated_at: DateTime<Utc>,
    pub(super) finished_at: Option<DateTime<Utc>>,
}

/// Hydrate a routing session with its ordered, owned attempt rows.
pub fn hydrate_routing_session(
    row: RoutingSessionRow,
    attempt_rows: Vec<VendorQueueAttemptRow>,
) -> Result<RoutingSession, DomainError> {
    let attempts = attempt_rows
        .into_iter()
        .map(hydrate_vendor_attempt)
        .collect::<Result<Vec<_>, _>>()?;
    if attempts
        .iter()
        .enumerate()
        .any(|(expected, attempt)| attempt.position as usize != expected)
    {
        return Err(corrupt("routing attempts are not contiguous"));
    }
    let target = match (row.target_kind.as_str(), row.category_id, row.keyword_id) {
        ("category", Some(id), None) => BulkTarget::Category(id),
        ("keyword", None, Some(id)) => BulkTarget::Keyword(KeywordId::from_uuid(id)),
        _ => return Err(corrupt("inconsistent routing target columns")),
    };
    let status = decode_routing_status(&row.status)?;
    let questionnaire = decode_questionnaire(row.questionnaire)?;
    let terminal_reason = row
        .terminal_reason
        .as_deref()
        .map(decode_terminal_reason)
        .transpose()?;
    let is_terminal = matches!(
        status,
        RoutingSessionStatus::Connected
            | RoutingSessionStatus::Cancelled
            | RoutingSessionStatus::Finished
            | RoutingSessionStatus::Exhausted
    );
    let shape_valid = if status == RoutingSessionStatus::Previewed {
        row.channel_id.is_none() && questionnaire.is_none() && !is_terminal
    } else if is_terminal {
        terminal_reason.is_some() && row.finished_at.is_some()
    } else {
        row.channel_id.is_some()
            && questionnaire.is_some()
            && terminal_reason.is_none()
            && row.finished_at.is_none()
    };
    let accepted_attempt_id = row.accepted_attempt_id.map(VendorQueueAttemptId::from_uuid);
    let accepted_count = attempts
        .iter()
        .filter(|attempt| attempt.status == VendorQueueStatus::Accepted)
        .count();
    let accepted_shape = if status == RoutingSessionStatus::Connected {
        accepted_attempt_id.is_some()
            && accepted_count == 1
            && attempts.iter().any(|attempt| {
                Some(attempt.id) == accepted_attempt_id
                    && attempt.status == VendorQueueStatus::Accepted
            })
            && terminal_reason == Some(TerminalReason::Accepted)
    } else {
        accepted_attempt_id.is_none()
            && accepted_count == 0
            && terminal_reason != Some(TerminalReason::Accepted)
    };
    if !shape_valid
        || !accepted_shape
        || row.expires_at < row.created_at
        || row.updated_at < row.created_at
    {
        return Err(corrupt("impossible stored routing aggregate"));
    }
    let revision = non_negative_u32(row.revision, "routing revision")?;
    let questionnaire_revision =
        non_negative_u32(row.questionnaire_revision, "questionnaire revision")?;
    if revision == 0 || questionnaire_revision == 0 {
        return Err(corrupt("routing revisions must be positive"));
    }
    Ok(RoutingSession {
        id: RoutingSessionId::from_uuid(row.id),
        customer_id: UserId::from_uuid(row.customer_id),
        channel_id: row.channel_id,
        batch_id: row.batch_id,
        target,
        status,
        current_vendor_position: non_negative_u32(
            row.current_vendor_position,
            "current vendor position",
        )?,
        questionnaire,
        attempts,
        revision,
        questionnaire_revision,
        accepted_attempt_id,
        terminal_reason,
        call_type: decode_call_type(&row.call_type)?,
        expires_at: row.expires_at,
        created_at: row.created_at,
        updated_at: row.updated_at,
        finished_at: row.finished_at,
    })
}

/// Raw columns required to hydrate a store call-waiting entry.
#[derive(Debug, Clone)]
pub struct CallQueueRow {
    pub(super) id: Uuid,
    pub(super) store_id: Uuid,
    pub(super) caller_id: Uuid,
    pub(super) callee_id: Option<Uuid>,
    pub(super) questionnaire: QuestionnaireColumns,
    pub(super) position: i32,
    pub(super) channel_id: Option<String>,
    pub(super) status: String,
    pub(super) created_at: DateTime<Utc>,
    pub(super) expires_at: DateTime<Utc>,
    pub(super) connected_at: Option<DateTime<Utc>>,
    pub(super) updated_at: DateTime<Utc>,
}

/// Hydrate a call-waiting row and enforce connection-state consistency.
pub fn hydrate_queue_entry(row: CallQueueRow) -> Result<CallQueueEntry, DomainError> {
    let status = decode_queue_status(&row.status)?;
    let questionnaire = decode_questionnaire(row.questionnaire)?
        .ok_or_else(|| corrupt("queue entry is missing request details"))?;
    let connection_shape_valid = match status {
        CallQueueStatus::Queued | CallQueueStatus::Cancelled | CallQueueStatus::Expired => {
            row.callee_id.is_none() && row.channel_id.is_none() && row.connected_at.is_none()
        }
        CallQueueStatus::Connecting => {
            row.callee_id.is_some() && row.channel_id.is_some() && row.connected_at.is_none()
        }
        CallQueueStatus::Connected => {
            row.callee_id.is_some() && row.channel_id.is_some() && row.connected_at.is_some()
        }
    };
    if !connection_shape_valid
        || row.expires_at <= row.created_at
        || row.updated_at < row.created_at
    {
        return Err(corrupt("impossible stored call queue aggregate"));
    }
    Ok(CallQueueEntry {
        id: row.id,
        store_id: StoreId::from_uuid(row.store_id),
        caller_id: UserId::from_uuid(row.caller_id),
        callee_id: row.callee_id.map(UserId::from_uuid),
        request: CallQueueRequest {
            intent_type: questionnaire.intent_type,
            request_description: questionnaire.request_description,
            urgency_level: questionnaire.urgency_level,
            is_one_time: questionnaire.is_one_time,
            location_type: questionnaire.location_type,
            frequency_type: questionnaire.frequency_type,
        },
        position: positive_position(row.position, "queue position")?,
        channel_id: row.channel_id,
        status,
        created_at: row.created_at,
        expires_at: row.expires_at,
        connected_at: row.connected_at,
        updated_at: row.updated_at,
    })
}

/// Hydrate store call-waiting settings, rejecting a negative stored size or
/// timeout rather than silently truncating it to zero.
pub fn hydrate_store_call_settings(
    call_waiting_enabled: bool,
    queue_enabled: bool,
    max_queue_size: i32,
    queue_timeout_seconds: i32,
) -> Result<StoreCallSettings, DomainError> {
    Ok(StoreCallSettings {
        call_waiting_enabled,
        queue_enabled,
        max_queue_size: non_negative_u32(max_queue_size, "max queue size")?,
        queue_timeout_seconds: non_negative_u32(queue_timeout_seconds, "queue timeout seconds")?,
    })
}

#[cfg(test)]
impl CallRow {
    fn ringing_direct() -> Self {
        Self {
            id: CallId::generate().as_uuid(),
            caller_id: UserId::generate().as_uuid(),
            dispatch: DispatchColumns::direct(UserId::generate()),
            call_type: "audio".to_string(),
            channel_id: "channel-1".to_string(),
            status: "ringing".to_string(),
            questionnaire: QuestionnaireColumns::default(),
            accepted_at: None,
            declined_at: None,
            decline_reason: None,
            other_reason: None,
            ended_at: None,
            ended_by: None,
            duration_seconds: None,
            terminal_reason: None,
            created_at: test_now(),
        }
    }
}

#[cfg(test)]
impl VendorQueueAttemptRow {
    fn pending() -> Self {
        Self {
            id: VendorQueueAttemptId::generate().as_uuid(),
            store_id: StoreId::generate().as_uuid(),
            position: 0,
            status: "PENDING".to_string(),
            rating_score: None,
            distance_km: None,
            response_rate: None,
            ring_started_at: None,
            ring_ended_at: None,
            timeout_expires_at: None,
            snapshot_name: None,
            snapshot_image_url: None,
            accepted_by_user_id: None,
            reason: None,
        }
    }
}

#[cfg(test)]
impl RoutingSessionRow {
    fn previewed() -> Self {
        Self {
            id: RoutingSessionId::generate().as_uuid(),
            customer_id: UserId::generate().as_uuid(),
            channel_id: None,
            batch_id: Uuid::new_v4(),
            target_kind: "category".to_string(),
            category_id: Some(7),
            keyword_id: None,
            status: "PREVIEWED".to_string(),
            current_vendor_position: 0,
            questionnaire: QuestionnaireColumns::default(),
            revision: 1,
            questionnaire_revision: 1,
            accepted_attempt_id: None,
            terminal_reason: None,
            call_type: "audio".to_string(),
            expires_at: test_now() + chrono::Duration::minutes(5),
            created_at: test_now(),
            updated_at: test_now(),
            finished_at: None,
        }
    }
}

#[cfg(test)]
impl CallQueueRow {
    fn queued() -> Self {
        Self {
            id: Uuid::new_v4(),
            store_id: StoreId::generate().as_uuid(),
            caller_id: UserId::generate().as_uuid(),
            callee_id: None,
            questionnaire: QuestionnaireColumns {
                intent_type: Some("ready_to_buy".to_string()),
                request_description: Some("need a delivery".to_string()),
                urgency_level: Some("very_urgent".to_string()),
                is_one_time: Some(true),
                location_type: None,
                frequency_type: Some("once".to_string()),
                images: Some(Vec::new()),
            },
            position: 1,
            channel_id: None,
            status: "queued".to_string(),
            created_at: test_now(),
            expires_at: test_now() + chrono::Duration::minutes(2),
            connected_at: None,
            updated_at: test_now(),
        }
    }
}

#[cfg(test)]
fn test_now() -> DateTime<Utc> {
    DateTime::from_timestamp(1_700_000_000, 0).expect("fixed timestamp is valid")
}

#[cfg(test)]
mod tests {
    use chrono::{DateTime, Duration, Utc};
    use kudicall_common::{
        CallId, KeywordId, RoutingSessionId, StoreId, UserId, VendorQueueAttemptId,
    };
    use kudicall_domain::calls::port::StoreCallSettings;
    use kudicall_domain::calls::{
        BulkDispatchCandidate, BulkDispatchOutcome, BulkDispatchState, BulkTarget, CallIntentType,
        CallQueueStatus, CallStatus, CallType, DispatchKind, FrequencyType, LocationType,
        RoutingSessionStatus, TerminalReason, UrgencyLevel, VendorQueueStatus,
    };
    use kudicall_domain::error::DomainError;
    use rust_decimal::Decimal;
    use serde_json::json;
    use std::str::FromStr;
    use uuid::Uuid;

    use super::*;

    fn now() -> DateTime<Utc> {
        DateTime::from_timestamp(1_700_000_000, 0).expect("fixed timestamp is valid")
    }

    fn storage<T>(result: Result<T, DomainError>) {
        assert!(matches!(result, Err(DomainError::Storage(_))));
    }

    fn questionnaire_columns() -> QuestionnaireColumns {
        QuestionnaireColumns {
            intent_type: Some("ready_to_buy".to_string()),
            request_description: Some("need a delivery".to_string()),
            urgency_level: Some("very_urgent".to_string()),
            is_one_time: Some(true),
            location_type: Some("home".to_string()),
            frequency_type: Some("once".to_string()),
            images: Some(vec!["https://example.test/request.jpg".to_string()]),
        }
    }

    fn candidate() -> BulkDispatchCandidate {
        BulkDispatchCandidate {
            store_id: StoreId::generate(),
            user_ids: vec![UserId::generate()],
            relevance_score: Decimal::from_str("0.1234567890123456789012345678")
                .expect("fixture decimal is valid"),
            outcome: Some(BulkDispatchOutcome::Declined),
            ring_started_at: Some(now()),
            ring_ended_at: Some(now() + Duration::seconds(5)),
        }
    }

    #[test]
    fn every_persisted_label_round_trips_and_unknown_labels_are_storage_errors() {
        for value in [
            CallStatus::Ringing,
            CallStatus::Accepted,
            CallStatus::Declined,
            CallStatus::Missed,
            CallStatus::Ended,
        ] {
            assert_eq!(
                decode_call_status(encode_call_status(value)).expect("known status"),
                value
            );
        }
        for value in [CallType::Audio, CallType::Video] {
            assert_eq!(
                decode_call_type(encode_call_type(value)).expect("known type"),
                value
            );
        }
        for value in [
            RoutingSessionStatus::Previewed,
            RoutingSessionStatus::Ringing,
            RoutingSessionStatus::Reviewing,
            RoutingSessionStatus::Connected,
            RoutingSessionStatus::Cancelled,
            RoutingSessionStatus::Finished,
            RoutingSessionStatus::Exhausted,
        ] {
            assert_eq!(
                decode_routing_status(encode_routing_status(value)).expect("known status"),
                value
            );
        }
        for value in [
            VendorQueueStatus::Pending,
            VendorQueueStatus::Ringing,
            VendorQueueStatus::Reviewing,
            VendorQueueStatus::Rejected,
            VendorQueueStatus::Accepted,
            VendorQueueStatus::Timeout,
            VendorQueueStatus::Skipped,
        ] {
            assert_eq!(
                decode_vendor_status(encode_vendor_status(value)).expect("known status"),
                value
            );
        }
        for value in [
            CallQueueStatus::Queued,
            CallQueueStatus::Connecting,
            CallQueueStatus::Connected,
            CallQueueStatus::Cancelled,
            CallQueueStatus::Expired,
        ] {
            assert_eq!(
                decode_queue_status(encode_queue_status(value)).expect("known status"),
                value
            );
        }
        for value in [
            TerminalReason::AllDeclined,
            TerminalReason::AllTimedOut,
            TerminalReason::NoVendorsAvailable,
            TerminalReason::Mixed,
            TerminalReason::Cancelled,
            TerminalReason::Accepted,
        ] {
            assert_eq!(
                decode_terminal_reason(encode_terminal_reason(value)).expect("known reason"),
                value
            );
        }
        for value in [
            CallIntentType::BrowsingInquiry,
            CallIntentType::ReadyToBuy,
            CallIntentType::Enquiry,
        ] {
            assert_eq!(
                decode_intent(encode_intent(value)).expect("known intent"),
                value
            );
        }
        for value in [
            UrgencyLevel::VeryUrgent,
            UrgencyLevel::SomewhatUrgent,
            UrgencyLevel::NotUrgent,
        ] {
            assert_eq!(
                decode_urgency(encode_urgency(value)).expect("known urgency"),
                value
            );
        }
        for value in [
            LocationType::Home,
            LocationType::Office,
            LocationType::Other,
        ] {
            assert_eq!(
                decode_location(encode_location(value)).expect("known location"),
                value
            );
        }
        for value in [
            FrequencyType::Once,
            FrequencyType::Occasionally,
            FrequencyType::VeryOften,
        ] {
            assert_eq!(
                decode_frequency(encode_frequency(value)).expect("known frequency"),
                value
            );
        }
        for value in [
            BulkDispatchOutcome::Accepted,
            BulkDispatchOutcome::Declined,
            BulkDispatchOutcome::TimedOut,
            BulkDispatchOutcome::Cancelled,
        ] {
            assert_eq!(
                decode_bulk_outcome(encode_bulk_outcome(value)).expect("known bulk outcome"),
                value
            );
        }

        storage(decode_call_status("unknown"));
        storage(decode_call_type("unknown"));
        storage(decode_routing_status("unknown"));
        storage(decode_vendor_status("unknown"));
        storage(decode_queue_status("unknown"));
        storage(decode_terminal_reason("unknown"));
        storage(decode_intent("unknown"));
        storage(decode_urgency("unknown"));
        storage(decode_location("unknown"));
        storage(decode_frequency("unknown"));
        storage(decode_bulk_outcome("unknown"));
    }

    #[test]
    fn bulk_target_columns_round_trip_both_target_kinds() {
        for target in [
            BulkTarget::Category(41),
            BulkTarget::Keyword(KeywordId::generate()),
        ] {
            let columns = encode_bulk_target(target);
            assert_eq!(decode_bulk_target(columns).expect("valid target"), target);
        }
        storage(decode_bulk_target(BulkTargetColumns {
            kind: "keyword".to_string(),
            category_id: Some(41),
            keyword_id: Some(KeywordId::generate().as_uuid()),
        }));
    }

    #[test]
    fn store_settings_hydration_checks_unsigned_database_values() {
        assert_eq!(
            hydrate_store_call_settings(true, true, 4, 120).expect("valid settings"),
            StoreCallSettings {
                call_waiting_enabled: true,
                queue_enabled: true,
                max_queue_size: 4,
                queue_timeout_seconds: 120,
            }
        );
        storage(hydrate_store_call_settings(false, false, -1, 120));
        storage(hydrate_store_call_settings(false, false, 4, -1));
    }

    #[test]
    fn checked_database_integers_reject_negative_zero_and_overflow() {
        storage(non_negative_u32(-1, "revision"));
        assert_eq!(non_negative_u32(0, "revision").expect("zero is allowed"), 0);
        storage(positive_position(0, "queue position"));
        storage(duration_seconds(Some(-1)));
        assert_eq!(
            duration_seconds(Some(12)).expect("positive duration"),
            Some(12)
        );
        storage(u32_to_i32(u32::MAX, "position"));
    }

    #[test]
    fn questionnaire_columns_are_all_absent_or_a_complete_shape() {
        assert_eq!(
            decode_questionnaire(QuestionnaireColumns::default()).expect("absent questionnaire"),
            None
        );

        let decoded = decode_questionnaire(questionnaire_columns())
            .expect("complete questionnaire")
            .expect("questionnaire exists");
        assert_eq!(decoded.intent_type, CallIntentType::ReadyToBuy);
        assert_eq!(decoded.location_type, Some(LocationType::Home));
        let encoded = QuestionnaireColumns::from_questionnaire(Some(&decoded));
        assert_eq!(
            decode_questionnaire(encoded).expect("encoded questionnaire"),
            Some(decoded)
        );

        let mut partial = questionnaire_columns();
        partial.frequency_type = None;
        storage(decode_questionnaire(partial));

        let mut unknown = questionnaire_columns();
        unknown.intent_type = Some("surprise".to_string());
        storage(decode_questionnaire(unknown));
    }

    #[test]
    fn bulk_json_round_trip_preserves_decimal_as_a_string_without_float_conversion() {
        let state = BulkDispatchState {
            queue: vec![candidate()],
            current_attempt_index: 1,
        };
        let encoded = encode_bulk_queue(&state).expect("bulk state serializes");
        assert_eq!(
            encoded[0]["relevance_score"],
            json!("0.1234567890123456789012345678")
        );

        let decoded = decode_bulk_state(encoded, 1).expect("bulk state hydrates");
        assert_eq!(decoded, state);
    }

    #[test]
    fn malformed_or_impossible_bulk_json_is_rejected() {
        storage(decode_bulk_state(json!({"not": "an array"}), 0));
        storage(decode_bulk_state(json!([{"store_id": "bad"}]), 0));

        let state = BulkDispatchState {
            queue: vec![candidate()],
            current_attempt_index: 0,
        };
        let encoded = encode_bulk_queue(&state).expect("bulk state serializes");
        storage(decode_bulk_state(encoded.clone(), -1));
        storage(decode_bulk_state(encoded, 2));

        let mut impossible = candidate();
        impossible.user_ids.clear();
        let invalid = BulkDispatchState {
            queue: vec![impossible],
            current_attempt_index: 0,
        };
        let encoded = encode_bulk_queue(&invalid).expect("wire shape serializes");
        storage(decode_bulk_state(encoded, 0));
    }

    #[test]
    fn dispatch_columns_reject_inconsistent_nullable_shapes() {
        let callee = UserId::generate();
        assert_eq!(
            decode_dispatch(DispatchColumns::direct(callee)).expect("direct dispatch"),
            DispatchKind::Direct {
                callee_user_id: callee
            }
        );

        let store = StoreId::generate();
        assert_eq!(
            decode_dispatch(DispatchColumns::store_fanout(store, callee)).expect("fanout dispatch"),
            DispatchKind::StoreFanout {
                store_id: store,
                callee_user_id: callee
            }
        );

        let keyword = KeywordId::generate();
        let state = BulkDispatchState {
            queue: vec![candidate()],
            current_attempt_index: 0,
        };
        let bulk = encode_dispatch(&DispatchKind::Bulk {
            target: BulkTarget::Keyword(keyword),
            state: state.clone(),
        })
        .expect("bulk dispatch serializes");
        assert_eq!(
            decode_dispatch(bulk).expect("bulk dispatch"),
            DispatchKind::Bulk {
                target: BulkTarget::Keyword(keyword),
                state
            }
        );

        storage(decode_dispatch(DispatchColumns {
            kind: "direct".to_string(),
            callee_user_id: None,
            ..DispatchColumns::empty()
        }));
        storage(decode_dispatch(DispatchColumns {
            kind: "routed".to_string(),
            callee_user_id: Some(callee.as_uuid()),
            ..DispatchColumns::empty()
        }));
        storage(decode_dispatch(DispatchColumns {
            kind: "bulk".to_string(),
            category_id: Some(7),
            keyword_id: Some(keyword.as_uuid()),
            dispatch_queue: Some(json!([])),
            current_attempt_index: Some(0),
            ..DispatchColumns::empty()
        }));
        storage(decode_dispatch(DispatchColumns {
            kind: "mystery".to_string(),
            ..DispatchColumns::empty()
        }));
    }

    #[test]
    fn call_hydration_rejects_impossible_status_and_duration_shapes() {
        let mut row = CallRow::ringing_direct();
        row.duration_seconds = Some(-1);
        storage(hydrate_call(row));

        let mut row = CallRow::ringing_direct();
        row.status = "ended".to_string();
        storage(hydrate_call(row));

        let mut row = CallRow::ringing_direct();
        row.status = "missed".to_string();
        row.ended_at = Some(now());
        row.terminal_reason = Some("accepted".to_string());
        storage(hydrate_call(row));
    }

    #[test]
    fn attempt_hydration_checks_positions_and_status_specific_columns() {
        let mut row = VendorQueueAttemptRow::pending();
        row.position = -1;
        storage(hydrate_vendor_attempt(row));

        let mut row = VendorQueueAttemptRow::pending();
        row.status = "ACCEPTED".to_string();
        row.accepted_by_user_id = Some(UserId::generate().as_uuid());
        storage(hydrate_vendor_attempt(row));
    }

    #[test]
    fn routing_hydration_rejects_negative_revisions_and_non_contiguous_attempts() {
        let mut row = RoutingSessionRow::previewed();
        row.revision = -1;
        storage(hydrate_routing_session(row, Vec::new()));

        let row = RoutingSessionRow::previewed();
        let mut attempt = VendorQueueAttemptRow::pending();
        attempt.position = 1;
        storage(hydrate_routing_session(row, vec![attempt]));
    }

    #[test]
    fn queue_hydration_rejects_zero_position_and_inconsistent_connection_columns() {
        let mut row = CallQueueRow::queued();
        row.position = 0;
        storage(hydrate_queue_entry(row));

        let mut row = CallQueueRow::queued();
        row.status = "connecting".to_string();
        row.callee_id = Some(UserId::generate().as_uuid());
        storage(hydrate_queue_entry(row));
    }

    #[test]
    fn fixture_identifiers_are_typed_and_non_interchangeable() {
        let row = CallRow::ringing_direct();
        let call = hydrate_call(row).expect("valid call fixture");
        let _: CallId = call.id;
        let _: RoutingSessionId = RoutingSessionId::generate();
        let _: VendorQueueAttemptId = VendorQueueAttemptId::generate();
        let _: Uuid = call.id.as_uuid();
    }
}
