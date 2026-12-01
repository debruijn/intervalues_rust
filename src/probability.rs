use crate::{BaseInterval, Interval, NumericDiscreteInterval};
use num_traits::{Num, ToPrimitive};
use rand::Rng;
use std::fmt;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// An error returned while constructing or querying a probability distribution.
pub enum ProbabilityError {
    /// A probability distribution needs at least one input segment or point.
    EmptyDistribution,
    /// Bounds or coordinates must be finite and ordered.
    InvalidBounds,
    /// Weights and masses must be finite and non-negative.
    InvalidWeight,
    /// The distribution must have finite, positive total mass.
    InvalidTotalMass,
    /// A probability must be finite and in the supported range.
    InvalidProbability,
    /// A range must have non-NaN, non-reversed bounds.
    InvalidRange,
    /// A calculated statistic is outside the representable floating-point range.
    NonFiniteResult,
}

impl fmt::Display for ProbabilityError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            Self::EmptyDistribution => "a probability distribution cannot be empty",
            Self::InvalidBounds => "distribution bounds must be finite and have positive length",
            Self::InvalidWeight => "distribution weights must be finite and non-negative",
            Self::InvalidTotalMass => "distribution must have finite, positive total mass",
            Self::InvalidProbability => "probability must be finite and in the supported range",
            Self::InvalidRange => "range bounds must not be NaN or reversed",
            Self::NonFiniteResult => "distribution calculation produced a non-finite result",
        };
        f.write_str(message)
    }
}

impl std::error::Error for ProbabilityError {}

#[derive(Clone, Copy, Debug, PartialEq)]
/// A positive-length constant-density part of a normalized PDF.
pub struct PdfSegment {
    start: f64,
    stop: f64,
    density: f64,
}

impl PdfSegment {
    /// Return the inclusive lower coordinate of this segment.
    pub fn start(&self) -> f64 {
        self.start
    }

    /// Return the upper coordinate of this segment.
    pub fn stop(&self) -> f64 {
        self.stop
    }

    /// Return the probability density on this segment.
    pub fn density(&self) -> f64 {
        self.density
    }

    /// Return this segment's probability mass.
    pub fn mass(&self) -> f64 {
        self.density * (self.stop - self.start)
    }
}

#[derive(Clone, Debug, PartialEq)]
/// A normalized, piecewise-constant continuous probability density.
///
/// Input interval values are non-negative relative density weights. Overlapping
/// intervals add density, and the result is normalized to total mass one.
///
/// ```
/// use intervalues::{Interval, IntervalPdf};
///
/// let pdf = IntervalPdf::new([
///     Interval::new(0.0, 1.0, 1.0),
///     Interval::new(2.0, 4.0, 2.0),
/// ]).unwrap();
/// assert!((pdf.probability_between(0.0, 1.0).unwrap() - 0.2).abs() < 1e-12);
/// ```
pub struct IntervalPdf {
    segments: Vec<PdfSegment>,
}

