//! Verify and orchestrate LiveKit webhook call lifecycle events.
use crate::error::UseCaseError;
use kudicall_common::Clock;
use kudicall_domain::calls::port::{
    LiveKitWebhookVerifier, OfflineCallInviteSender, OfflineContactCallRepository, SfuProvider,
};
use kudicall_domain::realtime::{RealtimeEvent, RealtimePublisher};
use std::{sync::Arc, time::Duration};
const SIP_IDENTITY: &str = "sip_gateway";

/// Signature-verified offline-call lifecycle orchestration.
#[derive(Clone)]
pub struct HandleLiveKitWebhook {
    verifier: Arc<dyn LiveKitWebhookVerifier>,
    calls: Arc<dyn OfflineContactCallRepository>,
    sfu: Arc<dyn SfuProvider>,
    realtime: Arc<dyn RealtimePublisher>,
    invite: Arc<dyn OfflineCallInviteSender>,
    clock: Arc<dyn Clock>,
    max_duration: Duration,
}
impl HandleLiveKitWebhook {
    /// Build the use case from provider and persistence ports.
    pub fn new(
        verifier: Arc<dyn LiveKitWebhookVerifier>,
        calls: Arc<dyn OfflineContactCallRepository>,
        sfu: Arc<dyn SfuProvider>,
        realtime: Arc<dyn RealtimePublisher>,
        invite: Arc<dyn OfflineCallInviteSender>,
        clock: Arc<dyn Clock>,
        max_duration: Duration,
    ) -> Self {
        Self {
            verifier,
            calls,
            sfu,
            realtime,
            invite,
            clock,
            max_duration,
        }
    }
    /// Verify the raw request before routing relevant lifecycle events.
    pub async fn execute(
        &self,
        body: &[u8],
        authorization: Option<&str>,
    ) -> Result<(), UseCaseError> {
        let event = self.verifier.verify(body, authorization)?;
        let Some(room) = event.room_name else {
            return Ok(());
        };
        match event.kind.as_str() {
            "participant_joined" if event.participant_identity.as_deref() == Some(SIP_IDENTITY) => {
                if self.calls.mark_accepted(&room, self.clock.now()).await? {
                    if let Some(call) = self.calls.find_by_room(&room).await? {
                        if let Err(error) = self
                            .realtime
                            .publish(
                                call.caller_id,
                                RealtimeEvent::OfflineCallAnswered {
                                    call_id: call.id,
                                    channel_id: room.clone(),
                                },
                            )
                            .await
                        {
                            tracing::warn!(%error,"failed to publish offline-call answer");
                        }
                        let this = self.clone();
                        tokio::spawn(async move {
                            tokio::time::sleep(this.max_duration).await;
                            if let Err(error) = this.finalize(&room, "time_limit_reached").await {
                                tracing::warn!(%error,"failed to apply offline-call duration cap");
                            }
                        });
                    }
                }
            }
            "participant_left" if event.participant_identity.as_deref() == Some(SIP_IDENTITY) => {
                self.finalize(&room, "remote_hangup").await?
            }
            "room_finished" => self.finalize(&room, "room_finished").await?,
            _ => {}
        }
        Ok(())
    }
    async fn finalize(&self, room: &str, reason: &str) -> Result<(), UseCaseError> {
        let Some(call) = self
            .calls
            .mark_ended(room, reason, self.clock.now())
            .await?
        else {
            return Ok(());
        };
        if let Err(error) = self.sfu.end_room(room).await {
            tracing::warn!(%error,"failed to tear down offline-call room");
        }
        if let Err(error) = self
            .realtime
            .publish(
                call.caller_id,
                RealtimeEvent::CallEnded {
                    channel_id: room.to_string(),
                    ended_by: None,
                    reason: Some(reason.to_string()),
                },
            )
            .await
        {
            tracing::warn!(%error,"failed to publish offline-call end");
        }
        let name = self.calls.caller_display_name(call.caller_id).await?;
        if let Err(error) = self.invite.send_invite(&call.target_phone, &name).await {
            tracing::warn!(%error,"failed to send offline-call invite");
        }
        Ok(())
    }
}
