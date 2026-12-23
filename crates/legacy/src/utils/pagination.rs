use actix_web::web;
use std::collections::HashMap;

pub const DEFAULT_PAGE: i64 = 1;
pub const DEFAULT_LIMIT: i64 = 10;

/// Extracts pagination parameters from query parameters
///

pub fn extract_pagination(
    query_params: &web::Query<HashMap<String, String>>,
    default_page: i64,
    default_limit: i64,
) -> (i64, i64) {
    let page = match query_params.get("page") {
        Some(value) => match value.parse::<i64>() {
            Ok(page) if page > 0 => page,
            _ => default_page,
        },
        None => default_page,
    };

    let limit = match query_params.get("limit") {
        Some(value) => match value.parse::<i64>() {
            Ok(limit) if (1..=100).contains(&limit) => limit,
            _ => default_limit,
        },
        None => default_limit,
    };

    (page, limit)
}
