use crate::BaseInterval;
use num_traits::{Num, ToPrimitive};
use std::fmt;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// An error returned while constructing or clipping a numeric interval set.
pub enum IntervalSetError {
    /// Bounds must be comparable and must not contain NaN.
    InvalidBounds,
}

impl fmt::Display for IntervalSetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidBounds => {
                f.write_str("interval-set bounds must be comparable and not NaN")
            }
        }
    }
}

impl std::error::Error for IntervalSetError {}

#[derive(Clone, Debug, PartialEq)]
/// A normalized union of closed numeric intervals.
///
/// Overlapping and touching intervals are merged. Because closed intervals
/// cannot represent the open boundaries produced by exact set subtraction,
/// `difference` retains the subtraction boundary points where needed.
///
/// ```
/// use intervalues::{BaseInterval, IntervalSet};
///
/// let left = IntervalSet::new([BaseInterval::new(0.0, 3.0)]).unwrap();
/// let right = IntervalSet::new([BaseInterval::new(1.0, 2.0)]).unwrap();
/// let difference = left.difference(&right);
/// assert_eq!(
///     difference.segments(),
///     &[BaseInterval::new(0.0, 1.0), BaseInterval::new(2.0, 3.0)]
/// );
/// ```
pub struct IntervalSet<T: Num + PartialOrd + Clone + fmt::Display> {
    intervals: Vec<BaseInterval<T>>,
}

