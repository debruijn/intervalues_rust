use crate::discrete_interval::{
    DateTimeDiscreteCollection, DateTimeDiscreteInterval, DiscreteCombinationKind,
    DiscreteIntervalError, NumericDiscreteCollection, NumericDiscreteInterval,
};

/// Combine numeric discrete runs as a meter.
///
/// Values are summed across every represented coordinate, including overlaps
/// between differing steps. The returned collection retains compact runs and
/// evaluates the sum when queried.
///
/// ```
/// use intervalues::{combine_numeric_discrete_meter, NumericDiscreteInterval};
///
/// let runs = vec![
///     NumericDiscreteInterval::new(0_i64, 3, 2, 1.0).unwrap(),
///     NumericDiscreteInterval::new(0_i64, 3, 3, 5.0).unwrap(),
/// ];
/// let meter = combine_numeric_discrete_meter(runs);
///
/// assert_eq!(meter.get_value(0).unwrap(), 6.0);
/// assert_eq!(meter.get_value(2).unwrap(), 1.0);
/// ```
pub fn combine_numeric_discrete_meter<T, U>(
    intervals: Vec<NumericDiscreteInterval<T, U>>,
) -> NumericDiscreteCollection<T, U> {
    NumericDiscreteCollection::with_kind(intervals, DiscreteCombinationKind::Meter)
}

/// Combine numeric discrete runs as a counter.
///
/// Values are summed at lookup; positive totals are truncated to an integer,
/// and totals below one are zero.
pub fn combine_numeric_discrete_counter<T, U>(
    intervals: Vec<NumericDiscreteInterval<T, U>>,
) -> NumericDiscreteCollection<T, U> {
    NumericDiscreteCollection::with_kind(intervals, DiscreteCombinationKind::Counter)
}

/// Combine numeric discrete runs as a set. A coordinate is present when any
/// input run represents it, regardless of its meter value.
pub fn combine_numeric_discrete_set<T, U>(
    intervals: Vec<NumericDiscreteInterval<T, U>>,
) -> NumericDiscreteCollection<T, U> {
    NumericDiscreteCollection::with_kind(intervals, DiscreteCombinationKind::Set)
}

/// Combine datetime discrete runs as a meter.
///
/// Naive and timezone-aware coordinates cannot be mixed. Aware coordinates
/// from different fixed offsets or IANA timezones are combined by instant.
/// The returned collection retains compact runs and evaluates values at lookup.
pub fn combine_datetime_discrete_meter<U>(
    intervals: Vec<DateTimeDiscreteInterval<U>>,
) -> Result<DateTimeDiscreteCollection<U>, DiscreteIntervalError> {
    combine_datetime_discrete(intervals, DiscreteCombinationKind::Meter)
}

/// Combine datetime discrete runs as a counter, truncating positive pointwise
/// sums to an integer and returning zero for totals below one.
pub fn combine_datetime_discrete_counter<U>(
    intervals: Vec<DateTimeDiscreteInterval<U>>,
) -> Result<DateTimeDiscreteCollection<U>, DiscreteIntervalError> {
    combine_datetime_discrete(intervals, DiscreteCombinationKind::Counter)
}

/// Combine datetime discrete runs as a set, including coordinates represented
/// by any input run.
pub fn combine_datetime_discrete_set<U>(
    intervals: Vec<DateTimeDiscreteInterval<U>>,
) -> Result<DateTimeDiscreteCollection<U>, DiscreteIntervalError> {
    combine_datetime_discrete(intervals, DiscreteCombinationKind::Set)
}

