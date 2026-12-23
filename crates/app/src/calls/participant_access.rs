//! Shared authorization for channel-scoped call adjuncts.

use kudicall_common::UserId;
use kudicall_domain::calls::port::CallRepository;
use kudicall_domain::calls::{Call, CallStatus, DispatchKind};
use kudicall_domain::error::DomainError;

use crate::error::UseCaseError;

pub(crate) fn includes_user(call: &Call, user_id: UserId) -> bool {
    if call.caller_id == user_id {
        return true;
    }
    match &call.dispatch {
        DispatchKind::Direct { callee_user_id }
        | DispatchKind::StoreFanout { callee_user_id, .. } => *callee_user_id == user_id,
        DispatchKind::Bulk { state, .. } => state
            .queue
            .iter()
            .any(|candidate| candidate.user_ids.contains(&user_id)),
        DispatchKind::Routed => false,
    }
}

pub(crate) async fn resolve_authorized_channel(
    calls: &dyn CallRepository,
    id: &str,
    user_id: UserId,
) -> Result<(String, Vec<Call>), UseCaseError> {
    let channel_id = calls
        .resolve_channel_id(id)
        .await?
        .ok_or(DomainError::CallNotFound)?;
    let channel_calls = calls.find_by_channel_id(&channel_id).await?;
    if !channel_calls
        .iter()
        .any(|call| includes_user(call, user_id))
    {
        return Err(UseCaseError::NotACallParticipant);
    }
    Ok((channel_id, channel_calls))
}

pub(crate) fn ensure_channel_is_live(calls: &[Call]) -> Result<(), UseCaseError> {
    if calls
        .iter()
        .any(|call| matches!(call.status, CallStatus::Ringing | CallStatus::Accepted))
    {
        return Ok(());
    }
    let status = calls
        .first()
        .map(|call| call.status)
        .ok_or(DomainError::CallNotFound)?;
    Err(UseCaseError::CallAlreadyTerminal { status })
}
