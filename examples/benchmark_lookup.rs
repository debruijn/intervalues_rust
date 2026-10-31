//! Compare linear, scalar, and batched lookup on sorted, disjoint intervals.
//!
//! Run with `cargo run --release --example benchmark_lookup`.

use intervalues::{Interval, IntervalCollection};
use std::hint::black_box;
use std::time::{Duration, Instant};

const SIZES: [usize; 4] = [128, 1_000, 10_000, 50_000];
const QUERY_COUNT: usize = 2_048;
const BATCH_QUERY_COUNTS: [usize; 4] = [32, 512, 2_048, 16_384];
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

fn benchmark_batch_case(collection: &IntervalCollection<i64, i64>, size: usize) {
    let query_limit = size as i64 * 3 + 1;
    for query_count in BATCH_QUERY_COUNTS {
        let mut unsorted_queries: Vec<_> = (0..query_count)
            .map(|index| (index as i64 * 7_919) % query_limit)
            .collect();
        let mut sorted_queries = unsorted_queries.clone();
        sorted_queries.sort_unstable();
        if query_count > 1 {
            unsorted_queries.rotate_left(query_count / 3);
        }

        for (order, queries) in [
            ("sorted", sorted_queries.as_slice()),
            ("unsorted", unsorted_queries.as_slice()),
        ] {
            let expected: Vec<_> = queries
                .iter()
                .map(|&query| collection.get_value(query))
                .collect();
            assert_eq!(collection.get_values(queries), expected);

            black_box(
                queries
                    .iter()
                    .map(|&query| collection.get_value(query))
                    .collect::<Vec<_>>(),
            );
            black_box(collection.get_values(queries));

            let mut repeated_samples = Vec::with_capacity(SAMPLES);
            for _ in 0..SAMPLES {
                let started = Instant::now();
                black_box(
                    black_box(queries)
                        .iter()
                        .map(|&query| collection.get_value(query))
                        .collect::<Vec<_>>(),
                );
                repeated_samples.push(started.elapsed());
            }

            let mut batch_samples = Vec::with_capacity(SAMPLES);
            for _ in 0..SAMPLES {
                let started = Instant::now();
                black_box(collection.get_values(black_box(queries)));
                batch_samples.push(started.elapsed());
            }

            let repeated = median(repeated_samples);
            let batch = median(batch_samples);
            println!(
                "batch n={size:>6} queries={query_count:>5} order={order:<8} \
                 repeated={:>8.3}us batch={:>8.3}us speedup={:.2}x",
                repeated.as_secs_f64() * 1_000_000.0,
                batch.as_secs_f64() * 1_000_000.0,
                repeated.as_secs_f64() / batch.as_secs_f64(),
            );
        }
    }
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
    benchmark_batch_case(&collection, size);
}

fn main() {
    println!(
        "Lookup benchmark: {SAMPLES} samples after one warm-up; \
         query generation and construction are excluded from lookup timings."
    );
    for size in SIZES {
        benchmark_case(size);
    }
}
