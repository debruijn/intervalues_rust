use crate::DateTimeCoordinate;
use chrono::{DateTime, FixedOffset, LocalResult, TimeDelta, TimeZone, Utc};
use chrono_tz::Tz;
use num_traits::ToPrimitive;
use std::cmp::Ordering;
use std::fmt;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// An error returned by continuous datetime interval operations.
pub enum DateTimeIntervalError {
    /// Naive and timezone-aware coordinates cannot be mixed.
    MixedAwareness,
    /// The stop coordinate precedes the start coordinate.
    StopBeforeStart,
    /// Datetime coordinates or shifts must use microsecond precision.
    SubMicrosecondPrecision,
    /// A fold value must be zero or one.
    InvalidFold,
    /// A target timezone is required unless timezone removal is requested.
    MissingTargetTimezone,
    /// A timezone cannot be removed from a naive datetime.
    CannotRemoveTimezoneFromNaive,
    /// A target timezone cannot be combined with timezone removal.
    TargetTimezoneWithRemoval,
    /// `fold` is only valid when localizing a naive datetime.
    FoldNotApplicable,
    /// A local datetime occurs twice and needs an explicit fold.
    AmbiguousLocalTime,
    /// A local datetime does not exist in the requested timezone.
    NonexistentLocalTime,
    /// Datetime arithmetic exceeds the supported range.
    CoordinateOverflow,
    /// A numeric value cannot be represented as a duration.
    InvalidValue,
}

impl fmt::Display for DateTimeIntervalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            Self::MixedAwareness => "naive and timezone-aware datetimes cannot be mixed",
            Self::StopBeforeStart => "stop must be greater than or equal to start",
            Self::SubMicrosecondPrecision => {
                "datetime coordinates and shifts must use microsecond precision"
            }
            Self::InvalidFold => "fold must be zero or one",
            Self::MissingTargetTimezone => {
                "target timezone is required unless timezone removal is requested"
            }
            Self::CannotRemoveTimezoneFromNaive => {
                "cannot remove timezone information from a naive datetime"
            }
            Self::TargetTimezoneWithRemoval => {
                "timezone removal cannot be combined with a target timezone"
            }
            Self::FoldNotApplicable => "fold is only applicable when converting naive datetimes",
            Self::AmbiguousLocalTime => "local datetime is ambiguous; specify fold zero or one",
            Self::NonexistentLocalTime => "local datetime does not exist in the target timezone",
            Self::CoordinateOverflow => "datetime arithmetic exceeds the supported range",
            Self::InvalidValue => "numeric value is outside the supported range",
        };
        f.write_str(message)
    }
}

impl std::error::Error for DateTimeIntervalError {}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// A timezone supported by continuous datetime interval conversion.
pub enum DateTimeTimeZone {
    /// A fixed UTC offset.
    FixedOffset(FixedOffset),
    /// An IANA timezone with daylight-saving rules.
    Iana(Tz),
}

#[derive(Clone, Debug, PartialEq)]
/// A continuous interval over naive or timezone-aware datetime coordinates.
///
/// Naive coordinates are ordered by wall time. Aware coordinates are ordered
/// by absolute instant while retaining their timezone representations.
///
/// ```
/// use chrono::TimeZone;
/// use intervalues::{DateTimeCoordinate, DateTimeInterval};
///
/// let start = DateTimeCoordinate::Iana(
///     chrono_tz::America::New_York
///         .with_ymd_and_hms(2024, 3, 10, 1, 30, 0)
///         .unwrap(),
/// );
/// let stop = DateTimeCoordinate::Iana(
///     chrono_tz::America::New_York
///         .with_ymd_and_hms(2024, 3, 10, 3, 30, 0)
///         .unwrap(),
/// );
/// let interval = DateTimeInterval::new(start, stop, 2.0).unwrap();
/// assert_eq!(interval.elapsed(), chrono::TimeDelta::hours(1));
/// ```
#[allow(clippy::derive_partial_eq_without_eq)]
pub struct DateTimeInterval<U = f64> {
    start: DateTimeCoordinate,
    stop: DateTimeCoordinate,
    value: U,
}

