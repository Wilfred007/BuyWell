//! The [`GeoCoordinate`] value object.

use crate::error::DomainError;

/// A validated latitude/longitude pair. Not a money type, so plain `f64` is
/// fine here (CLAUDE.md's `f64` ban is about currency amounts).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GeoCoordinate {
    /// Degrees north (+) or south (-) of the equator, in `-90.0..=90.0`.
    pub latitude: f64,
    /// Degrees east (+) or west (-) of the prime meridian, in
    /// `-180.0..=180.0`.
    pub longitude: f64,
}

impl GeoCoordinate {
    /// Validate and construct a coordinate.
    ///
    /// # Errors
    /// [`DomainError::InvalidCoordinate`] if either value is out of range,
    /// `NaN`, or infinite.
    pub fn parse(latitude: f64, longitude: f64) -> Result<Self, DomainError> {
        if !(-90.0..=90.0).contains(&latitude) || !(-180.0..=180.0).contains(&longitude) {
            return Err(DomainError::InvalidCoordinate);
        }
        Ok(Self {
            latitude,
            longitude,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_valid_coordinates() {
        assert!(GeoCoordinate::parse(0.0, 0.0).is_ok());
        assert!(GeoCoordinate::parse(90.0, 180.0).is_ok());
        assert!(GeoCoordinate::parse(-90.0, -180.0).is_ok());
        assert!(GeoCoordinate::parse(6.5244, 3.3792).is_ok());
    }

    #[test]
    fn rejects_out_of_range_latitude() {
        assert_eq!(
            GeoCoordinate::parse(90.1, 0.0).unwrap_err(),
            DomainError::InvalidCoordinate
        );
        assert_eq!(
            GeoCoordinate::parse(-90.1, 0.0).unwrap_err(),
            DomainError::InvalidCoordinate
        );
    }

    #[test]
    fn rejects_out_of_range_longitude() {
        assert_eq!(
            GeoCoordinate::parse(0.0, 180.1).unwrap_err(),
            DomainError::InvalidCoordinate
        );
        assert_eq!(
            GeoCoordinate::parse(0.0, -180.1).unwrap_err(),
            DomainError::InvalidCoordinate
        );
    }

    #[test]
    fn rejects_nan_and_infinite() {
        assert_eq!(
            GeoCoordinate::parse(f64::NAN, 0.0).unwrap_err(),
            DomainError::InvalidCoordinate
        );
        assert_eq!(
            GeoCoordinate::parse(0.0, f64::INFINITY).unwrap_err(),
            DomainError::InvalidCoordinate
        );
    }
}
