//! The shared `DomainError` enum. Domain operations return this; it never
//! carries HTTP status codes or SQL error types. Variants are
//! added per bounded context as invariants and services are built; these are
//! the identity (phone→OTP auth) variants. `api` maps each to an HTTP status.

use kudicall_common::{Currency, Money, MoneyError};

use crate::commerce::value_object::OrderStatus;

/// A domain-level failure: an invariant was violated or input was invalid.
/// Structured and matchable so callers can act on the specific cause; messages
/// are generic and safe to log (they never contain a raw OTP code or phone).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DomainError {
    /// The supplied phone number was not a valid E.164 number.
    #[error("invalid phone number")]
    InvalidPhoneNumber,
    /// The supplied email address was not a valid address.
    #[error("invalid email")]
    InvalidEmail,
    /// The supplied password did not meet the strength policy (length).
    #[error("password does not meet the strength policy")]
    WeakPassword,
    /// The supplied transaction PIN was not numeric digits of the required length.
    #[error("invalid pin format")]
    InvalidPin,
    /// The user has no transaction PIN set.
    #[error("transaction pin not set")]
    PinNotSet,
    /// The user already has a PIN; changing it requires the OTP reset flow.
    #[error("transaction pin already set")]
    PinAlreadySet,
    /// The PIN did not match.
    #[error("incorrect transaction pin")]
    PinIncorrect,
    /// Too many wrong PINs; verification is refused until `until`.
    #[error("transaction pin locked")]
    PinLocked {
        /// When the lock lifts.
        until: chrono::DateTime<chrono::Utc>,
    },
    /// A PIN reset was attempted without a verified reset OTP (or it expired).
    #[error("transaction pin reset not authorised")]
    PinResetNotAuthorized,
    /// The supplied URL was not a valid `http(s)` address.
    #[error("invalid url")]
    InvalidUrl,
    /// The supplied OTP was not the expected format (six numeric digits).
    #[error("invalid otp format")]
    InvalidOtpFormat,
    /// The OTP challenge is past its expiry instant.
    #[error("otp has expired")]
    OtpExpired,
    /// The OTP challenge was already consumed (single-use).
    #[error("otp already used")]
    OtpConsumed,
    /// The OTP challenge has no verification attempts remaining.
    #[error("too many incorrect attempts")]
    OtpMaxAttempts,
    /// The supplied OTP code did not match the challenge.
    #[error("otp does not match")]
    OtpMismatch,
    /// A presented access token failed verification (bad signature, expired,
    /// wrong algorithm, or unparseable claims). Opaque and generic: the reason is
    /// never surfaced to the client (the api maps this to a uniform 401).
    #[error("invalid access token")]
    InvalidAccessToken,
    /// An underlying storage/adapter operation failed. Opaque and generic: the
    /// detail is for logs only (never shown to a client), so a leaked SQLSTATE
    /// or connection error cannot reach the domain as a matchable case. Infra
    /// maps `sqlx::Error` and similar to this at the adapter boundary (§5).
    #[error("storage error")]
    Storage(String),
    /// A media provider (Cloudflare Images or R2) could not be reached or
    /// refused the request. Distinct from `Storage` so the api can answer 502
    /// ("upstream failed, retry") instead of 500 ("we have a bug"). Detail is
    /// for logs only.
    #[error("media provider unavailable")]
    MediaProviderUnavailable(String),
    /// A reference-data page was zero, empty, or exceeded the fixed maximum.
    #[error("invalid reference-data pagination")]
    InvalidReferencePagination,
    /// The referenced Nigerian geopolitical region does not exist.
    #[error("region not found")]
    RegionNotFound,
    /// The referenced Nigerian state does not exist.
    #[error("state not found")]
    StateNotFound,
    /// The referenced Nigerian local government area does not exist.
    #[error("local government area not found")]
    LgaNotFound,
    /// The referenced Nigerian city does not exist.
    #[error("city not found")]
    CityNotFound,
    /// The supplied date of birth was unparseable or in the future.
    #[error("invalid date of birth")]
    InvalidDateOfBirth,
    /// The supplied phone hash was not a well-formed 64-character hex digest.
    #[error("invalid phone hash")]
    InvalidPhoneHash,
    /// The supplied contact circle name was empty or too long.
    #[error("invalid circle name")]
    InvalidCircleName,
    /// The referenced contact circle does not exist.
    #[error("contact circle not found")]
    CircleNotFound,
    /// The acting user is not a member of this contact circle.
    #[error("not a member of this contact circle")]
    NotCircleMember,
    /// The acting member's role does not permit this action (only `Admin`/
    /// `Moderator` may add members).
    #[error("insufficient role in this contact circle")]
    InsufficientCircleRole,
    /// The contact circle already holds its maximum number of members.
    #[error("contact circle is at capacity")]
    CircleCapacityExceeded,
    /// The supplied push token was empty or too long.
    #[error("invalid push token")]
    InvalidPushToken,
    /// The supplied device identifier was empty or too long.
    #[error("invalid device identifier")]
    InvalidDeviceIdentifier,
    /// The referenced device token does not exist, or does not belong to the
    /// acting user. No separate ownership check — the repository query is
    /// scoped by both, so a mismatch and a missing row look identical.
    #[error("device token not found")]
    DeviceTokenNotFound,
    /// A push notification could not be delivered. Opaque and generic: the
    /// detail is for logs only, mirroring `Storage`.
    #[error("push delivery failed")]
    PushDeliveryFailed(String),
    /// The referenced address does not exist, or does not belong to the
    /// acting user. No separate ownership check — the repository query is
    /// scoped by both, so a mismatch and a missing row look identical.
    #[error("address not found")]
    AddressNotFound,
    /// The referenced user category does not exist, or does not belong to
    /// the acting user. No separate ownership check — the repository query
    /// is scoped by both, so a mismatch and a missing row look identical.
    #[error("category not found")]
    UserCategoryNotFound,
    /// The supplied conversation name was empty or too long.
    #[error("invalid conversation name")]
    InvalidConversationName,
    /// The supplied message body was empty (or all whitespace) or too long.
    #[error("invalid message")]
    InvalidMessageBody,
    /// An image's reported width or height was zero or over the maximum.
    #[error("invalid image dimensions")]
    InvalidImageDimensions,
    /// A caption was over the maximum length.
    #[error("invalid caption")]
    InvalidCaption,
    /// A voice-note waveform was empty or had too many samples.
    #[error("invalid waveform")]
    InvalidWaveform,
    /// The referenced message does not exist in the acting user's visible
    /// conversation scope.
    #[error("message not found")]
    MessageNotFound,
    /// A user tried to block themselves.
    #[error("you cannot block yourself")]
    CannotBlockSelf,
    /// A user tried to favourite themselves.
    #[error("you cannot favourite yourself")]
    FavouriteSelf,
    /// The favourite target does not exist, or is not available to the caller.
    /// One variant for every ineligible case, so a caller cannot probe which
    /// accounts or stores exist, are suspended, or have blocked them.
    #[error("favourite subject not found")]
    FavouriteSubjectNotFound,
    /// The favourite target exists but the caller may not favourite it.
    #[error("favourite subject not visible")]
    FavouriteSubjectNotVisible,
    /// The caller made too many favourite changes in the last minute.
    #[error("too many favourite changes")]
    FavouriteRateLimited,
    /// An `Idempotency-Key` was reused for a different favourite request.
    #[error("idempotency key reused with a different request")]
    FavouriteIdempotencyKeyReused,
    /// A presence lookup was refused: the viewer has no conversation with the
    /// target. One variant with no detail, so a caller cannot probe which
    /// accounts exist or are active.
    #[error("presence lookup not permitted")]
    PresenceNotPermitted,
    /// A delivery acknowledgement was refused: empty batch, a message outside
    /// the conversation, or one the acknowledging account sent itself. One
    /// variant on purpose, so a caller cannot probe which ids exist.
    #[error("delivery acknowledgement rejected")]
    ReceiptRejected,
    /// The supplied or persisted message content kind is not supported.
    #[error("invalid message kind")]
    InvalidMessageKind,
    /// A reply or forward relationship violates its conversation/visibility
    /// invariant.
    #[error("invalid message relation")]
    InvalidMessageRelation,
    /// A reaction is empty or exceeds its scalar/byte bounds.
    #[error("invalid reaction")]
    InvalidReaction,
    /// The sender attempted to edit a message after the permitted window.
    #[error("message edit window has expired")]
    MessageEditWindowExpired,
    /// The requested mutation is not allowed for a soft-deleted message.
    #[error("message is deleted")]
    MessageDeleted,
    /// The requested participant set is invalid: a direct conversation
    /// needs exactly two distinct users, or a group conversation ended up
    /// with fewer than two after deduplication.
    #[error("invalid conversation participants")]
    InvalidParticipants,
    /// The conversation already holds its maximum number of participants.
    #[error("conversation is at capacity")]
    GroupCapacityExceeded,
    /// The referenced conversation does not exist, or the acting user is not
    /// one of its participants. No separate ownership check — the
    /// repository query is scoped by both, so a mismatch and a missing row
    /// look identical.
    #[error("conversation not found")]
    ConversationNotFound,
    /// A chat-assignment transition was attempted that
    /// [`crate::messaging::value_object::AssignmentStatus::can_transition_to`]
    /// forbids — e.g. transferring an already-resolved assignment.
    #[error("cannot transition chat assignment from {from:?} to {to:?}")]
    InvalidChatAssignmentTransition {
        /// The assignment's current status.
        from: crate::messaging::value_object::AssignmentStatus,
        /// The status the caller tried to move it to.
        to: crate::messaging::value_object::AssignmentStatus,
    },
    /// The conversation has no active assignment (transfer/unassign/resolve
    /// all require one).
    #[error("conversation is not currently assigned")]
    ChatNotAssigned,
    /// The conversation already has an active assignment — assign a fresh
    /// team member with `transfer`, not `assign`. Legacy did not enforce
    /// this (a second manual assign call could silently create two active
    /// rows for one conversation); this rebuild closes that gap.
    #[error("conversation is already assigned")]
    ChatAlreadyAssigned,
    /// The acting team member's role does not permit this chat-management
    /// action (assign/transfer/unassign/resolve/view team workload).
    #[error("insufficient role to manage this chat")]
    InsufficientChatManagementRole,
    /// The proposed assignee is not a member of this store's team, so
    /// cannot be assigned or transferred a conversation.
    #[error("assignee is not a member of this store's team")]
    NotAStoreTeamMember,
    /// A latitude/longitude pair fell outside the valid ranges (-90..=90,
    /// -180..=180).
    #[error("invalid geographic coordinate")]
    InvalidCoordinate,
    /// A user tried to start a location-sharing session with themselves.
    #[error("cannot share location with yourself")]
    CannotShareLocationWithSelf,
    /// The referenced location-sharing session does not exist, or the
    /// acting user is neither its sharer nor its recipient. No separate
    /// ownership check — the repository query is scoped by both, so a
    /// mismatch and a missing row look identical.
    #[error("location sharing session not found")]
    LocationSharingSessionNotFound,
    /// A location-sharing status transition was attempted that
    /// [`crate::messaging::value_object::LocationSharingStatus::can_transition_to`]
    /// forbids — e.g. resuming an already-ended session.
    #[error("cannot transition location sharing session from {from:?} to {to:?}")]
    InvalidLocationSharingTransition {
        /// The session's current status.
        from: crate::messaging::value_object::LocationSharingStatus,
        /// The status the caller tried to move it to.
        to: crate::messaging::value_object::LocationSharingStatus,
    },
    /// A location update was posted to a session that has expired
    /// (`expires_at` is in the past).
    #[error("location sharing session has expired")]
    LocationSharingSessionExpired,
    /// A location update was posted to a session that is not currently
    /// `Active` (it is paused, or already ended).
    #[error("location sharing session is not active")]
    LocationSharingSessionNotActive,
    /// An instant-product or instant-service offer's name was empty (after
    /// trimming) or longer than 200 characters.
    #[error("invalid instant offer name")]
    InvalidInstantOfferName,
    /// The referenced instant-product offer does not exist, or the acting
    /// user is not a participant of its conversation. No separate ownership
    /// check — the repository query is scoped by both, so a mismatch and a
    /// missing row look identical.
    #[error("instant product offer not found")]
    InstantProductOfferNotFound,
    /// The referenced instant-service offer does not exist, or the acting
    /// user is not a participant of its conversation. No separate ownership
    /// check — the repository query is scoped by both, so a mismatch and a
    /// missing row look identical.
    #[error("instant service offer not found")]
    InstantServiceOfferNotFound,
    /// An instant-offer status transition was attempted that
    /// [`crate::messaging::value_object::OfferStatus::can_transition_to`]
    /// forbids — e.g. responding to an already-responded-to offer.
    #[error("cannot transition instant offer from {from:?} to {to:?}")]
    InvalidInstantOfferTransition {
        /// The offer's current status.
        from: crate::messaging::value_object::OfferStatus,
        /// The status the caller tried to move it to.
        to: crate::messaging::value_object::OfferStatus,
    },
    /// A team member tried to record a sale against an instant-product
    /// offer the recipient has not accepted.
    #[error("instant product offer has not been accepted")]
    InstantOfferNotAccepted,
    /// A chat request was built with neither a keyword nor a store category
    /// to match against.
    #[error("a chat request needs a keyword or a category")]
    ChatRequestTargetSelectorRequired,
    /// A chat request was built with both a keyword and a store category —
    /// a request matches exactly one.
    #[error("a chat request cannot match both a keyword and a category")]
    ChatRequestTargetSelectorConflict,
    /// The referenced chat request does not exist, or does not belong to
    /// the acting user. No separate ownership check — the repository query
    /// is scoped by both, so a mismatch and a missing row look identical.
    #[error("chat request not found")]
    ChatRequestNotFound,
    /// A chat request transition was attempted (accept) that requires
    /// `Pending`, but the request is already `Assigned`.
    #[error("chat request is not pending")]
    ChatRequestNotPending,
    /// A chat request has passed `expires_at` without being accepted.
    #[error("chat request has expired")]
    ChatRequestExpired,
    /// A store tried to accept or decline a chat request it is not an
    /// eligible (still-`Pending`) target of — never notified, or already
    /// responded, or lost the accept race to another store.
    #[error("this store is not an eligible target for this chat request")]
    ChatRequestTargetNotEligible,
    /// A target's response was recorded when it was not `Pending` (already
    /// responded, either directly or by losing an accept race).
    #[error("this store has already responded to this chat request")]
    ChatRequestTargetNotPending,
    /// A call-context instant-product offer cannot target its sender.
    #[error("cannot offer a product to yourself")]
    InstantProductSelfOffer,
    /// Only the named recipient may respond to a call-context instant-product
    /// offer.
    #[error("only the offer recipient may respond")]
    InstantProductRecipientOnly,
    /// Pending is not a valid response action.
    #[error("invalid instant-product response")]
    InvalidInstantProductResponse,
    /// The call-context offer already has a terminal response.
    #[error("instant-product offer already responded")]
    InstantProductAlreadyResponded,
    /// The call-context instant-product offer does not exist. Distinct from
    /// [`DomainError::InstantProductOfferNotFound`]'s chat-context sibling —
    /// see `CallInstantProductOffer`'s own doc comment for why these are two
    /// separate, independently-built concepts rather than one.
    #[error("call instant-product offer not found")]
    CallInstantProductOfferNotFound,
    /// LiveKit's webhook signature, body hash, or JSON payload was invalid.
    #[error("invalid LiveKit webhook")]
    InvalidLiveKitWebhook,

    // ── Wallet / ledger (Phase 6) ───────────────────────────────────────────
    /// An account does not hold enough for the requested debit. Raised by the
    /// non-negative invariant for the account kinds that may not go negative
    /// (`UserWallet`, `Escrow`); `balance` is the balance *before* the movement.
    #[error("insufficient funds: balance {balance}, required {required}")]
    InsufficientFunds {
        /// The balance available before the movement.
        balance: Money,
        /// The amount the movement needed.
        required: Money,
    },

    /// A ledger transaction's debits did not equal its credits.
    ///
    /// This is a **bug in us, not a client error**: nothing a caller sends can
    /// legitimately produce one, because every transaction is built through a
    /// service that balances its own legs. `api` must map it to 500 and it
    /// should page.
    #[error("ledger transaction does not balance: debits {debits}, credits {credits}")]
    UnbalancedTransaction {
        /// The sum of the debit legs.
        debits: Money,
        /// The sum of the credit legs.
        credits: Money,
    },

    /// Two amounts in different currencies met without an explicit conversion
    ///. Carries both so the caller can report which pair.
    #[error("currency mismatch: {left} vs {right}")]
    CurrencyMismatch {
        /// The left-hand currency.
        left: Currency,
        /// The right-hand currency.
        right: Currency,
    },

    /// A ledger entry carried a zero or negative amount. Direction expresses
    /// the sign in double-entry bookkeeping, so an entry's amount is always
    /// strictly positive.
    #[error("ledger entry amount must be strictly positive")]
    NonPositiveEntryAmount,

    /// A ledger transaction had fewer than two entries. Money always moves
    /// between at least two accounts; a one-legged transaction cannot balance.
    #[error("ledger transaction needs at least two entries")]
    TooFewEntries,

    /// An amount carried more than the four decimal places the `NUMERIC(20,4)`
    /// money columns hold. Defence in depth: `Money` rejects this at
    /// construction, and the invariant re-checks it at transaction assembly.
    #[error("money amount exceeds four decimal places")]
    MoneyScaleExceeded,

    /// An entry's currency did not match the currency of the account it posts
    /// against. Distinct from [`DomainError::CurrencyMismatch`], which is about
    /// two amounts; this is about an amount and an account.
    #[error("entry currency does not match the account currency")]
    AccountCurrencyMismatch,

    /// A movement was attempted against a closed or suspended ledger account.
    #[error("ledger account is not active")]
    InactiveAccount,

    /// A ledger account of the wrong kind was supplied for a leg — for example
    /// a user wallet where the escrow leg belongs. Prevents a purchase from
    /// silently crediting the wrong sort of account.
    #[error("unexpected ledger account kind for this leg")]
    UnexpectedAccountKind,

    /// A purchase's fee was larger than its gross amount, which would make the
    /// escrow leg negative.
    #[error("fee exceeds the gross amount")]
    FeeExceedsGross,

    /// A transfer named the same account as both source and destination. It
    /// would balance trivially while moving nothing, so it is rejected rather
    /// than written to the ledger as noise.
    #[error("cannot transfer to the same account")]
    SelfTransfer,

    /// A user cannot address a payment request to themselves.
    #[error("cannot request money from yourself")]
    CannotRequestMoneyFromSelf,

    /// A payment request must ask for a strictly positive amount.
    #[error("payment request amount must be strictly positive")]
    NonPositivePaymentRequestAmount,

    /// A reversal was attempted against a transaction that is not posted. Money
    /// that never left is *archived*, not compensated — compensating an unposted
    /// transaction would invent a movement that never happened.
    #[error("only a posted transaction can be reversed")]
    CannotReverseUnposted,

    /// A balance snapshot was handed an entry sequence at or below its
    /// high-water mark: either a replay or an out-of-order application. Applying
    /// it would double-count, which is exactly how a homegrown ledger's
    /// snapshot drifts from its entries.
    #[error("balance snapshot sequence is stale or replayed")]
    StaleSnapshotSequence,

    /// A ledger account referenced by an entry does not exist.
    #[error("ledger account not found")]
    AccountNotFound,

    /// A transaction status transition that the lifecycle does not permit — for
    /// example posting an already-posted transaction, or archiving a posted one.
    #[error("invalid ledger transaction status transition")]
    InvalidStatusTransition,

    /// A funding reference was empty. The reference is ours to generate, so an
    /// empty one is our bug, not a client's.
    #[error("invalid funding reference")]
    InvalidFundingReference,

    /// A Stellar account id was not a well-shaped `G…` public key.
    #[error("invalid stellar address")]
    InvalidStellarAddress,

    /// A Stellar transaction hash was not 64 lowercase hex characters.
    #[error("invalid stellar transaction hash")]
    InvalidStellarTxHash,

    /// A Stellar memo had an unknown type, a missing value, or an id outside
    /// the unsigned 64-bit range.
    #[error("invalid stellar memo")]
    InvalidStellarMemo,

    /// A Stellar asset code was not 1 to 12 alphanumeric characters.
    #[error("invalid stellar asset")]
    InvalidStellarAsset,

    /// An observed Stellar payment was internally inconsistent — a
    /// non-positive amount, more than seven decimal places, or an operation
    /// index outside the stored range.
    #[error("invalid stellar payment")]
    InvalidStellarPayment,

    /// A provider reported a payment against a reference we have no record of
    /// asking for. Crediting it would mean guessing whose money it is.
    #[error("no funding intent for reference {reference}")]
    UnknownFundingReference {
        /// The reference the provider named.
        reference: String,
    },

    /// A provider reported an amount the user never asked to pay. Crediting it
    /// anyway would mean the figure on the screen and the figure in the ledger
    /// came from different places.
    #[error("funding amount mismatch: expected {expected}, provider reported {reported}")]
    FundingAmountMismatch {
        /// What the funding intent recorded.
        expected: kudicall_common::Money,
        /// What the provider's payload claimed.
        reported: kudicall_common::Money,
    },

    /// A provider reported a disbursement outcome against a reference we have
    /// no record of dispatching. Settling or compensating it would mean
    /// guessing whose withdrawal it is.
    #[error("no dispatched withdrawal for reference {reference}")]
    UnknownPayoutReference {
        /// The reference the provider named.
        reference: String,
    },

    /// A webhook's signature did not verify. The request did not come from the
    /// provider, or did not arrive as they sent it.
    #[error("webhook signature verification failed")]
    InvalidWebhookSignature,

    /// A webhook body could not be read as the event it claims to be.
    #[error("malformed webhook payload")]
    MalformedWebhookPayload,

    /// A payout destination was not a well-formed Nigerian bank account: a
    /// three-digit NIP bank code and a ten-digit NUBAN account number.
    #[error("invalid payout destination")]
    InvalidPayoutDestination,

    /// Money was divided by zero.
    ///
    /// No ledger path divides money — the domain only adds and subtracts — so
    /// reaching this is a defect. The variant exists so the [`MoneyError`]
    /// conversion is *total and honest*: the alternative is folding an
    /// arithmetic fault into an unrelated variant, which would misreport the
    /// cause in the one place a misreport is most expensive.
    #[error("money divided by zero")]
    MoneyDivideByZero,

    // ── Catalog / media (Phase 15) ──────────────────────────────────────────
    /// The referenced keyword does not exist, or is not currently active.
    #[error("keyword not found")]
    KeywordNotFound,
    /// The referenced store category does not exist or is inactive, so a
    /// keyword suggestion cannot safely be queued against it.
    #[error("keyword suggestion category not found")]
    KeywordSuggestionCategoryNotFound,
    /// Image similarity search is not configured in this deployment. The
    /// route remains explicit rather than silently pretending a text search
    /// used the supplied image.
    #[error("image search unavailable")]
    ImageSearchUnavailable,
    /// The supplied content type is not accepted for this media kind (image
    /// upload with a non-allowlisted MIME type).
    #[error("unsupported content type for this media kind")]
    UnsupportedContentType,
    /// The referenced media object does not exist, or does not belong to the
    /// acting user. No separate ownership check — the repository query is
    /// scoped by both, so a mismatch and a missing row look identical.
    #[error("media not found")]
    MediaNotFound,
    /// The media object is not `Pending` (already confirmed) — confirm is
    /// not idempotent-by-design.
    #[error("media is not pending confirmation")]
    MediaNotPending,
    /// The media object exists but has not completed provider confirmation.
    #[error("media is not ready")]
    MediaNotReady,
    /// The provider could not confirm the upload exists yet (the client
    /// called confirm before actually uploading, or the upload failed).
    #[error("upload not found at the provider")]
    UploadNotFound,

    // ── Commerce: Store, team, Product (Phase 11, slice 1) ──────────────────
    /// A store's weekly hours did not contain exactly one entry per weekday,
    /// contained a duplicate weekday, or had a day with only one of
    /// `open_time`/`close_time` set.
    #[error("invalid store hours")]
    InvalidStoreHours,
    /// A product's price was zero or negative. A free listing is not
    /// representable — that is a discount/promotion concern, not a price.
    #[error("price must be strictly positive")]
    NonPositivePrice,
    /// The referenced store does not exist.
    #[error("store not found")]
    StoreNotFound,
    /// The referenced store is itself a clone and therefore cannot be used as
    /// the root of another hierarchy.
    #[error("store is not a master store")]
    StoreIsNotMaster,
    /// The store is `Suspended` and cannot accept the requested mutation
    /// (creating/updating a product, changing hours).
    #[error("store is not active")]
    StoreInactive,
    /// The referenced product does not exist.
    #[error("product not found")]
    ProductNotFound,
    /// The product is deactivated and cannot be updated back to active
    /// through this path (reserved for a future reactivation use case).
    #[error("product is not active")]
    ProductInactive,
    /// The referenced service listing does not exist.
    #[error("service not found")]
    ServiceNotFound,
    /// The service listing is deactivated and cannot be mutated.
    #[error("service is not active")]
    ServiceInactive,
    /// The referenced catalog category does not exist or is inactive.
    #[error("catalog category not found")]
    CatalogCategoryNotFound,
    /// A service listing cannot display more than five images.
    #[error("service cannot have more than five images")]
    TooManyServiceImages,
    /// A media object may only appear once on a service listing.
    #[error("service image is duplicated")]
    DuplicateServiceImage,
    /// Only ready image media owned by the acting user may be attached.
    #[error("media object is not an attachable service image")]
    InvalidServiceImage,
    /// A service listing page must be one-based and contain 1 through 100 rows.
    #[error("invalid service pagination")]
    InvalidServicePagination,
    /// A star rating must be between 1 and 5.
    #[error("rating must be between 1 and 5")]
    InvalidRating,
    /// The referenced store review does not exist.
    #[error("store review not found")]
    StoreReviewNotFound,
    /// An attempt to delete or modify a review that does not belong to the
    /// acting user (distinct from [`DomainError::NotAuthorizedForStore`],
    /// which gates store-team actions — a review's owner is the reviewer,
    /// not the store's team).
    #[error("not authorized for this review")]
    NotAuthorizedForReview,
    /// The referenced product group does not exist.
    #[error("product group not found")]
    ProductGroupNotFound,
    /// The referenced store category does not exist.
    #[error("store category not found")]
    StoreCategoryNotFound,
    /// The acting user is not a member of this store, or their role does not
    /// permit the requested action (only `Owner`/`Manager` manage products
    /// and hours; only `Owner` manages team membership).
    #[error("not authorized for this store")]
    NotAuthorizedForStore,
    /// An attempt to add a team member who already has a membership row for
    /// this store.
    #[error("user is already a team member of this store")]
    DuplicateTeamMember,
    /// The referenced store team membership does not exist.
    #[error("store team member not found")]
    TeamMemberNotFound,
    /// Removing this team member would leave the store with zero `Owner`s. A
    /// store must always retain at least one.
    #[error("cannot remove the store's last owner")]
    CannotRemoveLastOwner,

    // ── Commerce: Order, Cart, Escrow (Phase 11, slice 2) ────────────────────
    /// The referenced cart item (by product) does not exist in the cart.
    #[error("cart item not found")]
    CartItemNotFound,
    /// A cart item's quantity was zero or negative.
    #[error("quantity must be strictly positive")]
    NonPositiveQuantity,
    /// Checkout was attempted on a cart with no items.
    #[error("cart is empty")]
    EmptyCart,
    /// The referenced order does not exist.
    #[error("order not found")]
    OrderNotFound,
    /// An order transition was attempted that its current status does not
    /// permit — only `Placed` may move, and only to a terminal state.
    #[error("cannot transition order from {from:?} to {to:?}")]
    InvalidOrderTransition {
        /// The order's status when the transition was attempted.
        from: OrderStatus,
        /// The status the caller tried to move it to.
        to: OrderStatus,
    },
    /// The acting user is neither the order's buyer nor a member of the
    /// order's store with sufficient standing to act on it.
    #[error("not authorized for this order")]
    OrderNotAuthorized,

    // ── Calls (Phase 14) ──────────────────────────────────────────────────
    /// The referenced call does not exist.
    #[error("call not found")]
    CallNotFound,
    /// A call transition was attempted that its current status does not
    /// permit — see [`crate::calls::value_object::CallStatus::can_transition_to`].
    #[error("cannot transition call from {from:?} to {to:?}")]
    InvalidCallTransition {
        /// The call's status when the transition was attempted.
        from: crate::calls::value_object::CallStatus,
        /// The status the caller tried to move it to.
        to: crate::calls::value_object::CallStatus,
    },
    /// The referenced routing session does not exist.
    #[error("routing session not found")]
    RoutingSessionNotFound,
    /// A routing session transition was attempted that its current status
    /// does not permit.
    #[error("cannot transition routing session from {from:?} to {to:?}")]
    InvalidRoutingSessionTransition {
        /// The session's status when the transition was attempted.
        from: crate::calls::value_object::RoutingSessionStatus,
        /// The status the caller tried to move it to.
        to: crate::calls::value_object::RoutingSessionStatus,
    },
    /// The referenced vendor queue attempt does not exist.
    #[error("vendor queue attempt not found")]
    VendorQueueAttemptNotFound,
    /// A vendor queue attempt transition was attempted that its current
    /// status does not permit.
    #[error("cannot transition vendor queue attempt from {from:?} to {to:?}")]
    InvalidVendorQueueAttemptTransition {
        /// The attempt's status when the transition was attempted.
        from: crate::calls::value_object::VendorQueueStatus,
        /// The status the caller tried to move it to.
        to: crate::calls::value_object::VendorQueueStatus,
    },
    /// A notification-feed page was zero, empty, or exceeded the fixed
    /// maximum.
    #[error("invalid notification pagination")]
    InvalidNotificationPagination,
    /// No notification with that id belongs to the caller (never
    /// distinguishes "doesn't exist" from "belongs to someone else").
    #[error("notification not found")]
    NotificationNotFound,

    // ── Commerce: product/service group attachments and packages (D15) ──────
    /// A complimentary-group attachment's maximum was zero, or its minimum
    /// exceeded its maximum.
    #[error("minimum selections ({min}) exceeds maximum ({max})")]
    InvalidSelectionRange {
        /// The requested minimum number of picks.
        min: u32,
        /// The requested maximum number of picks.
        max: u32,
    },
    /// The referenced service package does not exist.
    #[error("service package not found")]
    ServicePackageNotFound,
    /// A store items-feed page must be one-based and contain 1 through 100
    /// rows.
    #[error("invalid items pagination")]
    InvalidItemsPagination,
    /// A product cannot display more than five images.
    #[error("product cannot have more than five images")]
    TooManyProductImages,
    /// A media object may only appear once on a product, and a position may
    /// only be used once.
    #[error("product image is duplicated")]
    DuplicateProductImage,
    /// Only ready image media owned by the acting user may be attached.
    #[error("media object is not an attachable product image")]
    InvalidProductImage,
}

