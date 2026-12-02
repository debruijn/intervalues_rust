# Changelog

Notable changes to this project are documented here. Historical entries for
published versions 0.1.0 through 0.3.1 were reconstructed retrospectively from
Cargo.toml version bumps and the commits leading up to each release. The
repository history available for this review contains no release tags.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project follows
[Semantic Versioning](https://semver.org/spec/v2.0.0.html). Published versions
are listed on [crates.io](https://crates.io/crates/intervalues/versions).

## [Unreleased]

### Added

- Add measure-weighted meter statistics and threshold regions to numeric and
  datetime continuous and discrete collections, including explicit-domain
  zero-fill semantics and normalized datetime-continuous region sets.

## [0.4.0] - 2026-12-02

### Added

- Add continuous datetime intervals, timezone conversion, and datetime meter,
  counter, and set combiners.
- Add bounded function intervals and piecewise function evaluation.
- Add generic interval maps with replacement, reset, lookup, resolution, and
  map-combination operations.
- Add live priority-map resolution with configurable ties, nested sources,
  provenance, active regions, and independent snapshots.
- Add normalized continuous `IntervalPdf` and discrete `IntervalPmf`
  foundations with probability queries, summaries, quantiles, and sampling.
- Add PDF mixtures, conditioning, aligned comparison segments, quantile and
  stochastic-dominance comparisons, and exact distance/divergence measures.
- Add empirical CDF distance, one-sample goodness-of-fit simulation, and
  two-sample KS permutation testing with reproducible caller-supplied RNGs.
- Add interval collection span totals, containment queries, and coordinate /
  range filters.
- Add numeric interval clamping, splitting, distance, disjointness, and border
  helpers for valued and unvalued intervals.
- Add datetime interval clamping, splitting, disjointness, and border helpers
  with instant-based aware-coordinate comparison.
- Add nearest-point clamping, boundary splitting, and step-aware borders to
  numeric and datetime discrete intervals.
- Add normalized continuous numeric `IntervalSet` union, intersection,
  difference, symmetric difference, clipping, and coverage predicates.
- Add numeric `NumericDiscreteSet` union, exact membership, intersection,
  difference, and symmetric difference across arithmetic runs with differing
  steps.
- Add `DateTimeDiscreteSet` operations with instant-based aware-coordinate
  matching, timezone-preserving compact results, naive/aware validation, and
  symmetric difference.
- Add `IntervalCollection::get_values()` for order-preserving batch lookup,
  with a sweep fast path for sorted queries.
- Add a reproducible benchmark example for sparse and dense interval
  combination workloads.
- Add a deterministic example for the supported numeric types.
- Add generated reference tests for interval combination and regression
  coverage for collection edge cases.

### Changed

- Move the million-interval demo out of the default binary path and scope
  `rand` to development targets.
- Sort `IntervalCollection::from_vec()` by lower bound, preserving input order
  for equal lower bounds.
- Change empty collection bound accessors to return `Option`.
- Change `get_value_of_interval_by_parts()` to return `Result`, reporting
  zero-valued queries explicitly.
- Upgrade `itertools` from 0.13 to 0.15.
- Upgrade `intfloat` from 0.1.0 to the published 0.2.0.
- Raise the supported Rust minimum from Rust 1.71 to 1.83.
- Upgrade `defaultmap` from 0.6 to 0.7.
- Refresh the Cargo lockfile using the Rust 1.83-aware resolver.
- Upgrade the demo's `rand` dependency to 0.9; its seeded input sequence
  differs from the previous version.
- Simplify numeric finiteness checking using the new minimum's `Option` API.

### Fixed

- Make empty collection accessors and display safe.
- Correct `get_value_of_interval_by_parts()` to split and clip covered pieces,
  preserve first-match precedence for overlaps, and omit uncovered or
  zero-valued pieces.
- Return the maximum upper bound for collections with overlapping intervals.
- Fix and verify the README quick-start example.

### Removed

- Remove the unused `counter` dependency.

## [0.3.1] - 2024-10-12

### Added

- Add direct set combination with `combine_as_set()`.
- Support the external `intfloat::IntFloat` numeric type.
- Add `to_f32()` conversions for decimal- and `IntFloat`-based intervals.
- Add `Debug` and `Display` formatting and expand API documentation.

### Changed

- Separate valued `Interval` and valueless `BaseInterval` types.

## [0.3.0] - 2024-10-10

### Added

- Add generic interval and collection APIs based on `num_traits`.
- Add `IntervalCollection` helpers for querying values, checking coverage,
  measuring total value, and exporting results as sets or counters.
- Add CI workflows, tests, and dual MIT/Apache licensing.

### Changed

- Replace the earlier integer-array and map-oriented API with generic interval
  types and collection results.

## [0.2.0] - 2024-10-03

### Added

- Add separate combiners for valued and unvalued integer intervals.
- Add experimental float-bound combination helpers using decimal-backed
  endpoint ordering.
- Add a README with installation and usage examples.

## [0.1.0] - 2024-10-03

### Added

- Initial release of the valued integer-interval combination prototype.
