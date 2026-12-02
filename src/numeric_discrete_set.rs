use crate::{DiscreteIntervalError, NumericDiscreteInterval, DEFAULT_ALIGNMENT_TOLERANCE};
use num_traits::{FromPrimitive, Num, ToPrimitive};
use std::fmt;

#[derive(Clone, Debug)]
/// A set of coordinates represented by compact numeric arithmetic runs.
///
/// Runs may overlap; duplicate representation does not change set membership.
/// Intersection and difference inspect represented points and recompress
/// their results into arithmetic runs.
pub struct NumericDiscreteSet<T: Num + PartialOrd + Clone + fmt::Display> {
    runs: Vec<NumericDiscreteInterval<T, ()>>,
}

impl<T> PartialEq for NumericDiscreteSet<T>
where
    T: Num + Copy + PartialOrd + FromPrimitive + ToPrimitive + fmt::Display,
{
    fn eq(&self, other: &Self) -> bool {
        matches!(self.is_subset(other), Ok(true)) && matches!(other.is_subset(self), Ok(true))
    }
}

impl<T> NumericDiscreteSet<T>
where
    T: Num + Copy + PartialOrd + FromPrimitive + ToPrimitive + fmt::Display,
{
    pub(crate) fn from_points(points: Vec<T>) -> Result<Self, DiscreteIntervalError> {
        Ok(Self {
            runs: compact_points(points)?,
        })
    }

    /// Create a set from discrete runs, ignoring their attached values.
    pub fn from_intervals<U>(
        intervals: impl IntoIterator<Item = NumericDiscreteInterval<T, U>>,
    ) -> Result<Self, DiscreteIntervalError> {
        let mut runs = Vec::new();
        for interval in intervals {
            interval.coordinate_at(interval.point_count() - 1)?;
            runs.push(NumericDiscreteInterval::new_with_tolerance(
                interval.start(),
                interval.point_count(),
                interval.step(),
                (),
                interval.tolerance(),
            )?);
        }
        sort_and_deduplicate(&mut runs);
        Ok(Self { runs })
    }

    /// Borrow the compact runs. Runs may overlap when steps differ.
    pub fn intervals(&self) -> &[NumericDiscreteInterval<T, ()>] {
        &self.runs
    }

    /// Return the number of stored runs, not the number of represented points.
    pub fn len(&self) -> usize {
        self.runs.len()
    }

    /// Return whether the set contains no runs.
    pub fn is_empty(&self) -> bool {
        self.runs.is_empty()
    }

    /// Return whether the exact coordinate is represented by any run.
    pub fn contains(&self, coordinate: T) -> Result<bool, DiscreteIntervalError> {
        for run in &self.runs {
            if contains_exact(run, coordinate)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Return the union, retaining compact input runs and removing duplicates.
    pub fn union(&self, other: &Self) -> Self {
        let mut runs = self.runs.clone();
        runs.extend(other.runs.iter().cloned());
        sort_and_deduplicate(&mut runs);
        Self { runs }
    }

    /// Return the shared represented coordinates as compact arithmetic runs.
    pub fn intersection(&self, other: &Self) -> Result<Self, DiscreteIntervalError> {
        let mut points = Vec::new();
        for left in &self.runs {
            for right in &other.runs {
                let (scan, lookup) = if left.point_count() <= right.point_count() {
                    (left, right)
                } else {
                    (right, left)
                };
                for index in 0..scan.point_count() {
                    let coordinate = scan.coordinate_at(index)?;
                    if contains_exact(lookup, coordinate)? {
                        points.push(coordinate);
                    }
                }
            }
        }
        Ok(Self {
            runs: compact_points(points)?,
        })
    }

    /// Return the represented coordinates in this set but not in `other`.
    pub fn difference(&self, other: &Self) -> Result<Self, DiscreteIntervalError> {
        let mut points = Vec::new();
        for run in &self.runs {
            for index in 0..run.point_count() {
                let coordinate = run.coordinate_at(index)?;
                if !other.contains(coordinate)? {
                    points.push(coordinate);
                }
            }
        }
        Ok(Self {
            runs: compact_points(points)?,
        })
    }

    /// Return the coordinates represented in exactly one of the two sets.
    pub fn symmetric_difference(&self, other: &Self) -> Result<Self, DiscreteIntervalError> {
        let left_only = self.difference(other)?;
        let right_only = other.difference(self)?;
        Ok(left_only.union(&right_only))
    }

    /// Return whether every represented coordinate in this set occurs in `other`.
    pub fn is_subset(&self, other: &Self) -> Result<bool, DiscreteIntervalError> {
        for run in &self.runs {
            for index in 0..run.point_count() {
                if !other.contains(run.coordinate_at(index)?)? {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }

    /// Return whether the sets share no represented coordinates.
    pub fn is_disjoint(&self, other: &Self) -> Result<bool, DiscreteIntervalError> {
        for run in &self.runs {
            for index in 0..run.point_count() {
                if other.contains(run.coordinate_at(index)?)? {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }
}

impl<T> Default for NumericDiscreteSet<T>
where
    T: Num + PartialOrd + Clone + fmt::Display,
{
    fn default() -> Self {
        Self { runs: Vec::new() }
    }
}

fn contains_exact<T>(
    interval: &NumericDiscreteInterval<T, ()>,
    coordinate: T,
) -> Result<bool, DiscreteIntervalError>
where
    T: Num + Copy + PartialOrd + FromPrimitive + ToPrimitive,
{
    let Some(index) = interval.index_of(coordinate) else {
        return Ok(false);
    };
    Ok(interval.coordinate_at(index)? == coordinate)
}

fn sort_and_deduplicate<T>(runs: &mut Vec<NumericDiscreteInterval<T, ()>>)
where
    T: Num + Copy + PartialOrd + FromPrimitive + ToPrimitive,
{
    runs.sort_by(|left, right| {
        left.start()
            .partial_cmp(&right.start())
            .expect("numeric discrete coordinates are comparable")
            .then_with(|| left.point_count().cmp(&right.point_count()))
            .then_with(|| {
                left.step()
                    .partial_cmp(&right.step())
                    .expect("numeric discrete steps are comparable")
            })
    });
    runs.dedup();
}

fn compact_points<T>(
    mut points: Vec<T>,
) -> Result<Vec<NumericDiscreteInterval<T, ()>>, DiscreteIntervalError>
where
    T: Num + Copy + PartialOrd + FromPrimitive + ToPrimitive + fmt::Display,
{
    points.sort_by(|left, right| {
        left.partial_cmp(right)
            .expect("validated numeric discrete coordinates are comparable")
    });
    points.dedup_by(|left, right| *left == *right);

    let mut runs = Vec::new();
    let mut index = 0;
    while index < points.len() {
        if index + 1 == points.len() {
            runs.push(NumericDiscreteInterval::new_with_tolerance(
                points[index],
                1,
                T::one(),
                (),
                DEFAULT_ALIGNMENT_TOLERANCE,
            )?);
            break;
        }

        let Some(step) = positive_difference(points[index], points[index + 1]) else {
            runs.push(singleton(points[index])?);
            index += 1;
            continue;
        };
        let remaining = points.len() - index;
        let candidate = match NumericDiscreteInterval::new_with_tolerance(
            points[index],
            remaining,
            step,
            (),
            DEFAULT_ALIGNMENT_TOLERANCE,
        ) {
            Ok(candidate) if candidate.coordinate_at(1)? == points[index + 1] => candidate,
            _ => {
                runs.push(singleton(points[index])?);
                index += 1;
                continue;
            }
        };

        let mut count = 2;
        while index + count < points.len() {
            match candidate.coordinate_at(count) {
                Ok(coordinate) if coordinate == points[index + count] => count += 1,
                _ => break,
            }
        }
        runs.push(NumericDiscreteInterval::new_with_tolerance(
            points[index],
            count,
            step,
            (),
            DEFAULT_ALIGNMENT_TOLERANCE,
        )?);
        index += count;
    }
    Ok(runs)
}

fn singleton<T>(coordinate: T) -> Result<NumericDiscreteInterval<T, ()>, DiscreteIntervalError>
where
    T: Num + Copy + PartialOrd + FromPrimitive + ToPrimitive,
{
    NumericDiscreteInterval::new_with_tolerance(
        coordinate,
        1,
        T::one(),
        (),
        DEFAULT_ALIGNMENT_TOLERANCE,
    )
}

fn positive_difference<T>(start: T, stop: T) -> Option<T>
where
    T: Num + Copy + PartialOrd + FromPrimitive + ToPrimitive + PartialEq,
{
    if let (Some(start), Some(stop)) = (exact_signed_integer(start), exact_signed_integer(stop)) {
        let difference = stop.checked_sub(start)?;
        let converted = T::from_i128(difference)?;
        return (difference > 0 && exact_signed_integer(converted) == Some(difference))
            .then_some(converted);
    }
    if let (Some(start), Some(stop)) = (exact_unsigned_integer(start), exact_unsigned_integer(stop))
    {
        let difference = stop.checked_sub(start)?;
        let converted = T::from_u128(difference)?;
        return (difference > 0 && exact_unsigned_integer(converted) == Some(difference))
            .then_some(converted);
    }

    let difference = stop - start;
    (difference > T::zero() && difference.to_f64().is_none_or(f64::is_finite)).then_some(difference)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numeric_discrete_intersection_finds_common_points_across_steps() {
        let every_point = NumericDiscreteInterval::new(0_i64, 5, 1, 0).unwrap();
        let every_other = NumericDiscreteInterval::new(0_i64, 3, 2, 99).unwrap();
        let set_a = NumericDiscreteSet::from_intervals([every_point]).unwrap();
        let set_b = NumericDiscreteSet::from_intervals([every_other]).unwrap();
        let intersection = set_a.intersection(&set_b).unwrap();

        assert_eq!(intersection.intervals().len(), 1);
        let run = &intersection.intervals()[0];
        assert_eq!((run.start(), run.point_count(), run.step()), (0, 3, 2));
        assert!((0..5).all(|point| set_a.contains(point).unwrap()));
        assert!(!intersection.contains(1).unwrap());
        assert!(intersection.contains(4).unwrap());
    }

    #[test]
    fn numeric_discrete_difference_recompresses_remaining_progression() {
        let every_point = NumericDiscreteInterval::new(0_i64, 5, 1, 0).unwrap();
        let every_other = NumericDiscreteInterval::new(0_i64, 3, 2, 5).unwrap();
        let set_a = NumericDiscreteSet::from_intervals([every_point]).unwrap();
        let set_b = NumericDiscreteSet::from_intervals([every_other]).unwrap();
        let difference = set_a.difference(&set_b).unwrap();

        assert_eq!(difference.intervals().len(), 1);
        let run = &difference.intervals()[0];
        assert_eq!((run.start(), run.point_count(), run.step()), (1, 2, 2));
        assert!(difference.contains(1).unwrap());
        assert!(!difference.contains(2).unwrap());
        assert!(difference.is_subset(&set_a).unwrap());
        assert!(difference.is_disjoint(&set_b).unwrap());
    }

    #[test]
    fn numeric_discrete_symmetric_difference_is_order_independent() {
        let every_point =
            NumericDiscreteSet::from_intervals([
                NumericDiscreteInterval::new(0_i64, 5, 1, 0).unwrap()
            ])
            .unwrap();
        let every_other =
            NumericDiscreteSet::from_intervals([
                NumericDiscreteInterval::new(0_i64, 3, 2, 5).unwrap()
            ])
            .unwrap();

        let difference = every_point.symmetric_difference(&every_other).unwrap();
        assert_eq!(
            difference,
            every_other.symmetric_difference(&every_point).unwrap()
        );
        assert_eq!(difference.intervals().len(), 1);
        let run = &difference.intervals()[0];
        assert_eq!((run.start(), run.point_count(), run.step()), (1, 2, 2));
        assert!(difference.contains(1).unwrap());
        assert!(difference.contains(3).unwrap());
        assert!(!difference.contains(0).unwrap());
        assert!(!difference.contains(2).unwrap());
        assert!(!difference.contains(4).unwrap());
    }

    #[test]
    fn numeric_discrete_union_remains_compact_and_ignores_values() {
        let left = NumericDiscreteInterval::new(0_i64, 3, 2, 1.0).unwrap();
        let right = NumericDiscreteInterval::new(1_i64, 2, 2, 4.0).unwrap();
        let set_a = NumericDiscreteSet::from_intervals([left]).unwrap();
        let set_b = NumericDiscreteSet::from_intervals([right]).unwrap();
        let union = set_a.union(&set_b);

        assert_eq!(union.len(), 2);
        assert_eq!(
            union,
            NumericDiscreteSet::from_intervals([
                NumericDiscreteInterval::new(0_i64, 5, 1, ()).unwrap()
            ])
            .unwrap()
        );
        for coordinate in 0..5 {
            assert!(union.contains(coordinate).unwrap());
        }
        assert!(set_a.is_disjoint(&set_b).unwrap());
    }

    #[test]
    fn numeric_discrete_set_handles_empty_sets_float_coordinates_and_invalid_runs() {
        let empty = NumericDiscreteSet::<i64>::default();
        let run = NumericDiscreteInterval::new(0_i64, 3, 2, ()).unwrap();
        let set = NumericDiscreteSet::from_intervals([run]).unwrap();

        assert!(empty.union(&set).is_subset(&set).unwrap());
        assert!(empty.is_disjoint(&set).unwrap());
        assert!(set.intersection(&empty).unwrap().is_empty());
        assert!(set.difference(&empty).unwrap().is_subset(&set).unwrap());

        let floats =
            NumericDiscreteSet::from_intervals([
                NumericDiscreteInterval::new(0.1_f64, 3, 0.1, ()).unwrap()
            ])
            .unwrap();
        assert!(floats.contains(0.30000000000000004).unwrap());
        assert!(!floats.contains(0.3).unwrap());

        let overflowing = NumericDiscreteInterval::new(i64::MAX, 2, 1, ()).unwrap();
        assert!(matches!(
            NumericDiscreteSet::from_intervals([overflowing]),
            Err(DiscreteIntervalError::CoordinateOverflow)
        ));
    }

    #[test]
    fn numeric_discrete_intersection_rejects_unaligned_runs_and_deduplicates_points() {
        let left = NumericDiscreteSet::from_intervals([
            NumericDiscreteInterval::new(0_i64, 3, 2, ()).unwrap(),
            NumericDiscreteInterval::new(0_i64, 3, 2, ()).unwrap(),
        ])
        .unwrap();
        let right =
            NumericDiscreteSet::from_intervals([
                NumericDiscreteInterval::new(1_i64, 3, 2, ()).unwrap()
            ])
            .unwrap();

        assert_eq!(left.len(), 1);
        assert!(left.intersection(&right).unwrap().is_empty());
        assert!(left.is_disjoint(&right).unwrap());
    }
}
