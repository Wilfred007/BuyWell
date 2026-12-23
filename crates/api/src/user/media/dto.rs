//! DTOs for the media endpoints (`/v1/media/*`).

use actix_web::body::BoxBody;
use actix_web::{HttpRequest, HttpResponse, Responder};
use kudicall_app::media::{CreateMediaCommand, CreateMediaReceipt};
use kudicall_common::UserId;
use kudicall_domain::media::{Media, MediaKind};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use validator::Validate;

/// Which provider a new media object will be stored with.
#[derive(Debug, Clone, Copy, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum MediaKindDto {
    /// A photo, stored with Cloudflare Images.
    Image,
    /// Any other file, stored in R2.
    File,
}

impl From<MediaKindDto> for MediaKind {
    fn from(dto: MediaKindDto) -> Self {
        match dto {
            MediaKindDto::Image => MediaKind::Image,
            MediaKindDto::File => MediaKind::File,
        }
    }
}

/// Request to issue an upload ticket for a new media object.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct CreateMediaRequest {
    /// `image` or `file`.
    pub kind: MediaKindDto,
    /// The MIME type of the object the caller intends to upload.
    #[validate(length(min = 1, max = 255))]
    #[schema(example = "image/png")]
    pub content_type: String,
}

/// Converts the create-media DTO into the use-case command, given the
/// caller's own id.
pub fn to_create_media_command(req: CreateMediaRequest, owner_id: UserId) -> CreateMediaCommand {
    CreateMediaCommand {
        owner_id,
        kind: req.kind.into(),
        content_type: req.content_type,
    }
}

/// An issued upload ticket: the caller uploads directly to `upload_url`,
/// then calls confirm.
#[derive(Debug, Serialize, ToSchema)]
pub struct CreateMediaResponse {
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub media_id: String,
    #[schema(example = "https://upload.example/direct-upload-token")]
    pub upload_url: String,
}

impl From<CreateMediaReceipt> for CreateMediaResponse {
    fn from(r: CreateMediaReceipt) -> Self {
        Self {
            media_id: r.media_id.to_string(),
            upload_url: r.upload_url,
        }
    }
}

/// Wraps [`CreateMediaResponse`] for the create endpoint only, which
/// responds **201 Created**. Mirrors `AddressCreated`.
pub struct MediaCreated(pub CreateMediaResponse);

impl Responder for MediaCreated {
    type Body = BoxBody;

    fn respond_to(self, _req: &HttpRequest) -> HttpResponse<Self::Body> {
        HttpResponse::Created().json(self.0)
    }
}

/// One of the caller's own media objects.
#[derive(Debug, Serialize, ToSchema)]
pub struct MediaResponse {
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub media_id: String,
    #[schema(example = "image")]
    pub kind: String,
    #[schema(example = "ready")]
    pub status: String,
    #[schema(example = "https://imagedelivery.net/acct/img-abc/public")]
    pub url: Option<String>,
}

impl From<Media> for MediaResponse {
    fn from(m: Media) -> Self {
        Self {
            media_id: m.id.to_string(),
            kind: m.kind.as_str().to_string(),
            status: m.status.as_str().to_string(),
            url: m.url,
        }
    }
}

/// Acknowledges a media object was deleted.
#[derive(Debug, Serialize, ToSchema)]
pub struct DeleteMediaResponse {
    pub deleted: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn to_create_media_command_carries_owner_and_maps_kind() {
        let owner_id = UserId::generate();
        let cmd = to_create_media_command(
            CreateMediaRequest {
                kind: MediaKindDto::Image,
                content_type: "image/png".to_string(),
            },
            owner_id,
        );
        assert_eq!(cmd.owner_id, owner_id);
        assert_eq!(cmd.kind, MediaKind::Image);
        assert_eq!(cmd.content_type, "image/png");
    }
}