impl IntervalPdf {
    /// Create a normalized PDF from valued continuous intervals.
    ///
    /// Intervals may overlap; their weights add on overlapping portions.
    pub fn new(
        intervals: impl IntoIterator<Item = Interval<f64, f64>>,
    ) -> Result<Self, ProbabilityError> {
        let intervals: Vec<_> = intervals.into_iter().collect();
        if intervals.is_empty() {
            return Err(ProbabilityError::EmptyDistribution);
        }

        let mut boundaries = Vec::with_capacity(intervals.len() * 2);
        for interval in &intervals {
            let start = interval.get_lb();
            let stop = interval.get_ub();
            let weight = interval.get_value();
            let width = stop - start;
            if !start.is_finite() || !stop.is_finite() || !width.is_finite() || width <= 0.0 {
                return Err(ProbabilityError::InvalidBounds);
            }
            if !weight.is_finite() || weight < 0.0 {
                return Err(ProbabilityError::InvalidWeight);
            }
            boundaries.extend([start, stop]);
        }

        boundaries.sort_by(f64::total_cmp);
        boundaries.dedup_by(|left, right| *left == *right);

        let mut raw_segments: Vec<PdfSegment> = Vec::new();
        for bounds in boundaries.windows(2) {
            let (start, stop) = (bounds[0], bounds[1]);
            let mut density = 0.0;
            for interval in &intervals {
                if interval.get_lb() <= start && interval.get_ub() >= stop {
                    density += interval.get_value();
                    if !density.is_finite() {
                        return Err(ProbabilityError::InvalidTotalMass);
                    }
                }
            }
            if density == 0.0 {
                continue;
            }

            if let Some(previous) = raw_segments.last_mut() {
                if previous.stop == start && previous.density == density {
                    previous.stop = stop;
                    continue;
                }
            }
            raw_segments.push(PdfSegment {
                start,
                stop,
                density,
            });
        }

        let total = compensated_sum(raw_segments.iter().map(PdfSegment::mass))
            .filter(|total| total.is_finite() && *total > 0.0)
            .ok_or(ProbabilityError::InvalidTotalMass)?;
        for segment in &mut raw_segments {
            segment.density /= total;
            if !segment.density.is_finite() || segment.density <= 0.0 {
                return Err(ProbabilityError::InvalidTotalMass);
            }
        }
        if raw_segments.is_empty() {
            return Err(ProbabilityError::InvalidTotalMass);
        }

        Ok(Self {
            segments: raw_segments,
        })
    }

    /// Create a normalized PDF from unvalued intervals with unit weights.
    pub fn from_base_intervals(
        intervals: impl IntoIterator<Item = BaseInterval<f64>>,
    ) -> Result<Self, ProbabilityError> {
        Self::new(
            intervals
                .into_iter()
                .map(|interval| Interval::new(interval.get_lb(), interval.get_ub(), 1.0)),
        )
    }

    /// Borrow the normalized, non-overlapping density segments.
    pub fn segments(&self) -> &[PdfSegment] {
        &self.segments
    }

    /// Return the total probability mass, which is one for a valid PDF.
    pub fn total_mass(&self) -> f64 {
        1.0
    }

    /// Return the probability at or below `coordinate`.
    pub fn cumulative(&self, coordinate: f64) -> Result<f64, ProbabilityError> {
        if coordinate.is_nan() {
            return Err(ProbabilityError::InvalidBounds);
        }
        let mass = compensated_sum(self.segments.iter().filter_map(|segment| {
            if coordinate <= segment.start {
                None
            } else {
                let stop = coordinate.min(segment.stop);
                Some(segment.density * (stop - segment.start))
            }
        }))
        .ok_or(ProbabilityError::NonFiniteResult)?;
        Ok(mass.clamp(0.0, 1.0))
    }

    /// Return the probability mass in `[start, stop]`, clipped to the support.
    pub fn probability_between(&self, start: f64, stop: f64) -> Result<f64, ProbabilityError> {
        if start.is_nan() || stop.is_nan() || stop < start {
            return Err(ProbabilityError::InvalidRange);
        }
        if start == stop {
            return Ok(0.0);
        }
        Ok((self.cumulative(stop)? - self.cumulative(start)?).max(0.0))
    }

    /// Return the density at `coordinate`; gaps and points outside support have density zero.
    ///
    /// At a shared boundary the segment to the right supplies the density. The
    /// rightmost support endpoint uses the final segment's density.
    pub fn density_at(&self, coordinate: f64) -> Result<f64, ProbabilityError> {
        if coordinate.is_nan() {
            return Err(ProbabilityError::InvalidBounds);
        }
        if let Some(segment) = self
            .segments
            .iter()
            .find(|segment| segment.start <= coordinate && coordinate < segment.stop)
        {
            return Ok(segment.density);
        }
        if self
            .segments
            .last()
            .is_some_and(|segment| coordinate == segment.stop)
        {
            return Ok(self.segments.last().expect("last segment exists").density);
        }
        Ok(0.0)
    }

