use crate::datetime_interval::{coordinate_key, validate_timezone_arguments};
use crate::meter_analytics::{add_measure, validate_threshold, ValueStatistics};
use crate::{
    DateTimeCoordinate, DateTimeInterval, DateTimeIntervalError, DateTimeIntervalSet,
    DateTimeTimeZone, MeterAnalyticsError,
};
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

impl<U> DateTimeIntervalCollection<U>
where
    U: Num + Copy + PartialOrd + FromPrimitive + ToPrimitive,
{
    fn value_statistics(
        &self,
        within: Option<DateTimeInterval<()>>,
    ) -> Result<ValueStatistics, MeterAnalyticsError> {
        if within
            .as_ref()
            .is_some_and(|domain| coordinate_key(domain.start()) == coordinate_key(domain.stop()))
        {
            return Err(MeterAnalyticsError::ZeroMeasureDomain);
        }
        let segments = datetime_value_segments(&self.intervals, within.as_ref())?;
        let mut measures = Vec::new();
        for (start, stop, value) in segments {
            let measure = elapsed_measure(&start, &stop)?;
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
    /// measure is elapsed time in microseconds.
    pub fn average_value(
        &self,
        within: Option<DateTimeInterval<()>>,
    ) -> Result<f64, MeterAnalyticsError> {
        self.value_statistics(within)?.average()
    }

    /// Return the smallest value over represented support or `within`.
    pub fn minimum_value(
        &self,
        within: Option<DateTimeInterval<()>>,
    ) -> Result<f64, MeterAnalyticsError> {
        Ok(self.value_statistics(within)?.minimum())
    }

    /// Return the largest value over represented support or `within`.
    pub fn maximum_value(
        &self,
        within: Option<DateTimeInterval<()>>,
    ) -> Result<f64, MeterAnalyticsError> {
        Ok(self.value_statistics(within)?.maximum())
    }

    /// Return the measure-weighted median over represented support or `within`.
    pub fn median_value(
        &self,
        within: Option<DateTimeInterval<()>>,
    ) -> Result<f64, MeterAnalyticsError> {
        Ok(self.value_statistics(within)?.median())
    }

    /// Return all values tied for greatest measure, in ascending order.
    pub fn mode_value(
        &self,
        within: Option<DateTimeInterval<()>>,
    ) -> Result<Vec<f64>, MeterAnalyticsError> {
        Ok(self.value_statistics(within)?.mode())
    }

    /// Return covered regions whose stored value is at least `minimum`.
    pub fn regions_at_least(
        &self,
        minimum: f64,
    ) -> Result<DateTimeIntervalSet, MeterAnalyticsError> {
        validate_threshold(minimum)?;
        let mut regions = Vec::new();
        for (start, stop, value) in datetime_value_segments(&self.intervals, None)? {
            if let Some(value) = value {
                let value = value.to_f64().ok_or(MeterAnalyticsError::InvalidValue)?;
                if !value.is_finite() {
                    return Err(MeterAnalyticsError::InvalidValue);
                }
                if value >= minimum {
                    regions.push((start, stop));
                }
            }
        }
        for interval in &self.intervals {
            if coordinate_key(interval.start()) == coordinate_key(interval.stop()) {
                let value = self
                    .get_value(interval.start())?
                    .to_f64()
                    .ok_or(MeterAnalyticsError::InvalidValue)?;
                if !value.is_finite() {
                    return Err(MeterAnalyticsError::InvalidValue);
                }
                if value >= minimum {
                    regions.push((interval.start().clone(), interval.stop().clone()));
                }
            }
        }
        DateTimeIntervalSet::new(regions).map_err(Into::into)
    }

    /// Return represented regions below `maximum`, optionally including
    /// uncovered parts of a continuous domain when zero is below the threshold.
    pub fn regions_below(
        &self,
        maximum: f64,
        within: Option<DateTimeInterval<()>>,
    ) -> Result<DateTimeIntervalSet, MeterAnalyticsError> {
        validate_threshold(maximum)?;
        if let Some(domain) = &within {
            if coordinate_key(domain.start()) == coordinate_key(domain.stop()) {
                let value = self
                    .get_value(domain.start())?
                    .to_f64()
                    .ok_or(MeterAnalyticsError::InvalidValue)?;
                if !value.is_finite() {
                    return Err(MeterAnalyticsError::InvalidValue);
                }
                let bounds = if value < maximum {
                    vec![(domain.start().clone(), domain.stop().clone())]
                } else {
                    Vec::new()
                };
                return DateTimeIntervalSet::new(bounds).map_err(Into::into);
            }
        }

        let mut regions = Vec::new();
        for (start, stop, value) in datetime_value_segments(&self.intervals, within.as_ref())? {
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
                regions.push((start, stop));
            }
        }
        for interval in &self.intervals {
            if coordinate_key(interval.start()) == coordinate_key(interval.stop())
                && within.as_ref().is_none_or(|domain| {
                    coordinate_key(interval.start()) >= coordinate_key(domain.start())
                        && coordinate_key(interval.start()) <= coordinate_key(domain.stop())
                })
            {
                let value = self
                    .get_value(interval.start())?
                    .to_f64()
                    .ok_or(MeterAnalyticsError::InvalidValue)?;
                if !value.is_finite() {
                    return Err(MeterAnalyticsError::InvalidValue);
                }
                if value < maximum {
                    regions.push((interval.start().clone(), interval.stop().clone()));
                }
            }
        }
        DateTimeIntervalSet::new(regions).map_err(Into::into)
    }
}

fn datetime_value_segments<U>(
    intervals: &[DateTimeInterval<U>],
    within: Option<&DateTimeInterval<()>>,
) -> Result<Vec<(DateTimeCoordinate, DateTimeCoordinate, Option<U>)>, MeterAnalyticsError>
where
    U: Copy,
{
    let mut boundaries = Vec::new();
    if let Some(domain) = within {
        let expected_awareness = domain.is_aware();
        if intervals
            .iter()
            .any(|interval| interval.is_aware() != expected_awareness)
        {
            return Err(MeterAnalyticsError::MixedDateTimeAwareness);
        }
        boundaries.extend([domain.start().clone(), domain.stop().clone()]);
        let domain_start = coordinate_key(domain.start());
        let domain_stop = coordinate_key(domain.stop());
        for interval in intervals {
            for boundary in [interval.start(), interval.stop()] {
                let key = coordinate_key(boundary);
                if key > domain_start && key < domain_stop {
                    boundaries.push(boundary.clone());
                }
            }
        }
    } else {
        if intervals.is_empty() {
            return Ok(Vec::new());
        }
        for interval in intervals {
            boundaries.extend([interval.start().clone(), interval.stop().clone()]);
        }
    }
    boundaries.sort_by_key(coordinate_key);
    boundaries.dedup_by(|left, right| coordinate_key(left) == coordinate_key(right));

    let mut segments = Vec::new();
    for pair in boundaries.windows(2) {
        let (start, stop) = (&pair[0], &pair[1]);
        let start_key = coordinate_key(start);
        let stop_key = coordinate_key(stop);
        if start_key >= stop_key {
            continue;
        }
        let value = intervals
            .iter()
            .find(|interval| {
                coordinate_key(interval.start()) <= start_key
                    && coordinate_key(interval.stop()) >= stop_key
            })
            .map(|interval| *interval.value());
        if value.is_some() || within.is_some() {
            segments.push((start.clone(), stop.clone(), value));
        }
    }
    Ok(segments)
}

fn elapsed_measure(
    start: &DateTimeCoordinate,
    stop: &DateTimeCoordinate,
) -> Result<f64, MeterAnalyticsError> {
    let microseconds = DateTimeInterval::<()>::new(start.clone(), stop.clone(), ())
        .map_err(MeterAnalyticsError::from)?
        .elapsed()
        .num_microseconds()
        .ok_or(MeterAnalyticsError::CoordinateOverflow)?;
    if microseconds <= 0 {
        return Err(MeterAnalyticsError::InvalidMeasure);
    }
    Ok(microseconds as f64)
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

    #[test]
    fn meter_analytics_weight_elapsed_time_and_include_domain_gaps() {
        let collection =
            DateTimeIntervalCollection::from_vec(vec![interval(0, 1, 2.0), interval(2, 3, 4.0)])
                .unwrap();
        let domain = DateTimeInterval::new(at(0), at(3), ()).unwrap();

        assert_eq!(collection.average_value(None), Ok(3.0));
        assert_eq!(collection.minimum_value(None), Ok(2.0));
        assert_eq!(collection.maximum_value(None), Ok(4.0));
        assert_eq!(collection.median_value(None), Ok(3.0));
        assert_eq!(collection.mode_value(None), Ok(vec![2.0, 4.0]));
        assert_eq!(collection.average_value(Some(domain.clone())), Ok(2.0));
        assert_eq!(collection.minimum_value(Some(domain.clone())), Ok(0.0));
        assert_eq!(collection.maximum_value(Some(domain.clone())), Ok(4.0));
        assert_eq!(collection.median_value(Some(domain.clone())), Ok(2.0));
        assert_eq!(
            collection.mode_value(Some(domain.clone())),
            Ok(vec![0.0, 2.0, 4.0])
        );
        let high = collection.regions_at_least(3.0).unwrap();
        assert!(high.contains(&at(2)).unwrap());
        assert!(!high.contains(&at(1)).unwrap());

        let below = collection.regions_below(3.0, Some(domain)).unwrap();
        assert!(below.contains(&at(0)).unwrap());
        assert!(below.contains(&at(1)).unwrap());
        assert!(!below.contains(&at(3)).unwrap());
    }

    #[test]
    fn datetime_meter_analytics_reject_empty_and_zero_measure_domains() {
        let empty = DateTimeIntervalCollection::<f64>::new();
        assert_eq!(
            empty.average_value(None),
            Err(MeterAnalyticsError::EmptySupport)
        );
        let point_domain = DateTimeInterval::new(at(1), at(1), ()).unwrap();
        assert_eq!(
            empty.average_value(Some(point_domain)),
            Err(MeterAnalyticsError::ZeroMeasureDomain)
        );
    }

    #[test]
    fn datetime_meter_analytics_reject_mixed_awareness_domains() {
        let collection = DateTimeIntervalCollection::from_vec(vec![interval(0, 1, 1.0)]).unwrap();
        let aware_start = DateTimeCoordinate::Iana(
            chrono_tz::UTC
                .with_ymd_and_hms(2024, 1, 1, 0, 0, 0)
                .unwrap(),
        );
        let aware_stop = DateTimeCoordinate::Iana(
            chrono_tz::UTC
                .with_ymd_and_hms(2024, 1, 1, 1, 0, 0)
                .unwrap(),
        );
        let domain = DateTimeInterval::new(aware_start, aware_stop, ()).unwrap();
        assert_eq!(
            collection.average_value(Some(domain)),
            Err(MeterAnalyticsError::MixedDateTimeAwareness)
        );
    }
}
