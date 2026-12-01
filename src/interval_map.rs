use crate::datetime_interval::compare_coordinates;
use crate::DateTimeCoordinate;
use std::cmp::Ordering;
use std::fmt;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// Errors raised by interval-map coordinate validation or operations.
pub enum IntervalMapError {
    /// A floating-point coordinate is not finite.
    InvalidCoordinate,
    /// Datetime coordinates have mixed naive/aware domains.
    MixedDateTimeAwareness,
    /// A range's start is after its stop.
    ReversedRange,
    /// Map assignments and resets require a non-empty range.
    EmptyRange,
}

impl fmt::Display for IntervalMapError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            Self::InvalidCoordinate => "interval-map coordinates must be finite",
            Self::MixedDateTimeAwareness => {
                "datetime coordinates must use the same naive/aware domain"
            }
            Self::ReversedRange => "range start must be less than or equal to stop",
            Self::EmptyRange => "map ranges must have positive length",
        };
        f.write_str(message)
    }
}

impl std::error::Error for IntervalMapError {}

/// A coordinate type supported by [`IntervalMap`].
///
/// Numeric maps use one concrete coordinate type at a time (for example
/// `IntervalMap<i64, _>` or `IntervalMap<f64, _>`). Datetime maps use
/// [`DateTimeCoordinate`] and compare aware values by instant.
pub trait IntervalMapCoordinate: Clone {
    /// Validate the coordinate and compare it with another coordinate.
    fn try_cmp(&self, other: &Self) -> Result<Ordering, IntervalMapError>;
}

macro_rules! impl_integer_coordinate {
    ($($type:ty),+ $(,)?) => {
        $(
            impl IntervalMapCoordinate for $type {
                fn try_cmp(&self, other: &Self) -> Result<Ordering, IntervalMapError> {
                    Ok(self.cmp(other))
                }
            }
        )+
    };
}

impl_integer_coordinate!(i8, i16, i32, i64, i128, isize, u8, u16, u32, u64, u128, usize);

impl IntervalMapCoordinate for f32 {
    fn try_cmp(&self, other: &Self) -> Result<Ordering, IntervalMapError> {
        if !self.is_finite() || !other.is_finite() {
            return Err(IntervalMapError::InvalidCoordinate);
        }
        self.partial_cmp(other)
            .ok_or(IntervalMapError::InvalidCoordinate)
    }
}

impl IntervalMapCoordinate for f64 {
    fn try_cmp(&self, other: &Self) -> Result<Ordering, IntervalMapError> {
        if !self.is_finite() || !other.is_finite() {
            return Err(IntervalMapError::InvalidCoordinate);
        }
        self.partial_cmp(other)
            .ok_or(IntervalMapError::InvalidCoordinate)
    }
}

impl IntervalMapCoordinate for DateTimeCoordinate {
    fn try_cmp(&self, other: &Self) -> Result<Ordering, IntervalMapError> {
        compare_coordinates(self, other).map_err(|_| IntervalMapError::MixedDateTimeAwareness)
    }
}

#[derive(Clone, Debug, PartialEq)]
/// Bounds for a half-open interval-map segment.
pub struct MapInterval<C = f64> {
    start: C,
    stop: C,
}

impl<C: IntervalMapCoordinate> MapInterval<C> {
    /// Create a segment's bounds, allowing zero width for validation workflows.
    pub fn new(start: C, stop: C) -> Result<Self, IntervalMapError> {
        if start.try_cmp(&stop)? == Ordering::Greater {
            return Err(IntervalMapError::ReversedRange);
        }
        Ok(Self { start, stop })
    }

    /// Return the lower bound.
    pub fn start(&self) -> &C {
        &self.start
    }

    /// Return the upper bound.
    pub fn stop(&self) -> &C {
        &self.stop
    }
}