    /// Return the probability of a value strictly greater than `coordinate`.
    pub fn survival(&self, coordinate: f64) -> Result<f64, ProbabilityError> {
        Ok(1.0 - self.cumulative(coordinate)?)
    }

    /// Return the expected coordinate.
    pub fn mean(&self) -> Result<f64, ProbabilityError> {
        let terms = self.segments.iter().map(|segment| {
            let width = segment.stop - segment.start;
            let center = segment.start / 2.0 + segment.stop / 2.0;
            segment.density * width * center
        });
        compensated_sum(terms)
            .filter(|mean| mean.is_finite())
            .ok_or(ProbabilityError::NonFiniteResult)
    }

    /// Return the variance.
    pub fn variance(&self) -> Result<f64, ProbabilityError> {
        let mean = self.mean()?;
        let terms = self.segments.iter().map(|segment| {
            let width = segment.stop - segment.start;
            let center = segment.start / 2.0 + segment.stop / 2.0;
            segment.mass() * ((center - mean).powi(2) + width.powi(2) / 12.0)
        });
        compensated_sum(terms)
            .filter(|variance| variance.is_finite() && *variance >= 0.0)
            .ok_or(ProbabilityError::NonFiniteResult)
    }

    /// Return the standard deviation.
    pub fn standard_deviation(&self) -> Result<f64, ProbabilityError> {
        Ok(self.variance()?.sqrt())
    }

    /// Return the coordinate at cumulative probability `probability`.
    pub fn quantile(&self, probability: f64) -> Result<f64, ProbabilityError> {
        validate_probability(probability, true)?;
        if probability == 0.0 {
            return Ok(self.segments[0].start);
        }
        if probability == 1.0 {
            return Ok(self.segments.last().expect("PDF has segments").stop);
        }

        let mut cumulative = 0.0;
        for segment in &self.segments {
            let next = cumulative + segment.mass();
            if probability <= next {
                let coordinate =
                    segment.start + (probability - cumulative).max(0.0) / segment.density;
                if coordinate.is_finite() {
                    return Ok(coordinate.min(segment.stop));
                }
                return Err(ProbabilityError::NonFiniteResult);
            }
            cumulative = next;
        }
        Ok(self.segments.last().expect("PDF has segments").stop)
    }

    /// Return the equal-tailed interval containing `level` probability.
    pub fn credible_interval(&self, level: f64) -> Result<(f64, f64), ProbabilityError> {
        if !level.is_finite() || !(0.0..1.0).contains(&level) {
            return Err(ProbabilityError::InvalidProbability);
        }
        let tail = (1.0 - level) / 2.0;
        Ok((self.quantile(tail)?, self.quantile(1.0 - tail)?))
    }

    /// Return a highest-density region, which may contain disjoint intervals.
    ///
    /// Equal-density ties are processed from left to right. If the requested
    /// mass cuts through a segment, a centered portion of that segment is used.
    pub fn highest_density_region(
        &self,
        probability: f64,
    ) -> Result<Vec<BaseInterval<f64>>, ProbabilityError> {
        if !probability.is_finite() || probability <= 0.0 || probability > 1.0 {
            return Err(ProbabilityError::InvalidProbability);
        }
        let mut segments: Vec<_> = self.segments.iter().collect();
        segments.sort_by(|left, right| {
            right
                .density
                .total_cmp(&left.density)
                .then_with(|| left.start.total_cmp(&right.start))
        });

        let mut remaining = probability;
        let mut selected = Vec::new();
        for segment in segments {
            let mass = segment.mass();
            let tolerance = 1e-15_f64.max(mass.abs() * 1e-12);
            if remaining >= mass || (remaining - mass).abs() <= tolerance {
                selected.push(BaseInterval::new(segment.start, segment.stop));
                remaining = (remaining - mass).max(0.0);
                if remaining == 0.0 {
                    break;
                }
            } else {
                let length = remaining / segment.density;
                let margin = (segment.stop - segment.start - length) / 2.0;
                selected.push(BaseInterval::new(
                    segment.start + margin,
                    segment.stop - margin,
                ));
                break;
            }
        }
        selected.sort_by(|left, right| left.get_lb().total_cmp(&right.get_lb()));
        Ok(selected)
    }

