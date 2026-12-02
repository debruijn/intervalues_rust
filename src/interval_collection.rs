use crate::{
    meter_analytics::{add_measure, validate_threshold, ValueStatistics},
    BaseInterval, Interval, IntervalSet, MeterAnalyticsError,
};
use num_traits::{Num, ToPrimitive};
use safecast::CastInto;
use std::fmt;
use std::fmt::{Debug, Display, Formatter};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// An error returned by an interval collection operation.
pub enum IntervalCollectionError {
    /// The query interval has a zero value, so its value ratio is undefined.
    ZeroQueryValue,
}

impl Display for IntervalCollectionError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::ZeroQueryValue => write!(f, "query interval value must not be zero"),
        }
    }
}

impl std::error::Error for IntervalCollectionError {}

#[derive(Clone, Hash, Eq, PartialEq, Debug)]
/// A sorted collection of valued intervals, usually returned by
/// [`combine_intervals`](crate::combine_intervals).
///
/// Lookup uses the first matching interval when stored intervals overlap.
/// Empty collections return `None` from bound accessors and zero from value
/// lookups. [`get_values`](Self::get_values) preserves query order.
///
/// # Examples
///
/// ```
/// use intervalues::{combine_intervals, BaseInterval, Interval};
///
/// let intervals = vec![Interval::new(0, 2, 1), Interval::new(1, 3, 2)];
/// let collection = combine_intervals(intervals);
///
/// assert_eq!(collection.get_values(&[0, 1, 2, 3]), vec![1, 1, 3, 2]);
/// assert_eq!(
///     collection.to_vec_as_set(),
///     vec![BaseInterval::new(0, 3)]
/// );
/// ```
pub struct IntervalCollection<T: Num + PartialOrd + Clone + Display, U: Num + PartialOrd + Display>
{
    intervals: Vec<Interval<T, U>>,
    // Binary lookup is only correct when interval ranges do not overlap.
    non_overlapping: bool,
}

impl<T, U> Display for IntervalCollection<T, U>
where
    T: Num + PartialOrd + Clone + Copy + Display,
    U: Num + PartialOrd + Clone + Copy + Display + std::iter::Sum,
{
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.print())
    }
}

