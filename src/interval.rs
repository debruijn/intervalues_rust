use crate::BaseInterval;
use intfloat::IntFloat;
use num_traits::{Num, ToPrimitive};
use rust_decimal::Decimal;
use std::cmp::{Ordering, PartialOrd};
use std::fmt;
use std::fmt::{Debug, Display, Formatter};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// An error returned by numeric interval utilities.
pub enum IntervalError {
    /// A split coordinate is not finite.
    InvalidCoordinate,
    /// Coordinates could not be ordered.
    IncomparableCoordinates,
}

impl Display for IntervalError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let message = match self {
            Self::InvalidCoordinate => "coordinates must be finite numeric values",
            Self::IncomparableCoordinates => "interval coordinates must be comparable",
        };
        f.write_str(message)
    }
}

impl std::error::Error for IntervalError {}

pub(crate) fn split_closed_bounds<T>(
    lower: &T,
    upper: &T,
    points: impl IntoIterator<Item = T>,
) -> Result<Vec<(T, T)>, IntervalError>
where
    T: Num + PartialOrd + Clone + ToPrimitive,
{
    if lower.partial_cmp(upper).is_none() {
        return Err(IntervalError::IncomparableCoordinates);
    }

    let mut boundaries = Vec::new();
    for point in points {
        if !point
            .to_f64()
            .is_some_and(|coordinate| coordinate.is_finite())
        {
            return Err(IntervalError::InvalidCoordinate);
        }
        let after_lower = lower
            .partial_cmp(&point)
            .ok_or(IntervalError::IncomparableCoordinates)?;
        let before_upper = point
            .partial_cmp(upper)
            .ok_or(IntervalError::IncomparableCoordinates)?;
        if after_lower == Ordering::Less && before_upper == Ordering::Less {
            boundaries.push(point);
        }
    }

    for (index, left) in boundaries.iter().enumerate() {
        if boundaries[index + 1..]
            .iter()
            .any(|right| left.partial_cmp(right).is_none())
        {
            return Err(IntervalError::IncomparableCoordinates);
        }
    }
    boundaries.sort_by(|left, right| {
        left.partial_cmp(right)
            .expect("split coordinates were checked for comparability")
    });
    boundaries.dedup();

    let mut coordinates = Vec::with_capacity(boundaries.len() + 2);
    coordinates.push(lower.clone());
    coordinates.extend(boundaries);
    coordinates.push(upper.clone());
    let pieces: Vec<_> = coordinates
        .windows(2)
        .filter(|bounds| bounds[0] < bounds[1])
        .map(|bounds| (bounds[0].clone(), bounds[1].clone()))
        .collect();
    if pieces.is_empty() {
        Ok(vec![(lower.clone(), upper.clone())])
    } else {
        Ok(pieces)
    }
}

pub(crate) fn clamp_closed_bounds<T>(
    lower: &T,
    upper: &T,
    coordinate: T,
) -> Result<T, IntervalError>
where
    T: Num + PartialOrd + Clone,
{
    match lower
        .partial_cmp(&coordinate)
        .ok_or(IntervalError::IncomparableCoordinates)?
    {
        Ordering::Greater => return Ok(lower.clone()),
        Ordering::Equal | Ordering::Less => {}
    }
    match coordinate
        .partial_cmp(upper)
        .ok_or(IntervalError::IncomparableCoordinates)?
    {
        Ordering::Greater => Ok(upper.clone()),
        Ordering::Equal | Ordering::Less => Ok(coordinate),
    }
}

pub(crate) fn distance_between_bounds<T>(
    left_lower: &T,
    left_upper: &T,
    right_lower: &T,
    right_upper: &T,
) -> Result<f64, IntervalError>
where
    T: Num + PartialOrd + Clone + ToPrimitive,
{
    if left_upper
        .partial_cmp(right_lower)
        .ok_or(IntervalError::IncomparableCoordinates)?
        == Ordering::Less
    {
        numeric_distance(right_lower, left_upper)
    } else if right_upper
        .partial_cmp(left_lower)
        .ok_or(IntervalError::IncomparableCoordinates)?
        == Ordering::Less
    {
        numeric_distance(left_lower, right_upper)
    } else {
        Ok(0.0)
    }
}