#[derive(Clone, Debug)]
/// A replacement-oriented, sorted map over half-open coordinate ranges.
///
/// Adjacent segments with equal payloads are coalesced. Defaults are returned
/// for uncovered coordinates but do not count as explicit map coverage.
///
/// ```
/// use intervalues::IntervalMap;
///
/// let mut map = IntervalMap::<i64, &str>::new(Some("off"));
/// map.assign(0, 10, "available").unwrap();
/// map.assign(3, 5, "maintenance").unwrap();
///
/// assert_eq!(map.get(&4).unwrap(), Some(&"maintenance"));
/// assert_eq!(map.get(&5).unwrap(), Some(&"available"));
/// assert_eq!(map.get(&10).unwrap(), Some(&"off"));
/// ```
pub struct IntervalMap<C = f64, Payload = ()> {
    default: Option<Payload>,
    segments: Vec<(MapInterval<C>, Payload)>,
}

impl<C, Payload> IntervalMap<C, Payload>
where
    C: IntervalMapCoordinate,
{
    /// Create an empty map with an optional lookup default.
    pub fn new(default: Option<Payload>) -> Self {
        Self {
            default,
            segments: Vec::new(),
        }
    }

    /// Return the configured lookup default.
    pub fn default_value(&self) -> Option<&Payload> {
        self.default.as_ref()
    }

    /// Replace the lookup default without changing explicit coverage.
    pub fn set_default(&mut self, default: Option<Payload>) {
        self.default = default;
    }

    /// Borrow the sorted segment and payload pairs.
    pub fn items(&self) -> &[(MapInterval<C>, Payload)] {
        &self.segments
    }

    /// Iterate over the segment bounds in coordinate order.
    pub fn iter(&self) -> impl Iterator<Item = &MapInterval<C>> {
        self.segments.iter().map(|(interval, _)| interval)
    }

    /// Return the number of explicitly mapped segments.
    pub fn len(&self) -> usize {
        self.segments.len()
    }

    /// Return whether the map has no explicit segments.
    pub fn is_empty(&self) -> bool {
        self.segments.is_empty()
    }

    /// Remove all explicit mappings while preserving the configured default.
    pub fn clear(&mut self) {
        self.segments.clear();
    }

    /// Replace mappings on the half-open range `[start, stop)`.
    ///
    /// This operation is atomic: invalid ranges or payload-comparison failures
    /// leave the original map unchanged.
    pub fn assign(&mut self, start: C, stop: C, payload: Payload) -> Result<(), IntervalMapError>
    where
        Payload: Clone + PartialEq,
    {
        validate_positive_range(&start, &stop)?;
        let mut replacement = Vec::with_capacity(self.segments.len() + 1);
        for (interval, existing_payload) in &self.segments {
            let existing_start = &interval.start;
            let existing_stop = &interval.stop;
            if existing_stop.try_cmp(&start)? != Ordering::Greater
                || existing_start.try_cmp(&stop)? != Ordering::Less
            {
                replacement.push((interval.clone(), (*existing_payload).clone()));
                continue;
            }
            if existing_start.try_cmp(&start)? == Ordering::Less {
                replacement.push((
                    MapInterval::new(existing_start.clone(), start.clone())?,
                    (*existing_payload).clone(),
                ));
            }
            if existing_stop.try_cmp(&stop)? == Ordering::Greater {
                replacement.push((
                    MapInterval::new(stop.clone(), existing_stop.clone())?,
                    (*existing_payload).clone(),
                ));
            }
        }
        replacement.push((MapInterval::new(start, stop)?, payload));
        sort_and_merge(&mut replacement)?;
        self.segments = replacement;
        Ok(())
    }

    /// Assign a segment using its existing bounds.
    pub fn assign_interval(
        &mut self,
        interval: MapInterval<C>,
        payload: Payload,
    ) -> Result<(), IntervalMapError>
    where
        Payload: Clone + PartialEq,
    {
        self.assign(interval.start, interval.stop, payload)
    }

    /// Remove explicit mappings on the half-open interval's range.
    pub fn reset(&mut self, interval: &MapInterval<C>) -> Result<(), IntervalMapError>
    where
        Payload: Clone,
    {
        validate_positive_range(&interval.start, &interval.stop)?;
        let mut replacement = Vec::with_capacity(self.segments.len());
        for (existing, payload) in &self.segments {
            let existing_start = &existing.start;
            let existing_stop = &existing.stop;
            if existing_stop.try_cmp(&interval.start)? != Ordering::Greater
                || existing_start.try_cmp(&interval.stop)? != Ordering::Less
            {
                replacement.push((existing.clone(), (*payload).clone()));
                continue;
            }
            if existing_start.try_cmp(&interval.start)? == Ordering::Less {
                replacement.push((
                    MapInterval::new(existing_start.clone(), interval.start.clone())?,
                    (*payload).clone(),
                ));
            }
            if existing_stop.try_cmp(&interval.stop)? == Ordering::Greater {
                replacement.push((
                    MapInterval::new(interval.stop.clone(), existing_stop.clone())?,
                    (*payload).clone(),
                ));
            }
        }
        self.segments = replacement;
        Ok(())
    }

    /// Remove explicit mappings on `[start, stop)`.
    pub fn reset_range(&mut self, start: C, stop: C) -> Result<(), IntervalMapError>
    where
        Payload: Clone,
    {
        self.reset(&MapInterval::new(start, stop)?)
    }

    /// Return the mapped payload or the configured default.
    pub fn get(&self, coordinate: &C) -> Result<Option<&Payload>, IntervalMapError> {
        self.validate_query_domain(coordinate)?;
        Ok(self.find_explicit(coordinate)?.or(self.default.as_ref()))
    }

    /// Return whether the coordinate has explicit coverage.
    pub fn contains(&self, coordinate: &C) -> Result<bool, IntervalMapError> {
        self.validate_query_domain(coordinate)?;
        Ok(self.find_explicit(coordinate)?.is_some())
    }

    fn find_explicit(&self, coordinate: &C) -> Result<Option<&Payload>, IntervalMapError> {
        for (interval, payload) in &self.segments {
            if interval.start.try_cmp(coordinate)? != Ordering::Greater
                && coordinate.try_cmp(&interval.stop)? == Ordering::Less
            {
                return Ok(Some(payload));
            }
            if interval.start.try_cmp(coordinate)? == Ordering::Greater {
                break;
            }
        }
        Ok(None)
    }

    fn validate_query_domain(&self, coordinate: &C) -> Result<(), IntervalMapError> {
        coordinate.try_cmp(coordinate)?;
        if let Some((interval, _)) = self.segments.first() {
            interval.start.try_cmp(coordinate)?;
        }
        Ok(())
    }
}

