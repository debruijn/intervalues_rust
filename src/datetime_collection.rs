use crate::datetime_interval::{coordinate_key, validate_timezone_arguments};
use crate::{DateTimeCoordinate, DateTimeInterval, DateTimeIntervalError, DateTimeTimeZone};
use num_traits::{FromPrimitive, Num, ToPrimitive};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum CombinationKind {
    Meter,
    Counter,
    Set,
}

#[derive(Clone, Debug, PartialEq)]
/// A sorted collection of continuous datetime intervals.
///
/// Combined collections retain normalized segments and support direct and
/// batch point lookups. A point on a shared boundary matches the earlier
/// segment, consistent with the Python interval collections.
#[allow(clippy::derive_partial_eq_without_eq)]
pub struct DateTimeIntervalCollection<U = f64> {
    intervals: Vec<DateTimeInterval<U>>,
}

impl<U> DateTimeIntervalCollection<U> {
    /// Create an empty collection.
    pub fn new() -> Self {
        Self {
            intervals: Vec::new(),
        }
    }

    /// Create a sorted collection from intervals after validating their domain.
    pub fn from_vec(
        mut intervals: Vec<DateTimeInterval<U>>,
    ) -> Result<Self, DateTimeIntervalError> {
        if let Some(first) = intervals.first() {
            if intervals
                .iter()
                .any(|interval| interval.is_aware() != first.is_aware())
            {
                return Err(DateTimeIntervalError::MixedAwareness);
            }
        }
        intervals.sort_by(|left, right| {
            coordinate_key(left.start()).cmp(&coordinate_key(right.start()))
        });
        Ok(Self { intervals })
    }

    /// Borrow the stored intervals.
    pub fn as_slice(&self) -> &[DateTimeInterval<U>] {
        &self.intervals
    }

    /// Consume the collection and return its intervals.
    pub fn into_vec(self) -> Vec<DateTimeInterval<U>> {
        self.intervals
    }

    /// Clone and return the stored intervals.
    pub fn to_vec(&self) -> Vec<DateTimeInterval<U>>
    where
        U: Clone,
    {
        self.intervals.clone()
    }

    /// Return the number of stored intervals.
    pub fn len(&self) -> usize {
        self.intervals.len()
    }

    /// Return whether the collection contains no intervals.
    pub fn is_empty(&self) -> bool {
        self.intervals.is_empty()
    }

    /// Return a collection with all intervals converted atomically.
    pub fn to_timezone(
        &self,
        target_timezone: Option<DateTimeTimeZone>,
        remove_timezone: bool,
        fold: Option<u8>,
    ) -> Result<Self, DateTimeIntervalError>
    where
        U: Clone,
    {
        validate_timezone_arguments(target_timezone, remove_timezone, fold)?;
        let intervals = self
            .intervals
            .iter()
            .map(|interval| interval.to_timezone(target_timezone, remove_timezone, fold))
            .collect::<Result<Vec<_>, _>>()?;
        Self::from_vec(intervals)
    }

    /// Convert all intervals in place; a failed conversion leaves the collection unchanged.
    pub fn convert_timezone_inplace(
        &mut self,
        target_timezone: Option<DateTimeTimeZone>,
        remove_timezone: bool,
        fold: Option<u8>,
    ) -> Result<(), DateTimeIntervalError>
    where
        U: Clone,
    {
        let converted = self.to_timezone(target_timezone, remove_timezone, fold)?;
        *self = converted;
        Ok(())
    }
}

impl<U> DateTimeIntervalCollection<U>
where
    U: Num + Copy + PartialOrd + FromPrimitive + ToPrimitive,
{
    /// Return the first stored value containing the coordinate, or zero.
    pub fn get_value(&self, coordinate: &DateTimeCoordinate) -> Result<U, DateTimeIntervalError> {
        for interval in &self.intervals {
            if interval.contains(coordinate)? {
                return Ok(*interval.value());
            }
        }
        Ok(U::zero())
    }

    /// Return the values for coordinates in the same order as the queries.
    pub fn get_values(
        &self,
        coordinates: &[DateTimeCoordinate],
    ) -> Result<Vec<U>, DateTimeIntervalError> {
        coordinates
            .iter()
            .map(|coordinate| self.get_value(coordinate))
            .collect()
    }

    /// Return whether the collection contains a coordinate with nonzero value.
    pub fn contains(&self, coordinate: &DateTimeCoordinate) -> Result<bool, DateTimeIntervalError> {
        Ok(self.get_value(coordinate)? != U::zero())
    }
}

impl<U> Default for DateTimeIntervalCollection<U> {
    fn default() -> Self {
        Self::new()
    }
}

/// Combine datetime intervals by summing their values over continuous spans.
pub fn combine_datetime_intervals_meter<U>(
    intervals: Vec<DateTimeInterval<U>>,
) -> Result<DateTimeIntervalCollection<U>, DateTimeIntervalError>
where
    U: Num + Copy + PartialOrd + FromPrimitive + ToPrimitive,
{
    combine_datetime_intervals(intervals, CombinationKind::Meter)
}