impl<T, U> IntervalCollection<T, U>
where
    T: Num + PartialOrd + Clone + Copy + Display,
    U: Num + PartialOrd + Clone + Copy + Display + std::iter::Sum,
{
    // from_vec and combine_intervals keep collections sorted by lower bound.

    /// Create an empty collection.
    pub fn new() -> Self {
        IntervalCollection {
            intervals: Vec::new(),
            non_overlapping: true,
        }
    }

    /// Return a concise display of the collection's bounds and size.
    pub fn print(&self) -> String {
        match self.get_bounds() {
            Some((lb, ub)) => format!(
                "IntervalCollection ({}x between {} and {})",
                self.len(),
                lb,
                ub
            ),
            None => "IntervalCollection (0x empty)".to_owned(),
        }
    }

    /// Return the lower bound of the first interval, or `None` when empty.
    pub fn get_lb(&self) -> Option<T> {
        self.intervals.first().map(|interval| interval.get_lb())
    }

    /// Return the greatest upper bound, or `None` when empty.
    pub fn get_ub(&self) -> Option<T> {
        self.intervals
            .iter()
            .map(|interval| interval.get_ub())
            .max_by(|left, right| {
                left.partial_cmp(right)
                    .expect("interval upper bounds must be comparable")
            })
    }

    /// Return the number of stored intervals.
    pub fn len(&self) -> usize {
        self.intervals.len()
    }

    /// Return whether the collection contains no intervals.
    pub fn is_empty(&self) -> bool {
        self.intervals.is_empty()
    }

    /// Return the outer bounds, or `None` when empty.
    pub fn get_bounds(&self) -> Option<(T, T)> {
        Some((self.get_lb()?, self.get_ub()?))
    }

    /// Return whether any stored interval contains `num`.
    pub fn contains_num(&self, num: T) -> bool {
        self.find_interval(num).is_some()
    }

    /// Return the first matching interval's value, or zero when no interval matches.
    pub fn get_value(&self, num: T) -> U {
        match self.find_interval(num) {
            Some(interval) => interval.get_value(),
            None => U::zero(),
        }
    }

    /// Return the values for `nums` in the same order as the queries.
    ///
    /// Sorted queries over non-overlapping intervals are evaluated in one
    /// forward pass. Other inputs use the same lookup behavior as repeated
    /// calls to [`get_value`](Self::get_value).
    pub fn get_values(&self, nums: &[T]) -> Vec<U> {
        if nums.len() < 2 {
            return nums.iter().map(|&num| self.get_value(num)).collect();
        }
        let is_sorted = nums.windows(2).all(|pair| {
            matches!(
                pair[0].partial_cmp(&pair[1]),
                Some(std::cmp::Ordering::Less | std::cmp::Ordering::Equal)
            )
        });
        if !self.non_overlapping || !is_sorted {
            return nums.iter().map(|&num| self.get_value(num)).collect();
        }

        let first = nums[0];
        let last = nums[nums.len() - 1];
        let interval_start = self
            .intervals
            .partition_point(|interval| interval.get_ub() < first);
        let interval_end = self
            .intervals
            .partition_point(|interval| interval.get_lb() <= last);
        let binary_steps = (usize::BITS - self.intervals.len().leading_zeros()) as usize;
        let sweep_limit = nums.len().saturating_mul(binary_steps).saturating_mul(2);
        if interval_end - interval_start > sweep_limit {
            return nums.iter().map(|&num| self.get_value(num)).collect();
        }

        let mut interval_index = interval_start;
        nums.iter()
            .map(|&num| {
                while interval_index < interval_end && self.intervals[interval_index].get_ub() < num
                {
                    interval_index += 1;
                }
                self.intervals[interval_index..interval_end]
                    .first()
                    .filter(|interval| interval.contains(num))
                    .map_or_else(U::zero, |interval| interval.get_value())
            })
            .collect()
    }

    fn find_interval(&self, num: T) -> Option<&Interval<T, U>> {
        if !self.non_overlapping {
            return self
                .intervals
                .iter()
                .find(|interval| interval.contains(num));
        }

        let next = self
            .intervals
            .partition_point(|interval| interval.get_lb() < num);
        if next > 0 && self.intervals[next - 1].contains(num) {
            return Some(&self.intervals[next - 1]);
        }
        if next < self.intervals.len() && self.intervals[next].contains(num) {
            return Some(&self.intervals[next]);
        }
        None
    }

    fn intervals_are_non_overlapping(intervals: &[Interval<T, U>]) -> bool {
        intervals
            .windows(2)
            .all(|pair| pair[0].get_lb() < pair[1].get_lb() && pair[0].get_ub() <= pair[1].get_lb())
    }

    /// Return whether the collection covers all of `interval`.
    pub fn contains_interval(&self, interval: Interval<T, U>) -> bool {
        let mut to_check = interval;
        for interval in self.intervals.iter() {
            if interval.superset(to_check) {
                return true;
            } else if to_check.get_lb() < interval.get_lb() {
                return false;
            } else if to_check.get_lb() > interval.get_ub() {
                continue;
            } else {
                to_check =
                    Interval::new(interval.get_ub(), to_check.get_ub(), to_check.get_value());
            }
        }
        false
    }

    /// Return all stored intervals containing `coordinate`, in collection order.
    pub fn find_all_containing_num(&self, coordinate: T) -> Vec<Interval<T, U>> {
        self.intervals
            .iter()
            .copied()
            .filter(|interval| interval.contains(coordinate))
            .collect()
    }

    /// Return all stored intervals that contain the complete query interval.
    pub fn find_all_containing_interval(&self, query: Interval<T, U>) -> Vec<Interval<T, U>> {
        self.intervals
            .iter()
            .copied()
            .filter(|interval| interval.superset(query))
            .collect()
    }

    /// Return stored intervals containing `coordinate`, preserving sorted order.
    pub fn filter_by_coordinate(&self, coordinate: T) -> Self {
        Self::from_vec(self.find_all_containing_num(coordinate))
    }

    /// Return stored intervals sharing coordinates with `query`.
    ///
    /// Endpoint-only contact is included, matching the collection's closed
    /// interval semantics.
    pub fn filter_by_range(&self, query: Interval<T, U>) -> Self {
        Self::from_vec(
            self.intervals
                .iter()
                .copied()
                .filter(|interval| interval.overlaps(&query))
                .collect(),
        )
    }

    /// Return the covered parts of `interval`, with each value divided by its query value.
    ///
    /// Uncovered and zero-valued parts are omitted. If stored intervals overlap, the first
    /// interval in collection order supplies the value for the overlapping part.
    ///
    /// Returns [`IntervalCollectionError::ZeroQueryValue`] when `interval` has a zero value.
    pub fn get_value_of_interval_by_parts(
        &self,
        interval: Interval<T, U>,
    ) -> Result<IntervalCollection<T, U>, IntervalCollectionError> {
        let query_value = interval.get_value();
        if query_value == U::zero() {
            return Err(IntervalCollectionError::ZeroQueryValue);
        }

        let query_lb = interval.get_lb();
        let query_ub = interval.get_ub();
        let mut boundaries = vec![query_lb, query_ub];
        for stored_interval in &self.intervals {
            let lb = stored_interval.get_lb();
            let ub = stored_interval.get_ub();
            if lb > query_lb && lb < query_ub {
                boundaries.push(lb);
            }
            if ub > query_lb && ub < query_ub {
                boundaries.push(ub);
            }
        }
        boundaries.sort_by(|left, right| {
            left.partial_cmp(right)
                .expect("interval bounds must be comparable")
        });
        boundaries.dedup();

        let mut values = Vec::new();
        for bounds in boundaries.windows(2) {
            let (lb, ub) = (bounds[0], bounds[1]);
            if let Some(stored_interval) = self
                .intervals
                .iter()
                .find(|stored| stored.get_lb() <= lb && stored.get_ub() >= ub)
            {
                let value = stored_interval.get_value() / query_value;
                if value != U::zero() {
                    values.push(Interval::new(lb, ub, value));
                }
            }
        }
        Ok(IntervalCollection::from_vec(values))
    }

    /// Return whether any stored interval overlaps `other`.
    pub fn get_partially_overlaps_interval(&self, other: &Interval<T, U>) -> bool {
        for interval in self.intervals.iter() {
            if interval.overlaps(other) {
                return true;
            }
        }
        false
    }

    /// Return whether any interval in `other` overlaps this collection.
    pub fn get_partially_overlaps(&self, other: IntervalCollection<T, U>) -> bool {
        for interval in other.intervals.iter() {
            if self.get_partially_overlaps_interval(interval) {
                return true;
            }
        }
        false
    }

    /// Create a collection sorted by lower bound.
    ///
    /// Intervals with equal lower bounds retain their input order.
    pub fn from_vec(mut intervals: Vec<Interval<T, U>>) -> Self {
        intervals.sort_by(|left, right| {
            left.get_lb()
                .partial_cmp(&right.get_lb())
                .expect("interval lower bounds must be comparable")
        });
        let non_overlapping = Self::intervals_are_non_overlapping(&intervals);
        IntervalCollection {
            intervals,
            non_overlapping,
        }
    }

    /// Borrow the stored intervals.
    pub fn as_slice(&self) -> &[Interval<T, U>] {
        &self.intervals
    }

    /// Consume the collection and return its intervals.
    pub fn into_vec(self) -> Vec<Interval<T, U>> {
        self.intervals
    }

    /// Consume the collection and return its intervals.
    pub fn to_vec_owned(self) -> Vec<Interval<T, U>> {
        self.into_vec()
    }

    /// Clone and return the stored intervals.
    pub fn to_vec(&self) -> Vec<Interval<T, U>> {
        self.intervals.clone()
    }

    /// Convert stored intervals to unvalued intervals, merging overlaps.
    pub fn to_vec_as_set(&self) -> Vec<BaseInterval<T>> {
        // TODO: create unvalued BI (no U)
        let mut new = Vec::new();
        if self.is_empty() {
            return new;
        }
        let mut this_interval = self.intervals[0];
        for next_interval in self.intervals[1..].iter() {
            if this_interval.can_join_as_set(next_interval) {
                this_interval = this_interval.join_ign_value(*next_interval);
            } else {
                new.push(this_interval.to_base());
                this_interval = *next_interval;
            }
        }
        new.push(this_interval.to_base());
        new
    }

    /// Return the sum of stored interval widths, counting overlaps separately.
    pub fn total_length(&self) -> T {
        self.intervals
            .iter()
            .fold(T::zero(), |total, interval| total + interval.get_width())
    }
}