impl<U> DateTimeInterval<U> {
    /// Construct an interval with explicit datetime bounds and a value.
    pub fn new(
        start: DateTimeCoordinate,
        stop: DateTimeCoordinate,
        value: U,
    ) -> Result<Self, DateTimeIntervalError> {
        if start.is_aware() != stop.is_aware() {
            return Err(DateTimeIntervalError::MixedAwareness);
        }
        if !has_microsecond_precision(&start) || !has_microsecond_precision(&stop) {
            return Err(DateTimeIntervalError::SubMicrosecondPrecision);
        }
        if compare_coordinates(&start, &stop)? == Ordering::Greater {
            return Err(DateTimeIntervalError::StopBeforeStart);
        }
        Ok(Self { start, stop, value })
    }

    /// Return the lower datetime bound, preserving its timezone representation.
    pub fn start(&self) -> &DateTimeCoordinate {
        &self.start
    }

    /// Return the upper datetime bound, preserving its timezone representation.
    pub fn stop(&self) -> &DateTimeCoordinate {
        &self.stop
    }

    /// Return the interval's value.
    pub fn value(&self) -> &U {
        &self.value
    }

    /// Return whether the interval uses timezone-aware coordinates.
    pub fn is_aware(&self) -> bool {
        self.start.is_aware()
    }

    /// Return the elapsed duration between the bounds, independent of value.
    pub fn elapsed(&self) -> TimeDelta {
        elapsed_between(&self.start, &self.stop)
    }

    /// Return the elapsed duration scaled by the interval value.
    ///
    /// The result is rounded to the nearest microsecond, with ties to even,
    /// matching Python's `timedelta` scaling.
    pub fn get_length(&self) -> Result<TimeDelta, DateTimeIntervalError>
    where
        U: ToPrimitive,
    {
        let microseconds = self
            .elapsed()
            .num_microseconds()
            .ok_or(DateTimeIntervalError::CoordinateOverflow)?;
        let value = self
            .value
            .to_f64()
            .ok_or(DateTimeIntervalError::InvalidValue)?;
        let rounded = ((microseconds as f64) * value).round_ties_even();
        if !rounded.is_finite() || rounded < i64::MIN as f64 || rounded >= -(i64::MIN as f64) {
            return Err(DateTimeIntervalError::CoordinateOverflow);
        }
        Ok(TimeDelta::microseconds(rounded as i64))
    }

    /// Return whether the interval contains a datetime, including its bounds.
    pub fn contains(&self, coordinate: &DateTimeCoordinate) -> Result<bool, DateTimeIntervalError> {
        Ok(
            compare_coordinates(&self.start, coordinate)? != Ordering::Greater
                && compare_coordinates(coordinate, &self.stop)? != Ordering::Greater,
        )
    }

    /// Return whether two intervals share any point, including endpoints.
    pub fn overlaps(&self, other: &Self) -> Result<bool, DateTimeIntervalError> {
        Ok(
            compare_coordinates(&self.start, &other.stop)? != Ordering::Greater
                && compare_coordinates(&other.start, &self.stop)? != Ordering::Greater,
        )
    }

    /// Return the elapsed gap, or zero when intervals overlap or touch.
    pub fn distance_to(&self, other: &Self) -> Result<TimeDelta, DateTimeIntervalError> {
        if compare_coordinates(&self.stop, &other.start)? == Ordering::Less {
            Ok(elapsed_between(&self.stop, &other.start))
        } else if compare_coordinates(&other.stop, &self.start)? == Ordering::Less {
            Ok(elapsed_between(&other.stop, &self.start))
        } else {
            Ok(TimeDelta::zero())
        }
    }

    /// Return a copy shifted by an elapsed duration.
    pub fn shifted_by(&self, shift: TimeDelta) -> Result<Self, DateTimeIntervalError>
    where
        U: Clone,
    {
        let micros = shift
            .num_microseconds()
            .ok_or(DateTimeIntervalError::CoordinateOverflow)?;
        if TimeDelta::microseconds(micros) != shift {
            return Err(DateTimeIntervalError::SubMicrosecondPrecision);
        }
        let start = add_elapsed(&self.start, shift)?;
        let stop = add_elapsed(&self.stop, shift)?;
        Self::new(start, stop, self.value.clone())
    }

