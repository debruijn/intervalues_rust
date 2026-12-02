# intervalues
Efficient combining of (valued) intervals of numbers for various applications.

## Installing

```sh
$ cargo add intervalues
```

Alternatively, you can edit your `Cargo.toml` directly and run `cargo update`:

```toml
[dependencies]
intervalues = "0.3.1"
```

## Getting started

A simple example to show how two valued intervals can be combined. In this case, one interval is on the interval [0, 2]
with a value of 1, and the other interval is on the interval [1, 3] with a value of 2. The result of combining is three
intervals: [0, 1] with a value of 1, [1, 2] with a value of 3, and [2, 3] with a value of 2. (Note that for now the 
distinction between open and closed intervals is ignored.)

```rust
use intervalues::{combine_intervals, Interval, IntervalCollection};

// Two intervals, from 0 to 2 with value 1 and 1 to 3 with value 2
let input: Vec<[i64; 3]> = vec![[0, 2, 1], [1, 3, 2]];
let input = input.iter()
    .map(|x| Interval::new(x[0], x[1], x[2]))
    .collect();
let out: IntervalCollection<i64, i64> = combine_intervals(input);

assert_eq!(
    out.to_vec(),
    vec![
        Interval::new(0, 1, 1),
        Interval::new(1, 2, 3),
        Interval::new(2, 3, 2),
    ]
);
```

`IntervalCollection` also supports overlap-aware filters and containment
queries. `total_length()` sums each stored span separately, while
`total_value()` weights spans by their values:

```rust
use intervalues::{Interval, IntervalCollection};

let collection = IntervalCollection::from_vec(vec![
    Interval::new(0, 2, 1),
    Interval::new(1, 3, 2),
]);
assert_eq!(collection.total_length(), 4);
assert_eq!(collection.find_all_containing_num(1).len(), 2);
assert_eq!(collection.filter_by_range(Interval::new(3, 4, 0)).len(), 1);
```

For closed numeric coverage, `IntervalSet` normalizes overlapping and touching
ranges and supports set operations. Since closed intervals cannot encode open
subtraction boundaries, a difference retains those boundary points:

```rust
use intervalues::{BaseInterval, IntervalSet};

let coverage = IntervalSet::new([BaseInterval::new(0.0, 3.0)]).unwrap();
let exclusion = IntervalSet::new([BaseInterval::new(1.0, 2.0)]).unwrap();
assert_eq!(
    coverage.difference(&exclusion).segments(),
    &[BaseInterval::new(0.0, 1.0), BaseInterval::new(2.0, 3.0)]
);
```

Numeric valued and unvalued intervals can be clamped, split at interior
coordinates, compared for border contact, and measured for distance:

```rust
use intervalues::{BaseInterval, Interval};

let interval = Interval::new(0, 10, 2);
assert_eq!(interval.clamp(12).unwrap(), 10);
assert_eq!(
    interval.split_at([7, 3]).unwrap(),
    vec![
        Interval::new(0, 3, 2),
        Interval::new(3, 7, 2),
        Interval::new(7, 10, 2),
    ]
);
assert_eq!(
    BaseInterval::new(0, 2).distance_to(&BaseInterval::new(5, 8)),
    Ok(3.0)
);
```

Continuous datetime intervals provide the same clamping, splitting,
disjointness, and border checks. Aware datetimes are compared by instant, and
operations reject mixing naive and aware coordinates.

Numeric and datetime discrete runs can be clamped to the nearest represented
point (ties choose the lower point), split at coordinate boundaries, and
checked for step-aware border contact.

For numeric discrete coordinates, `NumericDiscreteSet` ignores run values,
checks membership exactly, and recompresses intersections and differences:

