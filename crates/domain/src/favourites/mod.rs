//! The favourites bounded context: an account's personal bookmarks of other
//! users and of stores. A favourite is a bookmark only; it grants no call,
//! chat, order or customer-data access. Zero I/O; the port is implemented by
//! `infra`.

pub mod entity;
pub mod port;

pub use entity::{
    AddOutcome, FavouriteCategory, FavouriteCursor, FavouriteFilter, FavouriteRemoval,
    FavouriteView, NewFavourite, SubjectType,
};
pub use port::FavouriteRepository;