fn numeric_distance<T>(greater: &T, lesser: &T) -> Result<f64, IntervalError>
where
    T: Num + Clone + ToPrimitive,
{
    let approximate = greater
        .to_f64()
        .zip(lesser.to_f64())
        .map(|(greater, lesser)| greater - lesser);
    let distance = match approximate {
        Some(distance) if distance.is_finite() && distance != 0.0 => distance,
        _ => (greater.clone() - lesser.clone())
            .to_f64()
            .ok_or(IntervalError::InvalidCoordinate)?,
    };
    if distance.is_finite() {
        Ok(distance)
    } else {
        Err(IntervalError::InvalidCoordinate)
    }
}

#[derive(Clone, Copy, Hash, Eq, PartialEq)]
/// A valued closed interval with a lower bound, upper bound, and value.
///
/// Construction normalizes reversed bounds. Both endpoints are included by
/// [`contains`](Self::contains). Intervals can be combined with
/// [`combine_intervals`](crate::combine_intervals).
///
/// # Examples
///
/// ```
/// use intervalues::Interval;
///
/// let x = Interval::new(0, 1, 2.5);
/// assert_eq!(x.get_lb(), 0);
/// assert_eq!(x.get_ub(), 1);
/// assert_eq!(x.get_value(), 2.5);
/// ```
pub struct Interval<T: Num, U: Num> {
    lb: T,
    ub: T,
    val: U,
}

impl<T, U> Default for Interval<T, U>
where
    T: Num + PartialOrd + Clone,
    U: Num,
{
    fn default() -> Self {
        Interval {
            lb: T::zero(),
            ub: T::one(),
            val: U::one(),
        }
    }
}

impl<T, U> Debug for Interval<T, U>
where
    T: Num + PartialOrd + Clone + Display,
    U: Num + PartialOrd + Display,
{
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.print())
    }
}

impl<T, U> Display for Interval<T, U>
where
    T: Num + PartialOrd + Clone + Display,
    U: Num + PartialOrd + Display,
{
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.print())
    }
}