```rust
use intervalues::{NumericDiscreteInterval, NumericDiscreteSet};

let every_point =
    NumericDiscreteSet::from_intervals([NumericDiscreteInterval::new(0, 5, 1, 7).unwrap()])
        .unwrap();
let every_other =
    NumericDiscreteSet::from_intervals([NumericDiscreteInterval::new(0, 3, 2, 99).unwrap()])
        .unwrap();
let difference = every_point.difference(&every_other).unwrap();
let symmetric_difference = every_point.symmetric_difference(&every_other).unwrap();
assert_eq!(difference.intervals()[0].start(), 1);
assert_eq!(difference.intervals()[0].point_count(), 2);
assert_eq!(difference.intervals()[0].step(), 2);
assert_eq!(symmetric_difference, difference);
```

For datetime-discrete coordinates, aware values are matched by instant across
timezone representations, while each compact result run retains its starting
timezone:

```rust
use chrono::{FixedOffset, TimeDelta, TimeZone};
use intervalues::{
    DateTimeCoordinate, DateTimeDiscreteInterval, DateTimeDiscreteSet,
};

let new_york = DateTimeDiscreteSet::from_intervals([
    DateTimeDiscreteInterval::new(
        DateTimeCoordinate::Iana(
            chrono_tz::America::New_York
                .with_ymd_and_hms(2024, 1, 1, 0, 0, 0)
                .unwrap(),
        ),
        3,
        TimeDelta::hours(1),
        (),
    )
    .unwrap(),
])
.unwrap();
let utc_five = DateTimeCoordinate::FixedOffset(
    FixedOffset::east_opt(0)
        .unwrap()
        .with_ymd_and_hms(2024, 1, 1, 5, 0, 0)
        .unwrap(),
);
assert!(new_york.contains(&utc_five).unwrap());
```

Both discrete set types provide `symmetric_difference`; datetime sets compare
aware coordinates by instant and reject incompatible naive/aware inputs.

Continuous datetime intervals retain their timezone and use elapsed time when
measuring or combining spans:

```rust
use chrono::TimeZone;
use intervalues::{
    combine_datetime_intervals_meter, DateTimeCoordinate, DateTimeInterval,
};

let start = DateTimeCoordinate::Iana(
    chrono_tz::America::New_York
        .with_ymd_and_hms(2024, 3, 10, 1, 30, 0)
        .unwrap(),
);
let stop = DateTimeCoordinate::Iana(
    chrono_tz::America::New_York
        .with_ymd_and_hms(2024, 3, 10, 3, 30, 0)
        .unwrap(),
);
let interval = DateTimeInterval::new(start, stop, 2.0).unwrap();
assert_eq!(interval.elapsed(), chrono::TimeDelta::hours(1));

let meter = combine_datetime_intervals_meter(vec![interval]).unwrap();
let query = DateTimeCoordinate::Iana(
    chrono_tz::America::New_York
        .with_ymd_and_hms(2024, 3, 10, 3, 0, 0)
        .unwrap(),
);
assert_eq!(meter.get_value(&query).unwrap(), 2.0);
```

Numeric continuous, datetime continuous, and both discrete collection types
provide measure-weighted meter statistics and threshold-region queries. Without
a domain, statistics use represented support only; an explicit domain makes
uncovered coordinates contribute zero. Continuous measure is span width or
elapsed time, while discrete measure counts each distinct represented
coordinate once. Tied modes are returned in ascending order. `regions_at_least`
only returns represented regions; `regions_below` can also include uncovered
domain regions when zero is below the threshold.

```rust
use intervalues::{BaseInterval, Interval, IntervalCollection};

let meter = IntervalCollection::from_vec(vec![
    Interval::new(0, 2, 2.0),
    Interval::new(4, 6, 4.0),
]);
assert_eq!(meter.average_value(None), Ok(3.0));
assert_eq!(meter.average_value(Some(BaseInterval::new(0, 6))), Ok(2.0));
assert_eq!(
    meter.regions_at_least(3.0).unwrap().segments(),
    &[BaseInterval::new(4, 6)]
);
assert_eq!(
    meter
        .regions_below(3.0, Some(BaseInterval::new(0, 6)))
        .unwrap()
        .segments(),
    &[BaseInterval::new(0, 4)]
);
```

