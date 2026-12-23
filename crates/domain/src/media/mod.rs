//! The media bounded context: owner-scoped uploads backed by Cloudflare
//! Images (photos) and R2 (any other file) behind one [`MediaStorage`] port.
//! See `artifacts/specs/2026-08-05-media.md` for the full design and its
//! explicit non-goals.

pub mod entity;
pub mod port;
pub mod value_object;

pub use entity::{Media, MediaStatus};
pub use port::{MediaRepository, MediaStorage, UploadTicket};
pub use value_object::{ContentType, MediaKind};