impl<T, U> IntervalCollection<T, U>
where
    T: Num + PartialOrd + Clone + Copy + Display + ToPrimitive,
    U: Num + PartialOrd + Clone + Copy + ToPrimitive + std::iter::Sum + Display,
{
    fn value_statistics(
        &self,
        within: Option<BaseInterval<T>>,
    ) -> Result<ValueStatistics, MeterAnalyticsError> {
        if within.is_some_and(|domain| {
            let (start, stop) = domain.get_bounds();
            start == stop
        }) {
            return Err(MeterAnalyticsError::ZeroMeasureDomain);
        }
        let segments = numeric_value_segments(&self.intervals, within)?;
        let mut measures = Vec::new();
        for (start, stop, value) in segments {
            let measure = numeric_span(start, stop)?;
            let value = match value {
                Some(value) => value.to_f64().ok_or(MeterAnalyticsError::InvalidValue)?,
                None => 0.0,
            };
            add_measure(&mut measures, value, measure)?;
        }
        ValueStatistics::from_measures(measures)
    }

    /// Return the measure-weighted mean over represented support or `within`.
    ///
    /// Uncovered parts of an explicit domain contribute zero; continuous
    /// measure is coordinate width.
    pub fn average_value(
        &self,
        within: Option<BaseInterval<T>>,
    ) -> Result<f64, MeterAnalyticsError> {
        self.value_statistics(within)?.average()
    }

    /// Return the smallest value over represented support or `within`.
    pub fn minimum_value(
        &self,
        within: Option<BaseInterval<T>>,
    ) -> Result<f64, MeterAnalyticsError> {
        Ok(self.value_statistics(within)?.minimum())
    }

    /// Return the largest value over represented support or `within`.
    pub fn maximum_value(
        &self,
        within: Option<BaseInterval<T>>,
    ) -> Result<f64, MeterAnalyticsError> {
        Ok(self.value_statistics(within)?.maximum())
    }

    /// Return the measure-weighted median over represented support or `within`.
    pub fn median_value(
        &self,
        within: Option<BaseInterval<T>>,
    ) -> Result<f64, MeterAnalyticsError> {
        Ok(self.value_statistics(within)?.median())
    }

    /// Return all values tied for greatest measure, in ascending order.
    pub fn mode_value(
        &self,
        within: Option<BaseInterval<T>>,
    ) -> Result<Vec<f64>, MeterAnalyticsError> {
        Ok(self.value_statistics(within)?.mode())
    }

    /// Return covered regions whose stored value is at least `minimum`.
    pub fn regions_at_least(&self, minimum: f64) -> Result<IntervalSet<T>, MeterAnalyticsError> {
        validate_threshold(minimum)?;
        let mut regions = Vec::new();
        for (start, stop, value) in numeric_value_segments(&self.intervals, None)? {
            if let Some(value) = value {
                let value = value.to_f64().ok_or(MeterAnalyticsError::InvalidValue)?;
                if !value.is_finite() {
                    return Err(MeterAnalyticsError::InvalidValue);
                }
                if value >= minimum {
                    regions.push(BaseInterval::new(start, stop));
                }
            }
        }
        for interval in &self.intervals {
            if interval.get_lb() == interval.get_ub() {
                let value = self
                    .get_value(interval.get_lb())
                    .to_f64()
                    .ok_or(MeterAnalyticsError::InvalidValue)?;
                if !value.is_finite() {
                    return Err(MeterAnalyticsError::InvalidValue);
                }
                if value >= minimum {
                    regions.push(BaseInterval::new(interval.get_lb(), interval.get_ub()));
                }
            }
        }
        IntervalSet::new(regions).map_err(|_| MeterAnalyticsError::InvalidDomain)
    }

    /// Return represented regions below `maximum`, optionally including
    /// uncovered parts of a continuous domain when zero is below the threshold.
    pub fn regions_below(
        &self,
        maximum: f64,
        within: Option<BaseInterval<T>>,
    ) -> Result<IntervalSet<T>, MeterAnalyticsError> {
        validate_threshold(maximum)?;
        if let Some(domain) = within {
            let (start, stop) = domain.get_bounds();
            if start == stop {
                let value = self
                    .get_value(start)
                    .to_f64()
                    .ok_or(MeterAnalyticsError::InvalidValue)?;
                if !value.is_finite() {
                    return Err(MeterAnalyticsError::InvalidValue);
                }
                return IntervalSet::new((value < maximum).then_some(domain))
                    .map_err(|_| MeterAnalyticsError::InvalidDomain);
            }
        }

        let mut regions = Vec::new();
        for (start, stop, value) in numeric_value_segments(&self.intervals, within)? {
            let qualifies = match value {
                Some(value) => {
                    let value = value.to_f64().ok_or(MeterAnalyticsError::InvalidValue)?;
                    if !value.is_finite() {
                        return Err(MeterAnalyticsError::InvalidValue);
                    }
                    value < maximum
                }
                None => maximum > 0.0,
            };
            if qualifies {
                regions.push(BaseInterval::new(start, stop));
            }
        }
        for interval in &self.intervals {
            let point = interval.get_lb();
            if interval.get_lb() == interval.get_ub()
                && within.is_none_or(|domain| domain.contains(point))
            {
                let value = self
                    .get_value(point)
                    .to_f64()
                    .ok_or(MeterAnalyticsError::InvalidValue)?;
                if !value.is_finite() {
                    return Err(MeterAnalyticsError::InvalidValue);
                }
                if value < maximum {
                    regions.push(BaseInterval::new(point, point));
                }
            }
        }
        IntervalSet::new(regions).map_err(|_| MeterAnalyticsError::InvalidDomain)
    }
}