Datetime continuous analytics accept `Option<DateTimeInterval<()>>` as their
domain; discrete analytics accept the corresponding numeric or datetime
discrete run with a unit value. Naive and timezone-aware datetime domains
cannot be mixed. Empty support without a domain, zero-measure continuous
domains, and non-finite thresholds or meter values return
`MeterAnalyticsError`.

Piecewise numeric functions can be evaluated at a coordinate and combine all
matching intervals in insertion order, including both sides of a shared
inclusive boundary:

```rust
use intervalues::{FunctionInterval, IntervalFunction};

let profile = IntervalFunction::new(
    [
        FunctionInterval::new(0.0, 2.0, |x| x).unwrap(),
        FunctionInterval::new(1.0, 3.0, |x| 10.0 - x).unwrap(),
    ],
    |values| values.iter().sum(),
    0.0,
)
.unwrap();

assert_eq!(profile.evaluate(1.0), Ok(10.0));
assert_eq!(profile.evaluate(4.0), Ok(0.0));
```

For replacement-oriented mappings, `IntervalMap` uses half-open ranges,
preserves defaults only for uncovered coordinates, and merges adjacent equal
payloads:

```rust
use intervalues::IntervalMap;

let mut map = IntervalMap::<i64, &str>::new(Some("off"));
map.assign(0, 10, "available").unwrap();
map.assign(3, 5, "maintenance").unwrap();

assert_eq!(map.get(&4).unwrap(), Some(&"maintenance"));
assert_eq!(map.get(&5).unwrap(), Some(&"available"));
assert_eq!(map.get(&10).unwrap(), Some(&"off"));
```

For layered overrides, `PriorityIntervalMap` resolves the highest-priority
explicit coverage first; gaps in a higher-priority source fall through to
lower-priority sources:

```rust
use intervalues::{IntervalMap, PriorityIntervalMap, SharedIntervalMap, TiePolicy};
use std::{cell::RefCell, rc::Rc};

let base: SharedIntervalMap<i64, &str> = Rc::new(RefCell::new(IntervalMap::default()));
base.borrow_mut().assign(0, 10, "available").unwrap();
let override_map: SharedIntervalMap<i64, &str> =
    Rc::new(RefCell::new(IntervalMap::default()));
override_map
    .borrow_mut()
    .assign(3, 5, "maintenance")
    .unwrap();

let mut resolver =
    PriorityIntervalMap::<i64, &str>::new(Some("off"), TiePolicy::First);
resolver.add_interval_map(base, 1.0, None).unwrap();
resolver.add_interval_map(override_map, 2.0, None).unwrap();

assert_eq!(resolver.lookup(&4).unwrap(), Some("maintenance"));
assert_eq!(resolver.lookup(&6).unwrap(), Some("available"));
assert_eq!(resolver.lookup(&10).unwrap(), Some("off"));
```

Probability distributions use separate continuous-density and discrete-mass
types. A PDF normalizes interval weights by weighted length; a PMF converts
discrete runs to normalized point masses:

```rust
use intervalues::{Interval, IntervalPdf, IntervalPmf, NumericDiscreteInterval};

let pdf = IntervalPdf::new([
    Interval::new(0.0, 1.0, 1.0),
    Interval::new(2.0, 4.0, 2.0),
])
.unwrap();
assert!((pdf.probability_between(0.0, 1.0).unwrap() - 0.2).abs() < 1e-12);
assert_eq!(pdf.mean().unwrap(), 2.5);

let run = NumericDiscreteInterval::new(0_i64, 3, 1_i64, 1.0).unwrap();
let pmf = IntervalPmf::from_discrete_intervals(&[run]).unwrap();
assert!((pmf.mass_at(1.0).unwrap() - 1.0 / 3.0).abs() < 1e-12);
```

