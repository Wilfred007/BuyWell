//! Start an audio-only PSTN call to a contact who is not on KudiCall.
use crate::error::UseCaseError;
use kudicall_common::{CallId, Clock, UserId};
use kudicall_domain::calls::port::{
    OfflineCallClaimOutcome, OfflineContactCallRepository, PstnDispatchGuard, SfuProvider,
};
use kudicall_domain::calls::OfflineContactCall;
use kudicall_domain::identity::PhoneNumber;
use std::sync::Arc;

/// Client command decoded from `StartCall` with `id_type: phone_number`.
pub struct StartOfflineContactCallCommand {
    /// Authenticated caller.
    pub caller_id: UserId,
    /// Raw E.164 target.
    pub phone_number: String,
}
/// Successful dial information returned to the originating WS session.
pub struct StartOfflineContactCallOutcome {
    /// Durable call id.
    pub call_id: CallId,
    /// LiveKit room/channel.
    pub channel_id: String,
    /// Short-lived caller room token.
    pub token: String,
    /// Client SFU URL.
    pub server_url: String,
}
/// Orchestrates validation, abuse limits, persistence, token minting and PSTN dial-out.
pub struct StartOfflineContactCall {
    calls: Arc<dyn OfflineContactCallRepository>,
    guard: Arc<dyn PstnDispatchGuard>,
    sfu: Arc<dyn SfuProvider>,
    clock: Arc<dyn Clock>,
}
impl StartOfflineContactCall {
    /// Build the use case.
    pub fn new(
        calls: Arc<dyn OfflineContactCallRepository>,
        guard: Arc<dyn PstnDispatchGuard>,
        sfu: Arc<dyn SfuProvider>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            calls,
            guard,
            sfu,
            clock,
        }
    }
    /// Persist and start one offline-contact attempt.
    pub async fn execute(
        &self,
        cmd: StartOfflineContactCallCommand,
    ) -> Result<StartOfflineContactCallOutcome, UseCaseError> {
        let phone = PhoneNumber::parse(&cmd.phone_number)?;
        if self.calls.belongs_to_active_user(&phone).await? {
            return Err(UseCaseError::OfflineContactIsOnApp);
        }
        let now = self.clock.now();
        let call = OfflineContactCall::new(CallId::generate(), cmd.caller_id, phone, now);
        let day = now.format("%Y-%m-%d").to_string();
        let sim = match self
            .guard
            .claim_offline_call(
                &call.id.to_string(),
                cmd.caller_id,
                call.target_phone.as_str(),
                &day,
            )
            .await?
        {
            OfflineCallClaimOutcome::Reserved { sim } => sim,
            OfflineCallClaimOutcome::Duplicate => return Err(UseCaseError::OfflineCallDuplicate),
            OfflineCallClaimOutcome::CallerRateLimited => {
                return Err(UseCaseError::OfflineCallerRateLimited)
            }
            OfflineCallClaimOutcome::TargetRateLimited => {
                return Err(UseCaseError::OfflineTargetRateLimited)
            }
            OfflineCallClaimOutcome::NoSimAvailable => return Err(UseCaseError::NoSimAvailable),
        };
        self.calls.create(&call).await?;
        let token = self
            .sfu
            .mint_room_token(&cmd.caller_id.to_string(), &call.room_name)
            .await?;
        self.sfu
            .dial_out_pstn(&call.room_name, call.target_phone.as_str(), &sim)
            .await?;
        Ok(StartOfflineContactCallOutcome {
            call_id: call.id,
            channel_id: call.room_name,
            token,
            server_url: self.sfu.server_url(),
        })
    }
}
