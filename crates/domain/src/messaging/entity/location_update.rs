//! The [`LocationUpdate`] entity: one point in a location-sharing session's
//! live trail. Stored only in Redis with a TTL (never Postgres) — matches
//! legacy's privacy design, which keeps no persistent location history.

use chrono::{DateTime, Utc};
use kudicall_common::LocationSharingSessionId;

use crate::messaging::value_object::GeoCoordinate;

/// A single reported location within a session.
#[derive(Debug, Clone, PartialEq)]
pub struct LocationUpdate {
    /// The session this update belongs to.
    pub session_id: LocationSharingSessionId,
    /// Where the sharer was.
    pub coordinate: GeoCoordinate,
    /// GPS accuracy in meters, if the device reported one.
    pub accuracy: Option<f64>,
    /// Direction of travel in degrees (0-360), if reported.
    pub heading: Option<f64>,
    /// Speed of travel in meters per second, if reported.
    pub speed: Option<f64>,
    /// When this update was recorded.
    pub timestamp: DateTime<Utc>,
}

impl LocationUpdate {
    /// Build a fresh update stamped `now`.
    pub fn new(
        session_id: LocationSharingSessionId,
        coordinate: GeoCoordinate,
        accuracy: Option<f64>,
        heading: Option<f64>,
        speed: Option<f64>,
        now: DateTime<Utc>,
    ) -> Self {
        Self {
            session_id,
            coordinate,
            accuracy,
            heading,
            speed,
            timestamp: now,
        }
    }
}
