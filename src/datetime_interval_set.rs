use crate::datetime_interval::coordinate_key;
use crate::{DateTimeCoordinate, DateTimeInterval, DateTimeIntervalError};

#[derive(Clone, Debug, Default, PartialEq)]
/// A normalized union of closed continuous datetime intervals.
///
/// Overlapping and touching intervals are merged. Aware coordinates are
/// compared by instant; naive and aware intervals cannot be mixed.
pub struct DateTimeIntervalSet {
    intervals: Vec<DateTimeInterval<()>>,
}

impl DateTimeIntervalSet {
    /// Create a normalized set from datetime bound pairs.
    pub fn new(
        bounds: impl IntoIterator<Item = (DateTimeCoordinate, DateTimeCoordinate)>,
    ) -> Result<Self, DateTimeIntervalError> {
        let mut intervals = Vec::new();
        let mut awareness = None;
        for (start, stop) in bounds {
            if awareness.is_some_and(|expected| expected != start.is_aware()) {
                return Err(DateTimeIntervalError::MixedAwareness);
            }
            awareness = Some(start.is_aware());
            intervals.push(DateTimeInterval::new(start, stop, ())?);
        }
        intervals.sort_by_key(|interval| coordinate_key(interval.start()));

        let mut normalized: Vec<DateTimeInterval<()>> = Vec::with_capacity(intervals.len());
        for interval in intervals {
            if let Some(previous) = normalized.last_mut() {
                if coordinate_key(previous.stop()) >= coordinate_key(interval.start()) {
                    let stop = if coordinate_key(previous.stop()) >= coordinate_key(interval.stop())
                    {
                        previous.stop().clone()
                    } else {
                        interval.stop().clone()
                    };
                    *previous = DateTimeInterval::new(previous.start().clone(), stop, ())?;
                    continue;
                }
            }
            normalized.push(interval);
        }
        Ok(Self {
            intervals: normalized,
        })
    }

    /// Create a normalized set from valued intervals, ignoring their values.
    pub fn from_intervals<U>(
        intervals: impl IntoIterator<Item = DateTimeInterval<U>>,
    ) -> Result<Self, DateTimeIntervalError> {
        Self::new(
            intervals
                .into_iter()
                .map(|interval| (interval.start().clone(), interval.stop().clone())),
        )
    }

    /// Borrow the sorted, normalized intervals.
    pub fn segments(&self) -> &[DateTimeInterval<()>] {
        &self.intervals
    }

    /// Return the number of normalized intervals.
    pub fn len(&self) -> usize {
        self.intervals.len()
    }

    /// Return whether the set contains no intervals.
    pub fn is_empty(&self) -> bool {
        self.intervals.is_empty()
    }

    /// Return whether any interval contains the coordinate.
    pub fn contains(&self, coordinate: &DateTimeCoordinate) -> Result<bool, DateTimeIntervalError> {
        self.intervals.iter().try_fold(false, |found, interval| {
            if found {
                Ok(true)
            } else {
                interval.contains(coordinate)
            }
        })
    }

    /// Return the union of this set and `other`.
    pub fn union(&self, other: &Self) -> Result<Self, DateTimeIntervalError> {
        Self::from_intervals(self.intervals.iter().chain(&other.intervals).cloned())
    }
}
