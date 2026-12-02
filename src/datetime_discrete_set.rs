use crate::{
    datetime_interval::{compare_coordinates, elapsed_between},
    DateTimeCoordinate, DateTimeDiscreteInterval, DiscreteIntervalError,
};
use chrono::TimeDelta;

#[derive(Clone, Debug, Default)]
/// A set of datetime coordinates represented by compact elapsed-time runs.
///
/// Aware coordinates are compared by instant while each output run retains
/// the timezone representation of its first coordinate. Naive and aware
/// coordinates cannot be mixed in one non-empty set.
pub struct DateTimeDiscreteSet {
    runs: Vec<DateTimeDiscreteInterval<()>>,
    awareness: Option<bool>,
}

impl PartialEq for DateTimeDiscreteSet {
    fn eq(&self, other: &Self) -> bool {
        matches!(self.is_subset(other), Ok(true)) && matches!(other.is_subset(self), Ok(true))
    }
}

impl DateTimeDiscreteSet {
    pub(crate) fn from_points(
        points: Vec<DateTimeCoordinate>,
    ) -> Result<Self, DiscreteIntervalError> {
        let awareness = points.first().map(DateTimeCoordinate::is_aware);
        if points
            .iter()
            .any(|point| Some(point.is_aware()) != awareness)
        {
            return Err(DiscreteIntervalError::MixedDateTimeAwareness);
        }
        let runs = compact_points(points)?;
        Ok(Self {
            awareness: if runs.is_empty() { None } else { awareness },
            runs,
        })
    }

    /// Create a set from datetime runs, ignoring their attached values.
    pub fn from_intervals<U>(
        intervals: impl IntoIterator<Item = DateTimeDiscreteInterval<U>>,
    ) -> Result<Self, DiscreteIntervalError> {
        let mut runs = Vec::new();
        let mut awareness = None;
        for interval in intervals {
            let interval_awareness = interval.start().is_aware();
            if awareness.is_some_and(|expected| expected != interval_awareness) {
                return Err(DiscreteIntervalError::MixedDateTimeAwareness);
            }
            awareness = Some(interval_awareness);
            interval.coordinate_at(interval.point_count() - 1)?;
            runs.push(DateTimeDiscreteInterval::new(
                interval.start().clone(),
                interval.point_count(),
                interval.step(),
                (),
            )?);
        }
        sort_and_deduplicate(&mut runs);
        Ok(Self { runs, awareness })
    }

    /// Borrow the compact runs. Runs may overlap when steps differ.
    pub fn intervals(&self) -> &[DateTimeDiscreteInterval<()>] {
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

    /// Return whether this set contains the coordinate, comparing aware values by instant.
    pub fn contains(&self, coordinate: &DateTimeCoordinate) -> Result<bool, DiscreteIntervalError> {
        if self
            .awareness
            .is_some_and(|expected| expected != coordinate.is_aware())
        {
            return Err(DiscreteIntervalError::MixedDateTimeAwareness);
        }
        for run in &self.runs {
            if contains_exact(run, coordinate)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Return the union, retaining compact input runs and removing duplicates.
    pub fn union(&self, other: &Self) -> Result<Self, DiscreteIntervalError> {
        let awareness = compatible_awareness(self, other)?;
        let mut runs = self.runs.clone();
        runs.extend(other.runs.iter().cloned());
        sort_and_deduplicate(&mut runs);
        Ok(Self {
            awareness: if runs.is_empty() { None } else { awareness },
            runs,
        })
    }

    /// Return shared represented instants as compact elapsed-time runs.
    pub fn intersection(&self, other: &Self) -> Result<Self, DiscreteIntervalError> {
        if self.is_empty() || other.is_empty() {
            return Ok(Self::default());
        }
        let awareness = compatible_awareness(self, other)?;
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
                    if contains_exact(lookup, &coordinate)? {
                        points.push(coordinate);
                    }
                }
            }
        }
        let runs = compact_points(points)?;
        Ok(Self {
            awareness: if runs.is_empty() { None } else { awareness },
            runs,
        })
    }

    /// Return the represented instants in this set but not in `other`.
    pub fn difference(&self, other: &Self) -> Result<Self, DiscreteIntervalError> {
        if self.is_empty() {
            return Ok(Self::default());
        }
        if other.is_empty() {
            return Ok(self.clone());
        }
        let awareness = compatible_awareness(self, other)?;
        let mut points = Vec::new();
        for run in &self.runs {
            for index in 0..run.point_count() {
                let coordinate = run.coordinate_at(index)?;
                if !other.contains(&coordinate)? {
                    points.push(coordinate);
                }
            }
        }
        let runs = compact_points(points)?;
        Ok(Self {
            awareness: if runs.is_empty() { None } else { awareness },
            runs,
        })
    }

