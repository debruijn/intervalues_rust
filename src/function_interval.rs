use std::fmt;
use std::rc::Rc;

type Function = Rc<dyn Fn(f64) -> f64>;
type Combiner = Rc<dyn Fn(&[f64]) -> f64>;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// Errors raised while constructing or evaluating piecewise functions.
pub enum FunctionIntervalError {
    /// Bounds must be finite.
    NonFiniteBounds,
    /// The start bound exceeds the stop bound.
    ReversedBounds,
    /// A configured default must be finite.
    NonFiniteDefault,
    /// An evaluation coordinate must be finite.
    NonFiniteCoordinate,
    /// A function returned a non-finite value.
    NonFiniteFunctionResult,
    /// The combiner returned a non-finite value.
    NonFiniteCombinerResult,
}

impl fmt::Display for FunctionIntervalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            Self::NonFiniteBounds => "function interval bounds must be finite",
            Self::ReversedBounds => "interval start must be less than or equal to stop",
            Self::NonFiniteDefault => "default must be finite",
            Self::NonFiniteCoordinate => "coordinate must be finite",
            Self::NonFiniteFunctionResult => "function result must be finite",
            Self::NonFiniteCombinerResult => "combiner result must be finite",
        };
        f.write_str(message)
    }
}

impl std::error::Error for FunctionIntervalError {}

#[derive(Clone)]
/// A callable associated with finite, inclusive numeric bounds.
pub struct FunctionInterval {
    start: f64,
    stop: f64,
    function: Function,
}

impl FunctionInterval {
    /// Create a function interval without evaluating its callable.
    pub fn new(
        start: f64,
        stop: f64,
        function: impl Fn(f64) -> f64 + 'static,
    ) -> Result<Self, FunctionIntervalError> {
        if !start.is_finite() || !stop.is_finite() {
            return Err(FunctionIntervalError::NonFiniteBounds);
        }
        if start > stop {
            return Err(FunctionIntervalError::ReversedBounds);
        }
        Ok(Self {
            start,
            stop,
            function: Rc::new(function),
        })
    }

    /// Return the inclusive lower bound.
    pub fn start(&self) -> f64 {
        self.start
    }

    /// Return the inclusive upper bound.
    pub fn stop(&self) -> f64 {
        self.stop
    }

    /// Return whether a finite coordinate is inside the closed bounds.
    pub fn contains(&self, coordinate: f64) -> bool {
        coordinate.is_finite() && self.start <= coordinate && coordinate <= self.stop
    }

    /// Evaluate the stored callable at a finite coordinate.
    pub fn evaluate(&self, coordinate: f64) -> Result<f64, FunctionIntervalError> {
        if !coordinate.is_finite() {
            return Err(FunctionIntervalError::NonFiniteCoordinate);
        }
        let result = (self.function)(coordinate);
        if !result.is_finite() {
            return Err(FunctionIntervalError::NonFiniteFunctionResult);
        }
        Ok(result)
    }
}

/// Evaluate matching functions in insertion order and combine their values.
///
/// ```
/// use intervalues::{FunctionInterval, IntervalFunction};
///
/// let profile = IntervalFunction::new(
///     [
///         FunctionInterval::new(0.0, 2.0, |x| x).unwrap(),
///         FunctionInterval::new(1.0, 3.0, |x| 10.0 - x).unwrap(),
///     ],
///     |values| values.iter().sum(),
///     0.0,
/// )
/// .unwrap();
///
/// assert_eq!(profile.evaluate(1.0), Ok(10.0));
/// assert_eq!(profile.evaluate(4.0), Ok(0.0));
/// ```
pub struct IntervalFunction {
    intervals: Vec<FunctionInterval>,
    combine: Combiner,
    default: f64,
}

impl IntervalFunction {
    /// Create an evaluator from an ordered collection of intervals.
    ///
    /// The combiner receives values in interval insertion order, including
    /// duplicate intervals. It is not called when no interval matches.
    pub fn new(
        intervals: impl IntoIterator<Item = FunctionInterval>,
        combine: impl Fn(&[f64]) -> f64 + 'static,
        default: f64,
    ) -> Result<Self, FunctionIntervalError> {
        if !default.is_finite() {
            return Err(FunctionIntervalError::NonFiniteDefault);
        }
        Ok(Self {
            intervals: intervals.into_iter().collect(),
            combine: Rc::new(combine),
            default,
        })
    }

    /// Create an evaluator with a single function interval.
    pub fn from_interval(
        interval: FunctionInterval,
        combine: impl Fn(&[f64]) -> f64 + 'static,
        default: f64,
    ) -> Result<Self, FunctionIntervalError> {
        Self::new([interval], combine, default)
    }

    /// Evaluate all matching intervals and combine their results.
    pub fn evaluate(&self, coordinate: f64) -> Result<f64, FunctionIntervalError> {
        if !coordinate.is_finite() {
            return Err(FunctionIntervalError::NonFiniteCoordinate);
        }
        let mut results = Vec::new();
        for interval in &self.intervals {
            if interval.contains(coordinate) {
                results.push(interval.evaluate(coordinate)?);
            }
        }
        if results.is_empty() {
            return Ok(self.default);
        }
        let combined = (self.combine)(&results);
        if !combined.is_finite() {
            return Err(FunctionIntervalError::NonFiniteCombinerResult);
        }
        Ok(combined)
    }

