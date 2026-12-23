//! HTTP layer (Actix): routes, DTOs, extractors, error-to-HTTP mapping, and the
//! OpenAPI documents. Depends on `common`, `domain`, and `app`; never on
//! `infra`.
//!
//! Handlers stay thin — extract, convert, call one use case, convert back — and
//! request/response DTOs live here, never domain entities. The surface is split
//! into `user` and `admin` so each maps to exactly one OpenAPI document.

pub mod admin;
pub mod authz;
pub mod error;
pub mod extractor;
pub mod health;
pub mod image_url;
pub mod middleware;
pub mod openapi;
pub mod user;
pub mod webhook;
pub mod ws;

pub use authz::{
    AdminAuthorized, Authorized, ManageAdmins, ManageStore, RequiredAdminPermission,
    RequiredPermission, UseWallet, ViewAdminProfile, ViewOwnProfile,
};
pub use error::{ApiError, ErrorCode, FieldError};
pub use extractor::{
    AuthenticatedAdmin, AuthenticatedUser, Idempotent, ValidatedJson, IDEMPOTENCY_KEY_HEADER,
};
pub use openapi::{AdminApiDoc, UserApiDoc};
