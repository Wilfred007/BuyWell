//! Send confirmed audio and file media into a conversation.

use std::sync::Arc;

use kudicall_common::{Clock, ConversationId, MediaId, MessageId, UserId};
use kudicall_domain::media::{MediaKind, MediaRepository, MediaStatus};
use kudicall_domain::messaging::entity::message_attachment::normalize_caption;
use kudicall_domain::messaging::{
    AudioWaveform, ConversationRepository, ImageDimensions, Message, MessageAttachment,
    MessageBody, MessageDetail, MessageKind, MessageMediaDetail, MessageRepository,
};
use kudicall_domain::realtime::{RealtimeEvent, RealtimePublisher};
use kudicall_domain::DomainError;

use crate::error::UseCaseError;

/// Input for sending a confirmed audio or file attachment.
#[derive(Debug)]
pub struct SendAttachmentCommand {
    /// Authenticated sender.
    pub actor_id: UserId,
    /// Destination conversation.
    pub conversation_id: ConversationId,
    /// Confirmed media owned by the sender.
    pub media_id: MediaId,
    /// Audio, file or image.
    pub kind: MessageKind,
    /// Optional presentation-only filename.
    pub display_name: Option<String>,
    /// Optional duration for audio messages.
    pub duration_ms: Option<u32>,
    /// Visible, non-deleted message in the same conversation being replied to.
    pub reply_to_message_id: Option<MessageId>,
    /// Optional caption for an image or file; trimmed, blank means none.
    pub caption: Option<String>,
    /// Optional client-reported `(width, height)` in pixels, images only.
    pub dimensions: Option<(u32, u32)>,
    /// Optional bar heights (1 to 128 samples, each 0 to 255), audio only.
    pub waveform: Option<Vec<u8>>,
}

/// Sends a canonical media object into an accessible conversation.
pub struct SendAttachment {
    conversations: Arc<dyn ConversationRepository>,
    messages: Arc<dyn MessageRepository>,
    media: Arc<dyn MediaRepository>,
    clock: Arc<dyn Clock>,
    realtime: Arc<dyn RealtimePublisher>,
}

impl SendAttachment {
    /// Builds the use case over its repositories, clock, and publisher.
    pub fn new(
        conversations: Arc<dyn ConversationRepository>,
        messages: Arc<dyn MessageRepository>,
        media: Arc<dyn MediaRepository>,
        clock: Arc<dyn Clock>,
        realtime: Arc<dyn RealtimePublisher>,
    ) -> Self {
        Self {
            conversations,
            messages,
            media,
            clock,
            realtime,
        }
    }