impl<C, Payload> Default for IntervalMap<C, Payload>
where
    C: IntervalMapCoordinate,
{
    fn default() -> Self {
        Self::new(None)
    }
}

fn validate_positive_range<C: IntervalMapCoordinate>(
    start: &C,
    stop: &C,
) -> Result<(), IntervalMapError> {
    match start.try_cmp(stop)? {
        Ordering::Less => Ok(()),
        Ordering::Equal => Err(IntervalMapError::EmptyRange),
        Ordering::Greater => Err(IntervalMapError::ReversedRange),
    }
}

fn sort_and_merge<C, Payload>(
    segments: &mut Vec<(MapInterval<C>, Payload)>,
) -> Result<(), IntervalMapError>
where
    C: IntervalMapCoordinate,
    Payload: PartialEq,
{
    let mut sort_error = None;
    segments.sort_by(|left, right| {
        match left.0.start.try_cmp(&right.0.start) {
            Ok(Ordering::Equal) => left.0.stop.try_cmp(&right.0.stop),
            other => other,
        }
        .unwrap_or_else(|error| {
            sort_error = Some(error);
            Ordering::Equal
        })
    });
    if let Some(error) = sort_error {
        return Err(error);
    }

    let mut merged: Vec<(MapInterval<C>, Payload)> = Vec::with_capacity(segments.len());
    for (interval, payload) in segments.drain(..) {
        if let Some((previous, previous_payload)) = merged.last_mut() {
            if previous.stop.try_cmp(&interval.start)? == Ordering::Equal
                && *previous_payload == payload
            {
                previous.stop = interval.stop;
                continue;
            }
        }
        merged.push((interval, payload));
    }
    *segments = merged;
    Ok(())
}

