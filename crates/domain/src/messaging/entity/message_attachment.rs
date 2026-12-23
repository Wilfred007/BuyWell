//! Canonical media metadata attached to an audio or file message.

use kudicall_common::{MediaId, MessageId};

use crate::error::DomainError;
use crate::messaging::value_object::{AudioWaveform, ImageDimensions};

/// The longest caption, in characters.
pub const MAX_CAPTION_CHARS: usize = 1024;

/// Trim a caption; a blank one is no caption.
///
/// # Errors
/// [`DomainError::InvalidCaption`] if the trimmed text is over
/// [`MAX_CAPTION_CHARS`] characters (characters, not bytes, so non-Latin
/// captions are not penalised).
pub fn normalize_caption(raw: Option<String>) -> Result<Option<String>, DomainError> {
    let Some(raw) = raw else {
        return Ok(None);
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.chars().count() > MAX_CAPTION_CHARS {
        return Err(DomainError::InvalidCaption);
    }
    Ok(Some(trimmed.to_string()))
}

/// The media relation and bounded presentation metadata for one message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageAttachment {
    /// The message that owns this attachment.
    pub message_id: MessageId,
    /// The canonical, confirmed media object.
    pub media_id: MediaId,
    /// A sanitized display name supplied for presentation only.
    pub display_name: Option<String>,
    /// Client-reported audio duration in milliseconds, when applicable.
    pub audio_duration_ms: Option<u32>,
    /// Optional text shown with an image or file, already normalized by
    /// [`normalize_caption`].
    pub caption: Option<String>,
    /// Client-reported pixel size, present only for image messages.
    pub dimensions: Option<ImageDimensions>,
    /// Client-computed bar heights, present only for audio messages.
    pub waveform: Option<AudioWaveform>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caption_is_trimmed_and_blank_becomes_none() {
        assert_eq!(normalize_caption(None).unwrap(), None);
        assert_eq!(normalize_caption(Some("   ".into())).unwrap(), None);
        assert_eq!(
            normalize_caption(Some("  sunset  ".into())).unwrap(),
            Some("sunset".to_string())
        );
    }

    #[test]
    fn caption_limit_counts_characters_not_bytes() {
        let at_limit = "é".repeat(MAX_CAPTION_CHARS);
        assert_eq!(
            normalize_caption(Some(at_limit.clone())).unwrap(),
            Some(at_limit)
        );
        let over = "é".repeat(MAX_CAPTION_CHARS + 1);
        assert!(matches!(
            normalize_caption(Some(over)),
            Err(DomainError::InvalidCaption)
        ));
    }
}
