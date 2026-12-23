//! Request and response bodies for the favourites endpoints. DTOs only: none
//! is a domain entity, and categories and display fields are never accepted
//! from the client.

use actix_web::body::BoxBody;
use actix_web::{HttpRequest, HttpResponse, Responder};
use chrono::{DateTime, SecondsFormat, Utc};
use kudicall_app::favourites::list_favourites::FavouritesPage;
use kudicall_domain::favourites::{
    AddOutcome, FavouriteCategory, FavouriteFilter, FavouriteView, SubjectType,
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use validator::Validate;

use crate::error::{ApiError, FieldError};
use crate::image_url::ImageUrls;
use crate::user::favourites::cursor::FavouriteCursorSigner;

fn rfc3339(at: DateTime<Utc>) -> String {
    at.to_rfc3339_opts(SecondsFormat::Millis, true)
}

/// Parse the `{subject_type}` path segment.
///
/// # Errors
/// `400 invalid_subject_type` unless it is `user` or `store`.
pub fn parse_subject_type(raw: &str) -> Result<SubjectType, ApiError> {
    SubjectType::parse(raw).ok_or_else(ApiError::invalid_subject_type)
}

/// Query parameters for `GET /v1/favourites`.
#[derive(Debug, Deserialize, Validate, ToSchema, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct FavouritesQuery {
    /// Narrow to one tab: `contacts`, `customers` or `kudibook`. Omit for All.
    #[schema(example = "contacts")]
    pub category: Option<String>,
    /// Narrow to `user` or `store`.
    #[schema(example = "user")]
    pub subject_type: Option<String>,
    /// Rows per page, 1 to 50. Defaults to 25.
    #[validate(range(min = 1, max = 50))]
    #[schema(example = 25)]
    pub limit: Option<u32>,
    /// The `page.next_cursor` of the previous page. Omit for the first page.
    /// Only valid for the same account and filters, and for 24 hours.
    #[schema(example = "djF8MTc5OTk5OTk5OTEyMzQ1Nnw.c2lnbmF0dXJl")]
    pub cursor: Option<String>,
}

impl FavouritesQuery {
    /// The filter the query asks for.
    ///
    /// # Errors
    /// `422` for an unknown `category`; `400 invalid_subject_type` for an
    /// unknown `subject_type`.
    pub fn filter(&self) -> Result<FavouriteFilter, ApiError> {
        let category = self
            .category
            .as_deref()
            .map(|raw| {
                FavouriteCategory::parse(raw).ok_or_else(|| {
                    ApiError::validation(vec![FieldError {
                        field: "category".to_string(),
                        message: "must be contacts, customers or kudibook".to_string(),
                    }])
                })
            })
            .transpose()?;
        let subject_type = self
            .subject_type
            .as_deref()
            .map(parse_subject_type)
            .transpose()?;
        Ok(FavouriteFilter {
            category,
            subject_type,
        })
    }
}

/// What a favourite points at, with display fields resolved at read time.
#[derive(Debug, Serialize, ToSchema)]
pub struct FavouriteSubjectResponse {
    /// `user` or `store`.
    #[serde(rename = "type")]
    #[schema(example = "store")]
    pub subject_type: String,
    /// The user's or store's id.
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub id: String,
    /// Display name, or `null` if the subject has none.
    #[schema(example = "Ada Fabrics")]
    pub name: Option<String>,
    /// A loadable image URL, or `null` if there is no public image. The key is
    /// always present.
    #[schema(example = "https://imagedelivery.net/acct/img_9f8e7d6c/public")]
    pub image_url: Option<String>,
    /// `true` for a store, `false` for a user.
    #[schema(example = true)]
    pub is_store: bool,
}