/// Resolve maps in input order, using the first explicit coverage per span.
pub fn resolve_maps<'a, C, Payload, Maps>(
    maps: Maps,
    default: Option<Payload>,
) -> Result<IntervalMap<C, Payload>, IntervalMapError>
where
    C: IntervalMapCoordinate + 'a,
    Payload: Clone + PartialEq + 'a,
    Maps: IntoIterator<Item = &'a IntervalMap<C, Payload>>,
{
    let maps: Vec<_> = maps.into_iter().collect();
    let boundaries = collect_boundaries(&maps)?;
    let mut resolved = IntervalMap::new(default);
    for bounds in boundaries.windows(2) {
        let (start, stop) = (&bounds[0], &bounds[1]);
        for map in &maps {
            if let Some(payload) = map.find_explicit(start)? {
                resolved.assign(start.clone(), stop.clone(), (*payload).clone())?;
                break;
            }
        }
    }
    Ok(resolved)
}

/// Combine maps over their covered union, passing `None` for each input gap.
///
/// Input map defaults do not participate. Spans uncovered by every input are
/// omitted, and the result's default is `absent`.
pub fn combine_maps<'a, C, Payload, Output, Maps, Combine>(
    maps: Maps,
    combine: Combine,
    absent: Option<Output>,
) -> Result<IntervalMap<C, Output>, IntervalMapError>
where
    C: IntervalMapCoordinate + 'a,
    Payload: 'a,
    Output: Clone + PartialEq,
    Maps: IntoIterator<Item = &'a IntervalMap<C, Payload>>,
    Combine: Fn(&[Option<&Payload>]) -> Output,
{
    let maps: Vec<_> = maps.into_iter().collect();
    let boundaries = collect_boundaries(&maps)?;
    let mut combined = IntervalMap::new(absent);
    for bounds in boundaries.windows(2) {
        let (start, stop) = (&bounds[0], &bounds[1]);
        let values = maps
            .iter()
            .map(|map| map.find_explicit(start))
            .collect::<Result<Vec<_>, _>>()?;
        if values.iter().any(Option::is_some) {
            combined.assign(start.clone(), stop.clone(), combine(&values))?;
        }
    }
    Ok(combined)
}