impl From<MoneyError> for DomainError {
    /// Lift a `common`-level money failure into the domain's vocabulary.
    ///
    /// Every `Money` operation returns `Result`, so this conversion is what lets
    /// ledger code use `?` instead of unwrapping — no arithmetic failure is
    /// silently discarded on a money path.
    fn from(error: MoneyError) -> Self {
        match error {
            MoneyError::CurrencyMismatch { left, right } => {
                DomainError::CurrencyMismatch { left, right }
            }
            MoneyError::ScaleTooLarge { .. } => DomainError::MoneyScaleExceeded,
            MoneyError::DivideByZero => DomainError::MoneyDivideByZero,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calls::value_object::{CallStatus, RoutingSessionStatus, VendorQueueStatus};
    use rust_decimal::dec;

    #[test]
    fn messages_are_safe_and_carry_no_code() {
        // The rendered message must never contain a raw OTP or phone; it is
        // safe to log. These are generic strings.
        assert_eq!(DomainError::OtpMismatch.to_string(), "otp does not match");
        assert_eq!(DomainError::OtpExpired.to_string(), "otp has expired");
        assert_eq!(DomainError::OtpConsumed.to_string(), "otp already used");
        assert_eq!(
            DomainError::OtpMaxAttempts.to_string(),
            "too many incorrect attempts"
        );
        assert_eq!(
            DomainError::InvalidPhoneNumber.to_string(),
            "invalid phone number"
        );
        assert_eq!(
            DomainError::InvalidOtpFormat.to_string(),
            "invalid otp format"
        );
        assert_eq!(
            DomainError::InvalidPushToken.to_string(),
            "invalid push token"
        );
        assert_eq!(
            DomainError::InvalidDeviceIdentifier.to_string(),
            "invalid device identifier"
        );
        assert_eq!(
            DomainError::DeviceTokenNotFound.to_string(),
            "device token not found"
        );
        assert_eq!(
            DomainError::AddressNotFound.to_string(),
            "address not found"
        );
        assert_eq!(
            DomainError::InvalidConversationName.to_string(),
            "invalid conversation name"
        );
        assert_eq!(
            DomainError::InvalidMessageBody.to_string(),
            "invalid message"
        );
        assert_eq!(
            DomainError::InvalidParticipants.to_string(),
            "invalid conversation participants"
        );
        assert_eq!(
            DomainError::GroupCapacityExceeded.to_string(),
            "conversation is at capacity"
        );
        assert_eq!(
            DomainError::CannotBlockSelf.to_string(),
            "you cannot block yourself"
        );
        assert_eq!(
            DomainError::FavouriteSelf.to_string(),
            "you cannot favourite yourself"
        );
        assert_eq!(
            DomainError::FavouriteSubjectNotFound.to_string(),
            "favourite subject not found"
        );
        assert_eq!(
            DomainError::PresenceNotPermitted.to_string(),
            "presence lookup not permitted"
        );
        assert_eq!(
            DomainError::ReceiptRejected.to_string(),
            "delivery acknowledgement rejected"
        );
        assert_eq!(
            DomainError::ConversationNotFound.to_string(),
            "conversation not found"
        );
        assert_eq!(
            DomainError::ChatRequestTargetSelectorRequired.to_string(),
            "a chat request needs a keyword or a category"
        );
        assert_eq!(
            DomainError::ChatRequestTargetSelectorConflict.to_string(),
            "a chat request cannot match both a keyword and a category"
        );
        assert_eq!(
            DomainError::ChatRequestNotFound.to_string(),
            "chat request not found"
        );
        assert_eq!(
            DomainError::ChatRequestNotPending.to_string(),
            "chat request is not pending"
        );
        assert_eq!(
            DomainError::ChatRequestExpired.to_string(),
            "chat request has expired"
        );
        assert_eq!(
            DomainError::ChatRequestTargetNotEligible.to_string(),
            "this store is not an eligible target for this chat request"
        );
        assert_eq!(
            DomainError::ChatRequestTargetNotPending.to_string(),
            "this store has already responded to this chat request"
        );
        assert_eq!(
            DomainError::KeywordNotFound.to_string(),
            "keyword not found"
        );
        assert_eq!(
            DomainError::UnsupportedContentType.to_string(),
            "unsupported content type for this media kind"
        );
        assert_eq!(DomainError::MediaNotFound.to_string(), "media not found");
        assert_eq!(
            DomainError::MediaNotPending.to_string(),
            "media is not pending confirmation"
        );
        assert_eq!(
            DomainError::UploadNotFound.to_string(),
            "upload not found at the provider"
        );
    }

    #[test]
    fn invalid_access_token_message_is_generic() {
        assert_eq!(
            DomainError::InvalidAccessToken.to_string(),
            "invalid access token"
        );
    }

    #[test]
    fn is_equatable_for_test_assertions() {
        assert_eq!(DomainError::OtpExpired, DomainError::OtpExpired);
        assert_ne!(DomainError::OtpExpired, DomainError::OtpConsumed);
    }

    #[test]
    fn ledger_errors_carry_structured_amounts_not_strings() {
        // A caller must be able to match on the numbers and act,
        // not re-parse them out of a message.
        let balance = Money::new(dec!(100.00), Currency::Ngn).unwrap();
        let required = Money::new(dec!(250.00), Currency::Ngn).unwrap();
        let err = DomainError::InsufficientFunds { balance, required };

        match err {
            DomainError::InsufficientFunds { balance, required } => {
                assert_eq!(balance.amount(), dec!(100.00));
                assert_eq!(required.amount(), dec!(250.00));
            }
            other => panic!("unexpected variant: {other:?}"),
        }

        assert_eq!(
            DomainError::InsufficientFunds { balance, required }.to_string(),
            "insufficient funds: balance 100.00 NGN, required 250.00 NGN"
        );
    }

    #[test]
    fn unbalanced_transaction_reports_both_sides() {
        let debits = Money::new(dec!(500.0000), Currency::Ngn).unwrap();
        let credits = Money::new(dec!(499.9999), Currency::Ngn).unwrap();
        assert_eq!(
            DomainError::UnbalancedTransaction { debits, credits }.to_string(),
            "ledger transaction does not balance: debits 500.0000 NGN, credits 499.9999 NGN"
        );
    }

    #[test]
    fn ledger_messages_are_generic_and_safe_to_log() {
        assert_eq!(
            DomainError::NonPositiveEntryAmount.to_string(),
            "ledger entry amount must be strictly positive"
        );
        assert_eq!(
            DomainError::TooFewEntries.to_string(),
            "ledger transaction needs at least two entries"
        );
        assert_eq!(
            DomainError::CannotReverseUnposted.to_string(),
            "only a posted transaction can be reversed"
        );
        assert_eq!(
            DomainError::StaleSnapshotSequence.to_string(),
            "balance snapshot sequence is stale or replayed"
        );
        assert_eq!(
            DomainError::FeeExceedsGross.to_string(),
            "fee exceeds the gross amount"
        );
        assert_eq!(
            DomainError::SelfTransfer.to_string(),
            "cannot transfer to the same account"
        );
    }

    #[test]
    fn money_errors_lift_into_the_domain_vocabulary() {
        assert_eq!(
            DomainError::from(MoneyError::CurrencyMismatch {
                left: Currency::Ngn,
                right: Currency::Usd,
            }),
            DomainError::CurrencyMismatch {
                left: Currency::Ngn,
                right: Currency::Usd,
            }
        );
        assert_eq!(
            DomainError::from(MoneyError::ScaleTooLarge { scale: 5, max: 4 }),
            DomainError::MoneyScaleExceeded
        );
        assert_eq!(
            DomainError::from(MoneyError::DivideByZero),
            DomainError::MoneyDivideByZero
        );
    }

    #[test]
    fn currency_mismatch_names_both_currencies() {
        assert_eq!(
            DomainError::CurrencyMismatch {
                left: Currency::Ngn,
                right: Currency::Usd,
            }
            .to_string(),
            "currency mismatch: NGN vs USD"
        );
    }

    #[test]
    fn commerce_errors_are_generic_and_safe_to_log() {
        assert_eq!(
            DomainError::InvalidStoreHours.to_string(),
            "invalid store hours"
        );
        assert_eq!(
            DomainError::NonPositivePrice.to_string(),
            "price must be strictly positive"
        );
        assert_eq!(DomainError::StoreNotFound.to_string(), "store not found");
        assert_eq!(
            DomainError::StoreInactive.to_string(),
            "store is not active"
        );
        assert_eq!(
            DomainError::ProductNotFound.to_string(),
            "product not found"
        );
        assert_eq!(
            DomainError::ProductInactive.to_string(),
            "product is not active"
        );
        assert_eq!(
            DomainError::NotAuthorizedForStore.to_string(),
            "not authorized for this store"
        );
        assert_eq!(
            DomainError::DuplicateTeamMember.to_string(),
            "user is already a team member of this store"
        );
        assert_eq!(
            DomainError::TeamMemberNotFound.to_string(),
            "store team member not found"
        );
        assert_eq!(
            DomainError::CannotRemoveLastOwner.to_string(),
            "cannot remove the store's last owner"
        );
    }

    #[test]
    fn order_errors_are_generic_and_safe_to_log() {
        assert_eq!(
            DomainError::CartItemNotFound.to_string(),
            "cart item not found"
        );
        assert_eq!(
            DomainError::NonPositiveQuantity.to_string(),
            "quantity must be strictly positive"
        );
        assert_eq!(DomainError::EmptyCart.to_string(), "cart is empty");
        assert_eq!(DomainError::OrderNotFound.to_string(), "order not found");
        assert_eq!(
            DomainError::InvalidOrderTransition {
                from: OrderStatus::Completed,
                to: OrderStatus::Cancelled,
            }
            .to_string(),
            "cannot transition order from Completed to Cancelled"
        );
        assert_eq!(
            DomainError::OrderNotAuthorized.to_string(),
            "not authorized for this order"
        );
    }

    #[test]
    fn call_errors_are_generic_and_safe_to_log() {
        assert_eq!(DomainError::CallNotFound.to_string(), "call not found");
        assert_eq!(
            DomainError::InvalidCallTransition {
                from: CallStatus::Ended,
                to: CallStatus::Accepted,
            }
            .to_string(),
            "cannot transition call from Ended to Accepted"
        );
        assert_eq!(
            DomainError::RoutingSessionNotFound.to_string(),
            "routing session not found"
        );
        assert_eq!(
            DomainError::InvalidRoutingSessionTransition {
                from: RoutingSessionStatus::Finished,
                to: RoutingSessionStatus::Ringing,
            }
            .to_string(),
            "cannot transition routing session from Finished to Ringing"
        );
        assert_eq!(
            DomainError::VendorQueueAttemptNotFound.to_string(),
            "vendor queue attempt not found"
        );
        assert_eq!(
            DomainError::InvalidVendorQueueAttemptTransition {
                from: VendorQueueStatus::Accepted,
                to: VendorQueueStatus::Ringing,
            }
            .to_string(),
            "cannot transition vendor queue attempt from Accepted to Ringing"
        );
    }
}
