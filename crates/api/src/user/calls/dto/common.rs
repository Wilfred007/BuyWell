//! Shared call, routing, and queue wire contracts.
//!
//! Requests convert inward to application commands while authenticated actor
//! identities are supplied separately by handlers. Domain entities convert
//! outward into deliberate response shapes and are never serialized directly.

use std::str::FromStr;

use actix_web::body::BoxBody;
use actix_web::{HttpRequest, HttpResponse, Responder};
use kudicall_app::calls::accept_call::{AcceptCallCommand, AcceptCallReceipt};
use kudicall_app::calls::cancel_queued_call::CancelQueuedCallCommand;
use kudicall_app::calls::decline_call::DeclineCallCommand;
use kudicall_app::calls::end_call::{EndCallCommand, EndCallReceipt};
use kudicall_app::calls::get_call_history::GetCallHistoryQuery;
use kudicall_app::calls::get_call_session::{CallSessionView, GetCallSessionQuery};
use kudicall_app::calls::get_queue_position::GetQueuePositionQuery;
use kudicall_app::calls::initiate_call::{
    InitiateCallCommand, InitiateCallOutcome, InitiateCallTarget,
};
use kudicall_app::calls::initiate_call_workflow::InitiateCallWorkflowOutcome;
use kudicall_app::calls::join_call::JoinCallCommand;
use kudicall_app::calls::leave_call::LeaveCallCommand;
use kudicall_app::calls::list_call_participants::ListCallParticipantsQuery;
use kudicall_app::calls::mark_reviewing::MarkReviewingCommand;
use kudicall_app::calls::update_questionnaire::UpdateQuestionnaireCommand;
use kudicall_app::routing::accept_dispatch_attempt::AcceptDispatchAttemptCommand;
use kudicall_app::routing::decline_dispatch_attempt::DeclineDispatchAttemptCommand;
use kudicall_app::routing::get_batch_state::{BatchState, GetBatchStateQuery};
use kudicall_app::routing::mark_dispatch_attempt_reviewing::MarkDispatchAttemptReviewingCommand;
use kudicall_app::routing::preview_batch_candidates::{
    PreviewBatchCandidatesCommand, PreviewBatchCandidatesOutcome,
};
use kudicall_app::routing::start_batch_dispatch::StartBatchDispatchCommand;
use kudicall_common::{UserId, VendorQueueAttemptId};
use kudicall_domain::calls::port::{BulkRankingContext, QueuePosition};
use kudicall_domain::calls::{
    BulkTarget, Call, CallIntentType, CallParticipant, CallParticipantStatus, CallQueueEntry,
    CallQueueRequest, CallQueueStatus, CallStatus, CallType, DispatchKind, FrequencyType,
    LocationType, Questionnaire, RoutingSession, RoutingSessionStatus, TerminalReason,
    UrgencyLevel, VendorQueueAttempt, VendorQueueStatus,
};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;
use validator::{Validate, ValidateUrl, ValidationError};

use crate::error::{ApiError, FieldError};

fn invalid_field(field: &str, message: &str) -> ApiError {
    ApiError::validation(vec![FieldError {
        field: field.to_string(),
        message: message.to_string(),
    }])
}

fn parse_id<T>(raw: &str, field: &str) -> Result<T, ApiError>
where
    T: FromStr,
{
    raw.trim()
        .parse()
        .map_err(|_| invalid_field(field, "must be a valid UUID"))
}

fn parse_coordinate(
    raw: Option<String>,
    field: &str,
    minimum: Decimal,
    maximum: Decimal,
) -> Result<Option<Decimal>, ApiError> {
    raw.map(|value| {
        let parsed = Decimal::from_str(value.trim())
            .map_err(|_| invalid_field(field, "must be a decimal string"))?;
        if parsed < minimum || parsed > maximum {
            return Err(invalid_field(
                field,
                "is outside the supported coordinate range",
            ));
        }
        Ok(parsed)
    })
    .transpose()
}

/// Audio/video selection accepted and returned by the calls API.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CallTypeDto {
    /// Audio-only call.
    Audio,
    /// Audio and video call.
    Video,
}

impl From<CallTypeDto> for CallType {
    fn from(value: CallTypeDto) -> Self {
        match value {
            CallTypeDto::Audio => Self::Audio,
            CallTypeDto::Video => Self::Video,
        }
    }
}

impl From<CallType> for CallTypeDto {
    fn from(value: CallType) -> Self {
        match value {
            CallType::Audio => Self::Audio,
            CallType::Video => Self::Video,
        }
    }
}

/// A call lifecycle state rendered in stable lowercase form.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CallStatusDto {
    /// Awaiting an answer.
    Ringing,
    /// Answered by a recipient.
    Accepted,
    /// Declined before answer.
    Declined,
    /// Ended without an accepted connection.
    Missed,
    /// Ended after an accepted connection.
    Ended,
}

impl From<CallStatus> for CallStatusDto {
    fn from(value: CallStatus) -> Self {
        match value {
            CallStatus::Ringing => Self::Ringing,
            CallStatus::Accepted => Self::Accepted,
            CallStatus::Declined => Self::Declined,
            CallStatus::Missed => Self::Missed,
            CallStatus::Ended => Self::Ended,
        }
    }
}

/// Why a call or routed dispatch reached a terminal state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum TerminalReasonDto {
    /// Every candidate declined.
    AllDeclined,
    /// Every candidate timed out.
    AllTimedOut,
    /// No candidate was available.
    NoVendorsAvailable,
    /// Candidates produced a mixture of declines and timeouts.
    Mixed,
    /// The customer cancelled.
    Cancelled,
    /// A candidate accepted.
    Accepted,
}

impl From<TerminalReason> for TerminalReasonDto {
    fn from(value: TerminalReason) -> Self {
        match value {
            TerminalReason::AllDeclined => Self::AllDeclined,
            TerminalReason::AllTimedOut => Self::AllTimedOut,
            TerminalReason::NoVendorsAvailable => Self::NoVendorsAvailable,
            TerminalReason::Mixed => Self::Mixed,
            TerminalReason::Cancelled => Self::Cancelled,
            TerminalReason::Accepted => Self::Accepted,
        }
    }
}

/// Why the caller wants to reach a store or routed candidate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CallIntentTypeDto {
    /// The caller is browsing.
    BrowsingInquiry,
    /// The caller is ready to buy.
    ReadyToBuy,
    /// The caller has a general enquiry.
    Enquiry,
}

/// How urgently the caller needs a response.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum UrgencyLevelDto {
    /// Needed immediately.
    VeryUrgent,
    /// Needed soon.
    SomewhatUrgent,
    /// No particular urgency.
    NotUrgent,
}

/// Where the caller needs the product or service.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum LocationTypeDto {
    /// At home.
    Home,
    /// At an office.
    Office,
    /// Somewhere else.
    Other,
}

/// How frequently the caller needs the product or service.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum FrequencyTypeDto {
    /// A one-off need.
    Once,
    /// An occasional need.
    Occasionally,
    /// A frequent need.
    VeryOften,
}

macro_rules! bidirectional_enum {
    ($wire:ty, $domain:ty, { $($wire_variant:ident => $domain_variant:ident),+ $(,)? }) => {
        impl From<$wire> for $domain {
            fn from(value: $wire) -> Self {
                match value { $(<$wire>::$wire_variant => Self::$domain_variant,)+ }
            }
        }
        impl From<$domain> for $wire {
            fn from(value: $domain) -> Self {
                match value { $(<$domain>::$domain_variant => Self::$wire_variant,)+ }
            }
        }
    };
}

bidirectional_enum!(CallIntentTypeDto, CallIntentType, {
    BrowsingInquiry => BrowsingInquiry,
    ReadyToBuy => ReadyToBuy,
    Enquiry => Enquiry,
});
bidirectional_enum!(UrgencyLevelDto, UrgencyLevel, {
    VeryUrgent => VeryUrgent,
    SomewhatUrgent => SomewhatUrgent,
    NotUrgent => NotUrgent,
});
bidirectional_enum!(LocationTypeDto, LocationType, {
    Home => Home,
    Office => Office,
    Other => Other,
});
bidirectional_enum!(FrequencyTypeDto, FrequencyType, {
    Once => Once,
    Occasionally => Occasionally,
    VeryOften => VeryOften,
});