impl<T> IntervalSet<T>
where
    T: Num + Copy + PartialOrd + ToPrimitive + fmt::Display,
{
    /// Create a normalized set from closed numeric intervals.
    ///
    /// Empty input creates an empty set. NaN or incomparable bounds are
    /// rejected; infinite numeric bounds are allowed.
    pub fn new(
        intervals: impl IntoIterator<Item = BaseInterval<T>>,
    ) -> Result<Self, IntervalSetError> {
        let intervals: Vec<_> = intervals.into_iter().collect();
        for interval in &intervals {
            let (start, stop) = interval.get_bounds();
            if start.partial_cmp(&stop).is_none()
                || start.to_f64().is_some_and(f64::is_nan)
                || stop.to_f64().is_some_and(f64::is_nan)
            {
                return Err(IntervalSetError::InvalidBounds);
            }
        }
        Ok(Self::normalize(intervals))
    }

    fn normalize(mut intervals: Vec<BaseInterval<T>>) -> Self {
        intervals.sort_by(|left, right| {
            left.get_lb()
                .partial_cmp(&right.get_lb())
                .expect("validated interval-set bounds are comparable")
                .then_with(|| {
                    left.get_ub()
                        .partial_cmp(&right.get_ub())
                        .expect("validated interval-set bounds are comparable")
                })
        });

        let mut normalized: Vec<BaseInterval<T>> = Vec::with_capacity(intervals.len());
        for interval in intervals {
            if let Some(previous) = normalized.last_mut() {
                if interval.get_lb() <= previous.get_ub() {
                    let stop = if previous.get_ub() > interval.get_ub() {
                        previous.get_ub()
                    } else {
                        interval.get_ub()
                    };
                    *previous = BaseInterval::new(previous.get_lb(), stop);
                    continue;
                }
            }
            normalized.push(interval);
        }
        Self {
            intervals: normalized,
        }
    }

    /// Borrow the sorted, normalized intervals.
    pub fn segments(&self) -> &[BaseInterval<T>] {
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

    /// Return the outer bounds, or `None` for an empty set.
    pub fn get_bounds(&self) -> Option<(T, T)> {
        Some((
            self.intervals.first()?.get_lb(),
            self.intervals.last()?.get_ub(),
        ))
    }

    /// Return whether any interval contains `coordinate`.
    pub fn contains(&self, coordinate: T) -> bool {
        self.intervals
            .iter()
            .any(|interval| interval.contains(coordinate))
    }

    /// Return whether the set covers the complete closed interval.
    pub fn contains_interval(&self, query: BaseInterval<T>) -> bool {
        self.intervals
            .iter()
            .any(|interval| interval.superset(query))
    }

    /// Return the union of this set and `other`.
    pub fn union(&self, other: &Self) -> Self {
        Self::normalize(
            self.intervals
                .iter()
                .chain(&other.intervals)
                .copied()
                .collect(),
        )
    }

    /// Return the closed-interval intersection, including shared endpoints.
    pub fn intersection(&self, other: &Self) -> Self {
        let mut intersections = Vec::new();
        let (mut left_index, mut right_index) = (0, 0);
        while left_index < self.intervals.len() && right_index < other.intervals.len() {
            let left = self.intervals[left_index];
            let right = other.intervals[right_index];
            let start = if left.get_lb() > right.get_lb() {
                left.get_lb()
            } else {
                right.get_lb()
            };
            let stop = if left.get_ub() < right.get_ub() {
                left.get_ub()
            } else {
                right.get_ub()
            };
            if start <= stop {
                intersections.push(BaseInterval::new(start, stop));
            }
            match left
                .get_ub()
                .partial_cmp(&right.get_ub())
                .expect("validated bounds")
            {
                std::cmp::Ordering::Less => left_index += 1,
                std::cmp::Ordering::Greater => right_index += 1,
                std::cmp::Ordering::Equal => {
                    left_index += 1;
                    right_index += 1;
                }
            }
        }
        Self::normalize(intersections)
    }

    /// Return this set minus `other`.
    ///
    /// Closed intervals cannot encode half-open differences, so the resulting
    /// segments retain touching subtraction endpoints. Subtracting a single
    /// interior point therefore does not remove that point from the result.
    pub fn difference(&self, other: &Self) -> Self {
        let mut remaining = self.intervals.clone();
        for removal in &other.intervals {
            let mut next = Vec::new();
            for candidate in remaining {
                if removal.get_ub() < candidate.get_lb() || removal.get_lb() > candidate.get_ub() {
                    next.push(candidate);
                    continue;
                }
                if candidate.get_lb() < removal.get_lb() {
                    next.push(BaseInterval::new(candidate.get_lb(), removal.get_lb()));
                }
                if removal.get_ub() < candidate.get_ub() {
                    next.push(BaseInterval::new(removal.get_ub(), candidate.get_ub()));
                }
            }
            remaining = next;
            if remaining.is_empty() {
                break;
            }
        }
        Self::normalize(remaining)
    }

    /// Return the coordinates present in exactly one of the two sets.
    pub fn symmetric_difference(&self, other: &Self) -> Self {
        self.difference(other).union(&other.difference(self))
    }

    /// Return whether the sets share no coordinates.
    pub fn is_disjoint(&self, other: &Self) -> bool {
        let (mut left_index, mut right_index) = (0, 0);
        while left_index < self.intervals.len() && right_index < other.intervals.len() {
            let left = self.intervals[left_index];
            let right = other.intervals[right_index];
            if left.get_ub() >= right.get_lb() && right.get_ub() >= left.get_lb() {
                return false;
            }
            if left.get_ub() < right.get_ub() {
                left_index += 1;
            } else {
                right_index += 1;
            }
        }
        true
    }

    /// Return whether every coordinate in this set is covered by `other`.
    pub fn is_subset(&self, other: &Self) -> bool {
        self.difference(other).is_empty()
    }

    /// Return whether `other` is covered by this set.
    pub fn is_superset(&self, other: &Self) -> bool {
        other.is_subset(self)
    }

    /// Return the portion of this set intersecting a closed interval.
    pub fn clip(&self, interval: BaseInterval<T>) -> Result<Self, IntervalSetError> {
        let clip = Self::new([interval])?;
        Ok(self.intersection(&clip))
    }

    /// Return the sum of normalized interval widths.
    pub fn total_length(&self) -> T {
        self.intervals
            .iter()
            .fold(T::zero(), |total, interval| total + interval.get_width())
    }
}

impl<T> Default for IntervalSet<T>
where
    T: Num + PartialOrd + Clone + fmt::Display,
{
    fn default() -> Self {
        Self {
            intervals: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(ranges: &[(f64, f64)]) -> IntervalSet<f64> {
        IntervalSet::new(
            ranges
                .iter()
                .map(|&(start, stop)| BaseInterval::new(start, stop)),
        )
        .unwrap()
    }

    #[test]
    fn constructor_sorts_and_merges_overlapping_or_touching_ranges() {
        let intervals = IntervalSet::new([
            BaseInterval::new(4.0, 5.0),
            BaseInterval::new(1.0, 3.0),
            BaseInterval::new(0.0, 2.0),
            BaseInterval::new(3.0, 4.0),
        ])
        .unwrap();

        assert_eq!(intervals.segments(), &[BaseInterval::new(0.0, 5.0)]);
        assert_eq!(intervals.total_length(), 5.0);
    }

    #[test]
    fn intersection_and_clipping_include_closed_endpoint_contacts() {
        let left = set(&[(0.0, 3.0), (5.0, 8.0)]);
        let right = set(&[(2.0, 6.0)]);

        assert_eq!(left.total_length(), 6.0);
        assert_eq!(
            left.intersection(&right).segments(),
            &[BaseInterval::new(2.0, 3.0), BaseInterval::new(5.0, 6.0)]
        );
        assert_eq!(
            set(&[(0.0, 1.0)])
                .intersection(&set(&[(1.0, 2.0)]))
                .segments(),
            &[BaseInterval::new(1.0, 1.0)]
        );
        assert_eq!(
            left.clip(BaseInterval::new(2.0, 5.0)).unwrap().segments(),
            &[BaseInterval::new(2.0, 3.0), BaseInterval::new(5.0, 5.0)]
        );
    }

    #[test]
    fn difference_preserves_representable_closed_boundaries() {
        assert_eq!(
            set(&[(0.0, 3.0)])
                .difference(&set(&[(1.0, 2.0)]))
                .segments(),
            &[BaseInterval::new(0.0, 1.0), BaseInterval::new(2.0, 3.0)]
        );
        assert_eq!(
            set(&[(0.0, 2.0)])
                .difference(&set(&[(2.0, 3.0)]))
                .segments(),
            &[BaseInterval::new(0.0, 2.0)]
        );
        assert_eq!(
            set(&[(0.0, 2.0)])
                .difference(&set(&[(1.0, 1.0)]))
                .segments(),
            &[BaseInterval::new(0.0, 2.0)]
        );
    }

    #[test]
    fn union_symmetric_difference_and_coverage_predicates_are_consistent() {
        let left = set(&[(0.0, 3.0)]);
        let right = set(&[(2.0, 5.0)]);
        assert_eq!(
            left.union(&right).segments(),
            &[BaseInterval::new(0.0, 5.0)]
        );
        assert_eq!(
            left.symmetric_difference(&right).segments(),
            &[BaseInterval::new(0.0, 2.0), BaseInterval::new(3.0, 5.0)]
        );
        assert!(set(&[(0.0, 2.0), (2.0, 4.0)]).is_subset(&set(&[(0.0, 4.0)])));
        assert!(set(&[(0.0, 4.0)]).is_superset(&set(&[(1.0, 3.0)])));
        assert!(set(&[(0.0, 1.0)]).is_disjoint(&set(&[(2.0, 3.0)])));
        assert!(!set(&[(0.0, 1.0)]).is_disjoint(&set(&[(1.0, 2.0)])));
        assert!(!set(&[(0.0, 4.0)]).is_subset(&set(&[(0.0, 3.0)])));
    }

    #[test]
    fn empty_sets_and_invalid_bounds_are_handled() {
        let empty = IntervalSet::<f64>::default();
        assert!(empty.is_empty());
        assert_eq!(empty.get_bounds(), None);
        assert!(empty.is_subset(&set(&[(0.0, 1.0)])));
        assert!(empty.is_disjoint(&set(&[(0.0, 1.0)])));
        assert!(set(&[(0.0, 1.0)]).intersection(&empty).is_empty());
        assert_eq!(empty.union(&set(&[(0.0, 1.0)])), set(&[(0.0, 1.0)]));
        assert_eq!(set(&[(0.0, 1.0)]).difference(&empty), set(&[(0.0, 1.0)]));
        assert!(set(&[(0.0, 1.0)])
            .difference(&set(&[(0.0, 1.0)]))
            .is_empty());
        assert_eq!(
            IntervalSet::new([BaseInterval::new(0.0, f64::NAN)]),
            Err(IntervalSetError::InvalidBounds)
        );
        assert_eq!(
            empty.clip(BaseInterval::new(f64::NAN, 1.0)),
            Err(IntervalSetError::InvalidBounds)
        );
    }
}
