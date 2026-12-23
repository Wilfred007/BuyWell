//! The [`MediaStorage`] port: issuing, verifying, and deleting uploads at
//! the underlying provider (Cloudflare Images or R2).

use crate::error::DomainError;
use crate::media::value_object::MediaKind;

/// A one-time upload ticket: the client uploads bytes directly to
/// `upload_url` (a Cloudflare Images direct-upload URL, or a presigned R2
/// `PUT` URL) — the server never buffers upload bytes for either provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UploadTicket {
    /// Opaque provider-specific reference to persist on the `Media` row: a
    /// Cloudflare image id, or an R2 object key.
    pub provider_ref: String,
    /// The one-time URL the client uploads directly to.
    pub upload_url: String,
}

/// Issues, verifies, and deletes media objects at their provider. One port,
/// two providers behind it — [`MediaKind`] is the dispatch key ([`Image`
/// routes to Cloudflare Images, `File` to R2](MediaKind)), not a separate
/// provider field on every call.
#[async_trait::async_trait]
pub trait MediaStorage: Send + Sync {
    /// Request a one-time upload ticket for a `content_type`-typed object of
    /// the given `kind`.
    ///
    /// # Errors
    /// [`DomainError::MediaProviderUnavailable`] if the provider could not be reached or
    /// returned an unexpected response — opaque, logged detail only (§5).
    async fn issue_upload(
        &self,
        kind: MediaKind,
        content_type: &str,
    ) -> Result<UploadTicket, DomainError>;

    /// Whether the object referenced by `provider_ref` actually exists at
    /// the provider yet. `Ok(false)` means "not there yet" (client hasn't
    /// uploaded, or the upload failed) — not an error; the caller decides
    /// what that means.
    ///
    /// # Errors
    /// [`DomainError::MediaProviderUnavailable`] on a provider communication failure.
    async fn verify(&self, kind: MediaKind, provider_ref: &str) -> Result<bool, DomainError>;

    /// The public delivery URL for an already-`Ready` object. Pure string
    /// construction — no network call, hence not `async`.
    fn public_url(&self, kind: MediaKind, provider_ref: &str) -> String;

    /// Delete the object at the provider.
    ///
    /// # Errors
    /// [`DomainError::MediaProviderUnavailable`] on a provider communication failure.
    async fn delete(&self, kind: MediaKind, provider_ref: &str) -> Result<(), DomainError>;
}
