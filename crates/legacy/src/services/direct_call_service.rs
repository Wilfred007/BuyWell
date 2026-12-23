//! Direct Call Service for PSTN fallback (Online-to-Offline calls).
//!
//! Manages bidirectional calling between SIM cards and web clients via LiveKit + SIP trunks.
//! Uses LiveKit REST API (Twirp) for room creation and SIP participant creation.

use crate::config::DirectCallConfig;
use crate::errors::AppError;
use crate::models::direct_call::{
    CallDirection, CallState, CreateDirectCallRequest, DirectCall, DirectCallResponse,
};
use crate::utils::livekit::LiveKitTokenService;
use chrono::Utc;
use log::{info, warn};
use reqwest::Client;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;
use uuid::Uuid;

/// Direct Call service - creates LiveKit rooms and SIP dial-outs for PSTN fallback
pub struct DirectCallService {
    config: Arc<DirectCallConfig>,
    http_client: Client,
}

impl DirectCallService {
    pub fn new(config: Arc<DirectCallConfig>) -> Self {
        Self {
            config,
            http_client: Client::new(),
        }
    }

    /// Resolve SIM key and validate
    fn resolve_sim_key(&self, preferred_sim: Option<&str>) -> Result<String, AppError> {
        let sim_key = preferred_sim.unwrap_or("sim1").to_lowercase();
        let valid = [
            "sim1", "sim2", "sim3", "sim4", "sim5", "sim6", "sim7", "sim8",
        ];
        if !valid.contains(&sim_key.as_str()) {
            return Err(AppError::ValidationError(format!(
                "Invalid preferred_sim. Use sim1..sim8, got: {}",
                sim_key
            )));
        }
        let num = match sim_key.as_str() {
            "sim1" => self.config.sim_numbers.sim1.as_ref(),
            "sim2" => self.config.sim_numbers.sim2.as_ref(),
            "sim3" => self.config.sim_numbers.sim3.as_ref(),
            "sim4" => self.config.sim_numbers.sim4.as_ref(),
            "sim5" => self.config.sim_numbers.sim5.as_ref(),
            "sim6" => self.config.sim_numbers.sim6.as_ref(),
            "sim7" => self.config.sim_numbers.sim7.as_ref(),
            "sim8" => self.config.sim_numbers.sim8.as_ref(),
            _ => None,
        };
        if num.is_none() {
            return Err(AppError::ValidationError(format!(
                "{} is not configured (no MTN_SIM{}_NUMBER or MTN_SIM_NUMBER)",
                sim_key.to_uppercase(),
                if sim_key == "sim1" { "" } else { &sim_key[3..] }
            )));
        }
        Ok(sim_key)
    }

    /// Room name suffix based on SIM
    fn room_suffix(sim_key: &str) -> String {
        if sim_key == "sim1" {
            String::new()
        } else {
            format!("_{}", sim_key)
        }
    }

    /// Get outbound trunk ID for a SIM (priority: env override -> legacy -> first trunk)
    async fn get_outbound_trunk_id(&self, preferred_sim: &str) -> Option<String> {
        let env_key = format!(
            "SK_{}_OUTBOUND_TRUNK_ID",
            preferred_sim.to_uppercase().replace("sim", "SIM")
        );
        if let Ok(id) = std::env::var(&env_key) {
            if !id.is_empty() {
                return Some(id);
            }
        }
        if let Ok(id) = std::env::var("SK_OUTBOUND_TRUNK_ID") {
            if !id.is_empty() {
                return Some(id);
            }
        }
        // Could list trunks via LiveKit API - for now rely on env
        None
    }

    /// Generate a server-admin auth token for LiveKit's RoomService Twirp API
    /// (CreateRoom, DeleteRoom, and the SIP participant call below).
    ///
    /// This must NOT reuse `LiveKitTokenService::create_token` — that helper
    /// only ever sets `room_join: true`, which is a client join grant, not a
    /// server admin grant. LiveKit's RoomService rejects a join-only token
    /// with `401 unauthenticated / permissions denied` regardless of how the
    /// `room` field is set. Confirmed live 2026-08-24: every offline-contact
    /// call failed at CreateRoom with exactly that error. `room_create` /
    /// `room_list` / `room_admin` are project-level grants, not scoped to a
    /// specific room, so `room` is left empty here.
    fn auth_token(&self) -> Result<String, AppError> {
        LiveKitTokenService::create_token_with_grants(
            &self.config.livekit_api_key,
            &self.config.livekit_api_secret,
            "direct_call_server",
            "",
            livekit_api::access_token::VideoGrants {
                room_create: true,
                room_list: true,
                room_admin: true,
                ..Default::default()
            },
            Some(3600),
        )
    }

