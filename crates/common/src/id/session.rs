//! The [`SessionId`] and [`RefreshTokenId`] newtypes (identity slice B).

use crate::id::macros::newtype_id;

newtype_id! {
    /// Unique identifier for an authentication session — a refresh-token *family*
    /// opened on a successful login. Distinct from [`UserId`](crate::UserId): a
    /// user may hold several concurrent sessions (one per device).
    SessionId
}

newtype_id! {
    /// Unique identifier for a single refresh token within a session's rotation
    /// chain. Each `/refresh` mints a new one and consumes the previous.
    RefreshTokenId
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    #[test]
    fn ids_generate_distinct_and_round_trip() {
        assert_ne!(SessionId::generate(), SessionId::generate());
        let id = SessionId::generate();
        assert_eq!(SessionId::from_str(&id.to_string()).unwrap(), id);
        let rt = RefreshTokenId::generate();
        assert_eq!(RefreshTokenId::from_str(&rt.to_string()).unwrap(), rt);
    }
}