/// A confirmed pre-call questionnaire supplied by a client.
#[derive(Debug, Clone, Deserialize, Validate, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct QuestionnaireRequest {
    /// The caller's intent.
    #[schema(example = "ready_to_buy")]
    pub intent_type: CallIntentTypeDto,
    /// What the caller needs, between 100 and 2,000 characters.
    #[schema(
        example = "I need a verified electrician to repair repeated power trips in my home today."
    )]
    #[validate(
        length(min = 100, max = 2000),
        custom(function = "questionnaire_description")
    )]
    pub request_description: String,
    /// How urgently the caller needs a response.
    #[schema(example = "very_urgent")]
    pub urgency_level: UrgencyLevelDto,
    /// Whether this is a one-time need.
    #[schema(example = true)]
    pub is_one_time: bool,
    /// Where the product or service is needed, when relevant.
    #[schema(example = "home")]
    pub location_type: Option<LocationTypeDto>,
    /// How frequently the caller needs the product or service.
    #[schema(example = "once")]
    pub frequency_type: FrequencyTypeDto,
    /// HTTPS image URLs attached to the request, at most ten.
    #[schema(example = json!(["https://cdn.kudicall.com/requests/faulty-panel.jpg"]))]
    #[validate(length(max = 10), custom(function = "questionnaire_images"))]
    pub images: Vec<String>,
}

fn questionnaire_description(value: &str) -> Result<(), ValidationError> {
    if (100..=2000).contains(&value.trim().chars().count()) {
        Ok(())
    } else {
        Err(ValidationError::new("trimmed_length"))
    }
}

fn questionnaire_images(values: &[String]) -> Result<(), ValidationError> {
    if values.iter().all(|value| {
        value.len() <= 2048
            && value.starts_with("https://")
            && !value.chars().any(char::is_whitespace)
            && value.validate_url()
    }) {
        Ok(())
    } else {
        Err(ValidationError::new("bounded_https_url"))
    }
}

impl From<QuestionnaireRequest> for Questionnaire {
    fn from(value: QuestionnaireRequest) -> Self {
        Self {
            intent_type: value.intent_type.into(),
            request_description: value.request_description.trim().to_string(),
            urgency_level: value.urgency_level.into(),
            is_one_time: value.is_one_time,
            location_type: value.location_type.map(Into::into),
            frequency_type: value.frequency_type.into(),
            images: value.images,
        }
    }
}

/// A confirmed questionnaire returned to a client.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct QuestionnaireResponse {
    /// The caller's intent.
    #[schema(example = "ready_to_buy")]
    pub intent_type: CallIntentTypeDto,
    /// What the caller needs.
    #[schema(
        example = "I need a verified electrician to repair repeated power trips in my home today."
    )]
    pub request_description: String,
    /// How urgently the caller needs a response.
    #[schema(example = "very_urgent")]
    pub urgency_level: UrgencyLevelDto,
    /// Whether this is a one-time need.
    #[schema(example = true)]
    pub is_one_time: bool,
    /// Where the product or service is needed.
    #[schema(example = "home")]
    pub location_type: Option<LocationTypeDto>,
    /// How frequently the caller needs the product or service.
    #[schema(example = "once")]
    pub frequency_type: FrequencyTypeDto,
    /// Image URLs attached to the request.
    #[schema(example = json!(["https://cdn.kudicall.com/requests/faulty-panel.jpg"]))]
    pub images: Vec<String>,
}

impl From<Questionnaire> for QuestionnaireResponse {
    fn from(value: Questionnaire) -> Self {
        Self {
            intent_type: value.intent_type.into(),
            request_description: value.request_description,
            urgency_level: value.urgency_level.into(),
            is_one_time: value.is_one_time,
            location_type: value.location_type.map(Into::into),
            frequency_type: value.frequency_type.into(),
            images: value.images,
        }
    }
}

/// Supported destination discriminators for a new call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CallTargetKindDto {
    /// Ring one user.
    Direct,
    /// Ring a store team in parallel.
    StoreFanout,
    /// Rank and ring stores for a category.
    BulkCategory,
    /// Rank and ring stores for a keyword.
    BulkKeyword,
}

/// The destination selected for a new call.
#[derive(Debug, Clone, Deserialize, Validate, ToSchema)]
pub struct CallTargetRequest {
    /// Which destination field is active.
    #[schema(example = "direct")]
    pub kind: CallTargetKindDto,
    /// User to ring when `kind` is `direct`.
    #[schema(example = "b3f1c2d4-5e6f-4081-92a3-b4c5d6e7f809")]
    #[validate(length(min = 1, max = 36))]
    pub callee_user_id: Option<String>,
    /// Store whose team should ring when `kind` is `store_fanout`.
    #[schema(example = "7c9e6679-7425-40de-944b-e07fc1f90ae7")]
    #[validate(length(min = 1, max = 36))]
    pub store_id: Option<String>,
    /// Catalog category identifier when `kind` is `bulk_category`.
    #[schema(example = 41)]
    pub category_id: Option<i32>,
    /// Catalog keyword identifier when `kind` is `bulk_keyword`.
    #[schema(example = "10d4a3a2-a67c-4be5-b613-75a62ff38ada")]
    #[validate(length(min = 1, max = 36))]
    pub keyword_id: Option<String>,
}

impl CallTargetRequest {
    fn into_app_target(self) -> Result<InitiateCallTarget, ApiError> {
        match self.kind {
            CallTargetKindDto::Direct => Ok(InitiateCallTarget::Direct {
                callee_user_id: parse_id(
                    self.callee_user_id
                        .as_deref()
                        .ok_or_else(|| invalid_field("target.callee_user_id", "is required"))?,
                    "target.callee_user_id",
                )?,
            }),
            CallTargetKindDto::StoreFanout => Ok(InitiateCallTarget::StoreFanout {
                store_id: parse_id(
                    self.store_id
                        .as_deref()
                        .ok_or_else(|| invalid_field("target.store_id", "is required"))?,
                    "target.store_id",
                )?,
            }),
            CallTargetKindDto::BulkCategory => Ok(InitiateCallTarget::BulkCategory {
                category_id: self
                    .category_id
                    .ok_or_else(|| invalid_field("target.category_id", "is required"))?,
            }),
            CallTargetKindDto::BulkKeyword => Ok(InitiateCallTarget::BulkKeyword {
                keyword_id: parse_id(
                    self.keyword_id
                        .as_deref()
                        .ok_or_else(|| invalid_field("target.keyword_id", "is required"))?,
                    "target.keyword_id",
                )?,
            }),
        }
    }

    fn is_bulk(&self) -> bool {
        matches!(
            self.kind,
            CallTargetKindDto::BulkCategory | CallTargetKindDto::BulkKeyword
        )
    }
}

/// Ranking inputs used only for direct bulk category/keyword initiation.
#[derive(Debug, Clone, Deserialize, Validate, ToSchema)]
pub struct BulkRankingRequest {
    /// Free text scored against candidate catalogs.
    #[schema(example = "licensed electrician for a residential distribution-board repair")]
    #[validate(length(min = 1, max = 2000))]
    pub request_description: String,
    /// Caller latitude as a decimal string.
    #[schema(example = "6.5244", value_type = String)]
    #[validate(length(min = 1, max = 32))]
    pub caller_latitude: Option<String>,
    /// Caller longitude as a decimal string.
    #[schema(example = "3.3792", value_type = String)]
    #[validate(length(min = 1, max = 32))]
    pub caller_longitude: Option<String>,
    /// Whether candidate eligibility requires escrow support.
    #[schema(example = false)]
    pub requires_escrow: bool,
    /// Maximum ranked candidates retained by the direct-bulk flow.
    #[schema(example = 7)]
    #[validate(range(min = 1, max = 100))]
    pub pool_cap: u32,
}

impl BulkRankingRequest {
    fn into_context(self) -> Result<BulkRankingContext, ApiError> {
        Ok(BulkRankingContext {
            request_description: self.request_description.trim().to_string(),
            caller_latitude: parse_coordinate(
                self.caller_latitude,
                "ranking.caller_latitude",
                Decimal::from(-90),
                Decimal::from(90),
            )?,
            caller_longitude: parse_coordinate(
                self.caller_longitude,
                "ranking.caller_longitude",
                Decimal::from(-180),
                Decimal::from(180),
            )?,
            requires_escrow: self.requires_escrow,
            pool_cap: self.pool_cap,
        })
    }
}

/// Start a direct, store-fanout, category, or keyword call.
#[derive(Debug, Clone, Deserialize, Validate, ToSchema)]
pub struct InitiateCallRequest {
    /// Destination and dispatch mechanism.
    #[schema(example = json!({"kind": "direct", "callee_user_id": "b3f1c2d4-5e6f-4081-92a3-b4c5d6e7f809"}))]
    #[validate(nested)]
    pub target: CallTargetRequest,
    /// Audio or video.
    #[schema(example = "audio")]
    pub call_type: CallTypeDto,
    /// Confirmed questionnaire; required by store and bulk workflows.
    /// Omit this field for direct calls, which cannot carry questionnaires.
    #[schema(example = json!({"intent_type":"ready_to_buy","request_description":"I need a verified electrician to repair repeated power trips in my home today, including inspection and replacement of damaged breakers.","urgency_level":"very_urgent","is_one_time":true,"location_type":"home","frequency_type":"once","images":[]}))]
    #[validate(nested)]
    pub questionnaire: Option<QuestionnaireRequest>,
    /// Ranking inputs; required only for bulk category/keyword calls.
    #[schema(example = json!({"request_description":"licensed electrician","caller_latitude":"6.5244","caller_longitude":"3.3792","requires_escrow":false,"pool_cap":7}))]
    #[validate(nested)]
    pub ranking: Option<BulkRankingRequest>,
}

