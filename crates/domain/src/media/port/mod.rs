//! Media ports: the storage provider and the repository.
//! Signatures speak domain types only.

pub mod media_repository;
pub mod media_storage;

pub use media_repository::MediaRepository;
pub use media_storage::{MediaStorage, UploadTicket};
