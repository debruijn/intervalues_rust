//! Compare linear collection lookup with binary lookup on sorted, disjoint intervals.
//!
//! Run with `cargo run --release --example benchmark_lookup`.

use intervalues::{Interval, IntervalCollection};
use std::hint::black_box;
use std::time::{Duration, Instant};

const SIZES: [usize; 4] = [128, 1_000, 10_000, 50_000];
const QUERY_COUNT: usize = 2_048;
const SAMPLES: usize = 7;

fn median(mut durations: Vec<Duration>) -> Duration {
    durations.sort_unstable();
    durations[durations.len() / 2]
}

fn linear_checksum(intervals: &[Interval<i64, i64>], queries: &[i64]) -> i64 {
    queries.iter().fold(0, |sum, &query| {
        sum + intervals
            .iter()
            .find(|interval| interval.contains(query))
            .map_or(0, |interval| interval.get_value())
    })
}

fn collection_checksum(collection: &IntervalCollection<i64, i64>, queries: &[i64]) -> i64 {
    queries
        .iter()
        .fold(0, |sum, &query| sum + collection.get_value(query))
}

fn benchmark_case(size: usize) {
    let started = Instant::now();
    let intervals: Vec<_> = (0..size)
        .map(|index| {
            let lb = index as i64 * 3;
            Interval::new(lb, lb + 1, index as i64 + 1)
        })
        .collect();
    let collection = IntervalCollection::from_vec(intervals);
    let construction = started.elapsed();
    let intervals = collection.to_vec();
    let query_limit = size as i64 * 3 + 1;
    let queries: Vec<_> = (0..QUERY_COUNT)
        .map(|index| (index as i64 * 7_919) % query_limit)
        .collect();

    let expected = linear_checksum(&intervals, &queries);
    assert_eq!(collection_checksum(&collection, &queries), expected);

    black_box(linear_checksum(&intervals, &queries));
    black_box(collection_checksum(&collection, &queries));

    let mut linear_samples = Vec::with_capacity(SAMPLES);
    for _ in 0..SAMPLES {
        let started = Instant::now();
        black_box(linear_checksum(black_box(&intervals), black_box(&queries)));
        linear_samples.push(started.elapsed());
    }

    let mut collection_samples = Vec::with_capacity(SAMPLES);
    for _ in 0..SAMPLES {
        let started = Instant::now();
        black_box(collection_checksum(
            black_box(&collection),
            black_box(&queries),
        ));
        collection_samples.push(started.elapsed());
    }

    let linear = median(linear_samples);
    let collection_lookup = median(collection_samples);
    println!(
        "n={size:>6} queries={QUERY_COUNT:>5} build={:>8.3}ms \
         linear={:>8.3}ms collection={:>8.3}ms speedup={:.1}x checksum={expected}",
        construction.as_secs_f64() * 1_000.0,
        linear.as_secs_f64() * 1_000.0,
        collection_lookup.as_secs_f64() * 1_000.0,
        linear.as_secs_f64() / collection_lookup.as_secs_f64(),
    );
}

fn main() {
    println!(
        "Lookup benchmark: {SAMPLES} samples after one warm-up; \
         queries and construction are excluded from lookup timings."
    );
    for size in SIZES {
        benchmark_case(size);
    }
}