impl InitiateCallRequest {
    /// Build the workflow command for the authenticated caller.
    pub fn into_command(self, caller_id: UserId) -> Result<InitiateCallCommand, ApiError> {
        if self.target.kind == CallTargetKindDto::Direct && self.questionnaire.is_some() {
            return Err(invalid_field(
                "questionnaire",
                "must be omitted for direct calls",
            ));
        }
        let bulk = self.target.is_bulk();
        let ranking = match (bulk, self.ranking) {
            (true, Some(ranking)) => ranking.into_context()?,
            (true, None) => {
                return Err(invalid_field(
                    "ranking",
                    "is required for bulk category and keyword calls",
                ));
            }
            (false, _) => BulkRankingContext {
                request_description: String::new(),
                caller_latitude: None,
                caller_longitude: None,
                requires_escrow: false,
                pool_cap: 1,
            },
        };
        Ok(InitiateCallCommand {
            caller_id,
            target: self.target.into_app_target()?,
            call_type: self.call_type.into(),
            questionnaire: self.questionnaire.map(Into::into),
            ranking,
        })
    }
}

/// Bounded free-text decline details.
///
/// The domain deliberately has no controlled decline-reason vocabulary, so
/// the API validates size without inventing business categories.
#[derive(Debug, Clone, Deserialize, Validate, ToSchema)]
pub struct DeclineCallRequest {
    /// Short structured-or-display reason, when supplied.
    #[schema(example = "currently unavailable")]
    #[validate(length(min = 1, max = 50))]
    pub reason: Option<String>,
    /// Optional longer explanation.
    #[schema(example = "The requested specialist is unavailable until tomorrow morning.")]
    #[validate(length(min = 1, max = 500))]
    pub other_reason: Option<String>,
}

impl DeclineCallRequest {
    /// Build a decline command using the authenticated actor and route id.
    pub fn into_command(self, id: String, declining_user_id: UserId) -> DeclineCallCommand {
        DeclineCallCommand {
            id,
            declining_user_id,
            reason: self.reason.map(|value| value.trim().to_string()),
            other_reason: self.other_reason.map(|value| value.trim().to_string()),
        }
    }
}

/// Replace a live store or bulk call's confirmed questionnaire.
#[derive(Debug, Clone, Deserialize, Validate, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateQuestionnaireRequest {
    /// Complete replacement questionnaire.
    #[schema(example = json!({"intent_type":"ready_to_buy","request_description":"I need a verified electrician to repair repeated power trips in my home today, including inspection and replacement of damaged breakers.","urgency_level":"very_urgent","is_one_time":true,"location_type":"home","frequency_type":"once","images":[]}))]
    #[validate(nested)]
    pub questionnaire: QuestionnaireRequest,
}

impl UpdateQuestionnaireRequest {
    /// Build the update command for the authenticated call owner.
    pub fn into_command(self, channel_id: String, caller_id: UserId) -> UpdateQuestionnaireCommand {
        UpdateQuestionnaireCommand {
            channel_id,
            caller_id,
            questionnaire: self.questionnaire.into(),
        }
    }
}

/// A call or channel identifier read from a route.
#[derive(Debug, Clone, Deserialize, Validate, ToSchema)]
pub struct CallResourcePath {
    /// Call UUID or canonical channel identifier.
    #[schema(example = "7c9e6679-7425-40de-944b-e07fc1f90ae7")]
    #[validate(length(min = 1, max = 255))]
    pub id: String,
}

impl CallResourcePath {
    /// Build an accept command for the authenticated callee.
    pub fn into_accept_command(self, accepting_user_id: UserId) -> AcceptCallCommand {
        AcceptCallCommand {
            id: self.id,
            accepting_user_id,
        }
    }

    /// Build an end command for the authenticated participant.
    pub fn into_end_command(self, ended_by: UserId) -> EndCallCommand {
        EndCallCommand {
            id: self.id,
            ended_by,
        }
    }

    /// Build a reviewing command for the authenticated candidate.
    pub fn into_reviewing_command(self, reviewing_user_id: UserId) -> MarkReviewingCommand {
        MarkReviewingCommand {
            id: self.id,
            reviewing_user_id,
        }
    }

    /// Build a session query for the authenticated participant.
    pub fn into_session_query(self, requesting_user_id: UserId) -> GetCallSessionQuery {
        GetCallSessionQuery {
            id: self.id,
            requesting_user_id,
        }
    }
}

/// Pagination inputs for the authenticated caller's call history.
#[derive(Debug, Clone, Deserialize, Validate, ToSchema, utoipa::IntoParams)]
pub struct CallHistoryQuery {
    /// Maximum calls to return.
    #[schema(example = 20)]
    #[param(example = 20)]
    #[validate(range(min = 1, max = 100))]
    pub limit: u32,
}

/// Body for joining a call by UUID or signaling channel.
#[derive(Debug, Clone, Deserialize, Validate, ToSchema)]
pub struct JoinCallRequest {
    /// Call UUID or canonical signaling channel identifier.
    #[schema(example = "04d41c7a-23cf-4c61-912f-15365bfc1701")]
    #[validate(length(min = 1, max = 255))]
    pub call_id: String,
}

impl JoinCallRequest {
    /// Build the authenticated join command.
    pub fn into_command(self, user_id: UserId) -> JoinCallCommand {
        JoinCallCommand {
            call_id: self.call_id,
            user_id,
        }
    }
}

impl CallResourcePath {
    /// Build the authenticated leave command.
    pub fn into_leave_command(self, user_id: UserId) -> LeaveCallCommand {
        LeaveCallCommand {
            call_id: self.id,
            user_id,
        }
    }

    /// Build the authenticated participant-list query.
    pub fn into_participants_query(self, user_id: UserId) -> ListCallParticipantsQuery {
        ListCallParticipantsQuery {
            call_id: self.id,
            user_id,
        }
    }
}

impl CallHistoryQuery {
    /// Build a history query for the authenticated user.
    pub fn into_query(self, user_id: UserId) -> GetCallHistoryQuery {
        GetCallHistoryQuery {
            user_id,
            limit: self.limit,
        }
    }
}

/// Supported batch-routing target discriminators.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum BulkTargetKindDto {
    /// Route against a catalog category.
    Category,
    /// Route against a catalog keyword.
    Keyword,
}

/// A category or keyword target for batch-routing preview.
#[derive(Debug, Clone, Deserialize, Validate, ToSchema)]
pub struct BulkTargetRequest {
    /// Which target field is active.
    #[schema(example = "category")]
    pub kind: BulkTargetKindDto,
    /// Catalog category identifier when `kind` is `category`.
    #[schema(example = 41)]
    pub category_id: Option<i32>,
    /// Catalog keyword identifier when `kind` is `keyword`.
    #[schema(example = "10d4a3a2-a67c-4be5-b613-75a62ff38ada")]
    #[validate(length(min = 1, max = 36))]
    pub keyword_id: Option<String>,
}

impl BulkTargetRequest {
    fn try_into_domain(self) -> Result<BulkTarget, ApiError> {
        match self.kind {
            BulkTargetKindDto::Category => {
                Ok(BulkTarget::Category(self.category_id.ok_or_else(|| {
                    invalid_field("target.category_id", "is required")
                })?))
            }
            BulkTargetKindDto::Keyword => Ok(BulkTarget::Keyword(parse_id(
                self.keyword_id
                    .as_deref()
                    .ok_or_else(|| invalid_field("target.keyword_id", "is required"))?,
                "target.keyword_id",
            )?)),
        }
    }
}

/// Preview a stable batch-routing candidate snapshot.
#[derive(Debug, Clone, Deserialize, Validate, ToSchema)]
pub struct PreviewBatchCandidatesRequest {
    /// Category or keyword to route against.
    #[schema(example = json!({"kind":"category","category_id":41}))]
    #[validate(nested)]
    pub target: BulkTargetRequest,
    /// Audio or video.
    #[schema(example = "audio")]
    pub call_type: CallTypeDto,
}

impl PreviewBatchCandidatesRequest {
    /// Build the preview command for the authenticated customer.
    pub fn into_command(
        self,
        customer_id: UserId,
    ) -> Result<PreviewBatchCandidatesCommand, ApiError> {
        Ok(PreviewBatchCandidatesCommand {
            customer_id,
            target: self.target.try_into_domain()?,
            call_type: self.call_type.into(),
        })
    }
}

