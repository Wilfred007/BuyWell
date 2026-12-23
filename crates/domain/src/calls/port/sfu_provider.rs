//! The [`SfuProvider`] port: LiveKit room-token minting and, per the spec's
//! §3.4 owner-approved decision, PSTN SIP dial-out folded into the same
//! trait rather than a separate port.

use crate::error::DomainError;

/// Mints room tokens and dials PSTN fallback. One trait, not two — see the
/// spec §3.4 for why PSTN is a capability of the same LiveKit deployment,
/// not a separate provider.
#[async_trait::async_trait]
pub trait SfuProvider: Send + Sync {
    /// Mint a short-lived room-join token for `identity` to join `room`
    /// (the call's `channel_id`).
    async fn mint_room_token(&self, identity: &str, room: &str) -> Result<String, DomainError>;

    /// The public URL/scheme (`ws(s)://`) clients use to connect to the SFU.
    /// Synchronous — this is static configuration, not a network call.
    fn server_url(&self) -> String;

    /// Dial `phone_number` into `room` via SIP, using the already-chosen
    /// `sim` trunk. Round-robin SIM selection and rate-limit policy live in
    /// `app` (`PstnDispatchGuard`), not here — this method just executes one
    /// dial-out once a SIM has been picked. Returns the room name actually
    /// used.
    async fn dial_out_pstn(
        &self,
        room: &str,
        phone_number: &str,
        sim: &str,
    ) -> Result<String, DomainError>;

    /// Delete a room, disconnecting both app and SIP participants. LiveKit's
    /// room deletion is idempotent from the use case's perspective.
    async fn end_room(&self, room: &str) -> Result<(), DomainError>;
}