    /// Draw `count` samples using a caller-provided random number generator.
    pub fn sample<R: Rng + ?Sized>(&self, count: usize, rng: &mut R) -> Vec<f64> {
        (0..count)
            .map(|_| {
                self.quantile(rng.random())
                    .expect("random sample probability is valid")
            })
            .collect()
    }
}

#[derive(Clone, Debug, PartialEq)]
/// A normalized probability mass function over finite numeric points.
pub struct IntervalPmf {
    points: Vec<(f64, f64)>,
}

impl IntervalPmf {
    /// Create a normalized PMF from `(coordinate, unnormalized_mass)` pairs.
    pub fn from_points(
        points: impl IntoIterator<Item = (f64, f64)>,
    ) -> Result<Self, ProbabilityError> {
        let mut points: Vec<_> = points.into_iter().collect();
        if points.is_empty() {
            return Err(ProbabilityError::EmptyDistribution);
        }
        for (coordinate, mass) in &points {
            if !coordinate.is_finite() {
                return Err(ProbabilityError::InvalidBounds);
            }
            if !mass.is_finite() || *mass < 0.0 {
                return Err(ProbabilityError::InvalidWeight);
            }
        }
        points.sort_by(|left, right| left.0.total_cmp(&right.0));

        let mut combined: Vec<(f64, f64)> = Vec::with_capacity(points.len());
        for (coordinate, mass) in points {
            if let Some((last_coordinate, last_mass)) = combined.last_mut() {
                if *last_coordinate == coordinate {
                    *last_mass += mass;
                    if !last_mass.is_finite() {
                        return Err(ProbabilityError::InvalidTotalMass);
                    }
                    continue;
                }
            }
            combined.push((coordinate, mass));
        }

        let total = compensated_sum(combined.iter().map(|(_, mass)| *mass))
            .filter(|total| total.is_finite() && *total > 0.0)
            .ok_or(ProbabilityError::InvalidTotalMass)?;
        combined.retain(|(_, mass)| *mass > 0.0);
        for (_, mass) in &mut combined {
            *mass /= total;
        }
        Ok(Self { points: combined })
    }

    /// Convert numeric discrete runs into a normalized PMF.
    ///
    /// Coordinates and values are converted to `f64`, matching the
    /// distribution API. Overlapping runs add their mass at shared points.
    pub fn from_discrete_intervals<T, U>(
        intervals: &[NumericDiscreteInterval<T, U>],
    ) -> Result<Self, ProbabilityError>
    where
        T: Num + Copy + PartialOrd + ToPrimitive,
        U: ToPrimitive,
    {
        if intervals.is_empty() {
            return Err(ProbabilityError::EmptyDistribution);
        }
        let mut points = Vec::new();
        for interval in intervals {
            let start = interval
                .start()
                .to_f64()
                .ok_or(ProbabilityError::InvalidBounds)?;
            let step = interval
                .step()
                .to_f64()
                .ok_or(ProbabilityError::InvalidBounds)?;
            let mass = interval
                .value()
                .to_f64()
                .ok_or(ProbabilityError::InvalidWeight)?;
            if !start.is_finite() || !step.is_finite() {
                return Err(ProbabilityError::InvalidBounds);
            }
            if !mass.is_finite() || mass < 0.0 {
                return Err(ProbabilityError::InvalidWeight);
            }
            for index in 0..interval.point_count() {
                let coordinate = start + step * index as f64;
                if !coordinate.is_finite() {
                    return Err(ProbabilityError::InvalidBounds);
                }
                points.push((coordinate, mass));
            }
        }
        Self::from_points(points)
    }

