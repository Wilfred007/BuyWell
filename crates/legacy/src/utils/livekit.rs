use crate::errors::AppError;
use livekit_api::access_token::{AccessToken, VideoGrants};
use livekit_api::services::room::RoomClient;
use std::env;

/// LiveKit token service for generating proper LiveKit access tokens
pub struct LiveKitTokenService;

impl LiveKitTokenService {
    /// Generate a LiveKit access token for a user to join a room
    pub fn create_token(
        api_key: &str,
        api_secret: &str,
        identity: &str,
        room: &str,
        ttl_secs: Option<u64>,
    ) -> Result<String, AppError> {
        let token = AccessToken::with_api_key(api_key, api_secret)
            .with_identity(identity)
            .with_name(identity) // Use identity as name, can be customized
            .with_grants(VideoGrants {
                room_join: true,
                room: room.to_string(),
                ..Default::default()
            });

        // Set TTL if provided
        let token = if let Some(ttl) = ttl_secs {
            token.with_ttl(std::time::Duration::from_secs(ttl))
        } else {
            token
        };

        token.to_jwt().map_err(|e| {
            AppError::InternalServerError(format!("Failed to generate LiveKit token: {}", e))
        })
    }

    /// Generate a LiveKit access token with custom grants
    pub fn create_token_with_grants(
        api_key: &str,
        api_secret: &str,
        identity: &str,
        _room: &str,
        grants: VideoGrants,
        ttl_secs: Option<u64>,
    ) -> Result<String, AppError> {
        let token = AccessToken::with_api_key(api_key, api_secret)
            .with_identity(identity)
            .with_name(identity)
            .with_grants(grants);

        // Set TTL if provided
        let token = if let Some(ttl) = ttl_secs {
            token.with_ttl(std::time::Duration::from_secs(ttl))
        } else {
            token
        };

        token.to_jwt().map_err(|e| {
            AppError::InternalServerError(format!("Failed to generate LiveKit token: {}", e))
        })
    }

    /// Create RoomClient for server API calls
    fn create_room_client() -> Result<RoomClient, AppError> {
        let server_url = env::var("LIVEKIT_SERVER_URL")
            .or_else(|_| env::var("LIVEKIT_API_URL"))
            .unwrap_or_else(|_| "wss://kudicall-3r6swjf5.livekit.cloud".to_string())
            .replace("wss://", "https://")
            .replace("ws://", "http://");

        let api_key = env::var("LIVEKIT_API_KEY").unwrap_or_else(|_| "devkey".to_string());
        let api_secret = env::var("LIVEKIT_API_SECRET").unwrap_or_else(|_| "devsecret".to_string());

        // RoomClient::with_api_key takes URL, API key, and secret, returns RoomClient directly
        Ok(RoomClient::with_api_key(&server_url, &api_key, &api_secret))
    }

    /// Check if a participant is currently in a room
    pub async fn is_participant_in_room(
        room_name: &str,
        participant_identity: &str,
    ) -> Result<bool, AppError> {
        let client = Self::create_room_client()?;

        // List participants in the room
        let participants = client.list_participants(room_name).await.map_err(|e| {
            log::warn!("Failed to list participants in room {}: {}", room_name, e);
            AppError::InternalServerError(format!("Failed to list participants: {}", e))
        })?;

        // Check if our participant is in the list
        Ok(participants
            .iter()
            .any(|p| p.identity == participant_identity))
    }

    /// Send data message to specific participant(s) in a room
    pub async fn send_data_to_room(
        room_name: &str,
        data: Vec<u8>,
        destination_identities: Option<Vec<String>>,
        topic: Option<String>,
    ) -> Result<(), AppError> {
        let client = Self::create_room_client()?;

        // Create SendDataOptions for livekit-api 0.2.0
        use livekit_api::services::room::SendDataOptions;
        use livekit_protocol as proto;

        let options = SendDataOptions {
            kind: proto::data_packet::Kind::Reliable,
            destination_sids: destination_identities.unwrap_or_default(),
            topic,
        };

        client
            .send_data(room_name, data, options)
            .await
            .map_err(|e| {
                log::error!("Failed to send data to room {}: {}", room_name, e);
                AppError::InternalServerError(format!("Failed to send LiveKit data: {}", e))
            })?;

        Ok(())
    }
}
