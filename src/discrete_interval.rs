use chrono::{DateTime, FixedOffset, NaiveDateTime, TimeDelta, Utc};
use chrono_tz::Tz;
use num_traits::{FromPrimitive, Num, ToPrimitive};
use std::fmt;

/// Default tolerance used when aligning numeric discrete coordinates.
pub const DEFAULT_ALIGNMENT_TOLERANCE: f64 = 1e-6;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// An error produced while constructing or indexing a discrete interval.
pub enum DiscreteIntervalError {
    /// The run must contain at least one point.
    InvalidCount,
    /// A numeric coordinate could not be represented as a finite value.
    InvalidCoordinate,
    /// A step must be positive and representable.
    InvalidStep,
    /// Alignment tolerance must be finite and non-negative.
    InvalidTolerance,
    /// A stop coordinate precedes the start coordinate.
    StopBeforeStart,
    /// Advancing by a step would exceed the coordinate range.
    CoordinateOverflow,
    /// The requested point index is outside the run.
    IndexOutOfBounds,
    /// Naive and timezone-aware datetime coordinates cannot be mixed.
    MixedDateTimeAwareness,
}

impl fmt::Display for DiscreteIntervalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            Self::InvalidCount => "point count must be at least one",
            Self::InvalidCoordinate => "coordinates must be finite numeric values",
            Self::InvalidStep => "step must be finite and greater than zero",
            Self::InvalidTolerance => "alignment tolerance must be finite and non-negative",
            Self::StopBeforeStart => "stop must be greater than or equal to start",
            Self::CoordinateOverflow => "discrete coordinate is out of range",
            Self::IndexOutOfBounds => "discrete interval index is out of range",
            Self::MixedDateTimeAwareness => "naive and timezone-aware datetimes cannot be mixed",
        };
        f.write_str(message)
    }
}

impl std::error::Error for DiscreteIntervalError {}

#[derive(Clone, Debug, PartialEq)]
/// A finite numeric arithmetic progression with one value per represented point.
///
/// The default alignment tolerance matches Python's `BaseDiscreteInterval` and
/// is applied to the span measured in steps. Use
/// [`new_with_tolerance`](Self::new_with_tolerance) to override it.
///
/// ```
/// use intervalues::NumericDiscreteInterval;
///
/// let run = NumericDiscreteInterval::from_stop(0.0, 2.4, 0.5, 3.0).unwrap();
/// assert_eq!(run.point_count(), 5);
/// ```
pub struct NumericDiscreteInterval<T, U = f64> {
    start: T,
    step: T,
    count: usize,
    value: U,
    tolerance: f64,
}

