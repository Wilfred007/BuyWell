//! The closed set of content kinds stored in the chronological message stream.

/// The canonical content kind for a chat message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageKind {
    /// A plain-text message.
    Text,
    /// A message backed by a canonical audio media object.
    Audio,
    /// A message backed by a canonical file media object.
    File,
    /// A message backed by a canonical image media object.
    Image,
    /// A pending request for another participant to send money.
    MoneyRequest,
    /// A completed ledger-backed transfer represented in chat.
    MoneySent,
    /// A retained merchant catalog snapshot.
    SharedProduct,
    /// A retained buyer cart snapshot.
    CartProduct,
}

impl MessageKind {
    /// The stable value persisted in PostgreSQL and exposed on the wire.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Audio => "audio",
            Self::File => "file",
            Self::Image => "image",
            Self::MoneyRequest => "money_request",
            Self::MoneySent => "money_sent",
            Self::SharedProduct => "shared_product",
            Self::CartProduct => "cart_product",
        }
    }

    /// Parse a persisted or wire value. Unknown values are never guessed.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "text" => Some(Self::Text),
            "audio" => Some(Self::Audio),
            "file" => Some(Self::File),
            "image" => Some(Self::Image),
            "money_request" => Some(Self::MoneyRequest),
            "money_sent" => Some(Self::MoneySent),
            "shared_product" => Some(Self::SharedProduct),
            "cart_product" => Some(Self::CartProduct),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_round_trips_through_its_wire_value() {
        assert_eq!(MessageKind::Image.as_str(), "image");
        assert_eq!(MessageKind::parse("image"), Some(MessageKind::Image));
    }

    #[test]
    fn unknown_kinds_are_not_guessed() {
        assert_eq!(MessageKind::parse("video"), None);
    }
}
