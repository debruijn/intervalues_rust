use intervalues::{combine_intervals, Interval};
use intfloat::IntFloat;
use num_traits::{Num, ToPrimitive};
use rand::{rngs::StdRng, Rng, SeedableRng};
use rust_decimal::Decimal;
use std::fmt::{Debug, Display};
use std::hash::Hash;
use std::ops::{AddAssign, SubAssign};
use std::time::Instant;

const RNG_SEED: u64 = 0x1A7E_2A15;
const INTERVAL_COUNT: usize = 1_000_000;

fn main() {
    let mut rng = StdRng::seed_from_u64(RNG_SEED);

    println!(
        "Combining {INTERVAL_COUNT} intervals in four numeric configurations \
         using seed {RNG_SEED}:"
    );

    println!("\n(1) i32 bounds and integer values");
    let input = (0..INTERVAL_COUNT)
        .map(|_| Interval::new(rng.random_range(0..10_i32), rng.random_range(0..10_i32), 1))
        .collect();
    time_combination(input);

    println!("\n(2) i32 bounds and Decimal values");
    let input = (0..INTERVAL_COUNT)
        .map(|_| {
            Interval::new(
                rng.random_range(0..10_i32),
                rng.random_range(0..10_i32),
                Decimal::from_f32_retain(1.5).unwrap(),
            )
        })
        .collect();
    time_combination(input);

    println!("\n(3) Decimal bounds and Decimal values");
    let input = (0..INTERVAL_COUNT)
        .map(|_| {
            Interval::new(
                Decimal::from_f32_retain(rng.random_range(0..10_i32).to_f32().unwrap() + 0.5)
                    .unwrap(),
                Decimal::from_f32_retain(rng.random_range(0..10_i32).to_f32().unwrap() + 0.5)
                    .unwrap(),
                Decimal::from_f32_retain(1.5).unwrap(),
            )
        })
        .collect();
    time_combination(input);

    println!("\n(4) IntFloat bounds and IntFloat values");
    let input = (0..INTERVAL_COUNT)
        .map(|_| {
            Interval::new(
                IntFloat::from(rng.random_range(0..10_i32).to_f32().unwrap() + 0.5, 1),
                IntFloat::from(rng.random_range(0..10_i32).to_f32().unwrap() + 0.5, 1),
                IntFloat::from(1.5, 1),
            )
        })
        .collect();
    time_combination(input);
}

fn time_combination<T, U>(input: Vec<Interval<T, U>>)
where
    T: Num + PartialOrd + Clone + Copy + Eq + Hash + Display + Debug,
    U: Num
        + PartialOrd
        + Default
        + AddAssign
        + SubAssign
        + Clone
        + Copy
        + ToPrimitive
        + std::iter::Sum
        + Display
        + Debug,
{
    let before = Instant::now();
    let result = combine_intervals(input);
    println!("{} in {:?}", result, before.elapsed());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeded_demo_sequence_is_reproducible() {
        let mut rng = StdRng::seed_from_u64(RNG_SEED);
        let samples: Vec<i32> = (0..20).map(|_| rng.random_range(0..10_i32)).collect();
        assert_eq!(
            samples,
            [0, 2, 1, 0, 5, 8, 0, 6, 6, 2, 9, 6, 8, 3, 5, 8, 2, 1, 8, 0]
        );
    }
}
