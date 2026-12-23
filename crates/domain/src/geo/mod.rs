//! The geo bounded context: addresses, regions, and coordinates.
//!
//! Follows the entity/value_object/invariant/service/port layout; subfolders
//! are added as the context is built.

pub mod entity;
pub mod port;
pub mod reference;

pub use entity::Address;
pub use port::AddressRepository;
pub use reference::{
    City, Lga, Page, PageRequest, Region, RegionReferenceQueries, State, REGION_DATASET_VERSION,
};
