//! The [`ImageDimensions`] value object: the pixel width and height a client
//! reports for an image message.

use crate::error::DomainError;

/// Validated pixel dimensions of an image. Clients use them to reserve layout
/// space before the image loads, so a zero or absurd side would produce a
/// broken or hostile layout; both sides must be within
/// `1..=`[`ImageDimensions::MAX_SIDE`]. They are client-reported and
/// presentation-only; the server does not read the image to verify them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImageDimensions {
    width: u32,
    height: u32,
}

impl ImageDimensions {
    /// The largest accepted side, in pixels.
    pub const MAX_SIDE: u32 = 16384;

    /// Validate a width and height.
    ///
    /// # Errors
    /// [`DomainError::InvalidImageDimensions`] if either side is zero or over
    /// [`Self::MAX_SIDE`].
    pub fn new(width: u32, height: u32) -> Result<Self, DomainError> {
        let valid = 1..=Self::MAX_SIDE;
        if !valid.contains(&width) || !valid.contains(&height) {
            return Err(DomainError::InvalidImageDimensions);
        }
        Ok(Self { width, height })
    }

    /// Width in pixels.
    pub const fn width(self) -> u32 {
        self.width
    }

    /// Height in pixels.
    pub const fn height(self) -> u32 {
        self.height
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_the_inclusive_bounds() {
        let min = ImageDimensions::new(1, 1).unwrap();
        assert_eq!((min.width(), min.height()), (1, 1));
        let max = ImageDimensions::new(16384, 16384).unwrap();
        assert_eq!((max.width(), max.height()), (16384, 16384));
    }

    #[test]
    fn rejects_zero_and_oversized_sides() {
        for (w, h) in [(0, 10), (10, 0), (16385, 10), (10, 16385)] {
            assert!(matches!(
                ImageDimensions::new(w, h),
                Err(DomainError::InvalidImageDimensions)
            ));
        }
    }
}
