//! Keeps `docs/REALTIME.md` and the wire types from drifting apart. The
//! document promises a "Sent to" line for every event, so an event added to
//! `WsOutgoingMessage` without one, or left in the document after it is
//! removed, fails here.

use std::collections::BTreeSet;

use utoipa::OpenApi;

const DOC: &str = include_str!("../../../../docs/REALTIME.md");

/// Every `type` value the generated OpenAPI schema lists for
/// `WsOutgoingMessage`.
fn schema_event_names() -> BTreeSet<String> {
    let spec = serde_json::to_value(crate::openapi::UserApiDoc::openapi())
        .expect("the OpenAPI document serialises");
    spec["components"]["schemas"]["WsOutgoingMessage"]["oneOf"]
        .as_array()
        .expect("WsOutgoingMessage is a oneOf")
        .iter()
        .map(|variant| {
            variant["properties"]["type"]["enum"][0]
                .as_str()
                .expect("each variant pins its `type`")
                .to_string()
        })
        .collect()
}

/// Event names in the document's tables: the first cell of every table row,
/// split on commas, backticks stripped. Rows outside the event tables (the
/// command table, the error-code table) don't start with a PascalCase name.
fn documented_event_names() -> BTreeSet<String> {
    DOC.lines()
        .filter(|line| line.starts_with("| `"))
        .filter_map(|line| line.trim_start_matches('|').split('|').next())
        .flat_map(|cell| cell.split(','))
        .map(|name| name.trim().trim_matches('`').to_string())
        .filter(|name| name.chars().next().is_some_and(|c| c.is_ascii_uppercase()))
        .collect()
}

#[test]
fn the_schema_and_the_document_both_list_events() {
    // Guards against the two sides silently both being empty.
    assert!(schema_event_names().len() > 20);
    assert!(documented_event_names().len() > 20);
}

#[test]
fn every_event_in_the_schema_is_documented() {
    let missing: Vec<_> = schema_event_names()
        .difference(&documented_event_names())
        .cloned()
        .collect();
    assert!(
        missing.is_empty(),
        "events with no row in docs/REALTIME.md: {missing:?}"
    );
}

#[test]
fn every_event_in_the_document_still_exists() {
    let stale: Vec<_> = documented_event_names()
        .difference(&schema_event_names())
        .cloned()
        .collect();
    assert!(
        stale.is_empty(),
        "docs/REALTIME.md describes events that no longer exist: {stale:?}"
    );
}