impl<T, U> NumericDiscreteInterval<T, U>
where
    T: Num + Copy + PartialOrd + ToPrimitive,
{
    /// Construct a run from its start, point count, step, and value.
    pub fn new(start: T, count: usize, step: T, value: U) -> Result<Self, DiscreteIntervalError> {
        Self::new_with_tolerance(start, count, step, value, DEFAULT_ALIGNMENT_TOLERANCE)
    }

    /// Construct a run with an explicit non-negative alignment tolerance.
    pub fn new_with_tolerance(
        start: T,
        count: usize,
        step: T,
        value: U,
        tolerance: f64,
    ) -> Result<Self, DiscreteIntervalError> {
        if count == 0 {
            return Err(DiscreteIntervalError::InvalidCount);
        }
        if !is_finite_numeric(start) {
            return Err(DiscreteIntervalError::InvalidCoordinate);
        }
        if step <= T::zero() || !is_finite_numeric(step) {
            return Err(DiscreteIntervalError::InvalidStep);
        }
        if !tolerance.is_finite() || tolerance < 0.0 {
            return Err(DiscreteIntervalError::InvalidTolerance);
        }

        Ok(Self {
            start,
            step,
            count,
            value,
            tolerance,
        })
    }

    /// Construct a run from inclusive start/stop bounds, truncating an
    /// unaligned stop to the final represented point.
    pub fn from_stop(start: T, stop: T, step: T, value: U) -> Result<Self, DiscreteIntervalError>
    where
        T: FromPrimitive,
    {
        Self::from_stop_with_tolerance(start, stop, step, value, DEFAULT_ALIGNMENT_TOLERANCE)
    }

    /// Construct from inclusive bounds with an explicit alignment tolerance.
    pub fn from_stop_with_tolerance(
        start: T,
        stop: T,
        step: T,
        value: U,
        tolerance: f64,
    ) -> Result<Self, DiscreteIntervalError>
    where
        T: FromPrimitive,
    {
        if stop < start {
            return Err(DiscreteIntervalError::StopBeforeStart);
        }
        if !is_finite_numeric(stop) {
            return Err(DiscreteIntervalError::InvalidCoordinate);
        }
        if step <= T::zero() || !is_finite_numeric(step) {
            return Err(DiscreteIntervalError::InvalidStep);
        }
        if !tolerance.is_finite() || tolerance < 0.0 {
            return Err(DiscreteIntervalError::InvalidTolerance);
        }

        let count = count_between(start, stop, step, tolerance)?;

        Self::new_with_tolerance(start, count, step, value, tolerance)
    }

    /// Return the first coordinate in the run.
    pub fn start(&self) -> T {
        self.start
    }

    /// Return the positive distance between consecutive coordinates.
    pub fn step(&self) -> T {
        self.step
    }

    /// Return the number of represented coordinates.
    pub fn point_count(&self) -> usize {
        self.count
    }

    /// Return the value assigned to every coordinate in the run.
    pub fn value(&self) -> &U {
        &self.value
    }

    /// Return the configured floating-point alignment tolerance.
    pub fn tolerance(&self) -> f64 {
        self.tolerance
    }
}

fn count_between<T>(
    start: T,
    stop: T,
    step: T,
    tolerance: f64,
) -> Result<usize, DiscreteIntervalError>
where
    T: Copy + FromPrimitive + ToPrimitive + PartialEq,
{
    if let (Some(start), Some(stop), Some(step)) = (
        exact_signed_integer(start),
        exact_signed_integer(stop),
        exact_signed_integer(step),
    ) {
        let distance = stop.wrapping_sub(start) as u128;
        let step = u128::try_from(step).map_err(|_| DiscreteIntervalError::InvalidStep)?;
        let count = distance
            .checked_div(step)
            .and_then(|steps| steps.checked_add(1))
            .and_then(|count| usize::try_from(count).ok())
            .ok_or(DiscreteIntervalError::InvalidCount)?;
        return Ok(count);
    }

    if let (Some(start), Some(stop), Some(step)) = (
        exact_unsigned_integer(start),
        exact_unsigned_integer(stop),
        exact_unsigned_integer(step),
    ) {
        let count = stop
            .checked_sub(start)
            .and_then(|distance| distance.checked_div(step))
            .and_then(|steps| steps.checked_add(1))
            .and_then(|count| usize::try_from(count).ok())
            .ok_or(DiscreteIntervalError::InvalidCount)?;
        return Ok(count);
    }

    let start = start
        .to_f64()
        .ok_or(DiscreteIntervalError::InvalidCoordinate)?;
    let stop = stop
        .to_f64()
        .ok_or(DiscreteIntervalError::InvalidCoordinate)?;
    let step = step.to_f64().ok_or(DiscreteIntervalError::InvalidStep)?;
    let count = (tolerance + (stop - start) / step).floor() + 1.0;
    if !count.is_finite() || count < 1.0 || count >= usize::MAX as f64 {
        return Err(DiscreteIntervalError::InvalidCount);
    }
    Ok(count as usize)
}

fn exact_signed_integer<T>(value: T) -> Option<i128>
where
    T: Copy + FromPrimitive + ToPrimitive + PartialEq,
{
    let integer = value.to_i128()?;
    (T::from_i128(integer)? == value).then_some(integer)
}

fn exact_unsigned_integer<T>(value: T) -> Option<u128>
where
    T: Copy + FromPrimitive + ToPrimitive + PartialEq,
{
    let integer = value.to_u128()?;
    (T::from_u128(integer)? == value).then_some(integer)
}

fn is_finite_numeric<T: ToPrimitive>(value: T) -> bool {
    value.to_f64().map_or(true, f64::is_finite)
}

