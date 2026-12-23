//! The [`Profile`] value object: freeform descriptive data about a `User`.

use chrono::NaiveDate;

use crate::identity::{Email, Url};

/// Freeform descriptive data about a user. Every field optional — filled in
/// over time, not required at registration. Not itself an aggregate: it has
/// no independent lifecycle or invariants beyond its individual fields' own
/// validity, which their value-object constructors already enforce.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Profile {
    /// Given name.
    pub first_name: Option<String>,
    /// Family name.
    pub last_name: Option<String>,
    /// Contact email. Not a login credential (unlike admin email) — no
    /// uniqueness constraint, no verification flag.
    pub email: Option<Email>,
    /// Free-text country name. Structured geo validation is a later phase
    /// (P15-07).
    pub country: Option<String>,
    /// Free-text state/region name.
    pub state: Option<String>,
    /// Free-text city name.
    pub city: Option<String>,
    /// Personal or business website.
    pub website: Option<Url>,
    /// Date of birth. "Not in the future" is checked in the app layer against
    /// an injected `Clock`, not here (this type has no time dependency).
    pub date_of_birth: Option<NaiveDate>,
    /// Opaque reference to a stored profile image (e.g. a Cloudflare Images
    /// id). Not validated against any provider in this slice — real
    /// Cloudflare integration is deferred to P15-06.
    pub profile_image_id: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_all_none() {
        let p = Profile::default();
        assert_eq!(p.first_name, None);
        assert_eq!(p.email, None);
        assert_eq!(p.date_of_birth, None);
        assert_eq!(p.profile_image_id, None);
    }
}
