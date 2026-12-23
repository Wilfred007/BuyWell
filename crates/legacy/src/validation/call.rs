use crate::models::call::QuestionnaireData;

/// Error type for validation failures
#[derive(Debug)]
pub struct ValidationError {
    pub message: String,
}

impl ValidationError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

/// Validates that at least one callee target is provided
pub fn validate_has_callees(
    initial_callees: &[String],
    product_id: Option<i32>,
    store_id: Option<&String>,
) -> Result<(), ValidationError> {
    if initial_callees.is_empty() && product_id.is_none() && store_id.is_none() {
        return Err(ValidationError::new(
            "Either callee_id, callee_ids, product_id, or store_id must be provided",
        ));
    }
    Ok(())
}

/// Validates that all required questionnaire fields are present
pub fn validate_questionnaire_required(
    questionnaire: &Option<QuestionnaireData>,
) -> Result<(), ValidationError> {
    match questionnaire {
        Some(q) => {
            if !q.confirmed {
                return Err(ValidationError::new(
                    "Call questionnaire is required for store/keyword calls. All fields must be completed and confirmed.",
                ));
            }
            Ok(())
        }
        None => Err(ValidationError::new(
            "Call questionnaire is required for store/keyword calls. All fields must be completed and confirmed.",
        )),
    }
}

/// Validates intent_type enum value
pub fn validate_intent_type(intent_type: &str) -> Result<(), ValidationError> {
    match intent_type {
        "browsing_inquiry" | "ready_to_buy" | "enquiry" => Ok(()),
        _ => Err(ValidationError::new(
            "Invalid intent_type. Must be 'browsing_inquiry', 'ready_to_buy', or 'enquiry'",
        )),
    }
}

/// Validates that request description meets length requirements (min 15, max 100)
pub fn validate_request_description(description: &str) -> Result<(), ValidationError> {
    let len = description.trim().len();
    
    if len < 15 {
        return Err(ValidationError::new(
            "Request description must be at least 15 characters long",
        ));
    }
    
    if len > 100 {
        return Err(ValidationError::new(
            "Request description must not exceed 100 characters",
        ));
    }
    
    Ok(())
}

/// Validates urgency_level enum value
pub fn validate_urgency_level(urgency_level: &str) -> Result<(), ValidationError> {
    match urgency_level {
        "very_urgent" | "somewhat_urgent" | "not_urgent" => Ok(()),
        _ => Err(ValidationError::new(
            "Invalid urgency_level. Must be 'very_urgent', 'somewhat_urgent', or 'not_urgent'",
        )),
    }
}

/// Validates location_type enum value
pub fn validate_location_type(location_type: &str) -> Result<(), ValidationError> {
    match location_type {
        "home" | "office" | "other" => Ok(()),
        _ => Err(ValidationError::new(
            "Invalid location_type. Must be 'home', 'office', or 'other'",
        )),
    }
}

/// Validates frequency_type enum value
pub fn validate_frequency_type(frequency_type: &str) -> Result<(), ValidationError> {
    match frequency_type {
        "once" | "occasionally" | "very_often" => Ok(()),
        _ => Err(ValidationError::new(
            "Invalid frequency_type. Must be 'once', 'occasionally', or 'very_often'",
        )),
    }
}

/// Validates all questionnaire fields at once
pub fn validate_questionnaire_fields(
    questionnaire: &QuestionnaireData,
) -> Result<(), ValidationError> {
    validate_intent_type(&questionnaire.intent_type)?;
    validate_request_description(&questionnaire.request_description)?;
    validate_urgency_level(&questionnaire.urgency_level)?;
    if let Some(ref loc) = questionnaire.location_type {
        validate_location_type(loc)?;
    }
    validate_frequency_type(&questionnaire.frequency_type)?;

    if !questionnaire.confirmed {
        return Err(ValidationError::new("Questionnaire must be confirmed"));
    }

    Ok(())
}

/// Complete validation for store/keyword calls
pub fn validate_store_call_params(
    initial_callees: &[String],
    product_id: Option<i32>,
    store_id: Option<&String>,
    questionnaire: &Option<QuestionnaireData>,
) -> Result<(), ValidationError> {
    // Check if this is a store/keyword call
    let is_store_or_keyword_call = product_id.is_some() || store_id.is_some();

    if is_store_or_keyword_call {
        // Validate questionnaire is present and complete
        validate_questionnaire_required(questionnaire)?;

        // Validate all questionnaire fields
        if let Some(q) = questionnaire {
            validate_questionnaire_fields(q)?;
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_validate_intent_type() {
        assert!(validate_intent_type("browsing_inquiry").is_ok());
        assert!(validate_intent_type("ready_to_buy").is_ok());
        assert!(validate_intent_type("enquiry").is_ok());
        assert!(validate_intent_type("invalid").is_err());
    }

    #[test]
    fn test_validate_request_description() {
        let too_short = "Short";  // Less than 15
        let valid_min = "This is at least 15 chars"; // Exactly 15+
        let valid_max = "a".repeat(100); // Exactly 100
        let too_long = "a".repeat(101); // More than 100

        assert!(validate_request_description(too_short).is_err());
        assert!(validate_request_description(&valid_min).is_ok());
        assert!(validate_request_description(&valid_max).is_ok());
        assert!(validate_request_description(&too_long).is_err());
    }

    #[test]
    fn test_validate_urgency_level() {
        assert!(validate_urgency_level("very_urgent").is_ok());
        assert!(validate_urgency_level("somewhat_urgent").is_ok());
        assert!(validate_urgency_level("not_urgent").is_ok());
        assert!(validate_urgency_level("invalid").is_err());
    }

    #[test]
    fn test_validate_location_type() {
        assert!(validate_location_type("home").is_ok());
        assert!(validate_location_type("office").is_ok());
        assert!(validate_location_type("other").is_ok());
        assert!(validate_location_type("invalid").is_err());
    }

    #[test]
    fn test_validate_frequency_type() {
        assert!(validate_frequency_type("once").is_ok());
        assert!(validate_frequency_type("occasionally").is_ok());
        assert!(validate_frequency_type("very_often").is_ok());
        assert!(validate_frequency_type("invalid").is_err());
    }
}