#[derive(Clone, Debug, PartialEq)]
/// A datetime coordinate that retains whether it is naive, fixed-offset, or
/// associated with an IANA timezone.
pub enum DateTimeCoordinate {
    /// A timezone-naive local datetime.
    Naive(NaiveDateTime),
    /// A timezone-aware datetime with a fixed UTC offset.
    FixedOffset(DateTime<FixedOffset>),
    /// A timezone-aware datetime with an IANA timezone.
    Iana(DateTime<Tz>),
}

impl DateTimeCoordinate {
    /// Return whether this coordinate represents an absolute instant.
    pub fn is_aware(&self) -> bool {
        !matches!(self, Self::Naive(_))
    }

    /// Advance while retaining the coordinate's timezone representation.
    pub fn checked_add(&self, duration: TimeDelta) -> Option<Self> {
        match self {
            Self::Naive(value) => value.checked_add_signed(duration).map(Self::Naive),
            Self::FixedOffset(value) => value.checked_add_signed(duration).map(Self::FixedOffset),
            Self::Iana(value) => value.checked_add_signed(duration).map(Self::Iana),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
/// A finite datetime progression with a positive elapsed-time step.
///
/// Datetime steps use microsecond precision, matching Python's `timedelta`.
pub struct DateTimeDiscreteInterval<U = f64> {
    start: DateTimeCoordinate,
    step: TimeDelta,
    count: usize,
    value: U,
}

impl<U> DateTimeDiscreteInterval<U> {
    /// Construct a run from its start, point count, duration step, and value.
    pub fn new(
        start: DateTimeCoordinate,
        count: usize,
        step: TimeDelta,
        value: U,
    ) -> Result<Self, DiscreteIntervalError> {
        if count == 0 {
            return Err(DiscreteIntervalError::InvalidCount);
        }
        if step <= TimeDelta::zero() {
            return Err(DiscreteIntervalError::InvalidStep);
        }
        if step
            .num_microseconds()
            .is_some_and(|microseconds| microseconds == 0)
            || step
                .num_nanoseconds()
                .is_some_and(|nanoseconds| nanoseconds % 1_000 != 0)
        {
            return Err(DiscreteIntervalError::InvalidStep);
        }

        let interval = Self {
            start,
            step,
            count,
            value,
        };
        interval.coordinate_at(count - 1)?;
        Ok(interval)
    }

    /// Construct from inclusive datetime bounds, truncating an unaligned stop.
    pub fn from_stop(
        start: DateTimeCoordinate,
        stop: DateTimeCoordinate,
        step: TimeDelta,
        value: U,
    ) -> Result<Self, DiscreteIntervalError> {
        if start.is_aware() != stop.is_aware() {
            return Err(DiscreteIntervalError::MixedDateTimeAwareness);
        }
        if step <= TimeDelta::zero() {
            return Err(DiscreteIntervalError::InvalidStep);
        }

        let elapsed = datetime_elapsed_microseconds(&start, &stop)?;
        if elapsed < 0 {
            return Err(DiscreteIntervalError::StopBeforeStart);
        }
        let count = match step.num_microseconds() {
            Some(step_micros) if step_micros > 0 => usize::try_from(elapsed / step_micros + 1)
                .map_err(|_| DiscreteIntervalError::InvalidCount)?,
            Some(_) => return Err(DiscreteIntervalError::InvalidStep),
            None => 1,
        };

        Self::new(start, count, step, value)
    }

    /// Return the start coordinate, including its timezone representation.
    pub fn start(&self) -> &DateTimeCoordinate {
        &self.start
    }

    /// Return the positive elapsed-time step.
    pub fn step(&self) -> TimeDelta {
        self.step
    }

    /// Return the number of represented coordinates.
    pub fn point_count(&self) -> usize {
        self.count
    }

    /// Return the value assigned to every coordinate in the run.
    pub fn value(&self) -> &U {
        &self.value
    }

    /// Return the coordinate at a zero-based point index.
    pub fn coordinate_at(&self, index: usize) -> Result<DateTimeCoordinate, DiscreteIntervalError> {
        if index >= self.count {
            return Err(DiscreteIntervalError::IndexOutOfBounds);
        }
        if index == 0 {
            return Ok(self.start.clone());
        }
        let step_micros = self
            .step
            .num_microseconds()
            .ok_or(DiscreteIntervalError::CoordinateOverflow)?;
        let offset = i128::from(step_micros)
            .checked_mul(index as i128)
            .ok_or(DiscreteIntervalError::CoordinateOverflow)?;
        let offset =
            i64::try_from(offset).map_err(|_| DiscreteIntervalError::CoordinateOverflow)?;
        self.start
            .checked_add(TimeDelta::microseconds(offset))
            .ok_or(DiscreteIntervalError::CoordinateOverflow)
    }
}

fn datetime_elapsed_microseconds(
    start: &DateTimeCoordinate,
    stop: &DateTimeCoordinate,
) -> Result<i64, DiscreteIntervalError> {
    let elapsed = match (start, stop) {
        (DateTimeCoordinate::Naive(start), DateTimeCoordinate::Naive(stop)) => {
            stop.signed_duration_since(*start)
        }
        (DateTimeCoordinate::FixedOffset(start), DateTimeCoordinate::FixedOffset(stop)) => stop
            .with_timezone(&Utc)
            .signed_duration_since(start.with_timezone(&Utc)),
        (DateTimeCoordinate::FixedOffset(start), DateTimeCoordinate::Iana(stop)) => stop
            .with_timezone(&Utc)
            .signed_duration_since(start.with_timezone(&Utc)),
        (DateTimeCoordinate::Iana(start), DateTimeCoordinate::FixedOffset(stop)) => stop
            .with_timezone(&Utc)
            .signed_duration_since(start.with_timezone(&Utc)),
        (DateTimeCoordinate::Iana(start), DateTimeCoordinate::Iana(stop)) => stop
            .with_timezone(&Utc)
            .signed_duration_since(start.with_timezone(&Utc)),
        _ => return Err(DiscreteIntervalError::MixedDateTimeAwareness),
    };
    elapsed
        .num_microseconds()
        .ok_or(DiscreteIntervalError::CoordinateOverflow)
}

#[derive(Clone, Debug, PartialEq)]
/// A collection of compact numeric discrete runs.
pub struct NumericDiscreteCollection<T, U = f64> {
    intervals: Vec<NumericDiscreteInterval<T, U>>,
}

impl<T, U> NumericDiscreteCollection<T, U> {
    /// Create an empty collection.
    pub fn new() -> Self {
        Self {
            intervals: Vec::new(),
        }
    }

    /// Create a collection from compact runs.
    pub fn from_vec(intervals: Vec<NumericDiscreteInterval<T, U>>) -> Self {
        Self { intervals }
    }

    /// Borrow the runs in this collection.
    pub fn as_slice(&self) -> &[NumericDiscreteInterval<T, U>] {
        &self.intervals
    }

    /// Consume the collection and return its runs.
    pub fn into_vec(self) -> Vec<NumericDiscreteInterval<T, U>> {
        self.intervals
    }

    /// Return the number of runs.
    pub fn len(&self) -> usize {
        self.intervals.len()
    }

    /// Return whether the collection has no runs.
    pub fn is_empty(&self) -> bool {
        self.intervals.is_empty()
    }
}

impl<T, U> Default for NumericDiscreteCollection<T, U> {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Debug, PartialEq)]
/// A collection of compact datetime discrete runs.
pub struct DateTimeDiscreteCollection<U = f64> {
    intervals: Vec<DateTimeDiscreteInterval<U>>,
}

impl<U> DateTimeDiscreteCollection<U> {
    /// Create an empty collection.
    pub fn new() -> Self {
        Self {
            intervals: Vec::new(),
        }
    }

    /// Create a collection from compact runs.
    pub fn from_vec(intervals: Vec<DateTimeDiscreteInterval<U>>) -> Self {
        Self { intervals }
    }

    /// Borrow the runs in this collection.
    pub fn as_slice(&self) -> &[DateTimeDiscreteInterval<U>] {
        &self.intervals
    }

    /// Consume the collection and return its runs.
    pub fn into_vec(self) -> Vec<DateTimeDiscreteInterval<U>> {
        self.intervals
    }

    /// Return the number of runs.
    pub fn len(&self) -> usize {
        self.intervals.len()
    }

    /// Return whether the collection has no runs.
    pub fn is_empty(&self) -> bool {
        self.intervals.is_empty()
    }
}

impl<U> Default for DateTimeDiscreteCollection<U> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{NaiveDate, Offset, TimeZone};
    use chrono_tz::America::New_York;
    use intfloat::IntFloat;

    #[test]
    fn numeric_constructor_validates_count_step_and_tolerance() {
        assert!(matches!(
            NumericDiscreteInterval::new(0.0, 0, 1.0, 1.0),
            Err(DiscreteIntervalError::InvalidCount)
        ));
        assert!(matches!(
            NumericDiscreteInterval::new(0.0, 2, f64::NAN, 1.0),
            Err(DiscreteIntervalError::InvalidStep)
        ));
        assert!(matches!(
            NumericDiscreteInterval::new_with_tolerance(0.0, 2, 1.0, 1.0, f64::INFINITY),
            Err(DiscreteIntervalError::InvalidTolerance)
        ));
        assert!(NumericDiscreteInterval::new(0, 3, 2, 4).is_ok());
    }

    #[test]
    fn numeric_count_constructor_supports_intfloat_coordinates() {
        let start = IntFloat::from(1.0, 1);
        let step = IntFloat::from(0.5, 1);
        let interval = NumericDiscreteInterval::new(start, 3, step, 2.0).unwrap();
        assert_eq!(interval.start(), start);
        assert_eq!(interval.step(), step);
        assert_eq!(interval.point_count(), 3);
    }

    #[test]
    fn numeric_stop_constructor_truncates_to_last_aligned_point() {
        let interval = NumericDiscreteInterval::from_stop(0.0, 2.4, 0.5, 3.0).unwrap();
        assert_eq!(interval.point_count(), 5);
        assert_eq!(interval.start(), 0.0);
        assert_eq!(interval.step(), 0.5);
    }

    #[test]
    fn numeric_stop_constructor_honors_tolerance() {
        let interval =
            NumericDiscreteInterval::from_stop_with_tolerance(0.0, 0.999_999_5, 0.5, 1.0, 1e-6)
                .unwrap();
        assert_eq!(interval.point_count(), 3);
    }

    #[test]
    fn numeric_stop_constructor_rejects_reversed_bounds() {
        assert!(matches!(
            NumericDiscreteInterval::from_stop(2, 1, 1, 1),
            Err(DiscreteIntervalError::StopBeforeStart)
        ));
    }

    #[test]
    fn numeric_stop_constructor_supports_negative_coordinates() {
        let interval = NumericDiscreteInterval::from_stop(-2_i64, 4, 3, 1).unwrap();
        assert_eq!(interval.point_count(), 3);
    }

    #[test]
    fn numeric_stop_constructor_preserves_large_integer_precision() {
        let start = 9_007_199_254_740_993_i64;
        let interval = NumericDiscreteInterval::from_stop(start, start + 2, 1, 1).unwrap();
        assert_eq!(interval.point_count(), 3);
    }

    #[test]
    fn numeric_stop_constructor_handles_full_signed_range_differences() {
        let interval =
            NumericDiscreteInterval::from_stop(i128::MIN, i128::MAX, i128::MAX, 1).unwrap();
        assert_eq!(interval.point_count(), 3);
    }

    #[test]
    fn datetime_constructor_preserves_naive_fixed_and_iana_coordinates() {
        let naive = NaiveDate::from_ymd_opt(2024, 1, 1)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap();
        let naive_run = DateTimeDiscreteInterval::new(
            DateTimeCoordinate::Naive(naive),
            2,
            TimeDelta::hours(1),
            1.0,
        )
        .unwrap();
        assert!(!naive_run.start().is_aware());
        assert_eq!(
            naive_run.coordinate_at(1).unwrap(),
            DateTimeCoordinate::Naive(naive + TimeDelta::hours(1))
        );

        let fixed = DateTimeCoordinate::FixedOffset(Utc.fix().from_utc_datetime(&naive));
        assert!(fixed.is_aware());
        let zoned = DateTimeCoordinate::Iana(New_York.from_local_datetime(&naive).unwrap());
        assert!(zoned.is_aware());
    }

    #[test]
    fn datetime_coordinates_advance_by_elapsed_time_across_dst_fold() {
        let start = New_York
            .with_ymd_and_hms(2024, 11, 3, 0, 30, 0)
            .single()
            .unwrap();
        let interval = DateTimeDiscreteInterval::new(
            DateTimeCoordinate::Iana(start),
            4,
            TimeDelta::hours(1),
            1.0,
        )
        .unwrap();

        let points: Vec<_> = (0..4)
            .map(|index| interval.coordinate_at(index).unwrap())
            .collect();
        let utc_points: Vec<_> = points
            .iter()
            .map(|point| match point {
                DateTimeCoordinate::Iana(value) => value.with_timezone(&Utc),
                _ => panic!("timezone representation should be preserved"),
            })
            .collect();
        let fold_local_points: Vec<_> = points
            .iter()
            .filter_map(|point| match point {
                DateTimeCoordinate::Iana(value) => Some(value.naive_local()),
                _ => None,
            })
            .collect();
        let fold_offsets: Vec<_> = points
            .iter()
            .filter_map(|point| match point {
                DateTimeCoordinate::Iana(value) => Some(value.offset().fix()),
                _ => None,
            })
            .collect();
        assert_eq!(utc_points[1] - utc_points[0], TimeDelta::hours(1));
        assert_eq!(utc_points[2] - utc_points[1], TimeDelta::hours(1));
        assert_eq!(utc_points[3] - utc_points[2], TimeDelta::hours(1));
        assert_eq!(fold_local_points[1], fold_local_points[2]);
        assert_ne!(fold_offsets[1], fold_offsets[2]);
        assert_ne!(utc_points[1], utc_points[2]);
    }

    #[test]
    fn datetime_constructor_rejects_sub_microsecond_steps() {
        let start = NaiveDate::from_ymd_opt(2024, 1, 1)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap();
        assert!(matches!(
            DateTimeDiscreteInterval::new(
                DateTimeCoordinate::Naive(start),
                2,
                TimeDelta::nanoseconds(1),
                1.0
            ),
            Err(DiscreteIntervalError::InvalidStep)
        ));
    }

    #[test]
    fn datetime_stop_constructor_rejects_awareness_mismatch() {
        let naive = NaiveDate::from_ymd_opt(2024, 1, 1)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap();
        let aware = Utc.from_utc_datetime(&naive).fixed_offset();
        assert!(matches!(
            DateTimeDiscreteInterval::from_stop(
                DateTimeCoordinate::Naive(naive),
                DateTimeCoordinate::FixedOffset(aware),
                TimeDelta::hours(1),
                1.0
            ),
            Err(DiscreteIntervalError::MixedDateTimeAwareness)
        ));
    }

    #[test]
    fn datetime_stop_constructor_truncates_to_elapsed_aligned_points() {
        let start = NaiveDate::from_ymd_opt(2024, 1, 1)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap();
        let interval = DateTimeDiscreteInterval::from_stop(
            DateTimeCoordinate::Naive(start),
            DateTimeCoordinate::Naive(start + TimeDelta::seconds(10) + TimeDelta::microseconds(5)),
            TimeDelta::seconds(3),
            1.0,
        )
        .unwrap();
        assert_eq!(interval.point_count(), 4);
        assert_eq!(
            interval.coordinate_at(3).unwrap(),
            DateTimeCoordinate::Naive(start + TimeDelta::seconds(9))
        );
    }

    #[test]
    fn discrete_collections_default_to_empty_and_accept_runs() {
        let numeric: NumericDiscreteCollection<i64> = NumericDiscreteCollection::default();
        let datetime: DateTimeDiscreteCollection = DateTimeDiscreteCollection::new();
        assert!(numeric.is_empty());
        assert!(datetime.is_empty());

        let numeric_interval = NumericDiscreteInterval::new(0, 2, 1, 3).unwrap();
        let numeric = NumericDiscreteCollection::from_vec(vec![numeric_interval]);
        assert_eq!(numeric.len(), 1);
        assert_eq!(numeric.as_slice().len(), 1);
    }
}