    /// Borrow the sorted `(coordinate, normalized_mass)` pairs.
    pub fn items(&self) -> &[(f64, f64)] {
        &self.points
    }

    /// Return the number of positive-mass support points.
    pub fn len(&self) -> usize {
        self.points.len()
    }

    /// Return whether the distribution has no support points.
    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }

    /// Return the total probability mass, which is one for a valid PMF.
    pub fn total_mass(&self) -> f64 {
        1.0
    }

    /// Return the point mass at an exact coordinate.
    pub fn mass_at(&self, coordinate: f64) -> Result<f64, ProbabilityError> {
        if coordinate.is_nan() {
            return Err(ProbabilityError::InvalidBounds);
        }
        Ok(self
            .points
            .binary_search_by(|(point, _)| {
                point.partial_cmp(&coordinate).expect("finite coordinate")
            })
            .map(|index| self.points[index].1)
            .unwrap_or(0.0))
    }

    /// Return the probability of a value less than or equal to `coordinate`.
    pub fn cumulative(&self, coordinate: f64) -> Result<f64, ProbabilityError> {
        if coordinate.is_nan() {
            return Err(ProbabilityError::InvalidBounds);
        }
        let mass = compensated_sum(
            self.points
                .iter()
                .take_while(|(point, _)| *point <= coordinate)
                .map(|(_, mass)| *mass),
        )
        .ok_or(ProbabilityError::NonFiniteResult)?;
        Ok(mass.clamp(0.0, 1.0))
    }

    /// Return the smallest support point whose cumulative mass reaches `probability`.
    pub fn inverse_cumulative(&self, probability: f64) -> Result<f64, ProbabilityError> {
        validate_probability(probability, true)?;
        if probability == 0.0 {
            return Ok(self.points[0].0);
        }
        let mut cumulative = 0.0;
        for (point, mass) in &self.points {
            cumulative += mass;
            if probability <= cumulative {
                return Ok(*point);
            }
        }
        Ok(self.points.last().expect("PMF has support").0)
    }

    /// Draw `count` samples using a caller-provided random number generator.
    pub fn sample<R: Rng + ?Sized>(&self, count: usize, rng: &mut R) -> Vec<f64> {
        (0..count)
            .map(|_| {
                self.inverse_cumulative(rng.random())
                    .expect("random sample probability is valid")
            })
            .collect()
    }
}

fn validate_probability(probability: f64, allow_one: bool) -> Result<(), ProbabilityError> {
    let upper_valid = if allow_one {
        probability <= 1.0
    } else {
        probability < 1.0
    };
    if probability.is_finite() && probability >= 0.0 && upper_valid {
        Ok(())
    } else {
        Err(ProbabilityError::InvalidProbability)
    }
}