    /// Create LiveKit room via REST API
    async fn create_room(
        &self,
        room_name: &str,
        metadata: &HashMap<String, String>,
    ) -> Result<(), AppError> {
        let token = self.auth_token()?;
        let url = format!(
            "{}/twirp/livekit.RoomService/CreateRoom",
            self.config.livekit_url.trim_end_matches('/')
        );
        let metadata_json = serde_json::to_string(metadata).unwrap_or_default();
        let body = json!({
            "name": room_name,
            "empty_timeout": 300,
            "max_participants": 5,
            "metadata": metadata_json,
        });

        let resp = self
            .http_client
            .post(&url)
            .header("Authorization", format!("Bearer {}", token))
            .header("Content-Type", "application/json")
            .json(&body)
            .send()
            .await
            .map_err(|e| {
                AppError::InternalServerError(format!("LiveKit CreateRoom request failed: {}", e))
            })?;

        if !resp.status().is_success() {
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            return Err(AppError::InternalServerError(format!(
                "LiveKit CreateRoom failed: {} - {}",
                status, text
            )));
        }
        Ok(())
    }

    /// Create SIP participant (dial out) via LiveKit REST API
    async fn create_sip_participant(
        &self,
        trunk_id: &str,
        room_name: &str,
        phone_number: &str,
        from_number: Option<&str>,
        preferred_sim: &str,
    ) -> Result<(), AppError> {
        let token = self.auth_token()?;
        let url = format!(
            "{}/twirp/livekit.SIP/CreateSIPParticipant",
            self.config.livekit_url.trim_end_matches('/')
        );
        let sim_label = preferred_sim.to_uppercase();
        let participant_name = format!("SIP Gateway ({})", sim_label);

        let mut body: HashMap<&str, Value> = [
            ("sip_trunk_id", json!(trunk_id)),
            ("sip_call_to", json!(phone_number)),
            ("room_name", json!(room_name)),
            ("participant_identity", json!("sip_gateway")),
            ("participant_name", json!(participant_name)),
            ("play_dialtone", json!(true)),
            ("wait_until_answered", json!(false)),
            ("krisp_enabled", json!(true)),
        ]
        .into();

        if let Some(from) = from_number {
            body.insert("sip_number", json!(from));
        }

        let resp = self
            .http_client
            .post(&url)
            .header("Authorization", format!("Bearer {}", token))
            .header("Content-Type", "application/json")
            .json(&body)
            .send()
            .await
            .map_err(|e| {
                AppError::InternalServerError(format!(
                    "LiveKit CreateSIPParticipant request failed: {}",
                    e
                ))
            })?;

        if !resp.status().is_success() {
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            return Err(AppError::InternalServerError(format!(
                "LiveKit CreateSIPParticipant failed: {} - {}",
                status, text
            )));
        }
        info!(
            "Dialed SIP participant: room={}, phone={}, sim={}",
            room_name, phone_number, preferred_sim
        );
        Ok(())
    }

    /// Create outbound call (web client → phone)
    pub async fn create_outbound_call(
        &self,
        request: CreateDirectCallRequest,
    ) -> Result<DirectCallResponse, AppError> {
        let sim_key = self.resolve_sim_key(request.preferred_sim.as_deref())?;

        let target_number = request
            .target_number
            .clone()
            .or_else(|| match sim_key.as_str() {
                "sim1" => self.config.sim_numbers.sim1.clone(),
                "sim2" => self.config.sim_numbers.sim2.clone(),
                "sim3" => self.config.sim_numbers.sim3.clone(),
                "sim4" => self.config.sim_numbers.sim4.clone(),
                "sim5" => self.config.sim_numbers.sim5.clone(),
                "sim6" => self.config.sim_numbers.sim6.clone(),
                "sim7" => self.config.sim_numbers.sim7.clone(),
                "sim8" => self.config.sim_numbers.sim8.clone(),
                _ => None,
            })
            .ok_or_else(|| {
                AppError::ValidationError(
                    "target_number required and SIM not configured".to_string(),
                )
            })?;

        let call_id = format!("out_{}", Uuid::new_v4().simple());
        let suffix = Self::room_suffix(&sim_key);
        let room_name = if suffix.is_empty() {
            format!("direct_call_{}", call_id)
        } else {
            format!("direct_call{}_{}", suffix, call_id)
        };

        let from_number = match sim_key.as_str() {
            "sim1" => self.config.sim_numbers.sim1.as_deref(),
            "sim2" => self.config.sim_numbers.sim2.as_deref(),
            "sim3" => self.config.sim_numbers.sim3.as_deref(),
            "sim4" => self.config.sim_numbers.sim4.as_deref(),
            "sim5" => self.config.sim_numbers.sim5.as_deref(),
            "sim6" => self.config.sim_numbers.sim6.as_deref(),
            "sim7" => self.config.sim_numbers.sim7.as_deref(),
            "sim8" => self.config.sim_numbers.sim8.as_deref(),
            _ => None,
        };

        let mut metadata = HashMap::new();
        metadata.insert("type".to_string(), "direct_call".to_string());
        metadata.insert("direction".to_string(), "outbound".to_string());
        metadata.insert("target".to_string(), target_number.clone());
        metadata.insert("sim".to_string(), sim_key.clone());
        metadata.insert("client_id".to_string(), request.client_id.clone());
        metadata.insert("created_by".to_string(), "client".to_string());

        self.create_room(&room_name, &metadata).await?;

        let call = DirectCall {
            call_id: call_id.clone(),
            direction: CallDirection::Outbound,
            room_name: room_name.clone(),
            sim_number: target_number.clone(),
            state: CallState::Ringing,
            created_at: Utc::now(),
            connected_at: None,
            ended_at: None,
            participants: vec![],
            metadata: metadata
                .into_iter()
                .map(|(k, v)| (k, Value::String(v)))
                .collect(),
        };

        // SIP dial-out (best-effort - log warning on failure but don't fail the call)
        if let Some(trunk_id) = self.get_outbound_trunk_id(&sim_key).await {
            if let Err(e) = self
                .create_sip_participant(
                    &trunk_id,
                    &room_name,
                    &target_number,
                    from_number,
                    &sim_key,
                )
                .await
            {
                warn!("Failed to dial SIP participant (call still created): {}", e);
            }
        } else {
            warn!(
                "No outbound trunk found for {} - set SK_{}_OUTBOUND_TRUNK_ID or SK_OUTBOUND_TRUNK_ID",
                sim_key,
                sim_key.to_uppercase().replace("sim", "SIM")
            );
        }

        info!(
            "Created outbound call: call_id={}, room={}, target={}, sim={}",
            call_id, room_name, target_number, sim_key
        );

        Ok(call.to_response())
    }