/// Activate a previously previewed routed batch.
#[derive(Debug, Clone, Deserialize, Validate, ToSchema)]
pub struct StartBatchDispatchRequest {
    /// Client-generated ephemeral signaling channel identifier.
    #[schema(example = "68ddd1fa-7f35-4734-86ba-64a1e14107f5")]
    #[validate(length(min = 1, max = 255))]
    pub channel_id: String,
    /// Confirmed questionnaire attached when dispatch begins.
    #[schema(example = json!({"intent_type":"ready_to_buy","request_description":"I need a verified electrician to repair repeated power trips in my home today, including inspection and replacement of damaged breakers.","urgency_level":"very_urgent","is_one_time":true,"location_type":"home","frequency_type":"once","images":[]}))]
    #[validate(nested)]
    pub questionnaire: QuestionnaireRequest,
}

impl StartBatchDispatchRequest {
    /// Build an activation command for the authenticated preview owner.
    pub fn into_command(self, batch_id: Uuid, customer_id: UserId) -> StartBatchDispatchCommand {
        StartBatchDispatchCommand {
            batch_id,
            customer_id,
            channel_id: self.channel_id,
            questionnaire: self.questionnaire.into(),
        }
    }
}

/// A routed dispatch-attempt decline body.
#[derive(Debug, Clone, Deserialize, Validate, ToSchema)]
pub struct DeclineDispatchAttemptRequest {
    /// Optional free-text reason retained with the attempt.
    #[schema(example = "The requested service is outside our coverage area.")]
    #[validate(length(min = 1, max = 500))]
    pub reason: Option<String>,
}

impl DeclineDispatchAttemptRequest {
    /// Build the decline command for the authenticated store member.
    pub fn into_command(
        self,
        attempt_id: VendorQueueAttemptId,
        declining_user_id: UserId,
    ) -> DeclineDispatchAttemptCommand {
        DeclineDispatchAttemptCommand {
            attempt_id,
            declining_user_id,
            reason: self.reason.map(|value| value.trim().to_string()),
        }
    }
}

/// A client-facing batch identifier read from a route.
#[derive(Debug, Clone, Deserialize, Validate, ToSchema)]
pub struct BatchResourcePath {
    /// Batch UUID returned by preview.
    #[schema(example = "04d41c7a-23cf-4c61-912f-15365bfc1701")]
    #[validate(length(min = 1, max = 36))]
    pub batch_id: String,
}

impl BatchResourcePath {
    /// Parse the stable client-facing batch UUID.
    pub fn parse_batch_id(&self) -> Result<Uuid, ApiError> {
        parse_id(&self.batch_id, "batch_id")
    }

    /// Build the customer-scoped batch-state query.
    pub fn into_query(self, customer_id: UserId) -> Result<GetBatchStateQuery, ApiError> {
        Ok(GetBatchStateQuery {
            batch_id: parse_id(&self.batch_id, "batch_id")?,
            customer_id,
        })
    }
}

/// A routed attempt identifier read from a route.
#[derive(Debug, Clone, Deserialize, Validate, ToSchema)]
pub struct DispatchAttemptResourcePath {
    /// Stable attempt UUID.
    #[schema(example = "5a44fd54-9f9f-4b53-b7eb-62c318de6018")]
    #[validate(length(min = 1, max = 36))]
    pub attempt_id: String,
}

impl DispatchAttemptResourcePath {
    /// Parse the stable routed-attempt UUID.
    pub fn parse_attempt_id(&self) -> Result<VendorQueueAttemptId, ApiError> {
        parse_id(&self.attempt_id, "attempt_id")
    }

    /// Build an accept command for the authenticated store member.
    pub fn into_accept_command(
        self,
        accepting_user_id: UserId,
    ) -> Result<AcceptDispatchAttemptCommand, ApiError> {
        Ok(AcceptDispatchAttemptCommand {
            attempt_id: self.parse_attempt_id()?,
            accepting_user_id,
        })
    }

    /// Build a reviewing command for the authenticated store member.
    pub fn into_reviewing_command(
        self,
        reviewing_user_id: UserId,
    ) -> Result<MarkDispatchAttemptReviewingCommand, ApiError> {
        Ok(MarkDispatchAttemptReviewingCommand {
            attempt_id: self.parse_attempt_id()?,
            reviewing_user_id,
        })
    }
}

/// A caller-owned queue identifier read from a route.
#[derive(Debug, Clone, Deserialize, Validate, ToSchema)]
pub struct QueueResourcePath {
    /// Queue entry UUID.
    #[schema(example = "da53aa17-b74f-44c0-9d67-f5951fd8e9ce")]
    #[validate(length(min = 1, max = 36))]
    pub queue_id: String,
}

impl QueueResourcePath {
    /// Build a cancellation command using the authenticated caller.
    pub fn into_cancel_command(
        self,
        caller_id: UserId,
    ) -> Result<CancelQueuedCallCommand, ApiError> {
        Ok(CancelQueuedCallCommand {
            queue_id: parse_id(&self.queue_id, "queue_id")?,
            caller_id,
        })
    }

    /// Build a queue-position query.
    pub fn into_position_query(self) -> Result<GetQueuePositionQuery, ApiError> {
        Ok(GetQueuePositionQuery {
            queue_id: parse_id(&self.queue_id, "queue_id")?,
        })
    }
}

/// How an ordinary call was dispatched.
#[derive(Debug, Serialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CallTargetResponse {
    /// One direct recipient.
    Direct {
        /// Recipient user id.
        #[schema(example = "b3f1c2d4-5e6f-4081-92a3-b4c5d6e7f809")]
        callee_user_id: String,
    },
    /// One row of a store fan-out.
    StoreFanout {
        /// Store id.
        #[schema(example = "7c9e6679-7425-40de-944b-e07fc1f90ae7")]
        store_id: String,
        /// This row's recipient.
        #[schema(example = "b3f1c2d4-5e6f-4081-92a3-b4c5d6e7f809")]
        callee_user_id: String,
    },
    /// Embedded bulk dispatch.
    Bulk {
        /// Ranked category or keyword target.
        #[schema(example = json!({"kind":"category","category_id":41}))]
        target: BulkTargetResponse,
    },
    /// Dispatch managed by a separate routing session.
    Routed,
}

/// A category or keyword target returned by the API.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BulkTargetResponse {
    /// Catalog category.
    Category {
        /// Category identifier.
        #[schema(example = 41)]
        category_id: i32,
    },
    /// Catalog keyword.
    Keyword {
        /// Keyword UUID.
        #[schema(example = "10d4a3a2-a67c-4be5-b613-75a62ff38ada")]
        keyword_id: String,
    },
}

impl From<BulkTarget> for BulkTargetResponse {
    fn from(value: BulkTarget) -> Self {
        match value {
            BulkTarget::Category(category_id) => Self::Category { category_id },
            BulkTarget::Keyword(keyword_id) => Self::Keyword {
                keyword_id: keyword_id.to_string(),
            },
        }
    }
}

/// One ordinary call row rendered for history or session views.
#[derive(Debug, Serialize, ToSchema)]
pub struct CallResponse {
    /// Call UUID.
    #[schema(example = "7c9e6679-7425-40de-944b-e07fc1f90ae7")]
    pub call_id: String,
    /// Canonical signaling channel.
    #[schema(example = "04d41c7a-23cf-4c61-912f-15365bfc1701")]
    pub channel_id: String,
    /// Audio or video.
    #[schema(example = "audio")]
    pub call_type: CallTypeDto,
    /// Dispatch target.
    #[schema(example = json!({"kind":"direct","callee_user_id":"b3f1c2d4-5e6f-4081-92a3-b4c5d6e7f809"}))]
    pub target: CallTargetResponse,
    /// Current lifecycle state.
    #[schema(example = "ringing")]
    pub status: CallStatusDto,
    /// Confirmed questionnaire, when this flow uses one.
    #[schema(example = json!({"intent_type":"ready_to_buy","request_description":"I need a verified electrician to repair repeated power trips in my home today.","urgency_level":"very_urgent","is_one_time":true,"location_type":"home","frequency_type":"once","images":[]}))]
    pub questionnaire: Option<QuestionnaireResponse>,
    /// Short decline reason, when supplied.
    #[schema(example = "currently unavailable")]
    pub decline_reason: Option<String>,
    /// Longer decline explanation, when supplied.
    #[schema(example = "The requested specialist is unavailable until tomorrow morning.")]
    pub other_reason: Option<String>,
    /// Why the call became missed, when known.
    #[schema(example = "all_timed_out")]
    pub terminal_reason: Option<TerminalReasonDto>,
    /// When the call was accepted.
    #[schema(example = "2026-09-01T10:15:30Z", value_type = String, format = DateTime)]
    pub accepted_at: Option<String>,
    /// When the call was declined.
    #[schema(example = "2026-09-01T10:15:30Z", value_type = String, format = DateTime)]
    pub declined_at: Option<String>,
    /// When the call ended.
    #[schema(example = "2026-09-01T10:20:30Z", value_type = String, format = DateTime)]
    pub ended_at: Option<String>,
    /// Connected duration in seconds.
    #[schema(example = 300)]
    pub duration_seconds: Option<i32>,
    /// When the call was created.
    #[schema(example = "2026-09-01T10:15:00Z", value_type = String, format = DateTime)]
    pub created_at: String,
}