Both distributions support quantiles and sampling with a caller-provided
`rand` RNG; PDFs also expose moments, credible intervals, and highest-density
regions. PDFs can also be mixed, conditioned to a range, and compared using
Kolmogorov, Wasserstein-1, total variation, overlap, Hellinger,
Jensen-Shannon, and directed KL measures:

```rust
use intervalues::{BaseInterval, IntervalPdf};

let first = IntervalPdf::from_base_intervals([BaseInterval::new(0.0, 2.0)]).unwrap();
let second = IntervalPdf::from_base_intervals([BaseInterval::new(1.0, 3.0)]).unwrap();
assert!((first.wasserstein_distance(&second).unwrap() - 1.0).abs() < 1e-12);
assert!((first.total_variation_distance(&second).unwrap() - 0.5).abs() < 1e-12);

let mixture = IntervalPdf::mixture(&[first, second], Some(&[3.0, 1.0])).unwrap();
assert!((mixture.total_mass() - 1.0).abs() < 1e-12);
```

Sample diagnostics include the empirical one-sample CDF distance and
Monte-Carlo-calibrated one- and two-sample KS tests. Pass an RNG explicitly
for reproducible simulations; the goodness-of-fit test assumes the PDF was
specified independently of the observations:

```rust
use intervalues::{BaseInterval, IntervalPdf};
use rand::{rngs::StdRng, SeedableRng};

let pdf = IntervalPdf::from_base_intervals([BaseInterval::new(0.0, 1.0)]).unwrap();
let samples = [0.25, 0.5, 0.75];
assert!((pdf.empirical_cdf_distance(&samples).unwrap() - 0.25).abs() < 1e-12);

let mut rng = StdRng::seed_from_u64(42);
let (statistic, p_value) = pdf.goodness_of_fit_test(&samples, 999, &mut rng).unwrap();
assert!((statistic - 0.25).abs() < 1e-12);
assert!((0.001..=1.0).contains(&p_value));

let (two_sample_statistic, _) =
    IntervalPdf::two_sample_ks_test(&[0.0, 0.0, 1.0], &[0.0, 1.0, 1.0], 99, &mut rng).unwrap();
assert!((two_sample_statistic - 1.0 / 3.0).abs() < 1e-12);
```

The repository also includes a large, deterministic demonstration of supported
numeric types. Run it from a checkout with `cargo run --example demo`.
The lookup benchmark can be run with
`cargo run --release --example benchmark_lookup`.

Note that the input can be anything that implements the Num trait (and some other sensible traits). This package has
been tested with the standard library integer variable types (isize, usize, i32, etc) and also with 
rust_decimal::Decimal and intfloat::IntFloat. Standard library floats are not supported due to not being Hashable, but 
can be converted to Decimal and IntFloat.

Also note that the variable types used for the interval bounds and for the value/count don't have to be of the same
type, e.g. one can do `Interval::new(5, 10, Decimal::from(12.3))`.

See the [docs](https://docs.rs/intervalues/) for more functions and details. Feel free to open an issue in case some
things are unclear.

## Motivation & goal
This package is the Rust implementation of the Python package [intervalues](https://github.com/debruijn/intervalues).
The Python package contains organizational functionality around a core interval combination algorithm. In order to
explore speeding up this algorithm, this Rust implementation has been started. For now, the main goal is on coming to 
a stable implementation for the most important parts of the Python package, but if there are other ideas, then please
let me know!

## Development and maintenance

The crate supports Rust 1.83.0 and stable; CI builds and tests both. Stable
also runs formatting and Clippy checks. See
[repository maintenance](docs/maintenance.md) for branch, mirror, and runner
conventions, and [releasing](docs/releasing.md) for validation and manual
publication instructions.

## License
Licensed under either of Apache License, Version 2.0 or MIT license at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in this crate by you, as 
defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.