fn collect_boundaries<C, Payload>(
    maps: &[&IntervalMap<C, Payload>],
) -> Result<Vec<C>, IntervalMapError>
where
    C: IntervalMapCoordinate,
{
    let mut boundaries: Vec<C> = maps
        .iter()
        .flat_map(|map| {
            map.segments
                .iter()
                .flat_map(|(interval, _)| [interval.start.clone(), interval.stop.clone()])
        })
        .collect();
    let mut sort_error = None;
    boundaries.sort_by(|left, right| {
        left.try_cmp(right).unwrap_or_else(|error| {
            sort_error = Some(error);
            Ordering::Equal
        })
    });
    if let Some(error) = sort_error {
        return Err(error);
    }
    boundaries.dedup_by(|right, left| match left.try_cmp(right) {
        Ok(Ordering::Equal) => true,
        Ok(_) => false,
        Err(error) => {
            sort_error = Some(error);
            false
        }
    });
    if let Some(error) = sort_error {
        return Err(error);
    }
    Ok(boundaries)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};

    fn pairs<'a>(map: &'a IntervalMap<i64, &'a str>) -> Vec<(i64, i64, &'a str)> {
        map.items()
            .iter()
            .map(|(interval, payload)| (*interval.start(), *interval.stop(), *payload))
            .collect()
    }

    #[test]
    fn assignment_sorts_replaces_and_merges_adjacent_equal_segments() {
        let mut map = IntervalMap::new(Some("gap"));
        map.assign(5, 8, "late").unwrap();
        map.assign(0, 4, "early").unwrap();
        map.assign(2, 6, "replacement").unwrap();
        map.assign(4, 5, "replacement").unwrap();

        assert_eq!(
            pairs(&map),
            vec![(0, 2, "early"), (2, 6, "replacement"), (6, 8, "late")]
        );
    }

    #[test]
    fn reset_preserves_outer_fragments_and_restores_default() {
        let mut map = IntervalMap::new(Some("off"));
        map.assign(0, 10, "on").unwrap();
        map.reset_range(3, 7).unwrap();

        assert_eq!(pairs(&map), vec![(0, 3, "on"), (7, 10, "on")]);
        assert_eq!(map.get(&5), Ok(Some(&"off")));
        assert_eq!(map.contains(&5), Ok(false));
    }

    #[test]
    fn lookup_and_membership_use_half_open_boundaries() {
        let mut map = IntervalMap::new(Some("gap"));
        map.assign(0, 2, "left").unwrap();
        map.assign(2, 4, "right").unwrap();

        assert_eq!(map.get(&0), Ok(Some(&"left")));
        assert_eq!(map.get(&2), Ok(Some(&"right")));
        assert_eq!(map.get(&4), Ok(Some(&"gap")));
        assert_eq!(map.contains(&4), Ok(false));
    }

    #[test]
    fn invalid_ranges_leave_existing_segments_unchanged() {
        let mut map = IntervalMap::new(None);
        map.assign(0, 3, "stable").unwrap();
        let before = map.items().to_vec();

        assert_eq!(map.assign(2, 2, "empty"), Err(IntervalMapError::EmptyRange));
        assert_eq!(
            map.assign(4, 1, "reversed"),
            Err(IntervalMapError::ReversedRange)
        );
        assert_eq!(map.items(), before);
    }

    #[test]
    fn floating_coordinates_reject_non_finite_values() {
        let mut map = IntervalMap::<f64, &str>::default();
        assert_eq!(
            map.assign(f64::NAN, 1.0, "bad"),
            Err(IntervalMapError::InvalidCoordinate)
        );
        assert_eq!(
            map.assign(0.0, f64::INFINITY, "bad"),
            Err(IntervalMapError::InvalidCoordinate)
        );
        assert_eq!(map.get(&f64::NAN), Err(IntervalMapError::InvalidCoordinate));
        assert!(map.items().is_empty());
    }

    #[test]
    fn datetime_ranges_compare_instants_across_timezones_and_dst_folds() {
        let start = DateTimeCoordinate::Iana(
            chrono_tz::America::New_York
                .with_ymd_and_hms(2024, 11, 3, 1, 0, 0)
                .earliest()
                .unwrap(),
        );
        let fold = DateTimeCoordinate::Iana(
            chrono_tz::America::New_York
                .with_ymd_and_hms(2024, 11, 3, 1, 0, 0)
                .latest()
                .unwrap(),
        );
        let end = DateTimeCoordinate::Iana(
            chrono_tz::America::New_York
                .with_ymd_and_hms(2024, 11, 3, 2, 0, 0)
                .unwrap(),
        );
        let mut map = IntervalMap::default();
        map.assign(start.clone(), fold.clone(), "first").unwrap();
        map.assign(fold.clone(), end.clone(), "second").unwrap();

        assert_eq!(map.get(&start), Ok(Some(&"first")));
        assert_eq!(map.get(&fold), Ok(Some(&"second")));
        assert!(map.contains(&fold).unwrap());

        let equivalent_utc = DateTimeCoordinate::Iana(
            Utc.with_ymd_and_hms(2024, 11, 3, 6, 0, 0)
                .unwrap()
                .with_timezone(&chrono_tz::UTC),
        );
        assert_eq!(map.get(&equivalent_utc), Ok(Some(&"second")));
    }

    #[test]
    fn map_rejects_mixed_datetime_awareness_atomically() {
        let naive = DateTimeCoordinate::Naive(
            chrono::NaiveDate::from_ymd_opt(2024, 1, 1)
                .unwrap()
                .and_hms_opt(0, 0, 0)
                .unwrap(),
        );
        let aware = DateTimeCoordinate::Iana(
            chrono_tz::UTC
                .with_ymd_and_hms(2024, 1, 1, 1, 0, 0)
                .unwrap(),
        );
        let mut map = IntervalMap::default();
        map.assign(
            naive.clone(),
            naive.checked_add(chrono::TimeDelta::hours(2)).unwrap(),
            "naive",
        )
        .unwrap();
        let before = map.items().to_vec();

        assert_eq!(
            map.assign(
                aware.clone(),
                aware.checked_add(chrono::TimeDelta::hours(1)).unwrap(),
                "aware"
            ),
            Err(IntervalMapError::MixedDateTimeAwareness)
        );
        assert_eq!(map.items(), before);
        assert_eq!(
            map.get(&aware),
            Err(IntervalMapError::MixedDateTimeAwareness)
        );
    }

    #[test]
    fn resolve_and_combine_maps_partition_coverage_and_ignore_defaults() {
        let mut first = IntervalMap::new(Some(99));
        first.assign(0, 6, 1).unwrap();
        first.assign(2, 4, 2).unwrap();
        let mut second = IntervalMap::new(Some(88));
        second.assign(0, 3, 3).unwrap();

        let combined = combine_maps(
            [&first, &second],
            |values| values.iter().flatten().copied().sum::<i32>(),
            Some(0),
        )
        .unwrap();
        assert_eq!(
            combined
                .items()
                .iter()
                .map(|(interval, value)| (*interval.start(), *interval.stop(), *value))
                .collect::<Vec<_>>(),
            vec![(0, 2, 4), (2, 3, 5), (3, 4, 2), (4, 6, 1)]
        );

        let resolved = resolve_maps([&second, &first], Some(0)).unwrap();
        assert_eq!(
            resolved
                .items()
                .iter()
                .map(|(interval, value)| (*interval.start(), *interval.stop(), *value))
                .collect::<Vec<_>>(),
            vec![(0, 3, 3), (3, 4, 2), (4, 6, 1)]
        );
    }

    #[test]
    fn datetime_composition_partitions_across_timezone_representations() {
        let utc_start = Utc.with_ymd_and_hms(2024, 1, 1, 0, 0, 0).unwrap();
        let start = DateTimeCoordinate::Iana(utc_start.with_timezone(&chrono_tz::UTC));
        let mut first = IntervalMap::default();
        first
            .assign(
                start.clone(),
                start.checked_add(chrono::TimeDelta::hours(1)).unwrap(),
                1,
            )
            .unwrap();

        let local_start = DateTimeCoordinate::Iana(
            (utc_start + chrono::TimeDelta::minutes(15))
                .with_timezone(&chrono_tz::America::Los_Angeles),
        );
        let mut second = IntervalMap::default();
        second
            .assign(
                local_start.clone(),
                local_start
                    .checked_add(chrono::TimeDelta::minutes(30))
                    .unwrap(),
                2,
            )
            .unwrap();

        let combined = combine_maps(
            [&first, &second],
            |values| values.iter().flatten().copied().sum::<i32>(),
            Some(0),
        )
        .unwrap();
        let segments: Vec<_> = combined
            .items()
            .iter()
            .map(|(interval, value)| {
                let start_key = crate::datetime_interval::coordinate_key(interval.start());
                let stop_key = crate::datetime_interval::coordinate_key(interval.stop());
                (stop_key.0 - start_key.0, *value)
            })
            .collect();
        assert_eq!(segments, vec![(900, 1), (1800, 3), (900, 1)]);
    }
}
