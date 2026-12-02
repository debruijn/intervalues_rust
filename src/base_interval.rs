use crate::interval::{
    clamp_closed_bounds, distance_between_bounds, split_closed_bounds, IntervalError,
};
use intfloat::IntFloat;
use num_traits::{Num, ToPrimitive};
use rust_decimal::Decimal;
use std::cmp::PartialOrd;
use std::fmt;
use std::fmt::{Debug, Display, Formatter};

#[derive(Clone, Copy, Hash, Eq, PartialEq)]
/// An unvalued closed interval with a lower and upper bound.
///
/// Construction normalizes reversed bounds. Both endpoints are included by
/// [`contains`](Self::contains).
///
/// # Examples
///
/// ```
/// use intervalues::{Interval, BaseInterval};
///
/// let x = BaseInterval::new(0, 1);
/// let y = Interval::new(0, 1, 2);
/// assert_eq!(x.get_lb(), 0);
/// assert_eq!(x.get_ub(), 1);
/// assert_eq!(x, y.to_base());
/// ```
pub struct BaseInterval<T: Num> {
    lb: T,
    ub: T,
}

impl<T> Default for BaseInterval<T>
where
    T: Num + PartialOrd + Clone,
{
    fn default() -> Self {
        BaseInterval {
            lb: T::zero(),
            ub: T::one(),
        }
    }
}

impl<T> Debug for BaseInterval<T>
where
    T: Num + PartialOrd + Clone + Display,
{
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.print())
    }
}

impl<T> Display for BaseInterval<T>
where
    T: Num + PartialOrd + Clone + Display,
{
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.print())
    }
}