impl From<Call> for CallResponse {
    fn from(value: Call) -> Self {
        let target = match value.dispatch {
            DispatchKind::Direct { callee_user_id } => CallTargetResponse::Direct {
                callee_user_id: callee_user_id.to_string(),
            },
            DispatchKind::StoreFanout {
                store_id,
                callee_user_id,
            } => CallTargetResponse::StoreFanout {
                store_id: store_id.to_string(),
                callee_user_id: callee_user_id.to_string(),
            },
            DispatchKind::Bulk { target, .. } => CallTargetResponse::Bulk {
                target: target.into(),
            },
            DispatchKind::Routed => CallTargetResponse::Routed,
        };
        Self {
            call_id: value.id.to_string(),
            channel_id: value.channel_id,
            call_type: value.call_type.into(),
            target,
            status: value.status.into(),
            questionnaire: value.questionnaire.map(Into::into),
            decline_reason: value.decline_reason,
            other_reason: value.other_reason,
            terminal_reason: value.terminal_reason.map(Into::into),
            accepted_at: value.accepted_at.map(|timestamp| timestamp.to_rfc3339()),
            declined_at: value.declined_at.map(|timestamp| timestamp.to_rfc3339()),
            ended_at: value.ended_at.map(|timestamp| timestamp.to_rfc3339()),
            duration_seconds: value.duration_seconds,
            created_at: value.created_at.to_rfc3339(),
        }
    }
}

/// One queue entry returned from initiation or cancellation.
#[derive(Debug, Serialize, ToSchema)]
pub struct QueueEntryResponse {
    /// Queue entry UUID.
    #[schema(example = "da53aa17-b74f-44c0-9d67-f5951fd8e9ce")]
    pub queue_id: String,
    /// Store whose recipients are busy.
    #[schema(example = "7c9e6679-7425-40de-944b-e07fc1f90ae7")]
    pub store_id: String,
    /// One-based queue position.
    #[schema(example = 2)]
    pub position: u32,
    /// Current queue state.
    #[schema(example = "queued")]
    pub status: CallQueueStatusDto,
    /// Signaling channel, once assigned.
    #[schema(example = "04d41c7a-23cf-4c61-912f-15365bfc1701")]
    pub channel_id: Option<String>,
    /// Queue expiry deadline.
    #[schema(example = "2026-09-01T10:17:00Z", value_type = String, format = DateTime)]
    pub expires_at: String,
    /// When the entry connected.
    #[schema(example = "2026-09-01T10:16:00Z", value_type = String, format = DateTime)]
    pub connected_at: Option<String>,
    /// Retained request snapshot.
    #[schema(example = json!({"intent_type":"ready_to_buy","request_description":"I need a verified electrician to repair repeated power trips in my home today.","urgency_level":"very_urgent","is_one_time":true,"location_type":"home","frequency_type":"once"}))]
    pub request: CallQueueRequestResponse,
}

/// A store call queue lifecycle state.
#[derive(Debug, Clone, Copy, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CallQueueStatusDto {
    /// Waiting for a recipient.
    Queued,
    /// Recipient assignment is in progress.
    Connecting,
    /// The queued call connected.
    Connected,
    /// The caller cancelled.
    Cancelled,
    /// The queue deadline elapsed.
    Expired,
}

impl From<CallQueueStatus> for CallQueueStatusDto {
    fn from(value: CallQueueStatus) -> Self {
        match value {
            CallQueueStatus::Queued => Self::Queued,
            CallQueueStatus::Connecting => Self::Connecting,
            CallQueueStatus::Connected => Self::Connected,
            CallQueueStatus::Cancelled => Self::Cancelled,
            CallQueueStatus::Expired => Self::Expired,
        }
    }
}

/// Questionnaire subset persisted while a store call waits.
#[derive(Debug, Serialize, ToSchema)]
pub struct CallQueueRequestResponse {
    /// Caller intent.
    #[schema(example = "ready_to_buy")]
    pub intent_type: CallIntentTypeDto,
    /// What the caller needs.
    #[schema(
        example = "I need a verified electrician to repair repeated power trips in my home today."
    )]
    pub request_description: String,
    /// Urgency.
    #[schema(example = "very_urgent")]
    pub urgency_level: UrgencyLevelDto,
    /// Whether this is a one-time need.
    #[schema(example = true)]
    pub is_one_time: bool,
    /// Requested location type.
    #[schema(example = "home")]
    pub location_type: Option<LocationTypeDto>,
    /// Requested frequency.
    #[schema(example = "once")]
    pub frequency_type: FrequencyTypeDto,
}

impl From<CallQueueRequest> for CallQueueRequestResponse {
    fn from(value: CallQueueRequest) -> Self {
        Self {
            intent_type: value.intent_type.into(),
            request_description: value.request_description,
            urgency_level: value.urgency_level.into(),
            is_one_time: value.is_one_time,
            location_type: value.location_type.map(Into::into),
            frequency_type: value.frequency_type.into(),
        }
    }
}

impl From<CallQueueEntry> for QueueEntryResponse {
    fn from(value: CallQueueEntry) -> Self {
        Self {
            queue_id: value.id.to_string(),
            store_id: value.store_id.to_string(),
            position: value.position.get(),
            status: value.status.into(),
            channel_id: value.channel_id,
            expires_at: value.expires_at.to_rfc3339(),
            connected_at: value.connected_at.map(|timestamp| timestamp.to_rfc3339()),
            request: value.request.into(),
        }
    }
}

/// Result of the complete initiation workflow.
#[derive(Debug, Serialize, ToSchema)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum InitiateCallResponse {
    /// Call rows and signaling channel were created.
    Initiated {
        /// Canonical signaling channel shared by created rows.
        #[schema(example = "04d41c7a-23cf-4c61-912f-15365bfc1701")]
        channel_id: String,
        /// Explicit call wire views.
        calls: Vec<CallResponse>,
    },
    /// A busy store call was queued without creating a channel.
    Queued {
        /// Persisted queue receipt.
        entry: QueueEntryResponse,
    },
}

