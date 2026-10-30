# Changelog

Notable changes to this project are documented here.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project follows [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- Add a reproducible benchmark example for sparse and dense interval
  combination workloads.
- Add generated reference tests for interval combination and regression
  coverage for collection edge cases.

### Changed

- Sort `IntervalCollection::from_vec()` by lower bound, preserving input order
  for equal lower bounds.
- Return `Option` from empty collection bound accessors.
- Return a typed error from `get_value_of_interval_by_parts()` when the query
  value is zero.

### Fixed

- Make empty collection accessors and display safe.
- Correct `get_value_of_interval_by_parts()` to split and clip covered pieces,
  preserve first-match precedence for overlaps, and omit uncovered or
  zero-valued pieces.
- Return the maximum upper bound for collections with overlapping intervals.
- Fix and verify the README quick-start example.