    /// Borrow the intervals in insertion order.
    pub fn intervals(&self) -> &[FunctionInterval] {
        &self.intervals
    }

    /// Return the configured gap value.
    pub fn default_value(&self) -> f64 {
        self.default
    }

    /// Return the number of intervals.
    pub fn len(&self) -> usize {
        self.intervals.len()
    }

    /// Return whether no intervals are configured.
    pub fn is_empty(&self) -> bool {
        self.intervals.is_empty()
    }
}

impl fmt::Debug for FunctionInterval {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FunctionInterval")
            .field("start", &self.start)
            .field("stop", &self.stop)
            .field("function", &"<callable>")
            .finish()
    }
}

impl fmt::Debug for IntervalFunction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("IntervalFunction")
            .field("intervals", &self.intervals)
            .field("combine", &"<callable>")
            .field("default", &self.default)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn function_interval_stores_callable_without_evaluating_it() {
        let calls = Rc::new(std::cell::Cell::new(0));
        let interval_calls = Rc::clone(&calls);
        let interval = FunctionInterval::new(2.0, 5.0, move |coordinate| {
            interval_calls.set(interval_calls.get() + 1);
            coordinate
        })
        .unwrap();

        assert_eq!((interval.start(), interval.stop()), (2.0, 5.0));
        assert_eq!(calls.get(), 0);
    }

    #[test]
    fn function_interval_uses_inclusive_bounds_and_accepts_zero_width() {
        let interval = FunctionInterval::new(2.0, 2.0, |coordinate| coordinate).unwrap();
        assert!(interval.contains(2.0));
        assert!(!interval.contains(1.99));
        assert!(!interval.contains(f64::NAN));
    }

    #[test]
    fn function_interval_rejects_non_finite_or_reversed_bounds() {
        assert_eq!(
            FunctionInterval::new(f64::NAN, 1.0, |coordinate| coordinate).err(),
            Some(FunctionIntervalError::NonFiniteBounds)
        );
        assert_eq!(
            FunctionInterval::new(2.0, 1.0, |coordinate| coordinate).err(),
            Some(FunctionIntervalError::ReversedBounds)
        );
    }

    #[test]
    fn interval_function_uses_default_for_gaps_and_empty_input() {
        let combine_calls = Rc::new(std::cell::Cell::new(0));
        let interval = FunctionInterval::new(0.0, 1.0, f64::abs).unwrap();
        let calls = Rc::clone(&combine_calls);
        let function = IntervalFunction::new(
            [interval],
            move |values| {
                calls.set(calls.get() + 1);
                values.iter().sum()
            },
            7.0,
        )
        .unwrap();
        let empty = IntervalFunction::new([], |values: &[f64]| values.iter().sum(), 3.0).unwrap();

        assert_eq!(function.evaluate(2.0), Ok(7.0));
        assert_eq!(empty.evaluate(0.0), Ok(3.0));
        assert_eq!(combine_calls.get(), 0);
    }

    #[test]
    fn interval_function_combines_overlaps_in_order_and_keeps_duplicates() {
        let first = FunctionInterval::new(0.0, 2.0, |_| 1.0).unwrap();
        let second = FunctionInterval::new(1.0, 3.0, |_| 2.0).unwrap();
        let function = IntervalFunction::new(
            [first.clone(), second, first],
            |values| {
                assert_eq!(values, &[1.0, 2.0, 1.0]);
                values.iter().sum()
            },
            0.0,
        )
        .unwrap();

        assert_eq!(function.evaluate(1.0), Ok(4.0));
    }

    #[test]
    fn interval_function_validates_coordinates_function_results_and_combined_values() {
        let ordinary = FunctionInterval::new(0.0, 1.0, |_| 1.0).unwrap();
        let function = IntervalFunction::from_interval(ordinary, |values| values[0], 0.0).unwrap();
        assert_eq!(
            function.evaluate(f64::INFINITY),
            Err(FunctionIntervalError::NonFiniteCoordinate)
        );

        let non_finite_function = FunctionInterval::new(0.0, 1.0, |_| f64::NAN).unwrap();
        let function =
            IntervalFunction::from_interval(non_finite_function, |values| values[0], 0.0).unwrap();
        assert_eq!(
            function.evaluate(0.5),
            Err(FunctionIntervalError::NonFiniteFunctionResult)
        );

        let ordinary = FunctionInterval::new(0.0, 1.0, |_| 1.0).unwrap();
        let function = IntervalFunction::from_interval(ordinary, |_| f64::INFINITY, 0.0).unwrap();
        assert_eq!(
            function.evaluate(0.5),
            Err(FunctionIntervalError::NonFiniteCombinerResult)
        );
    }

    #[test]
    fn interval_function_rejects_non_finite_default() {
        assert_eq!(
            IntervalFunction::new([], |values: &[f64]| values.iter().sum(), f64::NAN).err(),
            Some(FunctionIntervalError::NonFiniteDefault)
        );
    }
}