impl From<InitiateCallOutcome> for InitiateCallResponse {
    fn from(value: InitiateCallOutcome) -> Self {
        Self::Initiated {
            channel_id: value.channel_id,
            calls: value.calls.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<InitiateCallWorkflowOutcome> for InitiateCallResponse {
    fn from(value: InitiateCallWorkflowOutcome) -> Self {
        match value {
            InitiateCallWorkflowOutcome::Initiated { outcome } => outcome.into(),
            InitiateCallWorkflowOutcome::Queued { entry } => Self::Queued {
                entry: entry.into(),
            },
        }
    }
}

/// Receipt returned after accepting an ordinary call.
#[derive(Debug, Serialize, ToSchema)]
pub struct AcceptCallResponse {
    /// Canonical signaling channel.
    #[schema(example = "04d41c7a-23cf-4c61-912f-15365bfc1701")]
    pub channel_id: String,
    /// Short-lived LiveKit room token.
    #[schema(value_type = String)]
    pub livekit_token: String,
    /// Public LiveKit server URL.
    #[schema(example = "wss://calls.kudicall.com")]
    pub server_url: String,
}

impl From<AcceptCallReceipt> for AcceptCallResponse {
    fn from(value: AcceptCallReceipt) -> Self {
        Self {
            channel_id: value.channel_id,
            livekit_token: value.livekit_token,
            server_url: value.server_url,
        }
    }
}

/// Receipt returned after ending an ordinary call.
#[derive(Debug, Serialize, ToSchema)]
pub struct EndCallResponse {
    /// Terminal lifecycle state.
    #[schema(example = "ended")]
    pub status: CallStatusDto,
    /// When the call ended.
    #[schema(example = "2026-09-01T10:20:30Z", value_type = String, format = DateTime)]
    pub ended_at: String,
    /// Connected duration in seconds.
    #[schema(example = 300)]
    pub duration_seconds: Option<i32>,
}

impl From<EndCallReceipt> for EndCallResponse {
    fn from(value: EndCallReceipt) -> Self {
        Self {
            status: value.status.into(),
            ended_at: value.ended_at.to_rfc3339(),
            duration_seconds: value.duration_seconds,
        }
    }
}

/// Current call state and optional authorized room credentials.
#[derive(Debug, Serialize, ToSchema)]
pub struct CallSessionResponse {
    /// Current call view.
    #[schema(example = json!({"call_id":"7c9e6679-7425-40de-944b-e07fc1f90ae7","channel_id":"04d41c7a-23cf-4c61-912f-15365bfc1701","call_type":"audio","target":{"kind":"direct","callee_user_id":"b3f1c2d4-5e6f-4081-92a3-b4c5d6e7f809"},"status":"accepted","questionnaire":null,"decline_reason":null,"other_reason":null,"terminal_reason":null,"accepted_at":"2026-09-01T10:15:30Z","declined_at":null,"ended_at":null,"duration_seconds":null,"created_at":"2026-09-01T10:15:00Z"}))]
    pub call: CallResponse,
    /// Fresh room token for an accepted callee.
    #[schema(value_type = String)]
    pub livekit_token: Option<String>,
    /// SFU URL returned with the token.
    #[schema(example = "wss://calls.kudicall.com")]
    pub server_url: Option<String>,
}

impl From<CallSessionView> for CallSessionResponse {
    fn from(value: CallSessionView) -> Self {
        Self {
            call: value.call.into(),
            livekit_token: value.livekit_token,
            server_url: value.server_url,
        }
    }
}

/// Paginated call history result.
#[derive(Debug, Serialize, ToSchema)]
pub struct CallHistoryResponse {
    /// Calls ordered newest first.
    #[schema(example = json!([]))]
    pub calls: Vec<CallResponse>,
}

/// A user's current presence in a call channel.
#[derive(Debug, Serialize, ToSchema)]
pub struct CallParticipantResponse {
    /// Stable participant-presence UUID.
    #[schema(example = "b3f1c2d4-5e6f-4081-92a3-b4c5d6e7f809")]
    pub participant_id: String,
    /// Connected user's UUID.
    #[schema(example = "7c9e6679-7425-40de-944b-e07fc1f90ae7")]
    pub user_id: String,
    /// Canonical signaling channel.
    #[schema(example = "04d41c7a-23cf-4c61-912f-15365bfc1701")]
    pub channel_id: String,
    /// Current connection state.
    #[schema(example = "connected")]
    pub status: String,
    /// Start of the current connection interval.
    #[schema(example = "2026-09-09T10:15:30Z", value_type = String, format = DateTime)]
    pub joined_at: String,
    /// End of the interval, absent while connected.
    #[schema(example = "2026-09-09T10:20:30Z", value_type = String, format = DateTime)]
    pub left_at: Option<String>,
}

impl From<CallParticipant> for CallParticipantResponse {
    fn from(value: CallParticipant) -> Self {
        Self {
            participant_id: value.id.to_string(),
            user_id: value.user_id.to_string(),
            channel_id: value.channel_id,
            status: match value.status {
                CallParticipantStatus::Connected => "connected",
                CallParticipantStatus::Disconnected => "disconnected",
            }
            .to_string(),
            joined_at: value.joined_at.to_rfc3339(),
            left_at: value.left_at.map(|timestamp| timestamp.to_rfc3339()),
        }
    }
}

/// Connected participants observed for a call channel.
#[derive(Debug, Serialize, ToSchema)]
pub struct CallParticipantsResponse {
    /// Participants ordered by connection time.
    pub participants: Vec<CallParticipantResponse>,
}

impl From<Vec<CallParticipant>> for CallParticipantsResponse {
    fn from(value: Vec<CallParticipant>) -> Self {
        Self {
            participants: value.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<Vec<Call>> for CallHistoryResponse {
    fn from(value: Vec<Call>) -> Self {
        Self {
            calls: value.into_iter().map(Into::into).collect(),
        }
    }
}

/// One routed candidate attempt.
#[derive(Debug, Serialize, ToSchema)]
pub struct VendorQueueAttemptResponse {
    /// Stable attempt UUID.
    #[schema(example = "5a44fd54-9f9f-4b53-b7eb-62c318de6018")]
    pub attempt_id: String,
    /// Candidate store UUID.
    #[schema(example = "7c9e6679-7425-40de-944b-e07fc1f90ae7")]
    pub store_id: String,
    /// Zero-based routing position.
    #[schema(example = 0)]
    pub position: u32,
    /// Attempt lifecycle state.
    #[schema(example = "ringing")]
    pub status: VendorQueueStatusDto,
    /// Rating snapshot as a decimal string.
    #[schema(example = "4.5", value_type = String)]
    pub rating_score: Option<String>,
    /// Distance snapshot in kilometres as a decimal string.
    #[schema(example = "1.2", value_type = String)]
    pub distance_km: Option<String>,
    /// Response-rate snapshot as a decimal string.
    #[schema(example = "0.9", value_type = String)]
    pub response_rate: Option<String>,
    /// Store display-name snapshot.
    #[schema(example = "Lagos Electrical Services")]
    pub snapshot_name: Option<String>,
    /// Store display-image snapshot.
    #[schema(example = "https://cdn.kudicall.com/stores/electrician.jpg")]
    pub snapshot_image_url: Option<String>,
    /// Ring start time.
    #[schema(example = "2026-09-01T10:15:00Z", value_type = String, format = DateTime)]
    pub ring_started_at: Option<String>,
    /// Ring deadline while active.
    #[schema(example = "2026-09-01T10:15:25Z", value_type = String, format = DateTime)]
    pub ring_expires_at: Option<String>,
    /// Ring completion time.
    #[schema(example = "2026-09-01T10:15:10Z", value_type = String, format = DateTime)]
    pub ring_ended_at: Option<String>,
    /// Free-text terminal reason, when supplied.
    #[schema(example = "outside coverage area")]
    pub reason: Option<String>,
}

/// A routed attempt lifecycle state.
#[derive(Debug, Clone, Copy, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum VendorQueueStatusDto {
    /// Not yet rung.
    Pending,
    /// Currently ringing.
    Ringing,
    /// Opened by a candidate.
    Reviewing,
    /// Declined by the candidate.
    Rejected,
    /// Accepted by the candidate.
    Accepted,
    /// Ring window elapsed.
    Timeout,
    /// Never rung because the session resolved.
    Skipped,
}

impl From<VendorQueueStatus> for VendorQueueStatusDto {
    fn from(value: VendorQueueStatus) -> Self {
        match value {
            VendorQueueStatus::Pending => Self::Pending,
            VendorQueueStatus::Ringing => Self::Ringing,
            VendorQueueStatus::Reviewing => Self::Reviewing,
            VendorQueueStatus::Rejected => Self::Rejected,
            VendorQueueStatus::Accepted => Self::Accepted,
            VendorQueueStatus::Timeout => Self::Timeout,
            VendorQueueStatus::Skipped => Self::Skipped,
        }
    }
}

impl From<VendorQueueAttempt> for VendorQueueAttemptResponse {
    fn from(value: VendorQueueAttempt) -> Self {
        Self {
            attempt_id: value.id.to_string(),
            store_id: value.store_id.to_string(),
            position: value.position,
            status: value.status.into(),
            rating_score: value.rating_score.map(|number| number.to_string()),
            distance_km: value.distance_km.map(|number| number.to_string()),
            response_rate: value.response_rate.map(|number| number.to_string()),
            snapshot_name: value.snapshot_name,
            snapshot_image_url: value.snapshot_image_url,
            ring_started_at: value
                .ring_started_at
                .map(|timestamp| timestamp.to_rfc3339()),
            ring_expires_at: value
                .timeout_expires_at
                .map(|timestamp| timestamp.to_rfc3339()),
            ring_ended_at: value.ring_ended_at.map(|timestamp| timestamp.to_rfc3339()),
            reason: value.reason,
        }
    }
}

/// A routed session lifecycle state.
#[derive(Debug, Clone, Copy, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum RoutingSessionStatusDto {
    /// Candidate snapshot only.
    Previewed,
    /// Current candidate is ringing.
    Ringing,
    /// Current candidate is reviewing.
    Reviewing,
    /// A candidate accepted.
    Connected,
    /// Customer cancelled.
    Cancelled,
    /// Persisted legacy terminal state.
    Finished,
    /// Candidate queue exhausted.
    Exhausted,
}

impl From<RoutingSessionStatus> for RoutingSessionStatusDto {
    fn from(value: RoutingSessionStatus) -> Self {
        match value {
            RoutingSessionStatus::Previewed => Self::Previewed,
            RoutingSessionStatus::Ringing => Self::Ringing,
            RoutingSessionStatus::Reviewing => Self::Reviewing,
            RoutingSessionStatus::Connected => Self::Connected,
            RoutingSessionStatus::Cancelled => Self::Cancelled,
            RoutingSessionStatus::Finished => Self::Finished,
            RoutingSessionStatus::Exhausted => Self::Exhausted,
        }
    }
}

/// Full client-recoverable routed session state.
#[derive(Debug, Serialize, ToSchema)]
pub struct RoutingSessionResponse {
    /// Client-facing batch UUID.
    #[schema(example = "04d41c7a-23cf-4c61-912f-15365bfc1701")]
    pub batch_id: String,
    /// Signaling channel once dispatch starts.
    #[schema(example = "68ddd1fa-7f35-4734-86ba-64a1e14107f5")]
    pub channel_id: Option<String>,
    /// Category or keyword target.
    #[schema(example = json!({"kind":"category","category_id":41}))]
    pub target: BulkTargetResponse,
    /// Current session state.
    #[schema(example = "ringing")]
    pub status: RoutingSessionStatusDto,
    /// Current zero-based candidate position.
    #[schema(example = 0)]
    pub current_vendor_position: u32,
    /// Confirmed questionnaire once dispatch starts.
    #[schema(example = json!({"intent_type":"ready_to_buy","request_description":"I need a verified electrician to repair repeated power trips in my home today.","urgency_level":"very_urgent","is_one_time":true,"location_type":"home","frequency_type":"once","images":[]}))]
    pub questionnaire: Option<QuestionnaireResponse>,
    /// Candidate attempts in fixed routing order.
    #[schema(example = json!([]))]
    pub attempts: Vec<VendorQueueAttemptResponse>,
    /// Monotonic event-ordering revision.
    #[schema(example = 2)]
    pub revision: u32,
    /// Monotonic questionnaire revision.
    #[schema(example = 1)]
    pub questionnaire_revision: u32,
    /// Accepted attempt UUID, once connected.
    #[schema(example = "5a44fd54-9f9f-4b53-b7eb-62c318de6018")]
    pub accepted_attempt_id: Option<String>,
    /// Terminal reason, once resolved.
    #[schema(example = "all_declined")]
    pub terminal_reason: Option<TerminalReasonDto>,
    /// Audio or video.
    #[schema(example = "audio")]
    pub call_type: CallTypeDto,
    /// Preview activation deadline.
    #[schema(example = "2026-09-01T10:20:00Z", value_type = String, format = DateTime)]
    pub expires_at: String,
    /// Creation time.
    #[schema(example = "2026-09-01T10:15:00Z", value_type = String, format = DateTime)]
    pub created_at: String,
    /// Last update time.
    #[schema(example = "2026-09-01T10:15:10Z", value_type = String, format = DateTime)]
    pub updated_at: String,
    /// Completion time.
    #[schema(example = "2026-09-01T10:18:00Z", value_type = String, format = DateTime)]
    pub finished_at: Option<String>,
}

impl From<RoutingSession> for RoutingSessionResponse {
    fn from(value: RoutingSession) -> Self {
        Self {
            batch_id: value.batch_id.to_string(),
            channel_id: value.channel_id,
            target: value.target.into(),
            status: value.status.into(),
            current_vendor_position: value.current_vendor_position,
            questionnaire: value.questionnaire.map(Into::into),
            attempts: value.attempts.into_iter().map(Into::into).collect(),
            revision: value.revision,
            questionnaire_revision: value.questionnaire_revision,
            accepted_attempt_id: value.accepted_attempt_id.map(|id| id.to_string()),
            terminal_reason: value.terminal_reason.map(Into::into),
            call_type: value.call_type.into(),
            expires_at: value.expires_at.to_rfc3339(),
            created_at: value.created_at.to_rfc3339(),
            updated_at: value.updated_at.to_rfc3339(),
            finished_at: value.finished_at.map(|timestamp| timestamp.to_rfc3339()),
        }
    }
}

/// Authoritative batch state with its active attempt identified explicitly.
#[derive(Debug, Serialize, ToSchema)]
pub struct BatchStateResponse {
    /// Complete session state.
    #[schema(example = json!({"batch_id":"04d41c7a-23cf-4c61-912f-15365bfc1701","channel_id":null,"target":{"kind":"category","category_id":41},"status":"previewed","current_vendor_position":0,"questionnaire":null,"attempts":[],"revision":1,"questionnaire_revision":1,"accepted_attempt_id":null,"terminal_reason":null,"call_type":"audio","expires_at":"2026-09-01T10:20:00Z","created_at":"2026-09-01T10:15:00Z","updated_at":"2026-09-01T10:15:00Z","finished_at":null}))]
    pub session: RoutingSessionResponse,
    /// Currently ringing/reviewing attempt UUID.
    #[schema(example = "5a44fd54-9f9f-4b53-b7eb-62c318de6018")]
    pub active_attempt_id: Option<String>,
}

impl From<BatchState> for BatchStateResponse {
    fn from(value: BatchState) -> Self {
        Self {
            session: value.session.into(),
            active_attempt_id: value.active_attempt_id.map(|id| id.to_string()),
        }
    }
}

/// Candidate-preview outcome.
#[derive(Debug, Serialize, ToSchema)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum PreviewBatchCandidatesResponse {
    /// A stable candidate snapshot was created.
    Created {
        /// Created session.
        session: Box<RoutingSessionResponse>,
    },
    /// No callable candidates were found.
    NoCandidates {
        /// Requested target.
        target: BulkTargetResponse,
        /// Requested call type.
        #[schema(example = "audio")]
        call_type: CallTypeDto,
    },
}

impl From<PreviewBatchCandidatesOutcome> for PreviewBatchCandidatesResponse {
    fn from(value: PreviewBatchCandidatesOutcome) -> Self {
        match value {
            PreviewBatchCandidatesOutcome::Created { session } => Self::Created {
                session: Box::new((*session).into()),
            },
            PreviewBatchCandidatesOutcome::NoCandidates { target, call_type } => {
                Self::NoCandidates {
                    target: target.into(),
                    call_type: call_type.into(),
                }
            }
        }
    }
}

/// A queue-position lookup result.
#[derive(Debug, Serialize, ToSchema)]
pub struct QueuePositionResponse {
    /// Whether the entry is still actively queued.
    #[schema(example = true)]
    pub queued: bool,
    /// One-based position when queued.
    #[schema(example = 2)]
    pub position: Option<u32>,
    /// Total active entries observed with the position.
    #[schema(example = 4)]
    pub total_in_queue: Option<u32>,
}

impl From<Option<QueuePosition>> for QueuePositionResponse {
    fn from(value: Option<QueuePosition>) -> Self {
        match value {
            Some(position) => Self {
                queued: true,
                position: Some(position.position.get()),
                total_in_queue: Some(position.total_in_queue.get()),
            },
            None => Self {
                queued: false,
                position: None,
                total_in_queue: None,
            },
        }
    }
}

macro_rules! json_responder {
    ($($type:ty => $status:ident),+ $(,)?) => {
        $(impl Responder for $type {
            type Body = BoxBody;

            fn respond_to(self, _req: &HttpRequest) -> HttpResponse<Self::Body> {
                HttpResponse::$status().json(self)
            }
        })+
    };
}

json_responder!(
    InitiateCallResponse => Created,
    AcceptCallResponse => Ok,
    EndCallResponse => Ok,
    CallSessionResponse => Ok,
    CallHistoryResponse => Ok,
    CallParticipantsResponse => Ok,
    QueueEntryResponse => Ok,
    QueuePositionResponse => Ok,
    RoutingSessionResponse => Ok,
    BatchStateResponse => Ok,
    PreviewBatchCandidatesResponse => Ok,
);

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;

    use chrono::{DateTime, TimeZone, Utc};
    use kudicall_common::{CallId, KeywordId, RoutingSessionId, StoreId};

    use super::*;

    fn description() -> String {
        "I need a verified electrician to inspect repeated power trips and replace any damaged breakers in my home today.".to_string()
    }

    fn questionnaire_request() -> QuestionnaireRequest {
        QuestionnaireRequest {
            intent_type: CallIntentTypeDto::ReadyToBuy,
            request_description: description(),
            urgency_level: UrgencyLevelDto::VeryUrgent,
            is_one_time: true,
            location_type: Some(LocationTypeDto::Home),
            frequency_type: FrequencyTypeDto::Once,
            images: Vec::new(),
        }
    }

    fn timestamp(seconds: i64) -> DateTime<Utc> {
        Utc.timestamp_opt(seconds, 0)
            .single()
            .expect("fixed timestamp is valid")
    }

    #[test]
    fn questionnaire_validation_enforces_description_boundaries() {
        let mut request = questionnaire_request();
        request.request_description = "x".repeat(99);
        assert!(request.validate().is_err());
        request.request_description = "x".repeat(100);
        assert!(request.validate().is_ok());
        request.request_description = "x".repeat(2_001);
        assert!(request.validate().is_err());
    }

    #[test]
    fn unknown_enum_strings_are_rejected_during_deserialization() {
        let payload = serde_json::json!({
            "intent_type": "invented_value",
            "request_description": description(),
            "urgency_level": "very_urgent",
            "is_one_time": true,
            "location_type": "home",
            "frequency_type": "once",
            "images": []
        });
        assert!(serde_json::from_value::<QuestionnaireRequest>(payload).is_err());
        assert!(serde_json::from_value::<CallTypeDto>(serde_json::json!("hologram")).is_err());
    }

    #[test]
    fn decline_reason_validation_is_bounded_without_inventing_a_taxonomy() {
        let valid = DeclineCallRequest {
            reason: Some("x".repeat(50)),
            other_reason: Some("x".repeat(500)),
        };
        assert!(valid.validate().is_ok());
        let oversized = DeclineCallRequest {
            reason: Some("x".repeat(51)),
            other_reason: Some("x".repeat(501)),
        };
        assert!(oversized.validate().is_err());
    }

    #[test]
    fn lifecycle_request_uses_the_authenticated_actor() {
        let actor = UserId::generate();
        let callee = UserId::generate();
        let command = InitiateCallRequest {
            target: CallTargetRequest {
                kind: CallTargetKindDto::Direct,
                callee_user_id: Some(callee.to_string()),
                store_id: None,
                category_id: None,
                keyword_id: None,
            },
            call_type: CallTypeDto::Audio,
            questionnaire: None,
            ranking: None,
        }
        .into_command(actor)
        .expect("valid direct command");

        assert_eq!(command.caller_id, actor);
        assert!(matches!(
            command.target,
            InitiateCallTarget::Direct { callee_user_id } if callee_user_id == callee
        ));
    }

    #[test]
    fn bulk_initiation_requires_ranking_and_parses_coordinates() {
        let missing = InitiateCallRequest {
            target: CallTargetRequest {
                kind: CallTargetKindDto::BulkCategory,
                callee_user_id: None,
                store_id: None,
                category_id: Some(41),
                keyword_id: None,
            },
            call_type: CallTypeDto::Audio,
            questionnaire: Some(questionnaire_request()),
            ranking: None,
        };
        assert!(missing.into_command(UserId::generate()).is_err());

        let command = InitiateCallRequest {
            target: CallTargetRequest {
                kind: CallTargetKindDto::BulkCategory,
                callee_user_id: None,
                store_id: None,
                category_id: Some(41),
                keyword_id: None,
            },
            call_type: CallTypeDto::Audio,
            questionnaire: Some(questionnaire_request()),
            ranking: Some(BulkRankingRequest {
                request_description: "electrician".to_string(),
                caller_latitude: Some("6.5244".to_string()),
                caller_longitude: Some("3.3792".to_string()),
                requires_escrow: false,
                pool_cap: 7,
            }),
        }
        .into_command(UserId::generate())
        .expect("valid bulk command");
        assert_eq!(
            command.ranking.caller_latitude,
            Some(Decimal::new(65244, 4))
        );
    }

    #[test]
    fn call_entity_converts_to_an_explicit_wire_view() {
        let callee = UserId::generate();
        let call = Call::new(
            CallId::generate(),
            UserId::generate(),
            DispatchKind::Direct {
                callee_user_id: callee,
            },
            CallType::Video,
            "channel-1".to_string(),
            timestamp(1_700_000_000),
        );
        let response: CallResponse = call.into();
        assert!(
            matches!(response.target, CallTargetResponse::Direct { callee_user_id } if callee_user_id == callee.to_string())
        );
        assert_eq!(response.call_type, CallTypeDto::Video);
        assert_eq!(response.status, CallStatusDto::Ringing);
    }

    #[test]
    fn routing_preview_request_builds_a_customer_scoped_command() {
        let customer = UserId::generate();
        let keyword = KeywordId::generate();
        let command = PreviewBatchCandidatesRequest {
            target: BulkTargetRequest {
                kind: BulkTargetKindDto::Keyword,
                category_id: None,
                keyword_id: Some(keyword.to_string()),
            },
            call_type: CallTypeDto::Video,
        }
        .into_command(customer)
        .expect("valid preview command");
        assert_eq!(command.customer_id, customer);
        assert_eq!(command.target, BulkTarget::Keyword(keyword));
        assert_eq!(command.call_type, CallType::Video);
    }

    #[test]
    fn routing_session_converts_attempts_and_stable_ids() {
        let customer = UserId::generate();
        let batch_id = Uuid::new_v4();
        let attempt_id = VendorQueueAttemptId::generate();
        let session = RoutingSession::preview(
            RoutingSessionId::generate(),
            customer,
            batch_id,
            BulkTarget::Category(41),
            CallType::Audio,
            vec![VendorQueueAttempt::new(
                attempt_id,
                StoreId::generate(),
                0,
                Some(Decimal::new(45, 1)),
                None,
                None,
                Some("Electricians".to_string()),
                None,
            )],
            timestamp(1_700_000_300),
            timestamp(1_700_000_000),
        );
        let response: RoutingSessionResponse = session.into();
        assert_eq!(response.batch_id, batch_id.to_string());
        assert_eq!(response.attempts[0].attempt_id, attempt_id.to_string());
        assert_eq!(response.attempts[0].rating_score.as_deref(), Some("4.5"));
    }

    #[test]
    fn queue_path_builds_commands_without_a_body_actor_id() {
        let queue_id = Uuid::new_v4();
        let caller = UserId::generate();
        let command = QueueResourcePath {
            queue_id: queue_id.to_string(),
        }
        .into_cancel_command(caller)
        .expect("valid queue id");
        assert_eq!(command.queue_id, queue_id);
        assert_eq!(command.caller_id, caller);
    }

    #[test]
    fn queue_entry_converts_position_status_and_request() {
        let now = timestamp(1_700_000_000);
        let queue_id = Uuid::new_v4();
        let entry = CallQueueEntry::new(
            queue_id,
            StoreId::generate(),
            UserId::generate(),
            CallQueueRequest {
                intent_type: CallIntentType::ReadyToBuy,
                request_description: description(),
                urgency_level: UrgencyLevel::VeryUrgent,
                is_one_time: true,
                location_type: Some(LocationType::Home),
                frequency_type: FrequencyType::Once,
            },
            NonZeroU32::new(2).expect("non-zero"),
            timestamp(1_700_000_120),
            now,
        );
        let response: QueueEntryResponse = entry.into();
        assert_eq!(response.queue_id, queue_id.to_string());
        assert_eq!(response.position, 2);
        assert!(matches!(response.status, CallQueueStatusDto::Queued));
    }

    #[test]
    fn empty_route_identifiers_fail_validation() {
        assert!(CallResourcePath { id: String::new() }.validate().is_err());
        assert!(QueueResourcePath {
            queue_id: String::new()
        }
        .validate()
        .is_err());
        assert!(CallResourcePath {
            id: "x".repeat(256)
        }
        .validate()
        .is_err());
    }

    #[test]
    fn static_route_resources_are_distinct_from_the_dynamic_call_resource() {
        use crate::user::calls::routes;

        assert_eq!(routes::HISTORY, "/history");
        assert_eq!(routes::BATCHES, "/batches");
        assert_eq!(routes::DISPATCH_ATTEMPTS, "/dispatch-attempts");
        assert_eq!(routes::QUEUE, "/queue");
        assert_eq!(routes::CALL_BY_ID, "/{id}");
        assert!([
            routes::HISTORY,
            routes::BATCHES,
            routes::DISPATCH_ATTEMPTS,
            routes::QUEUE,
        ]
        .iter()
        .all(|path| !path.starts_with("/{")));
    }
    #[test]
    fn questionnaire_replacement_rejects_unknown_fields_and_unbounded_image_urls() {
        let valid = serde_json::json!({"intent_type":"ready_to_buy", "request_description":"a".repeat(100),
            "urgency_level":"very_urgent", "is_one_time":true, "location_type":"home", "frequency_type":"once", "images":[]});
        for field in ["sender_id", "amount", "callee_id"] {
            let mut outer = serde_json::json!({"questionnaire":valid.clone()});
            outer[field] = serde_json::json!("forged");
            assert!(serde_json::from_value::<UpdateQuestionnaireRequest>(outer).is_err());
            let mut inner = valid.clone();
            inner[field] = serde_json::json!("forged");
            assert!(serde_json::from_value::<QuestionnaireRequest>(inner).is_err());
        }
        let mut request = questionnaire_request();
        for image in [
            "http://example.com/image".to_string(),
            "https://".to_string(),
            format!("https://example.com/{}", "a".repeat(2048)),
        ] {
            request.images = vec![image];
            assert!(request.validate().is_err());
        }
        request.images.clear();
        request.request_description = " ".repeat(100);
        assert!(request.validate().is_err());
    }

    #[test]
    fn direct_call_requests_require_questionnaire_omission() {
        let request = InitiateCallRequest {
            target: CallTargetRequest {
                kind: CallTargetKindDto::Direct,
                callee_user_id: Some(UserId::generate().to_string()),
                store_id: None,
                category_id: None,
                keyword_id: None,
            },
            call_type: CallTypeDto::Audio,
            questionnaire: Some(questionnaire_request()),
            ranking: None,
        };
        assert!(request.clone().into_command(UserId::generate()).is_err());
        let mut valid = request;
        valid.questionnaire = None;
        assert!(valid.into_command(UserId::generate()).is_ok());
    }
}