fn numeric_value_segments<T, U>(
    intervals: &[Interval<T, U>],
    within: Option<BaseInterval<T>>,
) -> Result<Vec<(T, T, Option<U>)>, MeterAnalyticsError>
where
    T: Num + PartialOrd + Copy + Display,
    U: Num + PartialOrd + Copy + Display,
{
    let mut boundaries = Vec::new();
    if let Some(domain) = within {
        let (start, stop) = domain.get_bounds();
        if start.partial_cmp(&stop).is_none() {
            return Err(MeterAnalyticsError::InvalidDomain);
        }
        boundaries.extend([start, stop]);
        for interval in intervals {
            for boundary in [interval.get_lb(), interval.get_ub()] {
                if boundary > start && boundary < stop {
                    boundaries.push(boundary);
                }
            }
        }
    } else {
        if intervals.is_empty() {
            return Ok(Vec::new());
        }
        for interval in intervals {
            boundaries.extend([interval.get_lb(), interval.get_ub()]);
        }
    }
    boundaries.sort_by(|left, right| {
        left.partial_cmp(right)
            .expect("numeric interval bounds must be comparable")
    });
    boundaries.dedup();

    let mut segments = Vec::new();
    for pair in boundaries.windows(2) {
        let (start, stop) = (pair[0], pair[1]);
        if start >= stop {
            continue;
        }
        let value = intervals
            .iter()
            .find(|interval| interval.get_lb() <= start && interval.get_ub() >= stop)
            .map(|interval| interval.get_value());
        if value.is_some() || within.is_some() {
            segments.push((start, stop, value));
        }
    }
    Ok(segments)
}