    /// Generate LiveKit token for client to join room
    pub fn generate_client_token(
        &self,
        room_name: &str,
        client_id: &str,
        client_name: Option<&str>,
    ) -> Result<String, AppError> {
        let identity = format!("client_{}", client_id);
        let name = client_name
            .filter(|s| !s.is_empty())
            .unwrap_or(&identity)
            .to_string();

        LiveKitTokenService::create_token(
            &self.config.livekit_api_key,
            &self.config.livekit_api_secret,
            &identity,
            room_name,
            Some(3600),
        )
    }

    /// Delete a LiveKit room, ending the call for every participant still in it.
    ///
    /// Used for the 120s offline-call duration cap and for explicit hangups.
    pub async fn end_room(&self, room_name: &str) -> Result<(), AppError> {
        let token = self.auth_token()?;
        let url = format!(
            "{}/twirp/livekit.RoomService/DeleteRoom",
            self.config.livekit_url.trim_end_matches('/')
        );
        let body = json!({ "room": room_name });

        let resp = self
            .http_client
            .post(&url)
            .header("Authorization", format!("Bearer {}", token))
            .header("Content-Type", "application/json")
            .json(&body)
            .send()
            .await
            .map_err(|e| {
                AppError::InternalServerError(format!("LiveKit DeleteRoom request failed: {}", e))
            })?;

        if !resp.status().is_success() {
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            return Err(AppError::InternalServerError(format!(
                "LiveKit DeleteRoom failed: {} - {}",
                status, text
            )));
        }

        info!("Deleted LiveKit room: room={}", room_name);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn test_config(livekit_url: String) -> Arc<DirectCallConfig> {
        Arc::new(DirectCallConfig {
            livekit_url,
            livekit_api_key: "test_key".to_string(),
            livekit_api_secret: "test_secret".to_string(),
            sim_numbers: crate::config::SimNumbers::default(),
            bulk_dispatch_pool_cap: 7,
            bulk_dispatch_vendor_timeout_secs: 25,
            offline_call_max_secs: 120,
        })
    }

    #[tokio::test]
    async fn end_room_calls_livekit_delete_room_twirp_endpoint() {
        let mock_server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/twirp/livekit.RoomService/DeleteRoom"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({})))
            .expect(1)
            .mount(&mock_server)
            .await;

        let service = DirectCallService::new(test_config(mock_server.uri()));

        let result = service.end_room("direct_call_abc123").await;

        assert!(
            result.is_ok(),
            "end_room should succeed: {:?}",
            result.err()
        );
    }

    #[tokio::test]
    async fn end_room_surfaces_livekit_error_response() {
        let mock_server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/twirp/livekit.RoomService/DeleteRoom"))
            .respond_with(ResponseTemplate::new(404).set_body_string("room not found"))
            .mount(&mock_server)
            .await;

        let service = DirectCallService::new(test_config(mock_server.uri()));

        let result = service.end_room("nonexistent_room").await;

        assert!(result.is_err());
    }
}