    /// Validates and persists the attachment, then publishes best-effort realtime events.
    ///
    /// A reply target is checked the same way [`crate::messaging::reply_to_message`]
    /// checks one: it must be visible to the sender, live in this conversation,
    /// and not be deleted.
    ///
    /// # Errors
    ///
    /// - [`DomainError::InvalidMessageKind`] if the media does not suit the kind
    ///   (an image needs an `Image` media object with an `image/*` type; audio
    ///   needs `audio/*`), or a caption is sent with audio, or dimensions with
    ///   anything but an image, or a waveform with anything but audio.
    /// - [`DomainError::InvalidCaption`], [`DomainError::InvalidImageDimensions`]
    ///   and [`DomainError::InvalidWaveform`] for an over-long caption, an
    ///   out-of-range size, or an empty or oversized waveform.
    pub async fn execute(&self, cmd: SendAttachmentCommand) -> Result<MessageDetail, UseCaseError> {
        if !matches!(
            cmd.kind,
            MessageKind::Audio | MessageKind::File | MessageKind::Image
        ) {
            return Err(DomainError::InvalidMessageKind.into());
        }
        // Presentation metadata is validated before any lookup so a bad value
        // never costs a database round trip or leaves a partial write.
        if cmd.kind == MessageKind::Audio && cmd.caption.is_some() {
            return Err(DomainError::InvalidMessageKind.into());
        }
        if cmd.kind != MessageKind::Image && cmd.dimensions.is_some() {
            return Err(DomainError::InvalidMessageKind.into());
        }
        if cmd.kind != MessageKind::Audio && cmd.waveform.is_some() {
            return Err(DomainError::InvalidMessageKind.into());
        }
        let waveform = cmd.waveform.map(AudioWaveform::new).transpose()?;
        let caption = normalize_caption(cmd.caption)?;
        let dimensions = cmd
            .dimensions
            .map(|(width, height)| ImageDimensions::new(width, height))
            .transpose()?;
        if !self
            .conversations
            .is_participant(cmd.conversation_id, cmd.actor_id)
            .await?
        {
            return Err(DomainError::ConversationNotFound.into());
        }
        if let Some(source_id) = cmd.reply_to_message_id {
            let source = self
                .messages
                .find_visible(source_id, cmd.actor_id)
                .await?
                .ok_or(DomainError::MessageNotFound)?;
            if source.message.conversation_id != cmd.conversation_id {
                return Err(DomainError::InvalidMessageRelation.into());
            }
            if source.message.deleted_at.is_some() {
                return Err(DomainError::MessageDeleted.into());
            }
        }
        let media = self
            .media
            .find_by_id(cmd.actor_id, cmd.media_id)
            .await?
            .ok_or(DomainError::MediaNotFound)?;
        if media.status != MediaStatus::Ready {
            return Err(DomainError::MediaNotReady.into());
        }
        let mime = media.content_type.as_str();
        let suits_kind = match cmd.kind {
            MessageKind::Audio => mime.starts_with("audio/"),
            // Unchanged: the file route takes any ready media that is not audio.
            MessageKind::File => !mime.starts_with("audio/"),
            // Cloudflare Images objects only; an R2 file that merely claims an
            // image type does not get the image treatment.
            MessageKind::Image => media.kind == MediaKind::Image && mime.starts_with("image/"),
            // Rejected by the guard at the top; listed so a new kind must be
            // decided here rather than falling into a wildcard.
            MessageKind::Text
            | MessageKind::MoneyRequest
            | MessageKind::MoneySent
            | MessageKind::SharedProduct
            | MessageKind::CartProduct => false,
        };
        if !suits_kind {
            return Err(DomainError::InvalidMessageKind.into());
        }

        let mut message = Message::new(
            MessageId::generate(),
            cmd.conversation_id,
            cmd.actor_id,
            MessageBody::parse(cmd.kind.as_str())?,
            self.clock.now(),
        );
        message.kind = cmd.kind;
        message.reply_to_message_id = cmd.reply_to_message_id;
        let attachment = MessageAttachment {
            message_id: message.id,
            media_id: cmd.media_id,
            display_name: cmd.display_name,
            audio_duration_ms: cmd.duration_ms,
            caption,
            dimensions,
            waveform,
        };
        self.messages
            .append_with_attachment(&message, &attachment)
            .await?;

        if let Ok(participants) = self
            .conversations
            .list_participants(cmd.conversation_id)
            .await
        {
            for participant in participants {
                if let Err(error) = self
                    .realtime
                    .publish(
                        participant.user_id,
                        RealtimeEvent::MessageSent {
                            conversation_id: cmd.conversation_id,
                            message_id: message.id,
                            sender_id: cmd.actor_id,
                        },
                    )
                    .await
                {
                    tracing::warn!("failed to publish MessageSent event: {error}");
                }
            }
        }

        let media_detail = MessageMediaDetail {
            url: media.url.ok_or(DomainError::MediaNotReady)?,
            mime_type: media.content_type.as_str().to_string(),
        };
        Ok(MessageDetail {
            message,
            attachment: Some(attachment),
            media: Some(media_detail),
            payment_request: None,
            money_sent: None,
            product_card: None,
            receipt: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use chrono::{TimeZone, Utc};
    use kudicall_common::TestClock;
    use kudicall_domain::media::{ContentType, Media, MediaKind, MediaRepository};
    use kudicall_domain::messaging::{
        ConversationParticipant, ConversationRepository, MessageRepository,
    };

    use super::*;
    use crate::media::testing::{FakeMediaRepository, Store as MediaStore};
    use crate::messaging::testing::{
        FakeConversationRepository, FakeMessageRepository, FakeRealtimePublisher,
        Store as MessageStore,
    };

    fn now() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn media(owner: UserId, mime: &str, ready: bool) -> Media {
        let mut media = Media::new_pending(
            MediaId::generate(),
            owner,
            MediaKind::File,
            ContentType::parse(MediaKind::File, mime).unwrap(),
            "test-object".to_string(),
            now(),
        );
        if ready {
            media
                .mark_ready("https://media.test/object".to_string())
                .unwrap();
        }
        media
    }

    #[tokio::test]
    async fn pending_foreign_and_mime_mismatched_media_are_rejected() {
        let actor = UserId::generate();
        let conversation_id = ConversationId::generate();
        let messages = Arc::new(Mutex::new(MessageStore {
            participants: vec![ConversationParticipant::new(conversation_id, actor, now())],
            ..Default::default()
        }));
        let pending = media(actor, "audio/ogg", false);
        let foreign = media(UserId::generate(), "audio/ogg", true);
        let document = media(actor, "application/pdf", true);
        let audio = media(actor, "audio/ogg", true);
        let media_store = Arc::new(Mutex::new(MediaStore {
            media: vec![
                pending.clone(),
                foreign.clone(),
                document.clone(),
                audio.clone(),
            ],
            ..Default::default()
        }));
        let use_case = SendAttachment::new(
            Arc::new(FakeConversationRepository {
                store: messages.clone(),
            }) as Arc<dyn ConversationRepository>,
            Arc::new(FakeMessageRepository {
                store: messages.clone(),
            }) as Arc<dyn MessageRepository>,
            Arc::new(FakeMediaRepository { store: media_store }) as Arc<dyn MediaRepository>,
            Arc::new(TestClock::new(now())),
            Arc::new(FakeRealtimePublisher::default()),
        );

        for (media_id, kind, expected) in [
            (pending.id, MessageKind::Audio, DomainError::MediaNotReady),
            (foreign.id, MessageKind::Audio, DomainError::MediaNotFound),
            (
                document.id,
                MessageKind::Audio,
                DomainError::InvalidMessageKind,
            ),
            (audio.id, MessageKind::File, DomainError::InvalidMessageKind),
        ] {
            let error = use_case
                .execute(SendAttachmentCommand {
                    actor_id: actor,
                    conversation_id,
                    media_id,
                    kind,
                    display_name: None,
                    duration_ms: None,
                    reply_to_message_id: None,
                    caption: None,
                    dimensions: None,
                    waveform: None,
                })
                .await
                .unwrap_err();
            assert!(matches!(error, UseCaseError::Domain(error) if error == expected));
        }
        assert!(messages.lock().unwrap().messages.is_empty());
    }
    /// Builds a use case over one shared store where `actor` participates in
    /// both `conversation_id` and `other_conversation_id`, plus a ready audio
    /// object owned by `actor`.
    fn reply_fixture(
        actor: UserId,
        conversation_id: ConversationId,
        other_conversation_id: ConversationId,
        seeded: Vec<Message>,
    ) -> (SendAttachment, Arc<Mutex<MessageStore>>, MediaId) {
        let messages = Arc::new(Mutex::new(MessageStore {
            participants: vec![
                ConversationParticipant::new(conversation_id, actor, now()),
                ConversationParticipant::new(other_conversation_id, actor, now()),
            ],
            messages: seeded,
            ..Default::default()
        }));
        let audio = media(actor, "audio/ogg", true);
        let audio_id = audio.id;
        let media_store = Arc::new(Mutex::new(MediaStore {
            media: vec![audio],
            ..Default::default()
        }));
        let use_case = SendAttachment::new(
            Arc::new(FakeConversationRepository {
                store: messages.clone(),
            }) as Arc<dyn ConversationRepository>,
            Arc::new(FakeMessageRepository {
                store: messages.clone(),
            }) as Arc<dyn MessageRepository>,
            Arc::new(FakeMediaRepository { store: media_store }) as Arc<dyn MediaRepository>,
            Arc::new(TestClock::new(now())),
            Arc::new(FakeRealtimePublisher::default()),
        );
        (use_case, messages, audio_id)
    }

    fn text_message(conversation_id: ConversationId, sender: UserId) -> Message {
        Message::new(
            MessageId::generate(),
            conversation_id,
            sender,
            MessageBody::parse("hello").unwrap(),
            now(),
        )
    }

    fn audio_command(
        actor: UserId,
        conversation_id: ConversationId,
        media_id: MediaId,
        reply_to_message_id: Option<MessageId>,
    ) -> SendAttachmentCommand {
        SendAttachmentCommand {
            actor_id: actor,
            conversation_id,
            media_id,
            kind: MessageKind::Audio,
            display_name: None,
            duration_ms: None,
            reply_to_message_id,
            caption: None,
            dimensions: None,
            waveform: None,
        }
    }

    #[tokio::test]
    async fn reply_target_is_persisted() {
        let actor = UserId::generate();
        let (conversation_id, other) = (ConversationId::generate(), ConversationId::generate());
        let source = text_message(conversation_id, actor);
        let (use_case, store, audio_id) =
            reply_fixture(actor, conversation_id, other, vec![source.clone()]);

        let detail = use_case
            .execute(audio_command(
                actor,
                conversation_id,
                audio_id,
                Some(source.id),
            ))
            .await
            .unwrap();

        assert_eq!(detail.message.reply_to_message_id, Some(source.id));
        let stored = store.lock().unwrap();
        let sent = stored
            .messages
            .iter()
            .find(|m| m.id == detail.message.id)
            .expect("reply persisted");
        assert_eq!(sent.reply_to_message_id, Some(source.id));
    }

    #[tokio::test]
    async fn reply_to_other_conversation_is_rejected() {
        let actor = UserId::generate();
        let (conversation_id, other) = (ConversationId::generate(), ConversationId::generate());
        let source = text_message(other, actor);
        let (use_case, store, audio_id) =
            reply_fixture(actor, conversation_id, other, vec![source.clone()]);

        let error = use_case
            .execute(audio_command(
                actor,
                conversation_id,
                audio_id,
                Some(source.id),
            ))
            .await
            .unwrap_err();

        assert!(matches!(
            error,
            UseCaseError::Domain(DomainError::InvalidMessageRelation)
        ));
        assert_eq!(store.lock().unwrap().messages.len(), 1);
    }

    #[tokio::test]
    async fn reply_to_deleted_message_is_rejected() {
        let actor = UserId::generate();
        let (conversation_id, other) = (ConversationId::generate(), ConversationId::generate());
        let mut source = text_message(conversation_id, actor);
        source.deleted_at = Some(now());
        let (use_case, store, audio_id) =
            reply_fixture(actor, conversation_id, other, vec![source.clone()]);

        let error = use_case
            .execute(audio_command(
                actor,
                conversation_id,
                audio_id,
                Some(source.id),
            ))
            .await
            .unwrap_err();

        assert!(matches!(
            error,
            UseCaseError::Domain(DomainError::MessageDeleted)
        ));
        assert_eq!(store.lock().unwrap().messages.len(), 1);
    }

    #[tokio::test]
    async fn reply_to_unknown_message_is_rejected() {
        let actor = UserId::generate();
        let (conversation_id, other) = (ConversationId::generate(), ConversationId::generate());
        let (use_case, store, audio_id) = reply_fixture(actor, conversation_id, other, vec![]);

        let error = use_case
            .execute(audio_command(
                actor,
                conversation_id,
                audio_id,
                Some(MessageId::generate()),
            ))
            .await
            .unwrap_err();

        assert!(matches!(
            error,
            UseCaseError::Domain(DomainError::MessageNotFound)
        ));
        assert!(store.lock().unwrap().messages.is_empty());
    }
    fn image_media(owner: UserId, mime: &str, kind: MediaKind) -> Media {
        let mut media = Media::new_pending(
            MediaId::generate(),
            owner,
            kind,
            ContentType::parse(kind, mime).unwrap(),
            "test-image".to_string(),
            now(),
        );
        media
            .mark_ready("https://media.test/image".to_string())
            .unwrap();
        media
    }

    /// One conversation, the actor as its only participant, and the given
    /// media objects owned by the actor.
    fn fixture(
        actor: UserId,
        conversation_id: ConversationId,
        media: Vec<Media>,
    ) -> (SendAttachment, Arc<Mutex<MessageStore>>) {
        let messages = Arc::new(Mutex::new(MessageStore {
            participants: vec![ConversationParticipant::new(conversation_id, actor, now())],
            ..Default::default()
        }));
        let media_store = Arc::new(Mutex::new(MediaStore {
            media,
            ..Default::default()
        }));
        let use_case = SendAttachment::new(
            Arc::new(FakeConversationRepository {
                store: messages.clone(),
            }) as Arc<dyn ConversationRepository>,
            Arc::new(FakeMessageRepository {
                store: messages.clone(),
            }) as Arc<dyn MessageRepository>,
            Arc::new(FakeMediaRepository { store: media_store }) as Arc<dyn MediaRepository>,
            Arc::new(TestClock::new(now())),
            Arc::new(FakeRealtimePublisher::default()),
        );
        (use_case, messages)
    }

    fn command(
        actor: UserId,
        conversation_id: ConversationId,
        media_id: MediaId,
        kind: MessageKind,
    ) -> SendAttachmentCommand {
        SendAttachmentCommand {
            actor_id: actor,
            conversation_id,
            media_id,
            kind,
            display_name: None,
            duration_ms: None,
            reply_to_message_id: None,
            caption: None,
            dimensions: None,
            waveform: None,
        }
    }

    #[tokio::test]
    async fn image_is_stored_with_normalized_caption_and_dimensions() {
        let actor = UserId::generate();
        let conversation_id = ConversationId::generate();
        let image = image_media(actor, "image/png", MediaKind::Image);
        let (use_case, store) = fixture(actor, conversation_id, vec![image.clone()]);
        let mut cmd = command(actor, conversation_id, image.id, MessageKind::Image);
        cmd.caption = Some("  Lagos at dusk  ".to_string());
        cmd.dimensions = Some((800, 600));

        let detail = use_case.execute(cmd).await.unwrap();

        assert_eq!(detail.message.kind, MessageKind::Image);
        let attachment = detail.attachment.expect("attachment returned");
        assert_eq!(attachment.caption.as_deref(), Some("Lagos at dusk"));
        let size = attachment.dimensions.expect("dimensions returned");
        assert_eq!((size.width(), size.height()), (800, 600));
        assert_eq!(detail.media.unwrap().mime_type, "image/png");
        assert_eq!(store.lock().unwrap().message_attachments.len(), 1);
    }

    #[tokio::test]
    async fn image_without_caption_or_size_is_allowed() {
        let actor = UserId::generate();
        let conversation_id = ConversationId::generate();
        let image = image_media(actor, "image/jpeg", MediaKind::Image);
        let (use_case, _) = fixture(actor, conversation_id, vec![image.clone()]);
        let mut cmd = command(actor, conversation_id, image.id, MessageKind::Image);
        cmd.caption = Some("   ".to_string());

        let attachment = use_case.execute(cmd).await.unwrap().attachment.unwrap();

        assert_eq!(attachment.caption, None);
        assert_eq!(attachment.dimensions, None);
    }

    #[tokio::test]
    async fn image_kind_requires_an_image_media_object() {
        let actor = UserId::generate();
        let conversation_id = ConversationId::generate();
        // R2 file object that merely claims an image mime type.
        let file_as_image = image_media(actor, "image/png", MediaKind::File);
        let audio = media(actor, "audio/ogg", true);
        let (use_case, store) = fixture(
            actor,
            conversation_id,
            vec![file_as_image.clone(), audio.clone()],
        );

        for media_id in [file_as_image.id, audio.id] {
            let error = use_case
                .execute(command(
                    actor,
                    conversation_id,
                    media_id,
                    MessageKind::Image,
                ))
                .await
                .unwrap_err();
            assert!(matches!(
                error,
                UseCaseError::Domain(DomainError::InvalidMessageKind)
            ));
        }
        assert!(store.lock().unwrap().messages.is_empty());
    }

    #[tokio::test]
    async fn image_media_still_cannot_be_sent_as_audio_but_can_as_file() {
        let actor = UserId::generate();
        let conversation_id = ConversationId::generate();
        let image = image_media(actor, "image/png", MediaKind::Image);
        let (use_case, _) = fixture(actor, conversation_id, vec![image.clone()]);

        let error = use_case
            .execute(command(
                actor,
                conversation_id,
                image.id,
                MessageKind::Audio,
            ))
            .await
            .unwrap_err();
        assert!(matches!(
            error,
            UseCaseError::Domain(DomainError::InvalidMessageKind)
        ));

        // Unchanged behaviour: the file route accepts any ready non-audio media.
        let sent = use_case
            .execute(command(actor, conversation_id, image.id, MessageKind::File))
            .await
            .unwrap();
        assert_eq!(sent.message.kind, MessageKind::File);
    }

    #[tokio::test]
    async fn bad_caption_or_dimensions_store_nothing() {
        let actor = UserId::generate();
        let conversation_id = ConversationId::generate();
        let image = image_media(actor, "image/png", MediaKind::Image);
        let (use_case, store) = fixture(actor, conversation_id, vec![image.clone()]);

        let mut too_long = command(actor, conversation_id, image.id, MessageKind::Image);
        too_long.caption = Some("x".repeat(1025));
        let error = use_case.execute(too_long).await.unwrap_err();
        assert!(matches!(
            error,
            UseCaseError::Domain(DomainError::InvalidCaption)
        ));

        for size in [(0, 600), (800, 0), (16385, 10)] {
            let mut cmd = command(actor, conversation_id, image.id, MessageKind::Image);
            cmd.dimensions = Some(size);
            let error = use_case.execute(cmd).await.unwrap_err();
            assert!(matches!(
                error,
                UseCaseError::Domain(DomainError::InvalidImageDimensions)
            ));
        }
        assert!(store.lock().unwrap().messages.is_empty());
    }

    #[tokio::test]
    async fn caption_and_size_are_limited_to_the_kinds_that_use_them() {
        let actor = UserId::generate();
        let conversation_id = ConversationId::generate();
        let audio = media(actor, "audio/ogg", true);
        let document = media(actor, "application/pdf", true);
        let (use_case, store) = fixture(
            actor,
            conversation_id,
            vec![audio.clone(), document.clone()],
        );

        let mut audio_caption = command(actor, conversation_id, audio.id, MessageKind::Audio);
        audio_caption.caption = Some("nope".to_string());
        let mut audio_size = command(actor, conversation_id, audio.id, MessageKind::Audio);
        audio_size.dimensions = Some((10, 10));
        let mut file_size = command(actor, conversation_id, document.id, MessageKind::File);
        file_size.dimensions = Some((10, 10));
        for cmd in [audio_caption, audio_size, file_size] {
            let error = use_case.execute(cmd).await.unwrap_err();
            assert!(matches!(
                error,
                UseCaseError::Domain(DomainError::InvalidMessageKind)
            ));
        }
        assert!(store.lock().unwrap().messages.is_empty());

        let mut file_caption = command(actor, conversation_id, document.id, MessageKind::File);
        file_caption.caption = Some("Q3 invoice".to_string());
        let attachment = use_case
            .execute(file_caption)
            .await
            .unwrap()
            .attachment
            .unwrap();
        assert_eq!(attachment.caption.as_deref(), Some("Q3 invoice"));
    }

    #[tokio::test]
    async fn image_reply_target_is_validated_and_persisted() {
        let actor = UserId::generate();
        let conversation_id = ConversationId::generate();
        let image = image_media(actor, "image/webp", MediaKind::Image);
        let (use_case, store) = fixture(actor, conversation_id, vec![image.clone()]);
        let source = text_message(conversation_id, actor);
        store.lock().unwrap().messages.push(source.clone());

        let mut cmd = command(actor, conversation_id, image.id, MessageKind::Image);
        cmd.reply_to_message_id = Some(source.id);
        let sent = use_case.execute(cmd).await.unwrap();
        assert_eq!(sent.message.reply_to_message_id, Some(source.id));

        let mut missing = command(actor, conversation_id, image.id, MessageKind::Image);
        missing.reply_to_message_id = Some(MessageId::generate());
        let error = use_case.execute(missing).await.unwrap_err();
        assert!(matches!(
            error,
            UseCaseError::Domain(DomainError::MessageNotFound)
        ));
    }
    #[tokio::test]
    async fn audio_waveform_is_stored_and_returned() {
        let actor = UserId::generate();
        let conversation_id = ConversationId::generate();
        let audio = media(actor, "audio/ogg", true);
        let (use_case, _) = fixture(actor, conversation_id, vec![audio.clone()]);
        let mut cmd = command(actor, conversation_id, audio.id, MessageKind::Audio);
        cmd.waveform = Some(vec![0, 40, 255, 90]);

        let attachment = use_case.execute(cmd).await.unwrap().attachment.unwrap();

        assert_eq!(attachment.waveform.unwrap().samples(), &[0, 40, 255, 90]);
    }

    #[tokio::test]
    async fn audio_without_a_waveform_is_unchanged() {
        let actor = UserId::generate();
        let conversation_id = ConversationId::generate();
        let audio = media(actor, "audio/ogg", true);
        let (use_case, _) = fixture(actor, conversation_id, vec![audio.clone()]);

        let attachment = use_case
            .execute(command(
                actor,
                conversation_id,
                audio.id,
                MessageKind::Audio,
            ))
            .await
            .unwrap()
            .attachment
            .unwrap();

        assert_eq!(attachment.waveform, None);
    }

    #[tokio::test]
    async fn empty_or_oversized_waveforms_store_nothing() {
        let actor = UserId::generate();
        let conversation_id = ConversationId::generate();
        let audio = media(actor, "audio/ogg", true);
        let (use_case, store) = fixture(actor, conversation_id, vec![audio.clone()]);

        for samples in [vec![], vec![1; 129]] {
            let mut cmd = command(actor, conversation_id, audio.id, MessageKind::Audio);
            cmd.waveform = Some(samples);
            let error = use_case.execute(cmd).await.unwrap_err();
            assert!(matches!(
                error,
                UseCaseError::Domain(DomainError::InvalidWaveform)
            ));
        }
        assert!(store.lock().unwrap().messages.is_empty());
    }

    #[tokio::test]
    async fn a_waveform_is_refused_on_file_and_image_messages() {
        let actor = UserId::generate();
        let conversation_id = ConversationId::generate();
        let document = media(actor, "application/pdf", true);
        let image = image_media(actor, "image/png", MediaKind::Image);
        let (use_case, store) = fixture(
            actor,
            conversation_id,
            vec![document.clone(), image.clone()],
        );

        for (media_id, kind) in [
            (document.id, MessageKind::File),
            (image.id, MessageKind::Image),
        ] {
            let mut cmd = command(actor, conversation_id, media_id, kind);
            cmd.waveform = Some(vec![1, 2, 3]);
            let error = use_case.execute(cmd).await.unwrap_err();
            assert!(matches!(
                error,
                UseCaseError::Domain(DomainError::InvalidMessageKind)
            ));
        }
        assert!(store.lock().unwrap().messages.is_empty());
    }
}