fn numeric_span<T>(start: T, stop: T) -> Result<f64, MeterAnalyticsError>
where
    T: Num + Copy + ToPrimitive + PartialEq,
{
    let approximate = stop
        .to_f64()
        .zip(start.to_f64())
        .map(|(stop, start)| stop - start);
    if let Some(width) = approximate.filter(|width| width.is_finite() && *width > 0.0) {
        return Ok(width);
    }
    if approximate == Some(0.0) && start != stop {
        let width = (stop - start)
            .to_f64()
            .ok_or(MeterAnalyticsError::InvalidMeasure)?;
        if width.is_finite() && width > 0.0 {
            return Ok(width);
        }
    }
    Err(MeterAnalyticsError::InvalidMeasure)
}

impl<T, U> Default for IntervalCollection<T, U>
where
    T: Num + PartialOrd + Clone + Copy + Display,
    U: Num + PartialOrd + Clone + Copy + Display + std::iter::Sum,
{
    fn default() -> Self {
        Self::new()
    }
}

impl<T, U> IntervalCollection<T, U>
where
    T: Num + PartialOrd + Clone + Copy + Display,
    U: Num + PartialOrd + Clone + Copy + std::iter::Sum + From<T> + Display,
{
    /// Return the sum of each interval's width multiplied by its value.
    pub fn total_value(&self) -> U {
        self.intervals
            .iter()
            .map(|x| <T as CastInto<U>>::cast_into(x.get_width()) * x.get_value())
            .sum()
    }
}

