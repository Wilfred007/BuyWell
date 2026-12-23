//! DTOs for the catalog keyword endpoints (`/v1/keywords/*`).

use kudicall_domain::catalog::Keyword;
use serde::Serialize;
use utoipa::ToSchema;

/// A catalog keyword.
#[derive(Debug, Serialize, ToSchema)]
pub struct KeywordResponse {
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub id: String,
    #[schema(example = "Jollof Rice")]
    pub name: String,
    #[schema(example = "Nigerian rice dishes")]
    pub description: Option<String>,
    #[schema(example = "🍚")]
    pub icon: Option<String>,
}

impl From<Keyword> for KeywordResponse {
    fn from(k: Keyword) -> Self {
        Self {
            id: k.id.to_string(),
            name: k.name,
            description: k.description,
            icon: k.icon,
        }
    }
}

/// A list of keywords.
#[derive(Debug, Serialize, ToSchema)]
pub struct ListKeywordsResponse {
    pub keywords: Vec<KeywordResponse>,
}

/// Whether a keyword is now favourited by the caller.
#[derive(Debug, Serialize, ToSchema)]
pub struct FavouriteStatusResponse {
    pub favourited: bool,
}
