//! The [`AudioWaveform`] value object: the bar heights a client draws for a
//! voice note.

use crate::error::DomainError;

/// A voice note's waveform: 1 to [`AudioWaveform::MAX_SAMPLES`] bar heights,
/// each `0..=255`. The client computes it while recording; the server only
/// bounds it so a message cannot carry an arbitrarily large payload into every
/// list response. Samples are presentation-only and never interpreted as audio.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioWaveform(Vec<u8>);

impl AudioWaveform {
    /// The most samples a waveform may hold.
    pub const MAX_SAMPLES: usize = 128;

    /// Validate a client-supplied waveform.
    ///
    /// # Errors
    /// [`DomainError::InvalidWaveform`] if empty or over [`Self::MAX_SAMPLES`].
    pub fn new(samples: Vec<u8>) -> Result<Self, DomainError> {
        if samples.is_empty() || samples.len() > Self::MAX_SAMPLES {
            return Err(DomainError::InvalidWaveform);
        }
        Ok(Self(samples))
    }

    /// The bar heights, in order.
    pub fn samples(&self) -> &[u8] {
        &self.0
    }

    /// The `SMALLINT[]` storage form. Postgres has no unsigned byte array type,
    /// and `SMALLINT` holds `0..=255` without wrapping.
    pub fn to_stored(&self) -> Vec<i16> {
        self.0.iter().map(|&sample| i16::from(sample)).collect()
    }

    /// Rebuild from the storage form.
    ///
    /// # Errors
    /// [`DomainError::InvalidWaveform`] if the stored array is empty, too long,
    /// or holds a value outside `0..=255`; the table CHECK forbids all three,
    /// so this means corrupt storage.
    pub fn from_stored(stored: &[i16]) -> Result<Self, DomainError> {
        let samples = stored
            .iter()
            .map(|&value| u8::try_from(value).map_err(|_| DomainError::InvalidWaveform))
            .collect::<Result<Vec<u8>, _>>()?;
        Self::new(samples)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_one_to_the_maximum_number_of_samples() {
        assert_eq!(AudioWaveform::new(vec![0]).unwrap().samples(), &[0]);
        let full = vec![255; AudioWaveform::MAX_SAMPLES];
        assert_eq!(
            AudioWaveform::new(full.clone()).unwrap().samples(),
            &full[..]
        );
    }

    #[test]
    fn rejects_empty_and_oversized_waveforms() {
        for samples in [vec![], vec![1; AudioWaveform::MAX_SAMPLES + 1]] {
            assert!(matches!(
                AudioWaveform::new(samples),
                Err(DomainError::InvalidWaveform)
            ));
        }
    }

    #[test]
    fn round_trips_through_the_signed_storage_form() {
        let waveform = AudioWaveform::new(vec![0, 7, 128, 255]).unwrap();
        let stored = waveform.to_stored();
        assert_eq!(stored, vec![0i16, 7, 128, 255]);
        assert_eq!(AudioWaveform::from_stored(&stored).unwrap(), waveform);
    }

    #[test]
    fn stored_values_outside_a_byte_are_corrupt() {
        for bad in [vec![-1i16], vec![256i16], vec![]] {
            assert!(matches!(
                AudioWaveform::from_stored(&bad),
                Err(DomainError::InvalidWaveform)
            ));
        }
    }
}
