//! The [`StoreHours`] value object: a store's weekly open/close schedule.

use chrono::{NaiveTime, Weekday};

use crate::error::DomainError;

/// One weekday's open/close window. `open_time`/`close_time` both `None`
/// means closed that day; both `Some` means open during that window. A
/// mismatched pair (one `Some`, one `None`) is rejected by `StoreHours::new`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DayHours {
    /// Which day of the week this entry describes.
    pub day_of_week: Weekday,
    /// Opening time, or `None` if closed this day.
    pub open_time: Option<NaiveTime>,
    /// Closing time, or `None` if closed this day.
    pub close_time: Option<NaiveTime>,
}

/// A store's full weekly schedule: exactly one [`DayHours`] entry per
/// [`Weekday`], no duplicates, no gaps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreHours(Vec<DayHours>);

impl StoreHours {
    /// Validate and build a weekly schedule.
    ///
    /// # Errors
    /// [`DomainError::InvalidStoreHours`] if `days` does not contain exactly
    /// one entry per weekday (a duplicate or a missing day), or if any entry
    /// has exactly one of `open_time`/`close_time` set — a store is either
    /// closed that day (both `None`) or open during a window (both `Some`).
    pub fn new(days: Vec<DayHours>) -> Result<Self, DomainError> {
        if days.len() != 7 {
            return Err(DomainError::InvalidStoreHours);
        }
        let mut seen = [false; 7];
        for day in &days {
            let idx = day.day_of_week.num_days_from_monday() as usize;
            if seen[idx] {
                return Err(DomainError::InvalidStoreHours);
            }
            seen[idx] = true;
            if day.open_time.is_some() != day.close_time.is_some() {
                return Err(DomainError::InvalidStoreHours);
            }
        }
        Ok(Self(days))
    }

    /// The seven daily entries, in the order they were supplied.
    pub fn days(&self) -> &[DayHours] {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn full_week_closed() -> Vec<DayHours> {
        [
            Weekday::Mon,
            Weekday::Tue,
            Weekday::Wed,
            Weekday::Thu,
            Weekday::Fri,
            Weekday::Sat,
            Weekday::Sun,
        ]
        .into_iter()
        .map(|day_of_week| DayHours {
            day_of_week,
            open_time: None,
            close_time: None,
        })
        .collect()
    }

    #[test]
    fn accepts_a_full_week_all_closed() {
        assert!(StoreHours::new(full_week_closed()).is_ok());
    }

    #[test]
    fn accepts_a_day_with_both_times_set() {
        let mut days = full_week_closed();
        days[0].open_time = NaiveTime::from_hms_opt(9, 0, 0);
        days[0].close_time = NaiveTime::from_hms_opt(17, 0, 0);
        assert!(StoreHours::new(days).is_ok());
    }

    #[test]
    fn rejects_fewer_than_seven_days() {
        let mut days = full_week_closed();
        days.pop();
        assert_eq!(StoreHours::new(days), Err(DomainError::InvalidStoreHours));
    }

    #[test]
    fn rejects_a_duplicate_weekday() {
        let mut days = full_week_closed();
        days[6].day_of_week = Weekday::Mon; // duplicate, and Sun is now missing
        assert_eq!(StoreHours::new(days), Err(DomainError::InvalidStoreHours));
    }

    #[test]
    fn rejects_a_mismatched_open_close_pair() {
        let mut days = full_week_closed();
        days[0].open_time = NaiveTime::from_hms_opt(9, 0, 0);
        // close_time left None — open without a close time is invalid.
        assert_eq!(StoreHours::new(days), Err(DomainError::InvalidStoreHours));
    }
}
