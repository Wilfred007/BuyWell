//! The messaging bounded context: direct and group conversations, their
//! participants, and typed chronological messages.

pub mod entity;
pub mod port;
pub mod value_object;

pub use entity::{
    CallInstantProductOffer, ChatAssignment, ChatRequest, ChatRequestMessage, ChatRequestTarget,
    Conversation, ConversationKind, ConversationLastMessage, ConversationParticipant,
    ConversationPerson, ConversationReadState, ConversationStoreContext, ConversationSummary,
    InstantProductContext, InstantProductOffer, InstantProductOfferStatus, InstantServiceOffer,
    LocationSharingSession, LocationUpdate, Message, MessageAttachment, MessageReaction,
    MessageReceipt, MessageRevision, ReceiptStatus, TeamMemberWorkload, GROUP_PARTICIPANTS_IN_LIST,
};
pub use port::{
    BroadcastClaim, BroadcastDelivery, BroadcastReceipt, BroadcastRecipient, BroadcastWrite,
    CallInstantProductOfferRepository, ChatAssignmentRepository, ChatBroadcastRepository,
    ChatMoneyRepository, ChatRequestRepository, ChatTransferDeliveryRepository,
    ChatTransferPayload, ConversationRepository, DeliveryOutcome, InstantProductOfferRepository,
    InstantServiceOfferRepository, LocationSharingRepository, LocationUpdateStore, MessageDetail,
    MessageEngagementRepository, MessageMediaDetail, MessageRepository, MoneySentMessageDetail,
    NewDelivery, PaymentRequestMessageDetail, ReadAdvance, ReceiptRepository, RequestMoneyOutcome,
    RequestMoneyReceipt, TeamMemberStatusRepository,
};
pub use value_object::{
    AssignmentStatus, AssignmentType, AudioWaveform, ChatRequestStatus, ChatRequestTargetStatus,
    ConversationName, GeoCoordinate, ImageDimensions, LocationSharingStatus, MessageBody,
    MessageKind, OfferStatus, Reaction,
};

pub use port::{ProductCardDetail, ProductCardKind, ProductCardRepository, ProductCardStatus};
