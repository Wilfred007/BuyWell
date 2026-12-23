//! Q-13 regression guard: the OTP "default token" backdoor must never return to
//! the legacy auth service. This scans the source of `auth_service.rs` for the
//! markers of the removed backdoor. The needles live here, in the test file, and
//! scan a *separate* source file — so there is no self-reference false positive.

const AUTH_SERVICE_SRC: &str = include_str!("../src/services/auth_service.rs");

#[test]
fn no_default_token_backdoor_markers_remain() {
    for needle in [
        "get_default_tokens",
        "is_default_token",
        "is_development_token",
        "Use any of these tokens",
    ] {
        assert!(
            !AUTH_SERVICE_SRC.contains(needle),
            "Q-13 backdoor marker {needle:?} is still present in auth_service.rs"
        );
    }
}