fn combine_datetime_discrete<U>(
    intervals: Vec<DateTimeDiscreteInterval<U>>,
    kind: DiscreteCombinationKind,
) -> Result<DateTimeDiscreteCollection<U>, DiscreteIntervalError> {
    if let Some(first) = intervals.first() {
        let is_aware = first.start().is_aware();
        if intervals
            .iter()
            .any(|interval| interval.start().is_aware() != is_aware)
        {
            return Err(DiscreteIntervalError::MixedDateTimeAwareness);
        }
    }

    Ok(DateTimeDiscreteCollection::with_kind(intervals, kind))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DateTimeCoordinate;
    use chrono::{TimeZone, Utc};
    use chrono_tz::America::New_York;

    #[test]
    fn numeric_meter_sums_overlaps_across_steps_independent_of_input_order() {
        let step_two = NumericDiscreteInterval::new(0_i64, 3, 2, 1.0).unwrap();
        let step_three = NumericDiscreteInterval::new(0_i64, 3, 3, 5.0).unwrap();

        let forward = combine_numeric_discrete_meter(vec![step_two.clone(), step_three.clone()]);
        let reverse = combine_numeric_discrete_meter(vec![step_three, step_two]);

        for (coordinate, expected) in [(0, 6.0), (2, 1.0), (3, 5.0), (4, 1.0), (6, 5.0)] {
            assert_eq!(forward.get_value(coordinate).unwrap(), expected);
            assert_eq!(reverse.get_value(coordinate).unwrap(), expected);
        }
    }

    #[test]
    fn numeric_meter_preserves_cross_step_cancellation() {
        let positive = NumericDiscreteInterval::new(-2_i64, 4, 2, 4.0).unwrap();
        let negative = NumericDiscreteInterval::new(0_i64, 2, 2, -4.0).unwrap();
        let meter = combine_numeric_discrete_meter(vec![positive, negative]);

        assert_eq!(meter.get_value(0).unwrap(), 0.0);
        assert_eq!(meter.get_value(2).unwrap(), 0.0);
        assert_eq!(meter.get_value(4).unwrap(), 4.0);
    }

    #[test]
    fn numeric_set_and_counter_apply_semantics_after_cross_step_summing() {
        let positive = NumericDiscreteInterval::new(0_i64, 2, 2, 0.8).unwrap();
        let overlapping = NumericDiscreteInterval::new(0_i64, 1, 3, 0.8).unwrap();
        let counter = combine_numeric_discrete_counter(vec![positive.clone(), overlapping.clone()]);
        assert_eq!(counter.get_value(0).unwrap(), 1.0);
        assert_eq!(counter.get_value(2).unwrap(), 0.0);

        let cancel = NumericDiscreteInterval::new(0_i64, 1, 1, -2.0).unwrap();
        let set = combine_numeric_discrete_set(vec![positive, cancel]);
        assert!(set.contains_num(0).unwrap());
        assert!(set.contains_num(2).unwrap());
        assert_eq!(set.get_value(0).unwrap(), 1.0);
        assert_eq!(set.get_value(2).unwrap(), 1.0);
    }

    #[test]
    fn numeric_meter_lookup_uses_alignment_tolerance() {
        let run = NumericDiscreteInterval::new(0.0, 3, 0.1, 2.0).unwrap();
        let meter = combine_numeric_discrete_meter(vec![run]);
        assert_eq!(meter.get_value(0.199_999_95).unwrap(), 2.0);
        assert_eq!(meter.get_value(0.200_01).unwrap(), 0.0);
    }

    #[test]
    fn numeric_collection_batch_lookup_preserves_query_order() {
        let run = NumericDiscreteInterval::new(-2_i64, 4, 2, 3.0).unwrap();
        let meter = combine_numeric_discrete_meter(vec![run]);

        assert_eq!(
            meter.get_values(&[4, -2, 1, 3]).unwrap(),
            vec![3.0, 3.0, 0.0, 0.0]
        );
        assert!(meter.contains_num(-2).unwrap());
    }

    #[test]
    fn datetime_meter_sums_different_timezone_representations_by_instant() {
        let instant = Utc.with_ymd_and_hms(2024, 1, 1, 12, 0, 0).unwrap();
        let utc_run = DateTimeDiscreteInterval::new(
            DateTimeCoordinate::FixedOffset(instant.fixed_offset()),
            2,
            chrono::TimeDelta::hours(1),
            2.0,
        )
        .unwrap();
        let new_york_run = DateTimeDiscreteInterval::new(
            DateTimeCoordinate::Iana(instant.with_timezone(&New_York)),
            2,
            chrono::TimeDelta::hours(1),
            3.0,
        )
        .unwrap();
        let meter = combine_datetime_discrete_meter(vec![utc_run, new_york_run]).unwrap();

        assert_eq!(
            meter
                .get_value(&DateTimeCoordinate::Iana(instant.with_timezone(&New_York)))
                .unwrap(),
            5.0
        );
    }

    #[test]
    fn datetime_counter_and_set_apply_pointwise_semantics() {
        let instant = Utc.with_ymd_and_hms(2024, 1, 1, 12, 0, 0).unwrap();
        let fractional = DateTimeDiscreteInterval::new(
            DateTimeCoordinate::FixedOffset(instant.fixed_offset()),
            2,
            chrono::TimeDelta::hours(1),
            0.6,
        )
        .unwrap();
        let overlapping = DateTimeDiscreteInterval::new(
            DateTimeCoordinate::Iana(instant.with_timezone(&New_York)),
            1,
            chrono::TimeDelta::hours(1),
            0.6,
        )
        .unwrap();
        let counter =
            combine_datetime_discrete_counter(vec![fractional.clone(), overlapping.clone()])
                .unwrap();
        assert_eq!(
            counter
                .get_value(&DateTimeCoordinate::FixedOffset(instant.fixed_offset()))
                .unwrap(),
            1.0
        );
        assert_eq!(
            counter
                .get_value(&DateTimeCoordinate::FixedOffset(
                    (instant + chrono::TimeDelta::hours(1)).fixed_offset()
                ))
                .unwrap(),
            0.0
        );

        let cancel = DateTimeDiscreteInterval::new(
            DateTimeCoordinate::FixedOffset(instant.fixed_offset()),
            1,
            chrono::TimeDelta::hours(1),
            -2.0,
        )
        .unwrap();
        let set = combine_datetime_discrete_set(vec![fractional, cancel]).unwrap();
        assert!(set
            .contains(&DateTimeCoordinate::Iana(instant.with_timezone(&New_York)))
            .unwrap());
        assert!(set
            .contains(&DateTimeCoordinate::FixedOffset(
                (instant + chrono::TimeDelta::hours(1)).fixed_offset()
            ))
            .unwrap());
        assert_eq!(
            set.get_values(&[
                DateTimeCoordinate::FixedOffset(
                    (instant + chrono::TimeDelta::hours(1)).fixed_offset()
                ),
                DateTimeCoordinate::Iana(instant.with_timezone(&New_York)),
            ])
            .unwrap(),
            vec![1.0, 1.0]
        );
    }

    #[test]
    fn datetime_combiners_reject_naive_and_aware_mixing() {
        let naive = chrono::NaiveDate::from_ymd_opt(2024, 1, 1)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap();
        let naive_run = DateTimeDiscreteInterval::new(
            DateTimeCoordinate::Naive(naive),
            1,
            chrono::TimeDelta::seconds(1),
            1.0,
        )
        .unwrap();
        let aware_run = DateTimeDiscreteInterval::new(
            DateTimeCoordinate::FixedOffset(Utc.from_utc_datetime(&naive).fixed_offset()),
            1,
            chrono::TimeDelta::seconds(1),
            1.0,
        )
        .unwrap();

        assert!(matches!(
            combine_datetime_discrete_meter(vec![naive_run, aware_run]),
            Err(DiscreteIntervalError::MixedDateTimeAwareness)
        ));
    }
}