impl<T, U> Interval<T, U>
where
    T: Num + PartialOrd + Clone + Display,
    U: Num + PartialOrd + Display,
{
    /// Create an interval, normalizing the bounds if they are reversed.
    pub fn new(lb: T, ub: T, val: U) -> Self {
        if ub > lb {
            Interval { lb, ub, val }
        } else {
            Interval {
                lb: ub,
                ub: lb,
                val,
            }
        }
    }

    pub fn print(&self) -> String {
        format!("[{};{}]x{}", self.lb, self.ub, self.val)
    }

    /// Consume the interval and return its bounds and value.
    pub fn to_tuple(self) -> (T, T, U) {
        (self.lb, self.ub, self.val)
    }

    /// Return the lower and upper bounds.
    pub fn get_bounds(self) -> (T, T) {
        (self.lb, self.ub)
    }

    /// Return the lower bound.
    pub fn get_lb(self) -> T {
        self.lb
    }

    /// Return the upper bound.
    pub fn get_ub(self) -> T {
        self.ub
    }

    /// Return the distance between the bounds.
    pub fn get_width(self) -> T {
        self.ub - self.lb
    }

    /// Return the value assigned to the interval.
    pub fn get_value(self) -> U {
        self.val
    }

    /// Return the distance between the bounds.
    pub fn len(self) -> T {
        self.ub - self.lb
    }

    /// Return whether `num` is within the closed interval, including endpoints.
    pub fn contains(self, num: T) -> bool {
        (num >= self.lb) && (num <= self.ub)
    }

    // TODO explore if T can be U here
    /// Return whether this interval contains all of `other`.
    pub fn superset(self, other: Interval<T, U>) -> bool {
        (other.ub <= self.ub) && (other.lb >= self.lb)
    }

    /// Return whether this interval is contained by `other`.
    pub fn subset(self, other: Interval<T, U>) -> bool {
        other.superset(self)
    }

    pub fn left_overlaps(&self, other: &Interval<T, U>) -> bool {
        (self.lb <= other.lb) && (self.ub <= other.ub) && (other.lb <= self.ub)
    }

    pub fn right_overlaps(self, other: &Interval<T, U>) -> bool {
        other.left_overlaps(&self)
    }

    /// Return whether this interval overlaps `other`, including shared endpoints.
    pub fn overlaps(self, other: &Interval<T, U>) -> bool {
        self.left_overlaps(other) || self.right_overlaps(other)
    }

    /// Return whether this interval ends at the start of `other`.
    pub fn left_borders(&self, other: &Self) -> bool {
        self.ub == other.lb
    }

    /// Return whether this interval starts at the end of `other`.
    pub fn right_borders(&self, other: &Self) -> bool {
        self.lb == other.ub
    }

    /// Return whether the intervals share a border.
    pub fn borders(&self, other: &Self) -> bool {
        self.left_borders(other) || self.right_borders(other)
    }

    /// Return whether the closed intervals share no coordinates.
    pub fn is_disjoint_with(&self, other: &Self) -> bool {
        self.ub < other.lb || other.ub < self.lb
    }

    /// Return the coordinate distance, or zero when intervals overlap or touch.
    pub fn distance_to(&self, other: &Self) -> Result<f64, IntervalError>
    where
        T: ToPrimitive,
    {
        distance_between_bounds(&self.lb, &self.ub, &other.lb, &other.ub)
    }

    /// Clamp a coordinate to the closed interval.
    pub fn clamp(&self, coordinate: T) -> Result<T, IntervalError> {
        clamp_closed_bounds(&self.lb, &self.ub, coordinate)
    }

    /// Split into ordered closed pieces at the supplied interior coordinates.
    ///
    /// Adjacent pieces share their split boundary. Coordinates outside the
    /// interval are ignored.
    pub fn split_at(&self, points: impl IntoIterator<Item = T>) -> Result<Vec<Self>, IntervalError>
    where
        T: ToPrimitive,
        U: Clone,
    {
        split_closed_bounds(&self.lb, &self.ub, points).map(|pieces| {
            pieces
                .into_iter()
                .map(|(lower, upper)| Self::new(lower, upper, self.val.clone()))
                .collect()
        })
    }

    pub fn can_join(self, other: &Interval<T, U>) -> bool {
        (((self.ub == other.lb) || (other.ub == self.lb)) && (self.val == other.val))
            || ((self.ub == other.ub) && (self.lb == other.lb))
    }

    pub fn join(self, other: Interval<T, U>) -> Interval<T, U> {
        // Two options to enter this -> same range, or bordering range but same val
        // So test (and if so, return for) option 1, and then continue with option 2
        if (self.ub == other.ub) && (self.lb == other.lb) {
            return Interval::new(self.lb, self.ub, self.val + other.val);
        }

        // Option 2 from above
        let (lb, ub) = if self.lb < other.lb {
            (self.lb, other.ub)
        } else {
            (other.lb, self.ub)
        };
        Interval::new(lb, ub, self.val)
    }

    pub fn can_join_as_set(self, other: &Interval<T, U>) -> bool {
        self.overlaps(other)
    }

    pub fn join_ign_value(self, other: Interval<T, U>) -> Interval<T, U> {
        let lb = if self.lb < other.lb {
            self.lb
        } else {
            other.lb
        };
        let ub = if self.ub > other.ub {
            self.ub
        } else {
            other.ub
        };
        Interval::new(lb, ub, U::one())
    }

    pub fn join_as_set(self, other: Interval<T, U>) -> BaseInterval<T> {
        let lb = if self.lb < other.lb {
            self.lb
        } else {
            other.lb
        };
        let ub = if self.ub > other.ub {
            self.ub
        } else {
            other.ub
        };
        BaseInterval::new(lb, ub)
    }

    pub fn to_base(self) -> BaseInterval<T> {
        BaseInterval::new(self.lb, self.ub)
    }
}