/// One favourite as the mobile list shows it.
#[derive(Debug, Serialize, ToSchema)]
pub struct FavouriteResponse {
    /// The favourite's own id.
    #[schema(example = "0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3c4d")]
    pub favourite_id: String,
    /// The user or store that was favourited.
    pub subject: FavouriteSubjectResponse,
    /// The tabs this favourite appears under, derived by the server. One or
    /// more of `contacts`, `customers`, `kudibook`.
    #[schema(example = json!(["contacts", "customers"]))]
    pub categories: Vec<String>,
    /// When it was first favourited (RFC 3339, UTC).
    #[schema(example = "2026-10-02T10:15:00.000Z")]
    pub created_at: String,
    /// When it was last favourited again; the list is sorted by this, newest
    /// first (RFC 3339, UTC).
    #[schema(example = "2026-10-02T10:15:00.000Z")]
    pub updated_at: String,
}

impl FavouriteResponse {
    /// Map a resolved favourite, turning the stored image reference into a URL.
    /// Stores have no image in this API yet, so their `image_url` is `null`.
    pub fn from_view(view: FavouriteView, images: &ImageUrls) -> Self {
        let is_store = view.subject_type == SubjectType::Store;
        let image_url = if is_store {
            None
        } else {
            images.profile_image(view.image_ref.as_deref())
        };
        Self {
            favourite_id: view.favourite_id.to_string(),
            subject: FavouriteSubjectResponse {
                subject_type: view.subject_type.as_str().to_string(),
                id: view.subject_id.to_string(),
                name: view.name,
                image_url,
                is_store,
            },
            categories: view
                .categories
                .iter()
                .map(|c| c.as_str().to_string())
                .collect(),
            created_at: rfc3339(view.created_at),
            updated_at: rfc3339(view.updated_at),
        }
    }
}

/// Cursor pagination state.
#[derive(Debug, Serialize, ToSchema)]
pub struct PageInfo {
    /// Pass as `cursor` to get the next page, or `null` on the last page.
    #[schema(example = "djF8MTc5OTk5OTk5OTEyMzQ1Nnw.c2lnbmF0dXJl")]
    pub next_cursor: Option<String>,
    /// `true` when another page exists.
    #[schema(example = false)]
    pub has_more: bool,
}

/// The rows and paging state of one page.
#[derive(Debug, Serialize, ToSchema)]
pub struct FavouritesData {
    /// The favourites, newest first.
    pub items: Vec<FavouriteResponse>,
    /// Paging state.
    pub page: PageInfo,
}

/// One page of the caller's favourites.
#[derive(Debug, Serialize, ToSchema)]
pub struct FavouritesListResponse {
    /// The page.
    pub data: FavouritesData,
}

impl FavouritesListResponse {
    /// Build the response, signing the next cursor for this owner and filter.
    pub fn from_page(
        page: FavouritesPage,
        images: &ImageUrls,
        signer: &FavouriteCursorSigner,
        owner: kudicall_common::UserId,
        filter: &FavouriteFilter,
        now: DateTime<Utc>,
    ) -> Self {
        let has_more = page.next.is_some();
        let next_cursor = page
            .next
            .as_ref()
            .map(|position| signer.encode(owner, filter, position, now));
        Self {
            data: FavouritesData {
                items: page
                    .items
                    .into_iter()
                    .map(|v| FavouriteResponse::from_view(v, images))
                    .collect(),
                page: PageInfo {
                    next_cursor,
                    has_more,
                },
            },
        }
    }
}

/// The result of favouriting a user or store.
#[derive(Debug, Serialize, ToSchema)]
pub struct FavouriteAddedResponse {
    /// Always `true`.
    #[schema(example = true)]
    pub favourited: bool,
    /// The saved favourite.
    pub favourite: FavouriteResponse,
}

/// The `PUT` response: `201 Created` for a new favourite, `200 OK` when it
/// already existed and was refreshed.
pub struct FavouriteSaved {
    body: FavouriteAddedResponse,
    created: bool,
}