fn compensated_sum(values: impl IntoIterator<Item = f64>) -> Option<f64> {
    let (mut sum, mut correction) = (0.0, 0.0);
    for value in values {
        if !value.is_finite() {
            return None;
        }
        let adjusted = value - correction;
        let next = sum + adjusted;
        correction = (next - sum) - adjusted;
        sum = next;
    }
    sum.is_finite().then_some(sum)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DiscreteIntervalError;
    use rand::rngs::StdRng;
    use rand::SeedableRng;

    fn close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-12,
            "{actual} differs from {expected}"
        );
    }

    #[test]
    fn pdf_normalizes_weighted_segments_and_sums_overlaps() {
        let pdf =
            IntervalPdf::new([Interval::new(0.0, 2.0, 1.0), Interval::new(1.0, 3.0, 1.0)]).unwrap();

        assert_eq!(pdf.segments().len(), 3);
        close(pdf.density_at(0.5).unwrap(), 0.25);
        close(pdf.density_at(1.5).unwrap(), 0.5);
        close(pdf.density_at(2.5).unwrap(), 0.25);
        close(pdf.total_mass(), 1.0);
    }

    #[test]
    fn pdf_queries_handle_gaps_boundaries_and_infinite_queries() {
        let pdf =
            IntervalPdf::new([Interval::new(1.0, 2.0, 1.0), Interval::new(4.0, 6.0, 2.0)]).unwrap();

        close(pdf.cumulative(f64::NEG_INFINITY).unwrap(), 0.0);
        close(pdf.cumulative(3.0).unwrap(), 0.2);
        close(pdf.cumulative(f64::INFINITY).unwrap(), 1.0);
        close(pdf.probability_between(1.5, 5.0).unwrap(), 0.5);
        close(pdf.density_at(2.0).unwrap(), 0.0);
        close(pdf.density_at(4.0).unwrap(), 0.4);
        close(pdf.density_at(6.0).unwrap(), 0.4);
        close(pdf.survival(3.0).unwrap(), 0.8);
        assert_eq!(
            pdf.probability_between(2.0, 1.0),
            Err(ProbabilityError::InvalidRange)
        );
        assert_eq!(
            pdf.cumulative(f64::NAN),
            Err(ProbabilityError::InvalidBounds)
        );
    }

    #[test]
    fn pdf_moments_quantiles_and_credible_interval_match_uniform_distribution() {
        let pdf = IntervalPdf::from_base_intervals([BaseInterval::new(2.0, 6.0)]).unwrap();

        close(pdf.mean().unwrap(), 4.0);
        close(pdf.variance().unwrap(), 4.0 / 3.0);
        close(pdf.standard_deviation().unwrap(), (4.0_f64 / 3.0).sqrt());
        close(pdf.quantile(0.25).unwrap(), 3.0);
        close(pdf.quantile(0.5).unwrap(), 4.0);
        assert_eq!(pdf.credible_interval(0.5).unwrap(), (3.0, 5.0));
        assert_eq!(
            pdf.quantile(f64::NAN),
            Err(ProbabilityError::InvalidProbability)
        );
    }

    #[test]
    fn pdf_weighted_gaps_have_correct_moments_and_quantiles() {
        let pdf =
            IntervalPdf::new([Interval::new(0.0, 1.0, 1.0), Interval::new(2.0, 4.0, 2.0)]).unwrap();

        close(pdf.mean().unwrap(), 2.5);
        close(pdf.variance().unwrap(), 77.0 / 60.0);
        close(pdf.quantile(0.6).unwrap(), 3.0);
        close(pdf.quantile(0.5).unwrap(), 2.75);
        let interval = pdf.credible_interval(0.8).unwrap();
        close(interval.0, 0.5);
        close(interval.1, 3.75);
    }

    #[test]
    fn highest_density_region_can_be_disjoint_and_trims_tied_density_centered() {
        let pdf =
            IntervalPdf::new([Interval::new(0.0, 1.0, 2.0), Interval::new(2.0, 4.0, 1.0)]).unwrap();
        let region = pdf.highest_density_region(0.75).unwrap();
        assert_eq!(
            region
                .iter()
                .map(|interval| (interval.get_lb(), interval.get_ub()))
                .collect::<Vec<_>>(),
            vec![(0.0, 1.0), (2.5, 3.5)]
        );

        let tied = IntervalPdf::from_base_intervals([
            BaseInterval::new(0.0, 1.0),
            BaseInterval::new(2.0, 3.0),
        ])
        .unwrap();
        let region = tied.highest_density_region(0.25).unwrap();
        assert_eq!((region[0].get_lb(), region[0].get_ub()), (0.25, 0.75));
    }

    #[test]
    fn pdf_and_pmf_sampling_are_seeded_and_stay_on_support() {
        let pdf = IntervalPdf::from_base_intervals([
            BaseInterval::new(0.0, 1.0),
            BaseInterval::new(2.0, 4.0),
        ])
        .unwrap();
        let mut first_rng = StdRng::seed_from_u64(42);
        let mut second_rng = StdRng::seed_from_u64(42);
        let first = pdf.sample(100, &mut first_rng);
        assert_eq!(first, pdf.sample(100, &mut second_rng));
        assert!(first
            .iter()
            .all(|sample| { (0.0..=1.0).contains(sample) || (2.0..=4.0).contains(sample) }));

        let pmf = IntervalPmf::from_points([(0.0, 1.0), (2.0, 1.0)]).unwrap();
        let mut first_rng = StdRng::seed_from_u64(9);
        let mut second_rng = StdRng::seed_from_u64(9);
        let first = pmf.sample(50, &mut first_rng);
        assert_eq!(first, pmf.sample(50, &mut second_rng));
        assert!(first.iter().all(|point| *point == 0.0 || *point == 2.0));
    }

    #[test]
    fn pmf_converts_discrete_runs_and_normalizes_overlap_mass() {
        let first = NumericDiscreteInterval::new(0_i64, 3, 1_i64, 1.0).unwrap();
        let second = NumericDiscreteInterval::new(2_i64, 3, 1_i64, 3.0).unwrap();
        let pmf = IntervalPmf::from_discrete_intervals(&[first, second]).unwrap();

        assert_eq!(
            pmf.items(),
            &[
                (0.0, 1.0 / 12.0),
                (1.0, 1.0 / 12.0),
                (2.0, 4.0 / 12.0),
                (3.0, 3.0 / 12.0),
                (4.0, 3.0 / 12.0)
            ]
        );
        close(pmf.mass_at(2.0).unwrap(), 4.0 / 12.0);
        close(pmf.cumulative(1.0).unwrap(), 2.0 / 12.0);
        assert_eq!(pmf.inverse_cumulative(2.0 / 12.0).unwrap(), 1.0);
        assert_eq!(pmf.inverse_cumulative(1.0).unwrap(), 4.0);
        assert_eq!(pmf.mass_at(5.0).unwrap(), 0.0);
        assert_eq!(
            pmf.inverse_cumulative(f64::NAN),
            Err(ProbabilityError::InvalidProbability)
        );
    }

    #[test]
    fn probability_distributions_reject_empty_invalid_and_zero_mass_inputs() {
        assert_eq!(
            IntervalPdf::new(Vec::new()),
            Err(ProbabilityError::EmptyDistribution)
        );
        assert_eq!(
            IntervalPdf::new([Interval::new(0.0, 1.0, -1.0)]),
            Err(ProbabilityError::InvalidWeight)
        );
        assert_eq!(
            IntervalPdf::new([Interval::new(0.0, 1.0, 0.0)]),
            Err(ProbabilityError::InvalidTotalMass)
        );
        assert_eq!(
            IntervalPdf::new([Interval::new(0.0, 1.0, f64::NAN)]),
            Err(ProbabilityError::InvalidWeight)
        );
        assert_eq!(
            IntervalPdf::new([Interval::new(0.0, f64::INFINITY, 1.0)]),
            Err(ProbabilityError::InvalidBounds)
        );
        assert_eq!(
            IntervalPmf::from_points([]),
            Err(ProbabilityError::EmptyDistribution)
        );
        assert_eq!(
            IntervalPmf::from_points([(0.0, 0.0)]),
            Err(ProbabilityError::InvalidTotalMass)
        );
        assert_eq!(
            IntervalPmf::from_points([(0.0, f64::INFINITY)]),
            Err(ProbabilityError::InvalidWeight)
        );
        let signed_zero = IntervalPmf::from_points([(-0.0, 1.0), (0.0, 2.0)]).unwrap();
        assert_eq!(signed_zero.len(), 1);
        close(signed_zero.mass_at(0.0).unwrap(), 1.0);
        assert!(matches!(
            NumericDiscreteInterval::new(0_i64, 0, 1_i64, 1.0),
            Err(DiscreteIntervalError::InvalidCount)
        ));
    }
}
