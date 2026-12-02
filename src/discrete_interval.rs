use crate::datetime_interval::coordinate_key;
use crate::meter_analytics::{add_measure, validate_threshold, ValueStatistics};
use crate::{DateTimeDiscreteSet, MeterAnalyticsError, NumericDiscreteSet};
use chrono::{DateTime, FixedOffset, NaiveDateTime, TimeDelta, Utc};
use chrono_tz::Tz;
use num_traits::{FromPrimitive, Num, ToPrimitive};
use std::cmp::Ordering;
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
    /// A combined value cannot be represented by the requested result type.
    InvalidValue,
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
            Self::InvalidValue => "combined value is outside the supported numeric range",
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

    /// Return the point index when `coordinate` is represented by this run.
    pub fn index_of(&self, coordinate: T) -> Option<usize>
    where
        T: FromPrimitive,
    {
        if !is_finite_numeric(coordinate) {
            return None;
        }

        if let (Some(start), Some(coordinate), Some(step)) = (
            exact_signed_integer(self.start),
            exact_signed_integer(coordinate),
            exact_signed_integer(self.step),
        ) {
            if coordinate < start {
                return None;
            }
            let distance = coordinate.wrapping_sub(start) as u128;
            let step = u128::try_from(step).ok()?;
            if distance % step != 0 {
                return None;
            }
            let index = usize::try_from(distance / step).ok()?;
            return (index < self.count).then_some(index);
        }

        if let (Some(start), Some(coordinate), Some(step)) = (
            exact_unsigned_integer(self.start),
            exact_unsigned_integer(coordinate),
            exact_unsigned_integer(self.step),
        ) {
            if coordinate < start {
                return None;
            }
            let distance = coordinate.checked_sub(start)?;
            if distance % step != 0 {
                return None;
            }
            let index = usize::try_from(distance / step).ok()?;
            return (index < self.count).then_some(index);
        }

        let start = self.start.to_f64()?;
        let coordinate = coordinate.to_f64()?;
        let step = self.step.to_f64()?;
        let stop = start + step * (self.count - 1) as f64;
        if coordinate < start - self.tolerance || coordinate > stop + self.tolerance {
            return None;
        }
        let position = (coordinate - start) / step;
        if !position.is_finite() {
            return None;
        }
        let nearest = (position + self.tolerance).trunc();
        let aligned = if self.tolerance == 0.0 {
            position == nearest
        } else {
            (position - nearest).abs() < self.tolerance
        };
        if !aligned || nearest < 0.0 || nearest >= self.count as f64 {
            return None;
        }
        Some(nearest as usize)
    }

    /// Clamp to the nearest represented coordinate, preferring the lower on ties.
    pub fn clamp(&self, coordinate: T) -> Result<T, DiscreteIntervalError>
    where
        T: FromPrimitive,
    {
        if coordinate.partial_cmp(&coordinate).is_none() {
            return Err(DiscreteIntervalError::InvalidCoordinate);
        }
        if coordinate <= self.start {
            return Ok(self.start);
        }

        let stop = self.coordinate_at(self.count - 1)?;
        if coordinate >= stop {
            return Ok(stop);
        }

        let index = nearest_numeric_index(self.start, self.step, coordinate)?;
        self.coordinate_at(index.min(self.count - 1))
    }

    /// Split the represented coordinates at the supplied boundaries.
    ///
    /// Each point at or before a boundary remains in the left-hand piece.
    pub fn split_at(
        &self,
        points: impl IntoIterator<Item = T>,
    ) -> Result<Vec<Self>, DiscreteIntervalError>
    where
        T: FromPrimitive,
        U: Clone,
    {
        let stop = self.coordinate_at(self.count - 1)?;
        let mut boundaries = Vec::new();
        for point in points {
            if !is_finite_numeric(point) {
                return Err(DiscreteIntervalError::InvalidCoordinate);
            }
            if point.partial_cmp(&self.start).is_none() || point.partial_cmp(&stop).is_none() {
                return Err(DiscreteIntervalError::InvalidCoordinate);
            }
            if point < self.start || point >= stop {
                continue;
            }
            let left_count = numeric_floor_index(self.start, self.step, point)?
                .checked_add(1)
                .ok_or(DiscreteIntervalError::CoordinateOverflow)?;
            if left_count < self.count {
                boundaries.push(left_count);
            }
        }
        boundaries.sort_unstable();
        boundaries.dedup();

        let mut positions = Vec::with_capacity(boundaries.len() + 2);
        positions.push(0);
        positions.extend(boundaries);
        positions.push(self.count);
        positions
            .windows(2)
            .map(|bounds| {
                Self::new_with_tolerance(
                    self.coordinate_at(bounds[0])?,
                    bounds[1] - bounds[0],
                    self.step,
                    self.value.clone(),
                    self.tolerance,
                )
            })
            .collect()
    }

    /// Return whether this run's next point after its stop is `other.start`.
    pub fn left_borders(&self, other: &Self) -> bool
    where
        T: FromPrimitive,
    {
        if self.step != other.step {
            return false;
        }
        self.coordinate_at(self.count - 1)
            .ok()
            .and_then(|stop| checked_numeric_add(stop, self.step))
            == Some(other.start)
    }

    /// Return whether this run starts immediately after `other` with the same step.
    pub fn right_borders(&self, other: &Self) -> bool
    where
        T: FromPrimitive,
    {
        if self.step != other.step {
            return false;
        }
        other
            .coordinate_at(other.count - 1)
            .ok()
            .and_then(|stop| checked_numeric_add(stop, other.step))
            == Some(self.start)
    }

    /// Return the coordinate represented by `index`, rejecting overflow.
    pub fn coordinate_at(&self, index: usize) -> Result<T, DiscreteIntervalError>
    where
        T: FromPrimitive,
    {
        if index >= self.count {
            return Err(DiscreteIntervalError::IndexOutOfBounds);
        }

        if let (Some(start), Some(step)) = (
            exact_signed_integer(self.start),
            exact_signed_integer(self.step),
        ) {
            let index =
                i128::try_from(index).map_err(|_| DiscreteIntervalError::CoordinateOverflow)?;
            let coordinate = step
                .checked_mul(index)
                .and_then(|offset| start.checked_add(offset))
                .ok_or(DiscreteIntervalError::CoordinateOverflow)?;
            let converted =
                T::from_i128(coordinate).ok_or(DiscreteIntervalError::CoordinateOverflow)?;
            if exact_signed_integer(converted) == Some(coordinate) {
                return Ok(converted);
            }
            return Err(DiscreteIntervalError::CoordinateOverflow);
        }

        if let (Some(start), Some(step)) = (
            exact_unsigned_integer(self.start),
            exact_unsigned_integer(self.step),
        ) {
            let index =
                u128::try_from(index).map_err(|_| DiscreteIntervalError::CoordinateOverflow)?;
            let coordinate = step
                .checked_mul(index)
                .and_then(|offset| start.checked_add(offset))
                .ok_or(DiscreteIntervalError::CoordinateOverflow)?;
            let converted =
                T::from_u128(coordinate).ok_or(DiscreteIntervalError::CoordinateOverflow)?;
            if exact_unsigned_integer(converted) == Some(coordinate) {
                return Ok(converted);
            }
            return Err(DiscreteIntervalError::CoordinateOverflow);
        }

        let multiplier = T::from_usize(index).ok_or(DiscreteIntervalError::CoordinateOverflow)?;
        let coordinate = self.start + self.step * multiplier;
        if is_finite_numeric(coordinate) {
            Ok(coordinate)
        } else {
            Err(DiscreteIntervalError::CoordinateOverflow)
        }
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
        return count_from_integer_distance(distance, step, tolerance);
    }

    if let (Some(start), Some(stop), Some(step)) = (
        exact_unsigned_integer(start),
        exact_unsigned_integer(stop),
        exact_unsigned_integer(step),
    ) {
        let distance = stop
            .checked_sub(start)
            .ok_or(DiscreteIntervalError::InvalidCount)?;
        return count_from_integer_distance(distance, step, tolerance);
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

fn count_from_integer_distance(
    distance: u128,
    step: u128,
    tolerance: f64,
) -> Result<usize, DiscreteIntervalError> {
    let quotient = distance / step;
    let remainder = distance % step;
    let extra_steps = (tolerance + remainder as f64 / step as f64).floor();
    if !extra_steps.is_finite() || extra_steps < 0.0 || extra_steps >= u128::MAX as f64 {
        return Err(DiscreteIntervalError::InvalidCount);
    }
    let count = quotient
        .checked_add(extra_steps as u128)
        .and_then(|steps| steps.checked_add(1))
        .and_then(|count| usize::try_from(count).ok())
        .ok_or(DiscreteIntervalError::InvalidCount)?;
    Ok(count)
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

fn numeric_floor_index<T>(start: T, step: T, coordinate: T) -> Result<usize, DiscreteIntervalError>
where
    T: Copy + FromPrimitive + ToPrimitive + PartialEq,
{
    if let (Some(start), Some(coordinate), Some(step)) = (
        exact_signed_integer(start),
        exact_signed_integer(coordinate),
        exact_signed_integer(step),
    ) {
        let distance = coordinate.wrapping_sub(start) as u128;
        let step = u128::try_from(step).map_err(|_| DiscreteIntervalError::InvalidStep)?;
        return usize::try_from(distance / step)
            .map_err(|_| DiscreteIntervalError::CoordinateOverflow);
    }
    if let (Some(start), Some(coordinate), Some(step)) = (
        exact_unsigned_integer(start),
        exact_unsigned_integer(coordinate),
        exact_unsigned_integer(step),
    ) {
        let distance = coordinate
            .checked_sub(start)
            .ok_or(DiscreteIntervalError::InvalidCoordinate)?;
        return usize::try_from(distance / step)
            .map_err(|_| DiscreteIntervalError::CoordinateOverflow);
    }

    let start = start
        .to_f64()
        .ok_or(DiscreteIntervalError::InvalidCoordinate)?;
    let coordinate = coordinate
        .to_f64()
        .ok_or(DiscreteIntervalError::InvalidCoordinate)?;
    let step = step.to_f64().ok_or(DiscreteIntervalError::InvalidStep)?;
    let position = (coordinate - start) / step;
    if !position.is_finite() || position < 0.0 || position.floor() >= usize::MAX as f64 {
        return Err(DiscreteIntervalError::CoordinateOverflow);
    }
    Ok(position.floor() as usize)
}

fn nearest_numeric_index<T>(
    start: T,
    step: T,
    coordinate: T,
) -> Result<usize, DiscreteIntervalError>
where
    T: Copy + FromPrimitive + ToPrimitive + PartialEq,
{
    if let (Some(start), Some(coordinate), Some(step)) = (
        exact_signed_integer(start),
        exact_signed_integer(coordinate),
        exact_signed_integer(step),
    ) {
        let distance = coordinate.wrapping_sub(start) as u128;
        let step = u128::try_from(step).map_err(|_| DiscreteIntervalError::InvalidStep)?;
        let lower = distance / step;
        let remainder = distance % step;
        let index = lower
            .checked_add(u128::from(remainder > step - remainder))
            .ok_or(DiscreteIntervalError::CoordinateOverflow)?;
        return usize::try_from(index).map_err(|_| DiscreteIntervalError::CoordinateOverflow);
    }
    if let (Some(start), Some(coordinate), Some(step)) = (
        exact_unsigned_integer(start),
        exact_unsigned_integer(coordinate),
        exact_unsigned_integer(step),
    ) {
        let distance = coordinate
            .checked_sub(start)
            .ok_or(DiscreteIntervalError::InvalidCoordinate)?;
        let lower = distance / step;
        let remainder = distance % step;
        let index = lower
            .checked_add(u128::from(remainder > step - remainder))
            .ok_or(DiscreteIntervalError::CoordinateOverflow)?;
        return usize::try_from(index).map_err(|_| DiscreteIntervalError::CoordinateOverflow);
    }

    let start = start
        .to_f64()
        .ok_or(DiscreteIntervalError::InvalidCoordinate)?;
    let coordinate = coordinate
        .to_f64()
        .ok_or(DiscreteIntervalError::InvalidCoordinate)?;
    let step = step.to_f64().ok_or(DiscreteIntervalError::InvalidStep)?;
    let position = (coordinate - start) / step;
    if !position.is_finite() || position < 0.0 {
        return Err(DiscreteIntervalError::InvalidCoordinate);
    }
    let lower = position.floor();
    let index = lower + f64::from(position - lower > 0.5);
    if index >= usize::MAX as f64 {
        return Err(DiscreteIntervalError::CoordinateOverflow);
    }
    Ok(index as usize)
}

fn checked_numeric_add<T>(left: T, right: T) -> Option<T>
where
    T: Copy + FromPrimitive + Num + PartialEq + PartialOrd + ToPrimitive,
{
    if let (Some(left), Some(right)) = (exact_signed_integer(left), exact_signed_integer(right)) {
        let sum = left.checked_add(right)?;
        let converted = T::from_i128(sum)?;
        return (exact_signed_integer(converted) == Some(sum)).then_some(converted);
    }
    if let (Some(left), Some(right)) = (exact_unsigned_integer(left), exact_unsigned_integer(right))
    {
        let sum = left.checked_add(right)?;
        let converted = T::from_u128(sum)?;
        return (exact_unsigned_integer(converted) == Some(sum)).then_some(converted);
    }
    let sum = left + right;
    is_finite_numeric(sum).then_some(sum)
}

fn compare_datetime_coordinates(
    left: &DateTimeCoordinate,
    right: &DateTimeCoordinate,
) -> Result<Ordering, DiscreteIntervalError> {
    if left.is_aware() != right.is_aware() {
        return Err(DiscreteIntervalError::MixedDateTimeAwareness);
    }
    Ok(coordinate_key(left).cmp(&coordinate_key(right)))
}

fn datetime_elapsed_nanoseconds(
    start: &DateTimeCoordinate,
    stop: &DateTimeCoordinate,
) -> Result<i128, DiscreteIntervalError> {
    let start = coordinate_key(start);
    let stop = coordinate_key(stop);
    let seconds = i128::from(stop.0) - i128::from(start.0);
    let nanoseconds = i128::from(stop.1) - i128::from(start.1);
    Ok(seconds * 1_000_000_000 + nanoseconds)
}

fn datetime_step_nanoseconds(step: TimeDelta) -> Result<i128, DiscreteIntervalError> {
    step.num_microseconds()
        .map(|microseconds| i128::from(microseconds) * 1_000)
        .ok_or(DiscreteIntervalError::CoordinateOverflow)
}

fn is_finite_numeric<T: ToPrimitive>(value: T) -> bool {
    value.to_f64().is_none_or(f64::is_finite)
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
            || step.subsec_nanos() % 1_000 != 0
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

    /// Return the point index when `coordinate` is represented by this run.
    pub fn index_of(
        &self,
        coordinate: &DateTimeCoordinate,
    ) -> Result<Option<usize>, DiscreteIntervalError> {
        let elapsed = datetime_elapsed_microseconds(&self.start, coordinate)?;
        if elapsed < 0 {
            return Ok(None);
        }
        let step = self
            .step
            .num_microseconds()
            .ok_or(DiscreteIntervalError::CoordinateOverflow)?;
        if step <= 0 || elapsed % step != 0 {
            return Ok(None);
        }
        let index = usize::try_from(elapsed / step)
            .map_err(|_| DiscreteIntervalError::CoordinateOverflow)?;
        Ok((index < self.count).then_some(index))
    }

    /// Clamp to the nearest represented coordinate, preferring the lower on ties.
    pub fn clamp(
        &self,
        coordinate: &DateTimeCoordinate,
    ) -> Result<DateTimeCoordinate, DiscreteIntervalError> {
        if compare_datetime_coordinates(coordinate, &self.start)? != Ordering::Greater {
            return Ok(self.start.clone());
        }
        let stop = self.coordinate_at(self.count - 1)?;
        if compare_datetime_coordinates(coordinate, &stop)? != Ordering::Less {
            return Ok(stop);
        }

        let elapsed = datetime_elapsed_nanoseconds(&self.start, coordinate)?;
        let step = datetime_step_nanoseconds(self.step)?;
        let lower_index = elapsed / step;
        let remainder = elapsed % step;
        let index = lower_index + i128::from(remainder > step - remainder);
        let index =
            usize::try_from(index).map_err(|_| DiscreteIntervalError::CoordinateOverflow)?;
        self.coordinate_at(index.min(self.count - 1))
    }

    /// Split represented coordinates so each point at or before a boundary
    /// remains in the left-hand piece.
    pub fn split_at(
        &self,
        points: impl IntoIterator<Item = DateTimeCoordinate>,
    ) -> Result<Vec<Self>, DiscreteIntervalError>
    where
        U: Clone,
    {
        let stop = self.coordinate_at(self.count - 1)?;
        let mut boundaries = Vec::new();
        for point in points {
            if compare_datetime_coordinates(&self.start, &point)? == Ordering::Greater
                || compare_datetime_coordinates(&point, &stop)? != Ordering::Less
            {
                continue;
            }
            let elapsed = datetime_elapsed_nanoseconds(&self.start, &point)?;
            let step = datetime_step_nanoseconds(self.step)?;
            let left_count = usize::try_from(elapsed / step + 1)
                .map_err(|_| DiscreteIntervalError::CoordinateOverflow)?;
            if left_count < self.count {
                boundaries.push(left_count);
            }
        }
        boundaries.sort_unstable();
        boundaries.dedup();

        let mut positions = Vec::with_capacity(boundaries.len() + 2);
        positions.push(0);
        positions.extend(boundaries);
        positions.push(self.count);
        positions
            .windows(2)
            .map(|bounds| {
                Self::new(
                    self.coordinate_at(bounds[0])?,
                    bounds[1] - bounds[0],
                    self.step,
                    self.value.clone(),
                )
            })
            .collect()
    }

    /// Return whether this run's next point after its stop is `other.start`.
    pub fn left_borders(&self, other: &Self) -> Result<bool, DiscreteIntervalError> {
        if self.step != other.step {
            return Ok(false);
        }
        let stop = self.coordinate_at(self.count - 1)?;
        let next = stop
            .checked_add(self.step)
            .ok_or(DiscreteIntervalError::CoordinateOverflow)?;
        Ok(compare_datetime_coordinates(&next, &other.start)? == Ordering::Equal)
    }

    /// Return whether this run starts immediately after `other` with the same step.
    pub fn right_borders(&self, other: &Self) -> Result<bool, DiscreteIntervalError> {
        if self.step != other.step {
            return Ok(false);
        }
        let stop = other.coordinate_at(other.count - 1)?;
        let next = stop
            .checked_add(other.step)
            .ok_or(DiscreteIntervalError::CoordinateOverflow)?;
        Ok(compare_datetime_coordinates(&self.start, &next)? == Ordering::Equal)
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
/// A compact additive overlay of numeric discrete runs.
///
/// The collection retains its contributing runs instead of expanding
/// arbitrary step combinations into potentially enormous canonical run sets.
pub struct NumericDiscreteCollection<T, U = f64> {
    intervals: Vec<NumericDiscreteInterval<T, U>>,
    kind: DiscreteCombinationKind,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum DiscreteCombinationKind {
    Meter,
    Counter,
    Set,
}

impl<T, U> NumericDiscreteCollection<T, U> {
    /// Create an empty collection.
    pub fn new() -> Self {
        Self {
            intervals: Vec::new(),
            kind: DiscreteCombinationKind::Meter,
        }
    }

    /// Create a collection from compact runs.
    pub fn from_vec(intervals: Vec<NumericDiscreteInterval<T, U>>) -> Self {
        Self {
            intervals,
            kind: DiscreteCombinationKind::Meter,
        }
    }

    /// Borrow the runs in this collection.
    pub fn as_slice(&self) -> &[NumericDiscreteInterval<T, U>] {
        &self.intervals
    }

    /// Consume the collection and return its runs.
    pub fn into_vec(self) -> Vec<NumericDiscreteInterval<T, U>> {
        self.intervals
    }

    /// Consume the collection and return its runs.
    pub fn to_vec_owned(self) -> Vec<NumericDiscreteInterval<T, U>> {
        self.into_vec()
    }

    /// Clone and return the stored runs.
    pub fn to_vec(&self) -> Vec<NumericDiscreteInterval<T, U>>
    where
        T: Clone,
        U: Clone,
    {
        self.intervals.clone()
    }

    /// Return the number of runs.
    pub fn len(&self) -> usize {
        self.intervals.len()
    }

    /// Return whether the collection has no runs.
    pub fn is_empty(&self) -> bool {
        self.intervals.is_empty()
    }

    pub(crate) fn with_kind(
        intervals: Vec<NumericDiscreteInterval<T, U>>,
        kind: DiscreteCombinationKind,
    ) -> Self {
        Self { intervals, kind }
    }
}

impl<T, U> NumericDiscreteCollection<T, U>
where
    T: Num + Copy + PartialOrd + FromPrimitive + ToPrimitive,
    U: Num + Copy + PartialOrd + FromPrimitive + ToPrimitive,
{
    /// Return the combined value at `coordinate`, or zero when no run contains it.
    pub fn get_value(&self, coordinate: T) -> Result<U, DiscreteIntervalError> {
        let mut values: Vec<U> = self
            .intervals
            .iter()
            .filter(|interval| interval.index_of(coordinate).is_some())
            .map(|interval| *interval.value())
            .collect();
        let has_support = !values.is_empty();
        values.sort_by(|left, right| left.partial_cmp(right).unwrap_or(std::cmp::Ordering::Equal));
        let sum = values
            .into_iter()
            .fold(U::zero(), |total, value| total + value);
        apply_combination_kind(sum, has_support, self.kind)
    }

    /// Return the combined values for `coordinates` in the same order.
    ///
    /// Each coordinate uses the same lookup behavior as
    /// [`get_value`](Self::get_value).
    pub fn get_values(&self, coordinates: &[T]) -> Result<Vec<U>, DiscreteIntervalError> {
        coordinates
            .iter()
            .map(|&coordinate| self.get_value(coordinate))
            .collect()
    }

    /// Return whether the combined value is non-zero at `coordinate`.
    pub fn contains_num(&self, coordinate: T) -> Result<bool, DiscreteIntervalError> {
        Ok(self.get_value(coordinate)? != U::zero())
    }
}

impl<T, U> NumericDiscreteCollection<T, U>
where
    T: Num + Copy + PartialOrd + FromPrimitive + ToPrimitive + fmt::Display,
    U: Num + Copy + PartialOrd + FromPrimitive + ToPrimitive,
{
    fn value_statistics(
        &self,
        within: Option<NumericDiscreteInterval<T, ()>>,
    ) -> Result<ValueStatistics, MeterAnalyticsError> {
        let coordinates = match within.as_ref() {
            Some(domain) => numeric_discrete_coordinates(std::slice::from_ref(domain))?,
            None => numeric_discrete_coordinates(&self.intervals)?,
        };
        let mut measures = Vec::with_capacity(coordinates.len());
        for coordinate in coordinates {
            let value = self
                .get_value(coordinate)?
                .to_f64()
                .ok_or(MeterAnalyticsError::InvalidValue)?;
            add_measure(&mut measures, value, 1.0)?;
        }
        ValueStatistics::from_measures(measures)
    }

    /// Return the point-count-weighted mean over represented coordinates or `within`.
    ///
    /// Uncovered coordinates in an explicit discrete domain contribute zero.
    pub fn average_value(
        &self,
        within: Option<NumericDiscreteInterval<T, ()>>,
    ) -> Result<f64, MeterAnalyticsError> {
        self.value_statistics(within)?.average()
    }

    /// Return the smallest value over represented coordinates or `within`.
    pub fn minimum_value(
        &self,
        within: Option<NumericDiscreteInterval<T, ()>>,
    ) -> Result<f64, MeterAnalyticsError> {
        Ok(self.value_statistics(within)?.minimum())
    }

    /// Return the largest value over represented coordinates or `within`.
    pub fn maximum_value(
        &self,
        within: Option<NumericDiscreteInterval<T, ()>>,
    ) -> Result<f64, MeterAnalyticsError> {
        Ok(self.value_statistics(within)?.maximum())
    }

    /// Return the point-count-weighted median over represented coordinates or `within`.
    pub fn median_value(
        &self,
        within: Option<NumericDiscreteInterval<T, ()>>,
    ) -> Result<f64, MeterAnalyticsError> {
        Ok(self.value_statistics(within)?.median())
    }

    /// Return all values tied for greatest point count, in ascending order.
    pub fn mode_value(
        &self,
        within: Option<NumericDiscreteInterval<T, ()>>,
    ) -> Result<Vec<f64>, MeterAnalyticsError> {
        Ok(self.value_statistics(within)?.mode())
    }

    /// Return represented coordinates whose combined value is at least `minimum`.
    pub fn regions_at_least(
        &self,
        minimum: f64,
    ) -> Result<NumericDiscreteSet<T>, MeterAnalyticsError> {
        validate_threshold(minimum)?;
        let mut selected = Vec::new();
        for coordinate in numeric_discrete_coordinates(&self.intervals)? {
            let value = self
                .get_value(coordinate)?
                .to_f64()
                .ok_or(MeterAnalyticsError::InvalidValue)?;
            if !value.is_finite() {
                return Err(MeterAnalyticsError::InvalidValue);
            }
            if value >= minimum {
                selected.push(coordinate);
            }
        }
        NumericDiscreteSet::from_points(selected).map_err(Into::into)
    }

    /// Return represented coordinates below `maximum`, including uncovered
    /// points from `within` when zero is below the threshold.
    pub fn regions_below(
        &self,
        maximum: f64,
        within: Option<NumericDiscreteInterval<T, ()>>,
    ) -> Result<NumericDiscreteSet<T>, MeterAnalyticsError> {
        validate_threshold(maximum)?;
        let coordinates = match within.as_ref() {
            Some(domain) => numeric_discrete_coordinates(std::slice::from_ref(domain))?,
            None => numeric_discrete_coordinates(&self.intervals)?,
        };
        let mut selected = Vec::new();
        for coordinate in coordinates {
            let value = self
                .get_value(coordinate)?
                .to_f64()
                .ok_or(MeterAnalyticsError::InvalidValue)?;
            if !value.is_finite() {
                return Err(MeterAnalyticsError::InvalidValue);
            }
            if value < maximum {
                selected.push(coordinate);
            }
        }
        NumericDiscreteSet::from_points(selected).map_err(Into::into)
    }
}

fn numeric_discrete_coordinates<T, U>(
    intervals: &[NumericDiscreteInterval<T, U>],
) -> Result<Vec<T>, DiscreteIntervalError>
where
    T: Num + Copy + PartialOrd + FromPrimitive + ToPrimitive,
{
    let mut coordinates = Vec::new();
    for interval in intervals {
        for index in 0..interval.point_count() {
            coordinates.push(interval.coordinate_at(index)?);
        }
    }
    coordinates.sort_by(|left, right| {
        left.partial_cmp(right)
            .expect("numeric discrete coordinates must be comparable")
    });
    coordinates.dedup_by(|left, right| *left == *right);
    Ok(coordinates)
}

impl<T, U> Default for NumericDiscreteCollection<T, U> {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Debug, PartialEq)]
/// A compact additive overlay of datetime discrete runs.
///
/// The collection retains its contributing runs instead of expanding
/// arbitrary step combinations into potentially enormous canonical run sets.
pub struct DateTimeDiscreteCollection<U = f64> {
    intervals: Vec<DateTimeDiscreteInterval<U>>,
    kind: DiscreteCombinationKind,
}

impl<U> DateTimeDiscreteCollection<U> {
    /// Create an empty collection.
    pub fn new() -> Self {
        Self {
            intervals: Vec::new(),
            kind: DiscreteCombinationKind::Meter,
        }
    }

    /// Create a collection from compact runs.
    pub fn from_vec(intervals: Vec<DateTimeDiscreteInterval<U>>) -> Self {
        Self {
            intervals,
            kind: DiscreteCombinationKind::Meter,
        }
    }

    /// Borrow the runs in this collection.
    pub fn as_slice(&self) -> &[DateTimeDiscreteInterval<U>] {
        &self.intervals
    }

    /// Consume the collection and return its runs.
    pub fn into_vec(self) -> Vec<DateTimeDiscreteInterval<U>> {
        self.intervals
    }

    /// Consume the collection and return its runs.
    pub fn to_vec_owned(self) -> Vec<DateTimeDiscreteInterval<U>> {
        self.into_vec()
    }

    /// Clone and return the stored runs.
    pub fn to_vec(&self) -> Vec<DateTimeDiscreteInterval<U>>
    where
        U: Clone,
    {
        self.intervals.clone()
    }

    /// Return the number of runs.
    pub fn len(&self) -> usize {
        self.intervals.len()
    }

    /// Return whether the collection has no runs.
    pub fn is_empty(&self) -> bool {
        self.intervals.is_empty()
    }

    pub(crate) fn with_kind(
        intervals: Vec<DateTimeDiscreteInterval<U>>,
        kind: DiscreteCombinationKind,
    ) -> Self {
        Self { intervals, kind }
    }
}

impl<U> DateTimeDiscreteCollection<U>
where
    U: Num + Copy + PartialOrd + FromPrimitive + ToPrimitive,
{
    /// Return the combined value at `coordinate`, or zero when no run contains it.
    pub fn get_value(&self, coordinate: &DateTimeCoordinate) -> Result<U, DiscreteIntervalError> {
        let mut values = Vec::new();
        for interval in &self.intervals {
            if interval.index_of(coordinate)?.is_some() {
                values.push(*interval.value());
            }
        }
        let has_support = !values.is_empty();
        values.sort_by(|left, right| left.partial_cmp(right).unwrap_or(std::cmp::Ordering::Equal));
        let sum = values
            .into_iter()
            .fold(U::zero(), |total, value| total + value);
        apply_combination_kind(sum, has_support, self.kind)
    }

    /// Return the combined values for `coordinates` in the same order.
    ///
    /// Each coordinate uses the same lookup behavior as
    /// [`get_value`](Self::get_value).
    pub fn get_values(
        &self,
        coordinates: &[DateTimeCoordinate],
    ) -> Result<Vec<U>, DiscreteIntervalError> {
        coordinates
            .iter()
            .map(|coordinate| self.get_value(coordinate))
            .collect()
    }

    /// Return whether the combined value is non-zero at `coordinate`.
    pub fn contains(&self, coordinate: &DateTimeCoordinate) -> Result<bool, DiscreteIntervalError> {
        Ok(self.get_value(coordinate)? != U::zero())
    }
}

impl<U> DateTimeDiscreteCollection<U>
where
    U: Num + Copy + PartialOrd + FromPrimitive + ToPrimitive,
{
    fn value_statistics(
        &self,
        within: Option<DateTimeDiscreteInterval<()>>,
    ) -> Result<ValueStatistics, MeterAnalyticsError> {
        let coordinates = match within.as_ref() {
            Some(domain) => datetime_discrete_coordinates(std::slice::from_ref(domain))?,
            None => datetime_discrete_coordinates(&self.intervals)?,
        };
        let mut measures = Vec::with_capacity(coordinates.len());
        for coordinate in coordinates {
            let value = self
                .get_value(&coordinate)?
                .to_f64()
                .ok_or(MeterAnalyticsError::InvalidValue)?;
            add_measure(&mut measures, value, 1.0)?;
        }
        ValueStatistics::from_measures(measures)
    }

    /// Return the point-count-weighted mean over represented coordinates or `within`.
    ///
    /// Uncovered coordinates in an explicit discrete domain contribute zero.
    pub fn average_value(
        &self,
        within: Option<DateTimeDiscreteInterval<()>>,
    ) -> Result<f64, MeterAnalyticsError> {
        self.value_statistics(within)?.average()
    }

    /// Return the smallest value over represented coordinates or `within`.
    pub fn minimum_value(
        &self,
        within: Option<DateTimeDiscreteInterval<()>>,
    ) -> Result<f64, MeterAnalyticsError> {
        Ok(self.value_statistics(within)?.minimum())
    }

    /// Return the largest value over represented coordinates or `within`.
    pub fn maximum_value(
        &self,
        within: Option<DateTimeDiscreteInterval<()>>,
    ) -> Result<f64, MeterAnalyticsError> {
        Ok(self.value_statistics(within)?.maximum())
    }

    /// Return the point-count-weighted median over represented coordinates or `within`.
    pub fn median_value(
        &self,
        within: Option<DateTimeDiscreteInterval<()>>,
    ) -> Result<f64, MeterAnalyticsError> {
        Ok(self.value_statistics(within)?.median())
    }

    /// Return all values tied for greatest point count, in ascending order.
    pub fn mode_value(
        &self,
        within: Option<DateTimeDiscreteInterval<()>>,
    ) -> Result<Vec<f64>, MeterAnalyticsError> {
        Ok(self.value_statistics(within)?.mode())
    }

    /// Return represented coordinates whose combined value is at least `minimum`.
    pub fn regions_at_least(
        &self,
        minimum: f64,
    ) -> Result<DateTimeDiscreteSet, MeterAnalyticsError> {
        validate_threshold(minimum)?;
        let mut selected = Vec::new();
        for coordinate in datetime_discrete_coordinates(&self.intervals)? {
            let value = self
                .get_value(&coordinate)?
                .to_f64()
                .ok_or(MeterAnalyticsError::InvalidValue)?;
            if !value.is_finite() {
                return Err(MeterAnalyticsError::InvalidValue);
            }
            if value >= minimum {
                selected.push(coordinate);
            }
        }
        DateTimeDiscreteSet::from_points(selected).map_err(Into::into)
    }

    /// Return represented coordinates below `maximum`, including uncovered
    /// points from `within` when zero is below the threshold.
    pub fn regions_below(
        &self,
        maximum: f64,
        within: Option<DateTimeDiscreteInterval<()>>,
    ) -> Result<DateTimeDiscreteSet, MeterAnalyticsError> {
        validate_threshold(maximum)?;
        let coordinates = match within.as_ref() {
            Some(domain) => datetime_discrete_coordinates(std::slice::from_ref(domain))?,
            None => datetime_discrete_coordinates(&self.intervals)?,
        };
        let mut selected = Vec::new();
        for coordinate in coordinates {
            let value = self
                .get_value(&coordinate)?
                .to_f64()
                .ok_or(MeterAnalyticsError::InvalidValue)?;
            if !value.is_finite() {
                return Err(MeterAnalyticsError::InvalidValue);
            }
            if value < maximum {
                selected.push(coordinate);
            }
        }
        DateTimeDiscreteSet::from_points(selected).map_err(Into::into)
    }
}

fn datetime_discrete_coordinates<U>(
    intervals: &[DateTimeDiscreteInterval<U>],
) -> Result<Vec<DateTimeCoordinate>, DiscreteIntervalError> {
    let awareness = intervals
        .first()
        .map(|interval| interval.start().is_aware());
    if intervals
        .iter()
        .any(|interval| Some(interval.start().is_aware()) != awareness)
    {
        return Err(DiscreteIntervalError::MixedDateTimeAwareness);
    }
    let mut coordinates = Vec::new();
    for interval in intervals {
        for index in 0..interval.point_count() {
            coordinates.push(interval.coordinate_at(index)?);
        }
    }
    coordinates.sort_by_key(coordinate_key);
    coordinates.dedup_by(|left, right| coordinate_key(left) == coordinate_key(right));
    Ok(coordinates)
}

fn apply_combination_kind<U>(
    value: U,
    has_support: bool,
    kind: DiscreteCombinationKind,
) -> Result<U, DiscreteIntervalError>
where
    U: Num + Copy + PartialOrd + FromPrimitive + ToPrimitive,
{
    match kind {
        DiscreteCombinationKind::Meter => Ok(value),
        DiscreteCombinationKind::Counter if value >= U::one() => {
            let count = value
                .to_usize()
                .ok_or(DiscreteIntervalError::InvalidValue)?;
            U::from_usize(count).ok_or(DiscreteIntervalError::InvalidValue)
        }
        DiscreteCombinationKind::Counter => Ok(U::zero()),
        DiscreteCombinationKind::Set if has_support => Ok(U::one()),
        DiscreteCombinationKind::Set => Ok(U::zero()),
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
    fn finite_numeric_preserves_unconvertible_values() {
        struct Unconvertible;

        impl ToPrimitive for Unconvertible {
            fn to_i64(&self) -> Option<i64> {
                None
            }

            fn to_u64(&self) -> Option<u64> {
                None
            }
        }

        assert!(is_finite_numeric(Unconvertible));
        assert!(is_finite_numeric(1.0));
        assert!(!is_finite_numeric(f64::INFINITY));
        assert!(!is_finite_numeric(f64::NAN));
    }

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
    fn numeric_coordinate_at_preserves_integer_precision_and_checks_bounds() {
        let start = 9_007_199_254_740_993_i64;
        let interval = NumericDiscreteInterval::new(start, 3, 2, ()).unwrap();
        assert_eq!(interval.coordinate_at(0).unwrap(), start);
        assert_eq!(interval.coordinate_at(2).unwrap(), start + 4);
        assert_eq!(
            interval.coordinate_at(3),
            Err(DiscreteIntervalError::IndexOutOfBounds)
        );

        let overflowing = NumericDiscreteInterval::new(i64::MAX, 2, 1, ()).unwrap();
        assert_eq!(
            overflowing.coordinate_at(1),
            Err(DiscreteIntervalError::CoordinateOverflow)
        );
        assert_eq!(
            NumericDiscreteInterval::new(2_u64, 3, 5, ())
                .unwrap()
                .coordinate_at(2),
            Ok(12)
        );
    }

    #[test]
    fn numeric_coordinate_at_uses_numeric_arithmetic_for_floats() {
        let interval = NumericDiscreteInterval::new(0.1_f64, 3, 0.1, ()).unwrap();
        assert_eq!(interval.coordinate_at(2).unwrap(), 0.30000000000000004);
    }

    #[test]
    fn numeric_discrete_interval_utilities_clamp_split_and_compare_steps() {
        let floating = NumericDiscreteInterval::new(1.0, 3, 1.0, 4).unwrap();
        assert_eq!(floating.clamp(0.0), Ok(1.0));
        assert_eq!(floating.clamp(1.5), Ok(1.0));
        assert_eq!(floating.clamp(1.51), Ok(2.0));
        assert_eq!(floating.clamp(5.0), Ok(3.0));
        assert_eq!(
            floating.clamp(f64::NAN),
            Err(DiscreteIntervalError::InvalidCoordinate)
        );

        let run = NumericDiscreteInterval::new(0, 6, 2, 3).unwrap();
        let pieces = run.split_at([4, 7, 4]).unwrap();
        assert_eq!(
            pieces
                .iter()
                .map(NumericDiscreteInterval::point_count)
                .collect::<Vec<_>>(),
            vec![3, 1, 2]
        );
        assert_eq!(
            pieces
                .iter()
                .flat_map(|piece| (0..piece.point_count())
                    .map(|index| piece.coordinate_at(index).unwrap()))
                .collect::<Vec<_>>(),
            vec![0, 2, 4, 6, 8, 10]
        );
        assert!(pieces.iter().all(|piece| *piece.value() == 3));
        let fractional = NumericDiscreteInterval::new(0.0, 5, 0.5, ()).unwrap();
        assert_eq!(
            fractional
                .split_at([0.75])
                .unwrap()
                .iter()
                .map(NumericDiscreteInterval::point_count)
                .collect::<Vec<_>>(),
            vec![2, 3]
        );
        assert_eq!(
            floating.split_at([f64::INFINITY]),
            Err(DiscreteIntervalError::InvalidCoordinate)
        );

        let left = NumericDiscreteInterval::new(0, 3, 2, 1).unwrap();
        let right = NumericDiscreteInterval::new(6, 2, 2, 1).unwrap();
        let wrong_step = NumericDiscreteInterval::new(6, 2, 1, 1).unwrap();
        assert!(left.left_borders(&right));
        assert!(right.right_borders(&left));
        assert!(!left.left_borders(&wrong_step));
    }

    #[test]
    fn numeric_discrete_clamp_and_split_preserve_large_integer_precision() {
        let start = 9_007_199_254_740_993_i64;
        let run = NumericDiscreteInterval::new(start, 3, 2, ()).unwrap();
        assert_eq!(run.clamp(start + 1), Ok(start));
        assert_eq!(run.clamp(start + 2), Ok(start + 2));
        let pieces = run.split_at([start + 2]).unwrap();
        assert_eq!(
            pieces
                .iter()
                .map(NumericDiscreteInterval::point_count)
                .collect::<Vec<_>>(),
            vec![2, 1]
        );
        assert_eq!(pieces[0].coordinate_at(1), Ok(start + 2));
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
    fn numeric_stop_constructor_applies_tolerance_to_integer_coordinates() {
        let aligned_by_tolerance =
            NumericDiscreteInterval::from_stop(0_i64, 1_999_999, 1_000_000, 1).unwrap();
        let exact_only =
            NumericDiscreteInterval::from_stop_with_tolerance(0_i64, 1_999_999, 1_000_000, 1, 0.0)
                .unwrap();
        assert_eq!(aligned_by_tolerance.point_count(), 3);
        assert_eq!(exact_only.point_count(), 2);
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
    fn datetime_discrete_interval_utilities_clamp_split_and_compare_steps() {
        let start = NaiveDate::from_ymd_opt(2024, 1, 1)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap();
        let coordinate = |offset| DateTimeCoordinate::Naive(start + offset);
        let run =
            DateTimeDiscreteInterval::new(coordinate(TimeDelta::zero()), 5, TimeDelta::hours(1), 3)
                .unwrap();
        assert_eq!(
            run.clamp(&coordinate(-TimeDelta::hours(1))),
            Ok(coordinate(TimeDelta::zero()))
        );
        assert_eq!(
            run.clamp(&coordinate(TimeDelta::minutes(30))),
            Ok(coordinate(TimeDelta::zero()))
        );
        assert_eq!(
            run.clamp(&coordinate(TimeDelta::minutes(31))),
            Ok(coordinate(TimeDelta::hours(1)))
        );
        assert_eq!(
            run.clamp(&coordinate(TimeDelta::hours(5))),
            Ok(coordinate(TimeDelta::hours(4)))
        );

        let pieces = run
            .split_at([
                coordinate(TimeDelta::minutes(90)),
                coordinate(TimeDelta::hours(2)),
                coordinate(TimeDelta::minutes(90)),
                coordinate(TimeDelta::hours(5)),
            ])
            .unwrap();
        assert_eq!(
            pieces
                .iter()
                .map(DateTimeDiscreteInterval::point_count)
                .collect::<Vec<_>>(),
            vec![2, 1, 2]
        );
        assert!(pieces.iter().all(|piece| *piece.value() == 3));

        let left =
            DateTimeDiscreteInterval::new(coordinate(TimeDelta::zero()), 2, TimeDelta::hours(1), 1)
                .unwrap();
        let right = DateTimeDiscreteInterval::new(
            coordinate(TimeDelta::hours(2)),
            2,
            TimeDelta::hours(1),
            1,
        )
        .unwrap();
        let wrong_step = DateTimeDiscreteInterval::new(
            coordinate(TimeDelta::hours(2)),
            2,
            TimeDelta::minutes(30),
            1,
        )
        .unwrap();
        assert!(left.left_borders(&right).unwrap());
        assert!(right.right_borders(&left).unwrap());
        assert!(!left.left_borders(&wrong_step).unwrap());

        let aware = DateTimeDiscreteInterval::new(
            DateTimeCoordinate::FixedOffset(Utc.from_utc_datetime(&start).fixed_offset()),
            2,
            TimeDelta::hours(1),
            1,
        )
        .unwrap();
        assert_eq!(
            run.clamp(aware.start()),
            Err(DiscreteIntervalError::MixedDateTimeAwareness)
        );
        assert_eq!(
            run.split_at([aware.start().clone()]),
            Err(DiscreteIntervalError::MixedDateTimeAwareness)
        );
        assert_eq!(
            left.left_borders(&aware),
            Err(DiscreteIntervalError::MixedDateTimeAwareness)
        );
    }

    #[test]
    fn datetime_discrete_split_and_borders_use_elapsed_time_across_dst_fold() {
        let start = New_York
            .with_ymd_and_hms(2024, 11, 3, 0, 30, 0)
            .single()
            .unwrap();
        let interval = DateTimeDiscreteInterval::new(
            DateTimeCoordinate::Iana(start),
            4,
            TimeDelta::hours(1),
            1,
        )
        .unwrap();
        let first_fold = interval.coordinate_at(1).unwrap();
        let second_fold = interval.coordinate_at(2).unwrap();
        let pieces = interval
            .split_at([second_fold.clone(), first_fold.clone()])
            .unwrap();
        assert_eq!(
            pieces
                .iter()
                .map(DateTimeDiscreteInterval::point_count)
                .collect::<Vec<_>>(),
            vec![2, 1, 1]
        );

        let left =
            DateTimeDiscreteInterval::new(interval.start().clone(), 2, TimeDelta::hours(1), 1)
                .unwrap();
        let right = DateTimeDiscreteInterval::new(second_fold, 2, TimeDelta::hours(1), 1).unwrap();
        assert!(left.left_borders(&right).unwrap());
        assert!(right.right_borders(&left).unwrap());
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
    fn datetime_constructor_rejects_sub_microsecond_precision_for_long_steps() {
        let start = NaiveDate::from_ymd_opt(2024, 1, 1)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap();
        let step = TimeDelta::days(110_000) + TimeDelta::nanoseconds(1_500);

        assert!(step.num_nanoseconds().is_none());
        assert!(matches!(
            DateTimeDiscreteInterval::new(DateTimeCoordinate::Naive(start), 1, step, ()),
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
        let numeric = NumericDiscreteCollection::from_vec(vec![numeric_interval.clone()]);
        assert_eq!(numeric.len(), 1);
        assert_eq!(numeric.as_slice().len(), 1);
        assert_eq!(numeric.to_vec(), vec![numeric_interval.clone()]);
        assert_eq!(numeric.clone().into_vec(), vec![numeric_interval.clone()]);
        assert_eq!(numeric.to_vec_owned(), vec![numeric_interval]);
    }

    #[test]
    fn numeric_meter_analytics_count_unique_coordinates_and_domain_gaps() {
        let collection = NumericDiscreteCollection::from_vec(vec![
            NumericDiscreteInterval::new(0_i64, 2, 1, 2.0).unwrap(),
            NumericDiscreteInterval::new(3, 1, 1, 4.0).unwrap(),
        ]);
        let domain = NumericDiscreteInterval::new(0, 4, 1, ()).unwrap();

        assert_eq!(collection.average_value(None), Ok(8.0 / 3.0));
        assert_eq!(collection.minimum_value(None), Ok(2.0));
        assert_eq!(collection.maximum_value(None), Ok(4.0));
        assert_eq!(collection.median_value(None), Ok(2.0));
        assert_eq!(collection.mode_value(None), Ok(vec![2.0]));
        assert_eq!(collection.average_value(Some(domain.clone())), Ok(2.0));
        assert_eq!(collection.minimum_value(Some(domain.clone())), Ok(0.0));
        assert_eq!(collection.maximum_value(Some(domain.clone())), Ok(4.0));
        assert_eq!(collection.median_value(Some(domain.clone())), Ok(2.0));
        assert_eq!(collection.mode_value(Some(domain.clone())), Ok(vec![2.0]));
        assert!(collection
            .regions_at_least(3.0)
            .unwrap()
            .contains(3)
            .unwrap());
        let below = collection.regions_below(1.0, Some(domain)).unwrap();
        assert!(below.contains(2).unwrap());
        assert!(!below.contains(1).unwrap());
    }

    #[test]
    fn numeric_meter_analytics_count_overlapping_coordinates_once() {
        let collection = NumericDiscreteCollection::from_vec(vec![
            NumericDiscreteInterval::new(0_i64, 2, 1, 2.0).unwrap(),
            NumericDiscreteInterval::new(1, 1, 1, 3.0).unwrap(),
        ]);
        assert_eq!(collection.average_value(None), Ok(7.0 / 2.0));
        assert_eq!(collection.minimum_value(None), Ok(2.0));
        assert_eq!(collection.maximum_value(None), Ok(5.0));
        assert_eq!(collection.mode_value(None), Ok(vec![2.0, 5.0]));
    }

    #[test]
    fn datetime_meter_analytics_count_unique_instants_and_domain_gaps() {
        let midnight = NaiveDate::from_ymd_opt(2024, 1, 1)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap();
        let at = |hour| DateTimeCoordinate::Naive(midnight + TimeDelta::hours(hour));
        let collection = DateTimeDiscreteCollection::from_vec(vec![
            DateTimeDiscreteInterval::new(at(0), 2, TimeDelta::hours(1), 2.0).unwrap(),
            DateTimeDiscreteInterval::new(at(3), 1, TimeDelta::hours(1), 4.0).unwrap(),
        ]);
        let domain = DateTimeDiscreteInterval::new(at(0), 4, TimeDelta::hours(1), ()).unwrap();

        assert_eq!(collection.average_value(None), Ok(8.0 / 3.0));
        assert_eq!(collection.minimum_value(None), Ok(2.0));
        assert_eq!(collection.maximum_value(None), Ok(4.0));
        assert_eq!(collection.median_value(None), Ok(2.0));
        assert_eq!(collection.mode_value(None), Ok(vec![2.0]));
        assert_eq!(collection.average_value(Some(domain.clone())), Ok(2.0));
        assert_eq!(collection.minimum_value(Some(domain.clone())), Ok(0.0));
        assert_eq!(collection.maximum_value(Some(domain.clone())), Ok(4.0));
        assert_eq!(collection.median_value(Some(domain.clone())), Ok(2.0));
        assert_eq!(collection.mode_value(Some(domain.clone())), Ok(vec![2.0]));
        assert!(collection
            .regions_at_least(3.0)
            .unwrap()
            .contains(&at(3))
            .unwrap());
        let below = collection.regions_below(1.0, Some(domain)).unwrap();
        assert!(below.contains(&at(2)).unwrap());
        assert!(!below.contains(&at(1)).unwrap());
    }
}