impl FavouriteSaved {
    /// Build from the use case's outcome.
    pub fn new(outcome: AddOutcome, images: &ImageUrls) -> Self {
        Self {
            created: outcome.created,
            body: FavouriteAddedResponse {
                favourited: true,
                favourite: FavouriteResponse::from_view(outcome.view, images),
            },
        }
    }
}

impl Responder for FavouriteSaved {
    type Body = BoxBody;

    fn respond_to(self, _req: &HttpRequest) -> HttpResponse<Self::Body> {
        if self.created {
            HttpResponse::Created().json(self.body)
        } else {
            HttpResponse::Ok().json(self.body)
        }
    }
}

/// The result of removing a favourite.
#[derive(Debug, Serialize, ToSchema)]
pub struct FavouriteRemovedResponse {
    /// Always `false`.
    #[schema(example = false)]
    pub favourited: bool,
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;
    use kudicall_common::FavouriteId;
    use uuid::Uuid;

    use super::*;

    fn view(subject_type: SubjectType, image_ref: Option<&str>) -> FavouriteView {
        let at = Utc.timestamp_opt(1_800_000_000, 0).unwrap();
        FavouriteView {
            favourite_id: FavouriteId::generate(),
            subject_type,
            subject_id: Uuid::new_v4(),
            name: Some("Chinwe Okafor".to_string()),
            image_ref: image_ref.map(str::to_string),
            categories: vec![FavouriteCategory::Contacts, FavouriteCategory::Customers],
            created_at: at,
            updated_at: at,
        }
    }

    fn images() -> ImageUrls {
        ImageUrls::new("https://cdn.test/acct")
    }

    #[test]
    fn a_user_favourite_serialises_to_the_handoff_shape() {
        let resp = FavouriteResponse::from_view(view(SubjectType::User, Some("img_1")), &images());
        let json = serde_json::to_value(&resp).unwrap();
        assert_eq!(json["subject"]["type"], "user");
        assert_eq!(json["subject"]["is_store"], false);
        assert_eq!(json["subject"]["name"], "Chinwe Okafor");
        assert_eq!(
            json["subject"]["image_url"],
            "https://cdn.test/acct/img_1/public"
        );
        assert_eq!(
            json["categories"],
            serde_json::json!(["contacts", "customers"])
        );
        assert_eq!(json["created_at"], "2027-01-15T08:00:00.000Z");
    }

    #[test]
    fn a_user_without_an_image_gets_a_null_url_key() {
        let resp = FavouriteResponse::from_view(view(SubjectType::User, None), &images());
        let json = serde_json::to_value(&resp).unwrap();
        assert!(json["subject"]
            .as_object()
            .unwrap()
            .contains_key("image_url"));
        assert!(json["subject"]["image_url"].is_null());
    }

    #[test]
    fn a_store_favourite_is_flagged_and_has_no_image_url() {
        let resp =
            FavouriteResponse::from_view(view(SubjectType::Store, Some("ignored")), &images());
        assert!(resp.subject.is_store);
        assert!(resp.subject.image_url.is_none());
    }

    #[test]
    fn the_query_parses_filters_and_rejects_unknown_values() {
        let q = |category: Option<&str>, subject_type: Option<&str>| FavouritesQuery {
            category: category.map(str::to_string),
            subject_type: subject_type.map(str::to_string),
            limit: None,
            cursor: None,
        };
        let f = q(Some("customers"), Some("user")).filter().unwrap();
        assert_eq!(f.category, Some(FavouriteCategory::Customers));
        assert_eq!(f.subject_type, Some(SubjectType::User));
        assert_eq!(q(None, None).filter().unwrap(), FavouriteFilter::default());
        assert!(q(Some("all"), None).filter().is_err());
        assert!(q(None, Some("product")).filter().is_err());
    }

    #[test]
    fn subject_type_in_the_path_must_be_user_or_store() {
        assert!(parse_subject_type("user").is_ok());
        assert!(parse_subject_type("store").is_ok());
        assert!(parse_subject_type("User").is_err());
        assert!(parse_subject_type("product").is_err());
    }
}
