//! Catalog use cases: listing keywords and managing a user's favourites.

pub mod discovery;
pub mod favourite_keyword;
pub mod list_favourite_keywords;
pub mod list_keywords;
pub mod testing;
pub mod unfavourite_keyword;

pub use discovery::{
    BrowseCatalog, KeywordPreferences, RecommendStores, RecordKeywordClick, SearchProducts,
    SuggestKeyword,
};
pub use favourite_keyword::{FavouriteKeyword, FavouriteKeywordCommand};
pub use list_favourite_keywords::ListFavouriteKeywords;
pub use list_keywords::ListKeywords;
pub use unfavourite_keyword::{UnfavouriteKeyword, UnfavouriteKeywordCommand};
