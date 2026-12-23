//! Value objects for the messaging bounded context.

pub mod assignment_status;
pub mod assignment_type;
pub mod audio_waveform;
pub mod chat_request_status;
pub mod chat_request_target_status;
pub mod conversation_name;
pub mod geo_coordinate;
pub mod image_dimensions;
pub mod location_sharing_status;
pub mod message_body;
pub mod message_kind;
pub mod offer_status;
pub mod reaction;

pub use assignment_status::AssignmentStatus;
pub use assignment_type::AssignmentType;
pub use audio_waveform::AudioWaveform;
pub use chat_request_status::ChatRequestStatus;
pub use chat_request_target_status::ChatRequestTargetStatus;
pub use conversation_name::ConversationName;
pub use geo_coordinate::GeoCoordinate;
pub use image_dimensions::ImageDimensions;
pub use location_sharing_status::LocationSharingStatus;
pub use message_body::MessageBody;
pub use message_kind::MessageKind;
pub use offer_status::OfferStatus;
pub use reaction::Reaction;