impl<T, U> IntervalCollection<T, U>
where
    T: Num + PartialOrd + Clone + Copy + Display,
    U: Num + PartialOrd + Clone + Copy + ToPrimitive + std::iter::Sum + Display,
{
    /// Convert positive values to integer counts, omitting values below one.
    pub fn to_vec_as_counter(&self) -> Vec<Interval<T, usize>> {
        let mut new = Vec::new();
        if self.is_empty() {
            return new;
        }
        let mut this_interval = self.intervals[0].val_to_count();
        for next_interval in self.intervals[1..].iter() {
            let next_count = next_interval.val_to_count();
            if this_interval.can_join(&next_count) {
                this_interval = this_interval.join(next_count);
            } else {
                if this_interval.get_value() >= 1 {
                    new.push(this_interval);
                }
                this_interval = next_count;
            }
        }
        if this_interval.get_value() >= 1 {
            new.push(this_interval);
        }
        new
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::combine_intervals;

    fn get_input() -> Vec<Interval<i64, i64>> {
        let input: Vec<[i64; 3]> = vec![[0, 2, 1], [1, 3, 2]];
        let input = input
            .iter()
            .map(|x| Interval::new(x[0], x[1], x[2]))
            .collect();
        input
    }

    #[test]
    fn test_bounds() {
        let this = IntervalCollection::from_vec(get_input());
        assert_eq!(this.get_lb(), Some(0));
        assert_eq!(this.get_ub(), Some(3));
        assert_eq!(this.get_bounds(), Some((0, 3)));
    }

    #[test]
    fn test_from_vec_sorts_by_lower_bound() {
        let intervals = vec![
            Interval::new(3, 4, 30),
            Interval::new(0, 1, 10),
            Interval::new(1, 2, 20),
        ];
        let collection = IntervalCollection::from_vec(intervals);

        assert_eq!(
            collection
                .to_vec()
                .into_iter()
                .map(|interval| interval.to_tuple())
                .collect::<Vec<_>>(),
            vec![(0, 1, 10), (1, 2, 20), (3, 4, 30)]
        );
    }

    #[test]
    fn test_slice_and_owned_vector_accessors() {
        let intervals = vec![Interval::new(0, 1, 10), Interval::new(2, 3, 20)];
        let collection = IntervalCollection::from_vec(intervals.clone());

        assert_eq!(collection.as_slice(), intervals.as_slice());
        assert_eq!(collection.clone().into_vec(), intervals);
        assert_eq!(collection.to_vec_owned(), intervals);
    }

    #[test]
    fn test_from_vec_preserves_input_order_for_equal_lower_bounds() {
        let intervals = vec![
            Interval::new(1, 3, 10),
            Interval::new(1, 2, 20),
            Interval::new(0, 1, 30),
        ];
        let collection = IntervalCollection::from_vec(intervals);

        assert_eq!(
            collection
                .to_vec()
                .into_iter()
                .map(|interval| interval.to_tuple())
                .collect::<Vec<_>>(),
            vec![(0, 1, 30), (1, 3, 10), (1, 2, 20)]
        );
    }

    #[test]
    fn test_bounds_include_maximum_upper_bound_for_overlapping_intervals() {
        let collection = IntervalCollection::from_vec(vec![
            Interval::new(1, 10, 1),
            Interval::new(2, 3, 1),
            Interval::new(0, 4, 1),
        ]);

        assert_eq!(collection.get_lb(), Some(0));
        assert_eq!(collection.get_ub(), Some(10));
        assert_eq!(collection.get_bounds(), Some((0, 10)));
    }

    #[test]
    fn test_empty_collection_has_safe_accessors_and_display() {
        let collection = IntervalCollection::<i64, i64>::new();

        assert!(collection.is_empty());
        assert_eq!(collection.get_lb(), None);
        assert_eq!(collection.get_ub(), None);
        assert_eq!(collection.get_bounds(), None);
        assert_eq!(collection.print(), "IntervalCollection (0x empty)");
        assert_eq!(collection.to_string(), "IntervalCollection (0x empty)");
        assert!(collection.get_values(&[]).is_empty());
        assert_eq!(collection.get_values(&[1, 2]), vec![0, 0]);

        let default_collection = IntervalCollection::<i64, i64>::default();
        assert!(default_collection.is_empty());
        assert_eq!(default_collection.len(), 0);
    }

    #[test]
    fn test_contains() {
        let this = combine_intervals::combine_intervals(get_input());
        assert!(this.contains_num(1));
        assert!(this.contains_num(2));
        assert!(this.contains_num(3));
        assert!(!this.contains_num(4));
        assert!(!this.contains_num(-1));
    }

    #[test]
    fn test_value() {
        let this = combine_intervals::combine_intervals(get_input());
        assert_eq!(this.get_value(1), 1);
        assert_eq!(this.get_value(2), 3);
        assert_eq!(this.get_value(3), 2);
        assert_eq!(this.get_value(4), 0);
    }

    #[test]
    fn collection_filters_find_containing_intervals_and_measure_stored_spans() {
        let intervals = vec![Interval::new(0, 2, 1), Interval::new(1, 3, 2)];
        let collection = IntervalCollection::from_vec(intervals.clone());

        assert_eq!(collection.total_length(), 4);
        assert_eq!(collection.total_value(), 6);
        assert_eq!(collection.find_all_containing_num(1), intervals);
        assert_eq!(
            collection.find_all_containing_interval(Interval::new(1, 2, 0)),
            intervals
        );
        assert_eq!(
            collection.filter_by_coordinate(1),
            IntervalCollection::from_vec(intervals.clone())
        );
        assert_eq!(
            collection.filter_by_range(Interval::new(3, 4, 0)),
            IntervalCollection::from_vec(vec![Interval::new(1, 3, 2)])
        );
        assert_eq!(IntervalCollection::<i64, i64>::new().total_length(), 0);
    }

    #[test]
    fn test_batch_lookup_matches_single_lookup_for_sorted_and_unsorted_queries() {
        let collection = IntervalCollection::from_vec(vec![
            Interval::new(0, 1, 10),
            Interval::new(1, 2, 20),
            Interval::new(4, 5, 0),
        ]);
        let sorted_queries = [-1, 0, 1, 1, 2, 3, 4, 5, 6];
        let unsorted_queries = [5, 1, 3, -1, 4, 2, 0, 6, 1];

        for queries in [&sorted_queries[..], &unsorted_queries[..]] {
            assert_eq!(
                collection.get_values(queries),
                queries
                    .iter()
                    .map(|&query| collection.get_value(query))
                    .collect::<Vec<_>>()
            );
        }
    }

    #[test]
    fn test_lookup_preserves_first_match_for_overlapping_intervals() {
        let collection =
            IntervalCollection::from_vec(vec![Interval::new(0, 5, 0), Interval::new(2, 3, 7)]);

        assert!(collection.contains_num(4));
        assert_eq!(collection.get_value(2), 0);
        assert_eq!(collection.get_value(4), 0);
        assert_eq!(collection.get_values(&[4, 2, 3]), vec![0, 0, 0]);
    }

    #[test]
    fn test_closed_endpoints_and_shared_boundary_lookup() {
        let collection = combine_intervals::combine_intervals(vec![
            Interval::new(0, 1, 1),
            Interval::new(1, 2, 2),
        ]);

        assert!(collection.contains_num(0));
        assert!(collection.contains_num(1));
        assert!(collection.contains_num(2));
        assert_eq!(collection.get_value(0), 1);
        assert_eq!(collection.get_value(1), 1);
        assert_eq!(collection.get_value(2), 2);
        assert_eq!(collection.total_value(), 3);
    }

    #[test]
    fn test_contains_interval() {
        let this = combine_intervals::combine_intervals(get_input());
        assert!(this.contains_interval(Interval::new(1, 2, 1)));
        assert!(this.contains_interval(Interval::new(0, 2, 1)));
        assert!(this.contains_interval(Interval::new(0, 3, 1)));
        assert!(this.contains_interval(Interval::new(1, 2, 6)));
        assert!(!this.contains_interval(Interval::new(-1, 2, 1)));
    }

    #[test]
    fn test_value_interval_by_parts_across_multiple_segments() {
        let collection = combine_intervals::combine_intervals(get_input());
        let expected =
            IntervalCollection::from_vec(vec![Interval::new(1, 2, 1), Interval::new(2, 3, 1)]);

        assert_eq!(
            collection
                .get_value_of_interval_by_parts(Interval::new(-1, 4, 2))
                .unwrap(),
            expected
        );
    }

    #[test]
    fn test_value_interval_by_parts_clips_to_covered_segments() {
        let collection = combine_intervals::combine_intervals(vec![
            Interval::new(0, 1, 2),
            Interval::new(3, 4, 4),
        ]);
        let expected =
            IntervalCollection::from_vec(vec![Interval::new(0, 1, 1), Interval::new(3, 4, 2)]);

        assert_eq!(
            collection
                .get_value_of_interval_by_parts(Interval::new(-1, 5, 2))
                .unwrap(),
            expected
        );
    }

    #[test]
    fn test_value_interval_by_parts_returns_empty_without_overlap() {
        let collection = combine_intervals::combine_intervals(get_input());

        assert_eq!(
            collection
                .get_value_of_interval_by_parts(Interval::new(5, 6, 2))
                .unwrap(),
            IntervalCollection::new()
        );
    }

    #[test]
    fn test_value_interval_by_parts_uses_first_match_for_overlaps_and_skips_zero_values() {
        let collection =
            IntervalCollection::from_vec(vec![Interval::new(0, 2, 0), Interval::new(1, 3, 4)]);
        let expected = IntervalCollection::from_vec(vec![Interval::new(2, 3, 2)]);

        assert_eq!(
            collection
                .get_value_of_interval_by_parts(Interval::new(0, 3, 2))
                .unwrap(),
            expected
        );
    }

    #[test]
    fn test_value_interval_by_parts_returns_error_for_zero_query_value() {
        let collection = combine_intervals::combine_intervals(get_input());

        assert_eq!(
            collection.get_value_of_interval_by_parts(Interval::new(0, 1, 0)),
            Err(IntervalCollectionError::ZeroQueryValue)
        );
    }

    #[test]
    fn test_total_value() {
        let this = combine_intervals::combine_intervals(get_input());
        assert_eq!(this.total_value(), 6);
    }

    #[test]
    fn test_len() {
        let this = IntervalCollection::from_vec(get_input());
        assert_eq!(this.len(), 2);
        let this = combine_intervals::combine_intervals(get_input());
        assert_eq!(this.len(), 3);
    }

    #[test]
    fn meter_analytics_weight_continuous_spans_and_include_domain_gaps() {
        let collection = IntervalCollection::from_vec(vec![
            Interval::new(0_i64, 2, 2.0),
            Interval::new(4, 6, 4.0),
        ]);
        let domain = BaseInterval::new(0, 6);

        assert_eq!(collection.average_value(None), Ok(3.0));
        assert_eq!(collection.minimum_value(None), Ok(2.0));
        assert_eq!(collection.maximum_value(None), Ok(4.0));
        assert_eq!(collection.median_value(None), Ok(3.0));
        assert_eq!(collection.mode_value(None), Ok(vec![2.0, 4.0]));
        assert_eq!(collection.average_value(Some(domain)), Ok(2.0));
        assert_eq!(collection.minimum_value(Some(domain)), Ok(0.0));
        assert_eq!(collection.maximum_value(Some(domain)), Ok(4.0));
        assert_eq!(collection.median_value(Some(domain)), Ok(2.0));
        assert_eq!(collection.mode_value(Some(domain)), Ok(vec![0.0, 2.0, 4.0]));
        assert_eq!(
            collection.regions_at_least(3.0).unwrap().segments(),
            &[BaseInterval::new(4, 6)]
        );
        assert_eq!(
            collection
                .regions_below(3.0, Some(domain))
                .unwrap()
                .segments(),
            &[BaseInterval::new(0, 4)]
        );
    }

    #[test]
    fn meter_analytics_reject_empty_and_zero_measure_domains_and_non_finite_thresholds() {
        let empty = IntervalCollection::<i64, f64>::new();
        assert_eq!(
            empty.average_value(None),
            Err(MeterAnalyticsError::EmptySupport)
        );
        assert_eq!(
            empty.average_value(Some(BaseInterval::new(1, 1))),
            Err(MeterAnalyticsError::ZeroMeasureDomain)
        );
        assert_eq!(
            empty.regions_at_least(f64::INFINITY),
            Err(MeterAnalyticsError::InvalidThreshold)
        );
    }

    #[test]
    fn meter_analytics_preserve_first_match_precedence_for_overlaps() {
        let collection = IntervalCollection::from_vec(vec![
            Interval::new(0_i64, 2, 1.0),
            Interval::new(1, 3, 10.0),
        ]);
        assert_eq!(collection.average_value(None), Ok(4.0));
        assert_eq!(collection.median_value(None), Ok(1.0));
    }
}