    /// Return a converted copy, preserving instants or local wall times.
    ///
    /// Naive local times in IANA zones require `fold` when ambiguous and fail
    /// when nonexistent. Removing timezone information preserves displayed
    /// local time.
    pub fn to_timezone(
        &self,
        target_timezone: Option<DateTimeTimeZone>,
        remove_timezone: bool,
        fold: Option<u8>,
    ) -> Result<Self, DateTimeIntervalError>
    where
        U: Clone,
    {
        let start = convert_coordinate(&self.start, target_timezone, remove_timezone, fold)?;
        let stop = convert_coordinate(&self.stop, target_timezone, remove_timezone, fold)?;
        Self::new(start, stop, self.value.clone())
    }

    /// Convert this interval in place; a failed conversion leaves it unchanged.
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

pub(crate) fn compare_coordinates(
    left: &DateTimeCoordinate,
    right: &DateTimeCoordinate,
) -> Result<Ordering, DateTimeIntervalError> {
    if left.is_aware() != right.is_aware() {
        return Err(DateTimeIntervalError::MixedAwareness);
    }
    Ok(coordinate_key(left).cmp(&coordinate_key(right)))
}

pub(crate) fn coordinate_key(coordinate: &DateTimeCoordinate) -> (i64, u32) {
    match coordinate {
        DateTimeCoordinate::Naive(value) => {
            let utc = value.and_utc();
            (utc.timestamp(), utc.timestamp_subsec_nanos())
        }
        DateTimeCoordinate::FixedOffset(value) => {
            (value.timestamp(), value.timestamp_subsec_nanos())
        }
        DateTimeCoordinate::Iana(value) => (value.timestamp(), value.timestamp_subsec_nanos()),
    }
}

pub(crate) fn elapsed_between(start: &DateTimeCoordinate, stop: &DateTimeCoordinate) -> TimeDelta {
    match (start, stop) {
        (DateTimeCoordinate::Naive(start), DateTimeCoordinate::Naive(stop)) => {
            stop.signed_duration_since(*start)
        }
        _ => coordinate_as_utc(stop).signed_duration_since(coordinate_as_utc(start)),
    }
}

fn coordinate_as_utc(coordinate: &DateTimeCoordinate) -> DateTime<Utc> {
    match coordinate {
        DateTimeCoordinate::FixedOffset(value) => value.with_timezone(&Utc),
        DateTimeCoordinate::Iana(value) => value.with_timezone(&Utc),
        DateTimeCoordinate::Naive(_) => unreachable!("naive coordinates have no UTC instant"),
    }
}

fn add_elapsed(
    coordinate: &DateTimeCoordinate,
    duration: TimeDelta,
) -> Result<DateTimeCoordinate, DateTimeIntervalError> {
    coordinate
        .checked_add(duration)
        .ok_or(DateTimeIntervalError::CoordinateOverflow)
}

fn has_microsecond_precision(coordinate: &DateTimeCoordinate) -> bool {
    let nanoseconds = match coordinate {
        DateTimeCoordinate::Naive(value) => value.and_utc().timestamp_subsec_nanos(),
        DateTimeCoordinate::FixedOffset(value) => value.timestamp_subsec_nanos(),
        DateTimeCoordinate::Iana(value) => value.timestamp_subsec_nanos(),
    };
    nanoseconds % 1_000 == 0
}

pub(crate) fn convert_coordinate(
    coordinate: &DateTimeCoordinate,
    target_timezone: Option<DateTimeTimeZone>,
    remove_timezone: bool,
    fold: Option<u8>,
) -> Result<DateTimeCoordinate, DateTimeIntervalError> {
    validate_timezone_arguments(target_timezone, remove_timezone, fold)?;
    if remove_timezone {
        if !coordinate.is_aware() {
            return Err(DateTimeIntervalError::CannotRemoveTimezoneFromNaive);
        }
        if fold.is_some() {
            return Err(DateTimeIntervalError::FoldNotApplicable);
        }
        return Ok(DateTimeCoordinate::Naive(match coordinate {
            DateTimeCoordinate::FixedOffset(value) => value.naive_local(),
            DateTimeCoordinate::Iana(value) => value.naive_local(),
            DateTimeCoordinate::Naive(_) => unreachable!("awareness checked above"),
        }));
    }

    if coordinate.is_aware() && fold.is_some() {
        return Err(DateTimeIntervalError::FoldNotApplicable);
    }
    let target_timezone = target_timezone.ok_or(DateTimeIntervalError::MissingTargetTimezone)?;
    match (coordinate, target_timezone) {
        (DateTimeCoordinate::Naive(value), DateTimeTimeZone::FixedOffset(offset)) => offset
            .from_local_datetime(value)
            .single()
            .map(DateTimeCoordinate::FixedOffset)
            .ok_or(DateTimeIntervalError::NonexistentLocalTime),
        (DateTimeCoordinate::Naive(value), DateTimeTimeZone::Iana(timezone)) => {
            match timezone.from_local_datetime(value) {
                LocalResult::Single(value) => Ok(DateTimeCoordinate::Iana(value)),
                LocalResult::Ambiguous(first, second) => match fold {
                    Some(0) => Ok(DateTimeCoordinate::Iana(first)),
                    Some(1) => Ok(DateTimeCoordinate::Iana(second)),
                    _ => Err(DateTimeIntervalError::AmbiguousLocalTime),
                },
                LocalResult::None => Err(DateTimeIntervalError::NonexistentLocalTime),
            }
        }

        (DateTimeCoordinate::FixedOffset(value), DateTimeTimeZone::FixedOffset(target)) => Ok(
            DateTimeCoordinate::FixedOffset(value.with_timezone(&target)),
        ),
        (DateTimeCoordinate::FixedOffset(value), DateTimeTimeZone::Iana(target)) => {
            Ok(DateTimeCoordinate::Iana(value.with_timezone(&target)))
        }
        (DateTimeCoordinate::Iana(value), DateTimeTimeZone::FixedOffset(target)) => Ok(
            DateTimeCoordinate::FixedOffset(value.with_timezone(&target)),
        ),
        (DateTimeCoordinate::Iana(value), DateTimeTimeZone::Iana(target)) => {
            Ok(DateTimeCoordinate::Iana(value.with_timezone(&target)))
        }
    }
}

pub(crate) fn validate_timezone_arguments(
    target_timezone: Option<DateTimeTimeZone>,
    remove_timezone: bool,
    fold: Option<u8>,
) -> Result<(), DateTimeIntervalError> {
    if fold.is_some_and(|fold| fold > 1) {
        return Err(DateTimeIntervalError::InvalidFold);
    }
    if remove_timezone && target_timezone.is_some() {
        return Err(DateTimeIntervalError::TargetTimezoneWithRemoval);
    }
    if !remove_timezone && target_timezone.is_none() {
        return Err(DateTimeIntervalError::MissingTargetTimezone);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{NaiveDate, NaiveTime};

    fn naive(year: i32, month: u32, day: u32, hour: u32, minute: u32) -> DateTimeCoordinate {
        DateTimeCoordinate::Naive(
            NaiveDate::from_ymd_opt(year, month, day)
                .unwrap()
                .and_time(NaiveTime::from_hms_opt(hour, minute, 0).unwrap()),
        )
    }

    #[test]
    fn validates_awareness_and_bounds() {
        let start = naive(2024, 1, 1, 0, 0);
        let stop = naive(2024, 1, 1, 1, 0);
        assert!(matches!(
            DateTimeInterval::new(
                start.clone(),
                DateTimeCoordinate::Iana(
                    chrono_tz::UTC
                        .with_ymd_and_hms(2024, 1, 1, 1, 0, 0)
                        .unwrap()
                ),
                1
            ),
            Err(DateTimeIntervalError::MixedAwareness)
        ));
        assert!(matches!(
            DateTimeInterval::new(stop, start, 1),
            Err(DateTimeIntervalError::StopBeforeStart)
        ));
    }

    #[test]
    fn aware_ordering_and_elapsed_length_use_instants() {
        let start = DateTimeCoordinate::FixedOffset(
            DateTime::parse_from_rfc3339("2024-01-01T10:00:00+02:00").unwrap(),
        );
        let stop = DateTimeCoordinate::Iana(
            chrono_tz::UTC
                .with_ymd_and_hms(2024, 1, 1, 9, 0, 0)
                .unwrap(),
        );
        let interval = DateTimeInterval::new(start, stop, 1.5).unwrap();
        assert_eq!(interval.elapsed(), TimeDelta::hours(1));
        assert_eq!(interval.get_length().unwrap(), TimeDelta::minutes(90));
    }

    #[test]
    fn scaling_rounds_to_nearest_even_microsecond() {
        let start = naive(2024, 1, 1, 0, 0);
        let stop = DateTimeCoordinate::Naive(match &start {
            DateTimeCoordinate::Naive(value) => *value + TimeDelta::microseconds(3),
            _ => unreachable!(),
        });
        let interval = DateTimeInterval::new(start, stop, 0.5).unwrap();
        assert_eq!(interval.get_length().unwrap(), TimeDelta::microseconds(2));
    }

    #[test]
    fn localization_handles_ambiguous_and_nonexistent_times() {
        let timezone = DateTimeTimeZone::Iana(chrono_tz::America::New_York);
        let ambiguous =
            DateTimeInterval::new(naive(2024, 11, 3, 1, 30), naive(2024, 11, 3, 1, 45), 1).unwrap();
        assert_eq!(
            ambiguous.to_timezone(Some(timezone), false, None),
            Err(DateTimeIntervalError::AmbiguousLocalTime)
        );

        let first = ambiguous
            .to_timezone(Some(timezone), false, Some(0))
            .unwrap();
        let second = ambiguous
            .to_timezone(Some(timezone), false, Some(1))
            .unwrap();
        let (DateTimeCoordinate::Iana(first), DateTimeCoordinate::Iana(second)) =
            (first.start(), second.start())
        else {
            unreachable!("IANA localization retains its timezone");
        };
        assert_eq!(second.signed_duration_since(*first), TimeDelta::hours(1));

        let nonexistent =
            DateTimeInterval::new(naive(2024, 3, 10, 2, 30), naive(2024, 3, 10, 2, 45), 1).unwrap();
        assert_eq!(
            nonexistent.to_timezone(Some(timezone), false, None),
            Err(DateTimeIntervalError::NonexistentLocalTime)
        );
    }

    #[test]
    fn failed_in_place_timezone_conversion_is_atomic() {
        let mut interval =
            DateTimeInterval::new(naive(2024, 3, 10, 2, 30), naive(2024, 3, 10, 2, 45), 1).unwrap();
        let original = interval.clone();
        assert_eq!(
            interval.convert_timezone_inplace(
                Some(DateTimeTimeZone::Iana(chrono_tz::America::New_York)),
                false,
                None,
            ),
            Err(DateTimeIntervalError::NonexistentLocalTime)
        );
        assert_eq!(interval, original);
    }

    #[test]
    fn removing_timezone_preserves_wall_time() {
        let aware = DateTimeCoordinate::Iana(
            chrono_tz::America::New_York
                .with_ymd_and_hms(2024, 1, 1, 12, 0, 0)
                .unwrap(),
        );
        let interval = DateTimeInterval::new(aware.clone(), aware, 1).unwrap();
        let naive = interval.to_timezone(None, true, None).unwrap();
        assert_eq!(
            naive.start(),
            &DateTimeCoordinate::Naive(
                NaiveDate::from_ymd_opt(2024, 1, 1)
                    .unwrap()
                    .and_hms_opt(12, 0, 0)
                    .unwrap()
            )
        );
    }
}