impl<T> Interval<T, T>
where
    T: Num,
{
    /// Return the interval's value multiplied by its width.
    pub fn get_total_value(self) -> T {
        (self.ub - self.lb) * self.val
    }
}

impl<T, U> Interval<T, U>
where
    T: Num + Clone + PartialOrd + Display,
    U: Num + PartialOrd + ToPrimitive,
{
    /// Convert a positive value to an integer count, truncating fractional parts.
    pub fn val_to_count(self) -> Interval<T, usize> {
        // To test if this works
        if self.val >= U::one() {
            Interval::new(self.lb, self.ub, self.val.to_usize().unwrap())
        } else {
            Interval::new(self.lb, self.ub, 0)
        }
    }
}

impl Interval<IntFloat, IntFloat> {
    pub fn to_f32(self) -> (f32, f32, f32) {
        (
            self.lb.to_f32().unwrap(),
            self.ub.to_f32().unwrap(),
            self.val.to_f32().unwrap(),
        )
    }
}

impl Interval<Decimal, Decimal> {
    pub fn to_f32(self) -> (f32, f32, f32) {
        (
            self.lb.to_f32().unwrap(),
            self.ub.to_f32().unwrap(),
            self.val.to_f32().unwrap(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use intfloat::IntFloat;
    use num_traits::{FromPrimitive, One};

    #[test]
    fn test_create_int_interval() {
        let a = Interval::new(1, 2, 1);
        assert_eq!(a.len(), 1);
        assert_eq!(a.get_value(), 1)
    }

    #[test]
    fn test_create_float_interval() {
        let a = Interval::new(1.0, 4.0, 2.0);
        assert_eq!(a.len(), 3.0);
        assert_eq!(a.get_value(), 2.0);
        assert_eq!(a.get_total_value(), 6.0)
    }

    #[test]
    fn test_create_mixed_interval() {
        let a = Interval::new(1.0, 2.0, 1);
        assert_eq!(a.len(), 1.0);
        assert_eq!(a.get_value(), 1)
    }

    #[test]
    fn test_create_mixed_interval2() {
        let a = Interval::new(1, 2, 1.0);
        assert_eq!(a.len(), 1);
        assert_eq!(a.get_value(), 1.0)
    }

    #[test]
    fn test_create_intfloat_interval() {
        let a = Interval::new(
            IntFloat::one(),
            IntFloat::from(3.0, 0),
            IntFloat::from(3.0, 0),
        );
        assert_eq!(a.len(), IntFloat::from(2.0, 0));
        assert_eq!(a.get_value(), IntFloat::from(3.0, 0));
        assert_eq!(a.get_total_value(), IntFloat::from(6.0, 0))
    }

    #[test]
    fn test_bounds() {
        let a = Interval::new(3, 7, 2);
        assert_eq!(a.to_tuple(), (3, 7, 2));
        assert_eq!(a.get_bounds(), (3, 7));
        assert_eq!(a.get_lb(), 3);
        assert_eq!(a.get_ub(), 7);
        assert_eq!(a.get_width(), 4);
    }

    #[test]
    fn test_total_value() {
        let a = Interval::new(3, 7, 2);
        assert_eq!(a.get_total_value(), 8);
        assert_eq!(a.get_value(), 2);
    }

    #[test]
    fn test_contains() {
        let a = Interval::new(3, 7, 2);
        assert!(a.contains(4));
        assert!(a.contains(3));
        assert!(a.contains(7));
        assert!(!a.contains(0));
    }

    #[test]
    fn test_superset_subset() {
        let a = Interval::new(3, 7, 2);
        let b = Interval::new(4, 6, 1);

        assert!(a.superset(b));
        assert!(b.subset(a));
        assert!(!a.subset(b));
        assert!(!b.superset(a));
    }

    #[test]
    fn test_overlaps() {
        let a = Interval::new(3, 6, 1);
        let b = Interval::new(4, 7, 2);

        assert!(a.left_overlaps(&b));
        assert!(b.right_overlaps(&a));
        assert!(!a.right_overlaps(&b));
        assert!(!b.left_overlaps(&a));
    }

    #[test]
    fn numeric_interval_utilities_clamp_split_and_compare_borders() {
        let interval = Interval::new(0.0, 10.0, 2.0);
        assert_eq!(interval.clamp(-1.0), Ok(0.0));
        assert_eq!(interval.clamp(5.0), Ok(5.0));
        assert_eq!(interval.clamp(11.0), Ok(10.0));
        assert!(interval.clamp(f64::NAN).is_err());

        assert_eq!(
            interval.split_at([7.0, 3.0, 3.0, 12.0]).unwrap(),
            vec![
                Interval::new(0.0, 3.0, 2.0),
                Interval::new(3.0, 7.0, 2.0),
                Interval::new(7.0, 10.0, 2.0),
            ]
        );
        assert!(interval.split_at([f64::NAN]).is_err());

        let left = Interval::new(0, 3, 1);
        let right = Interval::new(3, 5, 1);
        assert!(left.left_borders(&right));
        assert!(right.right_borders(&left));
        assert!(left.borders(&right));
        assert_eq!(left.distance_to(&right), Ok(0.0));
        assert!(!left.is_disjoint_with(&right));
        assert_eq!(
            Interval::new(0, 2, 1).distance_to(&Interval::new(5, 8, 1)),
            Ok(3.0)
        );
        assert_eq!(
            BaseInterval::new(0_i128, 9_007_199_254_740_992_i128).distance_to(&BaseInterval::new(
                9_007_199_254_740_993_i128,
                9_007_199_254_740_994_i128
            )),
            Ok(1.0)
        );
    }

    #[test]
    fn test_join() {
        let a = Interval::new(0, 2, 1);
        let b = Interval::new(2, 4, 2);
        let c = Interval::new(4, 6, 2);

        assert!(!a.can_join(&b));
        assert!(c.can_join(&b));
        assert!(b.can_join(&c));
        assert!(!a.can_join(&c));

        let d = Interval::new(0, 2, 2);
        let e = Interval::new(2, 6, 2);

        assert_eq!(a.join(a), d);
        assert_eq!(c.join(b), e);
    }

    #[test]
    fn test_join_ign_value() {
        let a = Interval::new(0, 2, 2);
        let b = Interval::new(1, 4, 3);
        let c = Interval::new(3, 6, 6);

        assert!(a.can_join_as_set(&b));
        assert!(c.can_join_as_set(&b));
        assert!(b.can_join_as_set(&c));
        assert!(!a.can_join_as_set(&c));

        let d = BaseInterval::new(0, 4);
        let e = BaseInterval::new(1, 6);
        let d2 = Interval::new(0, 4, 1);
        let e2 = Interval::new(1, 6, 1);

        assert_eq!(a.join_as_set(b), d);
        assert_eq!(c.join_as_set(b), e);

        assert_eq!(a.join_ign_value(b), d2);
        assert_eq!(c.join_ign_value(b), e2);
    }

    #[test]
    fn test_val_to_count() {
        let a = Interval::new(0, 2, 3.5);
        let b = Interval::new(0, 2, 3);
        assert_eq!(a.val_to_count(), b);

        let c = Interval::new(0, 2, -3.5);
        let d = Interval::new(0, 2, 0);
        assert_eq!(c.val_to_count(), d);
    }

    #[test]
    fn test_to_base() {
        let a = Interval::new(0, 2, 3.5);
        let b = BaseInterval::new(0, 2);
        assert_eq!(a.to_base(), b)
    }

    #[test]
    fn test_to_f32() {
        let a = Interval::new(
            Decimal::from_f32(1.2).unwrap(),
            Decimal::from_f32(3.5).unwrap(),
            Decimal::from_f32(2.5).unwrap(),
        );
        let b = Interval::new(
            IntFloat::from(1.2, 1),
            IntFloat::from(3.5, 1),
            IntFloat::from(2.5, 1),
        );
        assert_eq!(a.to_f32(), b.to_f32());
    }
}