    /// Return instants represented in exactly one of the two sets.
    pub fn symmetric_difference(&self, other: &Self) -> Result<Self, DiscreteIntervalError> {
        let left_only = self.difference(other)?;
        let right_only = other.difference(self)?;
        left_only.union(&right_only)
    }

    /// Return whether every represented instant in this set occurs in `other`.
    pub fn is_subset(&self, other: &Self) -> Result<bool, DiscreteIntervalError> {
        if self.is_empty() {
            return Ok(true);
        }
        if other.is_empty() {
            return Ok(false);
        }
        compatible_awareness(self, other)?;
        for run in &self.runs {
            for index in 0..run.point_count() {
                if !other.contains(&run.coordinate_at(index)?)? {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }

    /// Return whether the sets share no represented instants.
    pub fn is_disjoint(&self, other: &Self) -> Result<bool, DiscreteIntervalError> {
        if self.is_empty() || other.is_empty() {
            return Ok(true);
        }
        compatible_awareness(self, other)?;
        for run in &self.runs {
            for index in 0..run.point_count() {
                if other.contains(&run.coordinate_at(index)?)? {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }
}

fn compatible_awareness(
    left: &DateTimeDiscreteSet,
    right: &DateTimeDiscreteSet,
) -> Result<Option<bool>, DiscreteIntervalError> {
    match (left.awareness, right.awareness) {
        (Some(left), Some(right)) if left != right => {
            Err(DiscreteIntervalError::MixedDateTimeAwareness)
        }
        (Some(awareness), _) | (_, Some(awareness)) => Ok(Some(awareness)),
        (None, None) => Ok(None),
    }
}

fn contains_exact(
    interval: &DateTimeDiscreteInterval<()>,
    coordinate: &DateTimeCoordinate,
) -> Result<bool, DiscreteIntervalError> {
    let Some(index) = interval.index_of(coordinate)? else {
        return Ok(false);
    };
    let candidate = interval.coordinate_at(index)?;
    compare_coordinates(&candidate, coordinate)
        .map(|ordering| ordering.is_eq())
        .map_err(|_| DiscreteIntervalError::MixedDateTimeAwareness)
}

fn sort_and_deduplicate(runs: &mut Vec<DateTimeDiscreteInterval<()>>) {
    runs.sort_by(|left, right| {
        compare_coordinates(left.start(), right.start())
            .expect("validated datetime runs have compatible awareness")
            .then_with(|| left.point_count().cmp(&right.point_count()))
            .then_with(|| left.step().cmp(&right.step()))
    });
    runs.dedup();
}

fn compact_points(
    mut points: Vec<DateTimeCoordinate>,
) -> Result<Vec<DateTimeDiscreteInterval<()>>, DiscreteIntervalError> {
    points.sort_by(|left, right| {
        compare_coordinates(left, right)
            .expect("validated datetime points have compatible awareness")
    });
    points.dedup_by(|left, right| {
        compare_coordinates(left, right)
            .expect("validated datetime points have compatible awareness")
            .is_eq()
    });

    let mut runs = Vec::new();
    let mut index = 0;
    while index < points.len() {
        if index + 1 == points.len() {
            runs.push(DateTimeDiscreteInterval::new(
                points[index].clone(),
                1,
                TimeDelta::microseconds(1),
                (),
            )?);
            break;
        }

        let step = elapsed_between(&points[index], &points[index + 1]);
        let Some(step_micros) = step.num_microseconds() else {
            runs.push(singleton(&points[index])?);
            index += 1;
            continue;
        };
        if step_micros <= 0 || step.subsec_nanos() % 1_000 != 0 {
            runs.push(singleton(&points[index])?);
            index += 1;
            continue;
        }

        let mut count = 2;
        while index + count < points.len()
            && elapsed_between(&points[index + count - 1], &points[index + count]) == step
        {
            count += 1;
        }
        let max_count = usize::try_from(i64::MAX / step_micros)
            .unwrap_or(usize::MAX)
            .saturating_add(1);
        count = count.min(max_count);

        match DateTimeDiscreteInterval::new(points[index].clone(), count, step, ()) {
            Ok(run) => runs.push(run),
            Err(DiscreteIntervalError::CoordinateOverflow) => {
                runs.push(singleton(&points[index])?);
                index += 1;
                continue;
            }
            Err(error) => return Err(error),
        }
        index += count;
    }
    Ok(runs)
}

fn singleton(
    coordinate: &DateTimeCoordinate,
) -> Result<DateTimeDiscreteInterval<()>, DiscreteIntervalError> {
    DateTimeDiscreteInterval::new(coordinate.clone(), 1, TimeDelta::microseconds(1), ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{FixedOffset, TimeZone, Timelike};
    use chrono_tz::America::New_York;

    fn new_york_run(count: usize) -> DateTimeDiscreteInterval<()> {
        DateTimeDiscreteInterval::new(
            DateTimeCoordinate::Iana(New_York.with_ymd_and_hms(2024, 1, 1, 0, 0, 0).unwrap()),
            count,
            TimeDelta::hours(1),
            (),
        )
        .unwrap()
    }

    fn utc_coordinate(hour: u32) -> DateTimeCoordinate {
        DateTimeCoordinate::FixedOffset(
            FixedOffset::east_opt(0)
                .unwrap()
                .with_ymd_and_hms(2024, 1, 1, hour, 0, 0)
                .unwrap(),
        )
    }

    #[test]
    fn datetime_set_intersects_by_instant_across_timezone_representations() {
        let new_york = DateTimeDiscreteSet::from_intervals([new_york_run(3)]).unwrap();
        let utc = DateTimeDiscreteSet::from_intervals([DateTimeDiscreteInterval::new(
            utc_coordinate(5),
            2,
            TimeDelta::hours(1),
            (),
        )
        .unwrap()])
        .unwrap();
        let intersection = new_york.intersection(&utc).unwrap();

        assert_eq!(intersection.len(), 1);
        assert_eq!(intersection.intervals()[0].point_count(), 2);
        assert_eq!(intersection.intervals()[0].step(), TimeDelta::hours(1));
        assert!(intersection.contains(&utc_coordinate(5)).unwrap());
        assert!(intersection.contains(&utc_coordinate(6)).unwrap());
        assert!(intersection
            .contains(&DateTimeCoordinate::Naive(
                chrono::NaiveDate::from_ymd_opt(2024, 1, 1)
                    .unwrap()
                    .and_hms_opt(5, 0, 0)
                    .unwrap()
            ))
            .is_err());
    }

    #[test]
    fn datetime_set_difference_compacts_and_preserves_start_timezone() {
        let source = DateTimeDiscreteSet::from_intervals([new_york_run(3)]).unwrap();
        let middle = DateTimeDiscreteSet::from_intervals([DateTimeDiscreteInterval::new(
            utc_coordinate(6),
            1,
            TimeDelta::hours(1),
            (),
        )
        .unwrap()])
        .unwrap();
        let difference = source.difference(&middle).unwrap();

        assert_eq!(difference.len(), 1);
        let run = &difference.intervals()[0];
        assert_eq!(run.point_count(), 2);
        assert_eq!(run.step(), TimeDelta::hours(2));
        assert!(matches!(run.start(), DateTimeCoordinate::Iana(_)));
        assert!(difference.contains(&utc_coordinate(5)).unwrap());
        assert!(difference.contains(&utc_coordinate(7)).unwrap());
        assert!(!difference.contains(&utc_coordinate(6)).unwrap());
    }

    #[test]
    fn datetime_set_symmetric_difference_compacts_by_instant() {
        let source = DateTimeDiscreteSet::from_intervals([new_york_run(3)]).unwrap();
        let middle = DateTimeDiscreteSet::from_intervals([DateTimeDiscreteInterval::new(
            utc_coordinate(6),
            1,
            TimeDelta::hours(1),
            (),
        )
        .unwrap()])
        .unwrap();

        let difference = source.symmetric_difference(&middle).unwrap();
        assert_eq!(difference, middle.symmetric_difference(&source).unwrap());
        assert_eq!(difference.intervals().len(), 1);
        let run = &difference.intervals()[0];
        assert_eq!(run.point_count(), 2);
        assert_eq!(run.step(), TimeDelta::hours(2));
        assert!(matches!(run.start(), DateTimeCoordinate::Iana(_)));
        assert!(difference.contains(&utc_coordinate(5)).unwrap());
        assert!(difference.contains(&utc_coordinate(7)).unwrap());
        assert!(!difference.contains(&utc_coordinate(6)).unwrap());
    }

    #[test]
    fn datetime_set_rejects_mixed_awareness_and_handles_empty_sets() {
        let naive = DateTimeDiscreteSet::from_intervals([DateTimeDiscreteInterval::new(
            DateTimeCoordinate::Naive(
                chrono::NaiveDate::from_ymd_opt(2024, 1, 1)
                    .unwrap()
                    .and_hms_opt(0, 0, 0)
                    .unwrap(),
            ),
            1,
            TimeDelta::hours(1),
            (),
        )
        .unwrap()])
        .unwrap();
        let aware = DateTimeDiscreteSet::from_intervals([new_york_run(1)]).unwrap();
        let empty = DateTimeDiscreteSet::default();

        assert!(matches!(
            naive.union(&aware),
            Err(DiscreteIntervalError::MixedDateTimeAwareness)
        ));
        assert!(matches!(
            DateTimeDiscreteSet::from_intervals([
                DateTimeDiscreteInterval::new(
                    DateTimeCoordinate::Naive(
                        chrono::NaiveDate::from_ymd_opt(2024, 1, 1)
                            .unwrap()
                            .and_hms_opt(0, 0, 0)
                            .unwrap(),
                    ),
                    1,
                    TimeDelta::hours(1),
                    (),
                )
                .unwrap(),
                new_york_run(1),
            ]),
            Err(DiscreteIntervalError::MixedDateTimeAwareness)
        ));
        assert_eq!(empty.union(&aware).unwrap(), aware);
        assert!(empty.is_subset(&aware).unwrap());
        assert!(empty.is_disjoint(&aware).unwrap());
    }

    #[test]
    fn datetime_set_detects_unaligned_runs_and_compares_sets_semantically() {
        let hourly = DateTimeDiscreteSet::from_intervals([new_york_run(3)]).unwrap();
        let offset = DateTimeDiscreteSet::from_intervals([DateTimeDiscreteInterval::new(
            utc_coordinate(5)
                .checked_add(TimeDelta::minutes(30))
                .unwrap(),
            3,
            TimeDelta::hours(1),
            (),
        )
        .unwrap()])
        .unwrap();

        assert!(hourly.intersection(&offset).unwrap().is_empty());
        assert!(hourly.is_disjoint(&offset).unwrap());
        assert_eq!(
            hourly,
            DateTimeDiscreteSet::from_intervals([DateTimeDiscreteInterval::new(
                utc_coordinate(5),
                3,
                TimeDelta::hours(1),
                ()
            )
            .unwrap()])
            .unwrap()
        );
    }

    #[test]
    fn datetime_set_membership_rejects_sub_microsecond_near_matches() {
        let start = DateTimeCoordinate::Naive(
            chrono::NaiveDate::from_ymd_opt(2024, 1, 1)
                .unwrap()
                .and_hms_nano_opt(0, 0, 0, 0)
                .unwrap(),
        );
        let set = DateTimeDiscreteSet::from_intervals([DateTimeDiscreteInterval::new(
            start.clone(),
            2,
            TimeDelta::microseconds(1),
            (),
        )
        .unwrap()])
        .unwrap();
        let near_match = start.checked_add(TimeDelta::nanoseconds(1_500)).unwrap();

        assert!(set
            .contains(&start.checked_add(TimeDelta::microseconds(1)).unwrap())
            .unwrap());
        assert!(!set.contains(&near_match).unwrap());
    }

    #[test]
    fn datetime_set_uses_elapsed_steps_across_dst_transitions() {
        let utc_start = DateTimeCoordinate::FixedOffset(
            FixedOffset::east_opt(0)
                .unwrap()
                .with_ymd_and_hms(2024, 3, 10, 6, 0, 0)
                .unwrap(),
        );
        let utc_second = DateTimeCoordinate::FixedOffset(
            FixedOffset::east_opt(0)
                .unwrap()
                .with_ymd_and_hms(2024, 3, 10, 7, 0, 0)
                .unwrap(),
        );
        let new_york = DateTimeDiscreteSet::from_intervals([DateTimeDiscreteInterval::new(
            DateTimeCoordinate::Iana(New_York.with_ymd_and_hms(2024, 3, 10, 1, 0, 0).unwrap()),
            3,
            TimeDelta::hours(1),
            (),
        )
        .unwrap()])
        .unwrap();
        let utc = DateTimeDiscreteSet::from_intervals([DateTimeDiscreteInterval::new(
            utc_start,
            3,
            TimeDelta::hours(1),
            (),
        )
        .unwrap()])
        .unwrap();
        let intersection = new_york.intersection(&utc).unwrap();
        let second = intersection.intervals()[0].coordinate_at(1).unwrap();

        assert_eq!(intersection, new_york);
        assert!(matches!(
            second,
            DateTimeCoordinate::Iana(value) if value.hour() == 3
        ));
        assert!(intersection.contains(&utc_second).unwrap());
    }
}