/// Combine datetime intervals as positive-support spans.
pub fn combine_datetime_intervals_set<U>(
    intervals: Vec<DateTimeInterval<U>>,
) -> Result<DateTimeIntervalCollection<U>, DateTimeIntervalError>
where
    U: Num + Copy + PartialOrd + FromPrimitive + ToPrimitive,
{
    combine_datetime_intervals(intervals, CombinationKind::Set)
}

/// Combine datetime intervals as truncated positive counts.
pub fn combine_datetime_intervals_counter<U>(
    intervals: Vec<DateTimeInterval<U>>,
) -> Result<DateTimeIntervalCollection<U>, DateTimeIntervalError>
where
    U: Num + Copy + PartialOrd + FromPrimitive + ToPrimitive,
{
    combine_datetime_intervals(intervals, CombinationKind::Counter)
}

fn combine_datetime_intervals<U>(
    intervals: Vec<DateTimeInterval<U>>,
    kind: CombinationKind,
) -> Result<DateTimeIntervalCollection<U>, DateTimeIntervalError>
where
    U: Num + Copy + PartialOrd + FromPrimitive + ToPrimitive,
{
    let Some(first) = intervals.first() else {
        return Ok(DateTimeIntervalCollection {
            intervals: Vec::new(),
        });
    };
    let is_aware = first.is_aware();
    if intervals
        .iter()
        .any(|interval| interval.is_aware() != is_aware)
    {
        return Err(DateTimeIntervalError::MixedAwareness);
    }

    let mut endpoints = Vec::with_capacity(intervals.len() * 2);
    for interval in intervals {
        if !interval.value().to_f64().is_some_and(f64::is_finite) {
            return Err(DateTimeIntervalError::InvalidValue);
        }
        endpoints.push((interval.start().clone(), *interval.value()));
        endpoints.push((interval.stop().clone(), U::zero() - *interval.value()));
    }
    endpoints.sort_by_key(|endpoint| coordinate_key(&endpoint.0));

    let mut output: Vec<DateTimeInterval<U>> = Vec::new();
    let mut current_value = U::zero();
    let mut last_raw_value = None;
    let mut index = 0;
    while index < endpoints.len() {
        let coordinate = endpoints[index].0.clone();
        let key = coordinate_key(&coordinate);
        while index < endpoints.len() && coordinate_key(&endpoints[index].0) == key {
            current_value = current_value + endpoints[index].1;
            index += 1;
        }
        if index == endpoints.len() {
            break;
        }
        let next = endpoints[index].0.clone();
        if coordinate_key(&next) <= key {
            continue;
        }
        let Some(value) = output_value(current_value, kind)? else {
            last_raw_value = None;
            continue;
        };
        let can_merge = output.last().is_some_and(|previous| {
            coordinate_key(previous.stop()) == key
                && (kind == CombinationKind::Set || last_raw_value == Some(current_value))
        });
        if can_merge {
            let previous = output.pop().expect("last output interval exists");
            output.push(DateTimeInterval::new(
                previous.start().clone(),
                next,
                value,
            )?);
        } else {
            output.push(DateTimeInterval::new(coordinate, next, value)?);
            last_raw_value = Some(current_value);
        }
    }
    Ok(DateTimeIntervalCollection { intervals: output })
}

