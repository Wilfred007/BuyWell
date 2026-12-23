//! The [`TokenKind`] enum: which delivery channel a device token is for.

/// What a registered token is used for. An iPhone holds two independent
/// tokens: the regular APNs token, and a PushKit (VoIP) token that only
/// incoming-call delivery uses. They must never overwrite one another, which
/// is why the kind is part of what identifies a registration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TokenKind {
    /// FCM, regular APNs, or web push.
    Regular,
    /// An APNs PushKit token, used only to ring iOS for an incoming call.
    Voip,
}

impl TokenKind {
    /// The stable text form used on the wire.
    pub fn as_str(&self) -> &'static str {
        match self {
            TokenKind::Regular => "regular",
            TokenKind::Voip => "voip",
        }
    }

    /// Parse the client-supplied text form. Unknown text → `None`, which the
    /// api layer turns into a field-level 422.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "regular" => Some(TokenKind::Regular),
            "voip" => Some(TokenKind::Voip),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_both_kinds() {
        for kind in [TokenKind::Regular, TokenKind::Voip] {
            assert_eq!(TokenKind::parse(kind.as_str()), Some(kind));
        }
    }

    #[test]
    fn rejects_unknown_and_differently_cased_text() {
        assert_eq!(TokenKind::parse("VoIP"), None);
        assert_eq!(TokenKind::parse("pushkit"), None);
        assert_eq!(TokenKind::parse(""), None);
    }
}
