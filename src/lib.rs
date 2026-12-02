//! # Intervalues
//!
//! `intervalues` brings functionality to combine valued intervals together in an efficient manner.
//!
//! ## Getting started
//!
//! ```
//! use intervalues::{combine_intervals, Interval, IntervalCollection};
//!
//! let input: Vec<[i64; 3]> = vec![[0, 2, 1], [1, 3, 2]];
//! let intervals = input
//!     .iter()
//!     .map(|x| Interval::new(x[0], x[1], x[2]))
//!     .collect();
//! let combined: IntervalCollection<i64, i64> = combine_intervals(intervals);
//!
//! assert_eq!(
//!     combined.to_vec(),
//!     vec![
//!         Interval::new(0, 1, 1),
//!         Interval::new(1, 2, 3),
//!         Interval::new(2, 3, 2),
//!     ]
//! );
//! ```

mod base_interval;
mod combine_discrete;
mod combine_intervals;
mod datetime_collection;
mod datetime_discrete_set;
mod datetime_interval;
mod datetime_interval_set;
mod discrete_interval;
mod function_interval;
mod interval;
mod interval_collection;
mod interval_map;
mod interval_set;
mod meter_analytics;
mod numeric_discrete_set;
mod priority_interval_map;
mod probability;

pub use crate::base_interval::BaseInterval;
pub use crate::combine_discrete::{
    combine_datetime_discrete_counter, combine_datetime_discrete_meter,
    combine_datetime_discrete_set, combine_numeric_discrete_counter,
    combine_numeric_discrete_meter, combine_numeric_discrete_set,
};
pub use crate::combine_intervals::{combine_as_set, combine_intervals};
pub use crate::datetime_collection::{
    combine_datetime_intervals_counter, combine_datetime_intervals_meter,
    combine_datetime_intervals_set, DateTimeIntervalCollection,
};
pub use crate::datetime_discrete_set::DateTimeDiscreteSet;
pub use crate::datetime_interval::{DateTimeInterval, DateTimeIntervalError, DateTimeTimeZone};
pub use crate::datetime_interval_set::DateTimeIntervalSet;
pub use crate::discrete_interval::{
    DateTimeCoordinate, DateTimeDiscreteCollection, DateTimeDiscreteInterval,
    DiscreteIntervalError, NumericDiscreteCollection, NumericDiscreteInterval,
    DEFAULT_ALIGNMENT_TOLERANCE,
};
pub use crate::function_interval::{FunctionInterval, FunctionIntervalError, IntervalFunction};
pub use crate::interval::{Interval, IntervalError};
pub use crate::interval_collection::{IntervalCollection, IntervalCollectionError};
pub use crate::interval_map::{
    combine_maps, resolve_maps, IntervalMap, IntervalMapCoordinate, IntervalMapError, MapInterval,
};
pub use crate::interval_set::{IntervalSet, IntervalSetError};
pub use crate::meter_analytics::MeterAnalyticsError;
pub use crate::numeric_discrete_set::NumericDiscreteSet;
pub use crate::priority_interval_map::{
    PriorityIntervalMap, PriorityIntervalMapError, PriorityLookupResult,
    PriorityResolutionExplanation, PrioritySourceHandle, PrioritySourceMap, SharedIntervalMap,
    SharedPriorityIntervalMap, TiePolicy,
};
pub use crate::probability::{
    IntervalPdf, IntervalPmf, PdfComparisonSegment, PdfSegment, ProbabilityError,
};