fn output_value<U>(value: U, kind: CombinationKind) -> Result<Option<U>, DateTimeIntervalError>
where
    U: Num + Copy + PartialOrd + FromPrimitive + ToPrimitive,
{
    match kind {
        CombinationKind::Meter if value != U::zero() => Ok(Some(value)),
        CombinationKind::Set if value > U::zero() => Ok(Some(U::one())),
        CombinationKind::Counter if value >= U::one() => {
            let count = value
                .to_usize()
                .ok_or(DateTimeIntervalError::InvalidValue)?;
            Ok(Some(
                U::from_usize(count).ok_or(DateTimeIntervalError::InvalidValue)?,
            ))
        }
        _ => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{NaiveDate, NaiveTime, TimeDelta, TimeZone};

    fn at(hour: u32) -> DateTimeCoordinate {
        DateTimeCoordinate::Naive(
            NaiveDate::from_ymd_opt(2024, 1, 1)
                .unwrap()
                .and_time(NaiveTime::from_hms_opt(hour, 0, 0).unwrap()),
        )
    }

    fn interval(start: u32, stop: u32, value: f64) -> DateTimeInterval<f64> {
        DateTimeInterval::new(at(start), at(stop), value).unwrap()
    }

    #[test]
    fn meter_sweeps_and_merges_equal_adjacent_values() {
        let collection = combine_datetime_intervals_meter(vec![
            interval(0, 2, 1.0),
            interval(1, 3, 2.0),
            interval(3, 4, 3.0),
        ])
        .unwrap();
        let actual: Vec<_> = collection
            .as_slice()
            .iter()
            .map(|item| {
                (
                    coordinate_key(item.start()).0,
                    coordinate_key(item.stop()).0,
                    *item.value(),
                )
            })
            .collect();
        assert_eq!(
            actual,
            vec![
                (1_704_067_200, 1_704_070_800, 1.0),
                (1_704_070_800, 1_704_074_400, 3.0),
                (1_704_074_400, 1_704_078_000, 2.0),
                (1_704_078_000, 1_704_081_600, 3.0),
            ]
        );
    }

    #[test]
    fn set_and_counter_follow_positive_support_and_truncation() {
        let input = vec![interval(0, 2, 0.6), interval(1, 3, 0.6)];
        let set = combine_datetime_intervals_set(input.clone()).unwrap();
        assert_eq!(set.len(), 1);
        assert_eq!(*set.as_slice()[0].value(), 1.0);
        let counter = combine_datetime_intervals_counter(input).unwrap();
        assert_eq!(counter.len(), 1);
        assert_eq!(*counter.as_slice()[0].value(), 1.0);

        let counter =
            combine_datetime_intervals_counter(vec![interval(0, 1, 1.1), interval(1, 2, 1.1)])
                .unwrap();
        assert_eq!(counter.len(), 1);
        assert_eq!(*counter.as_slice()[0].value(), 1.0);
    }

    #[test]
    fn lookup_preserves_order_and_checks_awareness() {
        let collection = combine_datetime_intervals_meter(vec![interval(0, 2, 1.0)]).unwrap();
        assert_eq!(
            collection.get_values(&[at(1), at(3)]).unwrap(),
            vec![1.0, 0.0]
        );
        assert_eq!(
            collection.get_value(&DateTimeCoordinate::Iana(
                chrono_tz::UTC
                    .with_ymd_and_hms(2024, 1, 1, 1, 0, 0)
                    .unwrap(),
            )),
            Err(DateTimeIntervalError::MixedAwareness)
        );
    }

    #[test]
    fn rejects_mixed_awareness_and_non_finite_values() {
        let aware = DateTimeCoordinate::Iana(
            chrono_tz::UTC
                .with_ymd_and_hms(2024, 1, 1, 0, 0, 0)
                .unwrap(),
        );
        let aware_interval = DateTimeInterval::new(aware.clone(), aware, 1.0).unwrap();
        assert_eq!(
            combine_datetime_intervals_meter(vec![interval(0, 1, 1.0), aware_interval]),
            Err(DateTimeIntervalError::MixedAwareness)
        );
        assert_eq!(
            combine_datetime_intervals_meter(vec![interval(0, 1, f64::NAN)]),
            Err(DateTimeIntervalError::InvalidValue)
        );
    }

    #[test]
    fn failed_collection_timezone_conversion_is_atomic() {
        let mut collection = DateTimeIntervalCollection::from_vec(vec![
            interval(0, 1, 1.0),
            DateTimeInterval::new(
                DateTimeCoordinate::Naive(
                    NaiveDate::from_ymd_opt(2024, 11, 3)
                        .unwrap()
                        .and_hms_opt(1, 30, 0)
                        .unwrap(),
                ),
                DateTimeCoordinate::Naive(
                    NaiveDate::from_ymd_opt(2024, 11, 3)
                        .unwrap()
                        .and_hms_opt(1, 45, 0)
                        .unwrap(),
                ),
                2.0,
            )
            .unwrap(),
        ])
        .unwrap();
        let original = collection.clone();
        assert_eq!(
            collection.convert_timezone_inplace(
                Some(DateTimeTimeZone::Iana(chrono_tz::America::New_York)),
                false,
                None,
            ),
            Err(DateTimeIntervalError::AmbiguousLocalTime)
        );
        assert_eq!(collection, original);

        let empty = DateTimeIntervalCollection::<f64>::new();
        assert_eq!(
            empty.to_timezone(None, false, None),
            Err(DateTimeIntervalError::MissingTargetTimezone)
        );
    }

    #[test]
    fn elapsed_durations_are_independent_of_wall_clock_changes() {
        let start = DateTimeCoordinate::Iana(
            chrono_tz::America::New_York
                .with_ymd_and_hms(2024, 3, 10, 1, 30, 0)
                .unwrap(),
        );
        let stop = DateTimeCoordinate::Iana(
            chrono_tz::America::New_York
                .with_ymd_and_hms(2024, 3, 10, 3, 30, 0)
                .unwrap(),
        );
        let input = DateTimeInterval::new(start, stop, 1.0).unwrap();
        let output = combine_datetime_intervals_meter(vec![input]).unwrap();
        assert_eq!(output.as_slice()[0].elapsed(), TimeDelta::hours(1));
    }
}
