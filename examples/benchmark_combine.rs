//! Reproducible combination benchmarks.
//!
//! Run with `cargo run --release --example benchmark_combine`.

use intervalues::{combine_intervals, Interval};
use std::hint::black_box;
use std::time::{Duration, Instant};

const SIZES: [usize; 3] = [1_000, 10_000, 50_000];
const SAMPLES: usize = 7;

fn sparse_inputs(size: usize) -> Vec<(i64, i64, i64)> {
    (0..size)
        .map(|index| {
            let start = (index as i64) * 2;
            (start, start + 1, 1)
        })
        .collect()
}

fn dense_inputs(size: usize) -> Vec<(i64, i64, i64)> {
    (0..size)
        .map(|index| {
            let start = index as i64;
            (start, start + size as i64, 1)
        })
        .collect()
}

fn median(mut durations: Vec<Duration>) -> Duration {
    durations.sort_unstable();
    durations[durations.len() / 2]
}

fn benchmark_case(name: &str, size: usize, build: fn(usize) -> Vec<(i64, i64, i64)>) {
    let started = Instant::now();
    let raw_inputs = build(size);
    let raw_setup = started.elapsed();

    let started = Instant::now();
    let inputs: Vec<Interval<i64, i64>> = raw_inputs
        .iter()
        .map(|&(start, stop, value)| Interval::new(start, stop, value))
        .collect();
    let conversion = started.elapsed();

    let warmup = inputs.clone();
    black_box(combine_intervals(warmup).len());

    let mut clone_samples = Vec::with_capacity(SAMPLES);
    for _ in 0..SAMPLES {
        let started = Instant::now();
        black_box(inputs.clone());
        clone_samples.push(started.elapsed());
    }

    let mut combine_samples = Vec::with_capacity(SAMPLES);
    let mut output_segments = 0;
    for _ in 0..SAMPLES {
        let owned_inputs = inputs.clone();
        let started = Instant::now();
        let output = combine_intervals(black_box(owned_inputs));
        combine_samples.push(started.elapsed());
        output_segments = black_box(output.len());
    }

    println!(
        "{name:>12} n={size:>6} output={output_segments:>6} \
         raw_setup={:>8.3}ms conversion={:>8.3}ms clone_median={:>8.3}ms \
         combine_median={:>8.3}ms",
        raw_setup.as_secs_f64() * 1_000.0,
        conversion.as_secs_f64() * 1_000.0,
        median(clone_samples).as_secs_f64() * 1_000.0,
        median(combine_samples).as_secs_f64() * 1_000.0,
    );
}

fn main() {
    println!(
        "Combination benchmark: {SAMPLES} samples after one warm-up; \
         setup, conversion, cloning, and combination are timed separately."
    );
    for size in SIZES {
        benchmark_case("sparse", size, sparse_inputs);
        benchmark_case("dense", size, dense_inputs);
    }
}