impl<T> BaseInterval<T>
where
    T: Num + PartialOrd + Clone + Display,
{
    /// Create an interval, normalizing the bounds if they are reversed.
    pub fn new(lb: T, ub: T) -> Self {
        if ub > lb {
            BaseInterval { lb, ub }
        } else {
            BaseInterval { lb: ub, ub: lb }
        }
    }

    pub fn print(&self) -> String {
        format!("[{};{}]", self.lb, self.ub)
    }

    /// Consume the interval and return its bounds.
    pub fn to_tuple(self) -> (T, T) {
        (self.lb, self.ub)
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

    /// Return the implicit value of an unvalued interval (`1`).
    pub fn get_value(self) -> T {
        T::one()
    }

    /// Return the distance between the bounds.
    pub fn len(self) -> T {
        self.ub - self.lb
    }

    /// Return whether `num` is within the closed interval, including endpoints.
    pub fn contains(self, num: T) -> bool {
        (num >= self.lb) && (num <= self.ub)
    }

    /// Return whether this interval contains all of `other`.
    pub fn superset(self, other: BaseInterval<T>) -> bool {
        (other.ub <= self.ub) && (other.lb >= self.lb)
    }

    /// Return whether this interval is contained by `other`.
    pub fn subset(self, other: BaseInterval<T>) -> bool {
        other.superset(self)
    }

    pub fn left_overlaps(&self, other: &BaseInterval<T>) -> bool {
        (self.lb <= other.lb) && (self.ub <= other.ub) && (other.lb <= self.ub)
    }

    pub fn right_overlaps(self, other: &BaseInterval<T>) -> bool {
        other.left_overlaps(&self)
    }

    /// Return whether this interval overlaps `other`, including shared endpoints.
    pub fn overlaps(self, other: BaseInterval<T>) -> bool {
        self.left_overlaps(&other) || self.right_overlaps(&other)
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
    {
        split_closed_bounds(&self.lb, &self.ub, points).map(|pieces| {
            pieces
                .into_iter()
                .map(|(lb, ub)| Self::new(lb, ub))
                .collect()
        })
    }

    pub fn can_join(self, other: BaseInterval<T>) -> bool {
        // TODO: to test this more
        self.overlaps(other)
    }

    pub fn join(self, other: BaseInterval<T>) -> BaseInterval<T> {
        if (self.ub == other.ub) && (self.lb == other.lb) {
            return BaseInterval::new(self.lb, self.ub);
        }

        // Option 2 from above
        let (lb, ub) = if self.lb < other.lb {
            (self.lb, other.ub)
        } else {
            (other.lb, self.ub)
        };
        BaseInterval::new(lb, ub)
    }

    /// Return the interval's total value, equal to its width.
    pub fn get_total_value(self) -> T {
        self.get_width()
    }
}

impl BaseInterval<IntFloat> {
    pub fn to_f32(self) -> (f32, f32) {
        (self.lb.to_f32().unwrap(), self.ub.to_f32().unwrap())
    }
}

impl BaseInterval<Decimal> {
    pub fn to_f32(self) -> (f32, f32) {
        (self.lb.to_f32().unwrap(), self.ub.to_f32().unwrap())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use intfloat::IntFloat;
    use num_traits::{FromPrimitive, One};

    #[test]
    fn test_create_int_interval() {
        let a = BaseInterval::new(1, 2);
        assert_eq!(a.len(), 1);
        assert_eq!(a.get_value(), 1)
    }

    #[test]
    fn test_create_float_interval() {
        let a = BaseInterval::new(1.2, 4.2);
        assert_eq!(a.len(), 3.0);
        assert_eq!(a.get_value(), 1.0);
        assert_eq!(a.get_total_value(), 3.0)
    }

    #[test]
    fn test_create_intfloat_interval() {
        let a = BaseInterval::new(IntFloat::one(), IntFloat::from(2.0, 0));
        assert_eq!(a.len(), IntFloat::one());
        assert_eq!(a.get_value(), IntFloat::one());
        assert_eq!(a.get_total_value(), IntFloat::one())
    }

    #[test]
    fn test_bounds() {
        let a = BaseInterval::new(3, 7);
        assert_eq!(a.to_tuple(), (3, 7));
        assert_eq!(a.get_bounds(), (3, 7));
        assert_eq!(a.get_lb(), 3);
        assert_eq!(a.get_ub(), 7);
        assert_eq!(a.get_width(), 4);
    }

    #[test]
    fn test_total_value() {
        let a = BaseInterval::new(3, 7);
        assert_eq!(a.get_total_value(), 4);
        assert_eq!(a.get_value(), 1);
    }

    #[test]
    fn test_contains() {
        let a = BaseInterval::new(3, 7);
        assert!(a.contains(4));
        assert!(a.contains(3));
        assert!(a.contains(7));
        assert!(!a.contains(0));
    }

    #[test]
    fn test_superset_subset() {
        let a = BaseInterval::new(3, 7);
        let b = BaseInterval::new(4, 6);

        assert!(a.superset(b));
        assert!(b.subset(a));
        assert!(!a.subset(b));
        assert!(!b.superset(a));
    }

    #[test]
    fn test_overlaps() {
        let a = BaseInterval::new(3, 6);
        let b = BaseInterval::new(4, 7);

        assert!(a.left_overlaps(&b));
        assert!(b.right_overlaps(&a));
        assert!(!a.right_overlaps(&b));
        assert!(!b.left_overlaps(&a));
    }

    #[test]
    fn base_interval_utilities_clamp_split_and_compare_borders() {
        let interval = BaseInterval::new(0, 10);
        assert_eq!(interval.clamp(-1), Ok(0));
        assert_eq!(interval.clamp(5), Ok(5));
        assert_eq!(interval.clamp(11), Ok(10));
        assert_eq!(
            interval.split_at([7, 3, 3, 12]).unwrap(),
            vec![
                BaseInterval::new(0, 3),
                BaseInterval::new(3, 7),
                BaseInterval::new(7, 10),
            ]
        );

        let left = BaseInterval::new(0, 3);
        let right = BaseInterval::new(3, 5);
        assert!(left.left_borders(&right));
        assert!(right.right_borders(&left));
        assert!(left.borders(&right));
        assert_eq!(left.distance_to(&right), Ok(0.0));
        assert!(!left.is_disjoint_with(&right));
        assert_eq!(
            BaseInterval::new(0, 2).distance_to(&BaseInterval::new(5, 8)),
            Ok(3.0)
        );
    }

    #[test]
    fn test_join() {
        let a = BaseInterval::new(0, 2);
        let b = BaseInterval::new(1, 4);
        let c = BaseInterval::new(3, 6);

        assert!(a.can_join(b));
        assert!(c.can_join(b));
        assert!(b.can_join(c));
        assert!(!a.can_join(c));

        let d = BaseInterval::new(0, 4);
        let e = BaseInterval::new(1, 6);

        assert_eq!(a.join(b), d);
        assert_eq!(c.join(b), e);
    }

    #[test]
    fn test_to_f32() {
        let a = BaseInterval::new(
            Decimal::from_f32(1.2).unwrap(),
            Decimal::from_f32(3.5).unwrap(),
        );
        let b = BaseInterval::new(IntFloat::from(1.2, 1), IntFloat::from(3.5, 1));
        assert_eq!(a.to_f32(), b.to_f32());
    }
}
