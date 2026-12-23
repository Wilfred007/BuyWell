//! The [`Questionnaire`] value object and its four constrained fields: the
//! pre-call intent form a customer fills in for a store/category/keyword
//! call. Mirrors legacy's four Postgres enums
//! (`crates/legacy/migrations/20260116105000_add_call_questionnaire_to_calls.sql`).

/// Why the customer is calling.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallIntentType {
    /// Just looking, not ready to commit yet.
    BrowsingInquiry,
    /// Ready to buy now.
    ReadyToBuy,
    /// A general question, added after the original two-value enum shipped
    /// (`ALTER TYPE call_intent_type ADD VALUE 'enquiry'`, same migration).
    Enquiry,
}

impl CallIntentType {
    /// The stable text form persisted in the `intent_type` column.
    pub fn as_str(&self) -> &'static str {
        match self {
            CallIntentType::BrowsingInquiry => "browsing_inquiry",
            CallIntentType::ReadyToBuy => "ready_to_buy",
            CallIntentType::Enquiry => "enquiry",
        }
    }

    /// Parse the persisted text form. Unknown text → `None`.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "browsing_inquiry" => Some(CallIntentType::BrowsingInquiry),
            "ready_to_buy" => Some(CallIntentType::ReadyToBuy),
            "enquiry" => Some(CallIntentType::Enquiry),
            _ => None,
        }
    }
}

/// How urgent the request is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UrgencyLevel {
    /// Needed right away.
    VeryUrgent,
    /// Needed soon, not urgently.
    SomewhatUrgent,
    /// No particular time pressure.
    NotUrgent,
}

impl UrgencyLevel {
    /// The stable text form persisted in the `urgency_level` column.
    pub fn as_str(&self) -> &'static str {
        match self {
            UrgencyLevel::VeryUrgent => "very_urgent",
            UrgencyLevel::SomewhatUrgent => "somewhat_urgent",
            UrgencyLevel::NotUrgent => "not_urgent",
        }
    }

    /// Parse the persisted text form. Unknown text → `None`.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "very_urgent" => Some(UrgencyLevel::VeryUrgent),
            "somewhat_urgent" => Some(UrgencyLevel::SomewhatUrgent),
            "not_urgent" => Some(UrgencyLevel::NotUrgent),
            _ => None,
        }
    }
}

/// Where the product/service is needed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocationType {
    /// At the customer's home.
    Home,
    /// At the customer's office.
    Office,
    /// Somewhere else.
    Other,
}

impl LocationType {
    /// The stable text form persisted in the `location_type` column.
    pub fn as_str(&self) -> &'static str {
        match self {
            LocationType::Home => "home",
            LocationType::Office => "office",
            LocationType::Other => "other",
        }
    }

    /// Parse the persisted text form. Unknown text → `None`.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "home" => Some(LocationType::Home),
            "office" => Some(LocationType::Office),
            "other" => Some(LocationType::Other),
            _ => None,
        }
    }
}

/// How often the product/service is needed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrequencyType {
    /// A one-off need.
    Once,
    /// Every so often.
    Occasionally,
    /// Very frequently.
    VeryOften,
}

impl FrequencyType {
    /// The stable text form persisted in the `frequency_type` column.
    pub fn as_str(&self) -> &'static str {
        match self {
            FrequencyType::Once => "once",
            FrequencyType::Occasionally => "occasionally",
            FrequencyType::VeryOften => "very_often",
        }
    }

    /// Parse the persisted text form. Unknown text → `None`.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "once" => Some(FrequencyType::Once),
            "occasionally" => Some(FrequencyType::Occasionally),
            "very_often" => Some(FrequencyType::VeryOften),
            _ => None,
        }
    }
}

/// The pre-call questionnaire a customer completes for a store/category/
/// keyword call. On `Call` this is optional (nullable until
/// `questionnaire_confirmed`, per `calls`' own nullable columns); on
/// `RoutingSession` it is required (`routing_sessions`' equivalent columns
/// are `NOT NULL` except `location_type`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Questionnaire {
    /// Why the customer is calling.
    pub intent_type: CallIntentType,
    /// Free-text description of the request. Minimum 100 characters,
    /// enforced at the `api` validation layer (D1), not here — this type
    /// only represents a *confirmed* questionnaire's shape, and the minimum-
    /// length rule is a client-input-quality concern, not a domain invariant
    /// (nothing about the call's correctness depends on the description's
    /// length).
    pub request_description: String,
    /// How urgent the request is.
    pub urgency_level: UrgencyLevel,
    /// One-time or recurring need.
    pub is_one_time: bool,
    /// Where it's needed. `None` is legal — legacy's own column has no
    /// `NOT NULL` on either table.
    pub location_type: Option<LocationType>,
    /// How often it's needed.
    pub frequency_type: FrequencyType,
    /// Image URLs attached to the request.
    pub images: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intent_type_round_trips_through_text_including_the_later_added_variant() {
        for s in [
            CallIntentType::BrowsingInquiry,
            CallIntentType::ReadyToBuy,
            CallIntentType::Enquiry,
        ] {
            assert_eq!(CallIntentType::parse(s.as_str()), Some(s));
        }
        assert_eq!(CallIntentType::parse("???"), None);
    }

    #[test]
    fn urgency_level_round_trips_through_text() {
        for s in [
            UrgencyLevel::VeryUrgent,
            UrgencyLevel::SomewhatUrgent,
            UrgencyLevel::NotUrgent,
        ] {
            assert_eq!(UrgencyLevel::parse(s.as_str()), Some(s));
        }
    }

    #[test]
    fn location_type_round_trips_through_text() {
        for s in [
            LocationType::Home,
            LocationType::Office,
            LocationType::Other,
        ] {
            assert_eq!(LocationType::parse(s.as_str()), Some(s));
        }
    }

    #[test]
    fn frequency_type_round_trips_through_text() {
        for s in [
            FrequencyType::Once,
            FrequencyType::Occasionally,
            FrequencyType::VeryOften,
        ] {
            assert_eq!(FrequencyType::parse(s.as_str()), Some(s));
        }
    }
}
