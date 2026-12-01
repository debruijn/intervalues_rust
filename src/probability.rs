use crate::{BaseInterval, Interval, NumericDiscreteInterval};
use num_traits::{Num, ToPrimitive};
use rand::seq::SliceRandom;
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
    /// Mixture weights must have one entry per component.
    WeightCountMismatch,
    /// Conditioning retained no probability mass.
    ZeroProbabilityRange,
    /// An empirical diagnostic requires at least one observation per sample.
    EmptySamples,
    /// Sample observations must be finite.
    InvalidSample,
    /// A simulation or permutation count must be positive.
    InvalidSimulationCount,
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
            Self::WeightCountMismatch => "mixture weights must match the number of PDFs",
            Self::ZeroProbabilityRange => "conditioning range has zero probability",
            Self::EmptySamples => "samples must not be empty",
            Self::InvalidSample => "sample observations must be finite",
            Self::InvalidSimulationCount => "simulation count must be positive",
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

/// Aligned `(start, stop, density_self, density_other, cdf_self, cdf_other)` data.
pub type PdfComparisonSegment = (f64, f64, f64, f64, f64, f64);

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

    /// Return a weighted mixture of normalized PDFs.
    ///
    /// Omitted weights assign equal weight to each component. Finite
    /// non-negative weights are scaled before combining to avoid overflow;
    /// at least one weight must be positive.
    pub fn mixture(
        distributions: &[Self],
        weights: Option<&[f64]>,
    ) -> Result<Self, ProbabilityError> {
        if distributions.is_empty() {
            return Err(ProbabilityError::EmptyDistribution);
        }
        let weights = match weights {
            Some(weights) if weights.len() != distributions.len() => {
                return Err(ProbabilityError::WeightCountMismatch);
            }
            Some(weights) => weights.to_vec(),
            None => vec![1.0; distributions.len()],
        };
        if weights
            .iter()
            .any(|weight| !weight.is_finite() || *weight < 0.0)
        {
            return Err(ProbabilityError::InvalidWeight);
        }
        let scale = weights.iter().copied().fold(0.0_f64, f64::max);
        if scale == 0.0 {
            return Err(ProbabilityError::InvalidTotalMass);
        }

        let intervals = distributions
            .iter()
            .zip(weights)
            .filter(|(_, weight)| *weight > 0.0)
            .flat_map(|(pdf, weight)| {
                let weight = weight / scale;
                pdf.segments.iter().map(move |segment| {
                    Interval::new(segment.start, segment.stop, segment.density * weight)
                })
            });
        Self::new(intervals)
    }

    /// Return this PDF conditioned to lie within `[start, stop]`.
    ///
    /// Infinite bounds are allowed; NaN, reversed, equal, and zero-probability
    /// ranges are rejected.
    pub fn condition(&self, start: f64, stop: f64) -> Result<Self, ProbabilityError> {
        if start.is_nan() || stop.is_nan() || stop < start {
            return Err(ProbabilityError::InvalidRange);
        }
        if start == stop {
            return Err(ProbabilityError::ZeroProbabilityRange);
        }

        let intervals: Vec<_> = self
            .segments
            .iter()
            .filter_map(|segment| {
                let clipped_start = segment.start.max(start);
                let clipped_stop = segment.stop.min(stop);
                (clipped_start < clipped_stop)
                    .then(|| Interval::new(clipped_start, clipped_stop, segment.density))
            })
            .collect();
        if intervals.is_empty() {
            return Err(ProbabilityError::ZeroProbabilityRange);
        }
        Self::new(intervals).map_err(|error| {
            if error == ProbabilityError::InvalidTotalMass {
                ProbabilityError::ZeroProbabilityRange
            } else {
                error
            }
        })
    }

    /// Return aligned density and CDF values over the combined support.
    ///
    /// Tuples have the shape `(start, stop, density_self, density_other,
    /// cdf_self_at_start, cdf_other_at_start)`. Gaps inside the combined
    /// support are included; regions outside both supports are omitted.
    pub fn comparison_segments(
        &self,
        other: &Self,
    ) -> Result<Vec<PdfComparisonSegment>, ProbabilityError> {
        self.aligned_density_segments(other)?
            .into_iter()
            .map(|(start, stop, density_self, density_other)| {
                Ok((
                    start,
                    stop,
                    density_self,
                    density_other,
                    self.cumulative(start)?,
                    other.cumulative(start)?,
                ))
            })
            .collect()
    }

    /// Return quantile differences `(p, Q_self(p) - Q_other(p))`.
    pub fn quantile_difference(
        &self,
        other: &Self,
        probabilities: &[f64],
    ) -> Result<Vec<(f64, f64)>, ProbabilityError> {
        for &probability in probabilities {
            validate_probability(probability, true)?;
        }
        probabilities
            .iter()
            .map(|&probability| {
                Ok((
                    probability,
                    self.quantile(probability)? - other.quantile(probability)?,
                ))
            })
            .collect()
    }

    /// Return whether `self` is first-order stochastically no larger than `other`.
    ///
    /// Strict dominance additionally requires a strictly greater CDF at some
    /// support boundary.
    pub fn first_order_stochastically_dominates(
        &self,
        other: &Self,
        strict: bool,
    ) -> Result<bool, ProbabilityError> {
        let segments = self.aligned_density_segments(other)?;
        let mut differences = Vec::with_capacity(segments.len() * 2);
        for (start, stop, _, _) in segments {
            differences.push(self.cumulative(start)? - other.cumulative(start)?);
            differences.push(self.cumulative(stop)? - other.cumulative(stop)?);
        }
        let dominates = differences.iter().all(|difference| *difference >= -1e-12);
        Ok(dominates && (!strict || differences.iter().any(|difference| *difference > 1e-12)))
    }

    /// Return the Kolmogorov distance, the maximum absolute CDF difference.
    pub fn kolmogorov_distance(&self, other: &Self) -> Result<f64, ProbabilityError> {
        let segments = self.aligned_density_segments(other)?;
        let mut distance = 0.0_f64;
        for (start, stop, _, _) in segments {
            distance = distance
                .max((self.cumulative(start)? - other.cumulative(start)?).abs())
                .max((self.cumulative(stop)? - other.cumulative(stop)?).abs());
        }
        Ok(distance)
    }

    /// Return the exact one-dimensional Wasserstein-1 distance.
    pub fn wasserstein_distance(&self, other: &Self) -> Result<f64, ProbabilityError> {
        let areas = self
            .aligned_density_segments(other)?
            .into_iter()
            .map(|(start, stop, _, _)| {
                let left = self.cumulative(start)? - other.cumulative(start)?;
                let right = self.cumulative(stop)? - other.cumulative(stop)?;
                let width = stop - start;
                let (left_abs, right_abs) = (left.abs(), right.abs());
                let area = if left * right < 0.0 {
                    width * (left_abs.powi(2) + right_abs.powi(2)) / (2.0 * (left_abs + right_abs))
                } else {
                    width * (left_abs + right_abs) / 2.0
                };
                Ok(area)
            })
            .collect::<Result<Vec<_>, ProbabilityError>>()?;
        compensated_sum(areas)
            .filter(|distance| *distance >= 0.0)
            .ok_or(ProbabilityError::NonFiniteResult)
    }

    /// Return one half of the integrated absolute density difference.
    pub fn total_variation_distance(&self, other: &Self) -> Result<f64, ProbabilityError> {
        let areas = self
            .aligned_density_segments(other)?
            .into_iter()
            .map(|(start, stop, left, right)| (stop - start) * (left - right).abs());
        finite_nonnegative_sum(areas).map(|area| area / 2.0)
    }

    /// Return the integral of the pointwise minimum density.
    pub fn overlap_coefficient(&self, other: &Self) -> Result<f64, ProbabilityError> {
        let areas = self
            .aligned_density_segments(other)?
            .into_iter()
            .map(|(start, stop, left, right)| (stop - start) * left.min(right));
        finite_nonnegative_sum(areas)
    }

    /// Return the Hellinger distance on the conventional `[0, 1]` scale.
    pub fn hellinger_distance(&self, other: &Self) -> Result<f64, ProbabilityError> {
        let terms =
            self.aligned_density_segments(other)?
                .into_iter()
                .map(|(start, stop, left, right)| {
                    0.5 * (stop - start) * (left.sqrt() - right.sqrt()).powi(2)
                });
        Ok(finite_nonnegative_sum(terms)?.sqrt())
    }

    /// Return the symmetric Jensen-Shannon divergence in natural-log units.
    pub fn jensen_shannon_divergence(&self, other: &Self) -> Result<f64, ProbabilityError> {
        let terms = self.aligned_density_segments(other)?.into_iter().flat_map(
            |(start, stop, left, right)| {
                let midpoint = left / 2.0 + right / 2.0;
                let width = stop - start;
                [
                    (left > 0.0).then(|| 0.5 * width * left * (left.ln() - midpoint.ln())),
                    (right > 0.0).then(|| 0.5 * width * right * (right.ln() - midpoint.ln())),
                ]
                .into_iter()
                .flatten()
            },
        );
        compensated_sum(terms)
            .map(|divergence| divergence.max(0.0))
            .ok_or(ProbabilityError::NonFiniteResult)
    }

    /// Return the directed Kullback-Leibler divergence `D_KL(self || other)`.
    ///
    /// Returns infinity when `other` has zero density over positive mass in
    /// `self`.
    pub fn kl_divergence(&self, other: &Self) -> Result<f64, ProbabilityError> {
        let mut terms = Vec::new();
        for (start, stop, left, right) in self.aligned_density_segments(other)? {
            if left == 0.0 {
                continue;
            }
            if right == 0.0 {
                return Ok(f64::INFINITY);
            }
            terms.push((stop - start) * left * (left.ln() - right.ln()));
        }
        compensated_sum(terms)
            .map(|divergence| divergence.max(0.0))
            .ok_or(ProbabilityError::NonFiniteResult)
    }

    fn aligned_density_segments(
        &self,
        other: &Self,
    ) -> Result<Vec<(f64, f64, f64, f64)>, ProbabilityError> {
        let mut boundaries: Vec<_> = self
            .segments
            .iter()
            .chain(&other.segments)
            .flat_map(|segment| [segment.start, segment.stop])
            .collect();
        boundaries.sort_by(f64::total_cmp);
        boundaries.dedup_by(|left, right| *left == *right);

        boundaries
            .windows(2)
            .map(|bounds| {
                let (start, stop) = (bounds[0], bounds[1]);
                let density = |pdf: &Self| {
                    pdf.segments
                        .iter()
                        .find(|segment| segment.start <= start && segment.stop >= stop)
                        .map_or(0.0, |segment| segment.density)
                };
                Ok((start, stop, density(self), density(other)))
            })
            .collect()
    }

    /// Return the one-sample Kolmogorov-Smirnov distance from observations to this PDF.
    ///
    /// This descriptive statistic is not a p-value. For valid inference, the
    /// PDF must be specified independently of these observations.
    pub fn empirical_cdf_distance(&self, samples: &[f64]) -> Result<f64, ProbabilityError> {
        validate_samples(samples)?;
        let mut ordered = samples.to_vec();
        ordered.sort_by(f64::total_cmp);

        let size = ordered.len() as f64;
        let mut distance = 0.0_f64;
        let mut index = 0;
        while index < ordered.len() {
            let value = ordered[index];
            let mut after = index + 1;
            while after < ordered.len() && ordered[after] == value {
                after += 1;
            }
            let expected = self.cumulative(value)?;
            distance = distance
                .max((index as f64 / size - expected).abs())
                .max((after as f64 / size - expected).abs());
            index = after;
        }
        Ok(distance)
    }

    /// Return the empirical KS statistic and its Monte Carlo goodness-of-fit p-value.
    ///
    /// The null assumes this PDF was fully specified independently of the
    /// observed sample. If parameters were estimated from those observations,
    /// the fitting process must also be repeated in every simulation for a
    /// calibrated p-value.
    pub fn goodness_of_fit_test<R: Rng + ?Sized>(
        &self,
        samples: &[f64],
        simulations: usize,
        rng: &mut R,
    ) -> Result<(f64, f64), ProbabilityError> {
        validate_samples(samples)?;
        validate_simulation_count(simulations)?;
        let observed = self.empirical_cdf_distance(samples)?;
        let mut exceedances = 0_usize;
        for _ in 0..simulations {
            let simulated = self.sample(samples.len(), rng);
            if self.empirical_cdf_distance(&simulated)? >= observed {
                exceedances += 1;
            }
        }
        Ok((
            observed,
            (exceedances as f64 + 1.0) / (simulations as f64 + 1.0),
        ))
    }

    /// Return the two-sample KS statistic and its Monte Carlo permutation p-value.
    ///
    /// Under the null, pooled observations are exchangeable between the
    /// samples. The p-value uses the plus-one correction.
    pub fn two_sample_ks_test<R: Rng + ?Sized>(
        samples_a: &[f64],
        samples_b: &[f64],
        permutations: usize,
        rng: &mut R,
    ) -> Result<(f64, f64), ProbabilityError> {
        validate_samples(samples_a)?;
        validate_samples(samples_b)?;
        validate_simulation_count(permutations)?;

        let observed = two_sample_ks_statistic(samples_a, samples_b);
        let first_size = samples_a.len();
        let mut pooled: Vec<_> = samples_a.iter().chain(samples_b).copied().collect();
        let mut exceedances = 0_usize;
        for _ in 0..permutations {
            pooled.shuffle(rng);
            let statistic = two_sample_ks_statistic(&pooled[..first_size], &pooled[first_size..]);
            if statistic >= observed {
                exceedances += 1;
            }
        }
        Ok((
            observed,
            (exceedances as f64 + 1.0) / (permutations as f64 + 1.0),
        ))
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

fn finite_nonnegative_sum(values: impl IntoIterator<Item = f64>) -> Result<f64, ProbabilityError> {
    compensated_sum(values)
        .filter(|sum| *sum >= 0.0)
        .ok_or(ProbabilityError::NonFiniteResult)
}

fn validate_samples(samples: &[f64]) -> Result<(), ProbabilityError> {
    if samples.is_empty() {
        return Err(ProbabilityError::EmptySamples);
    }
    if samples.iter().any(|sample| !sample.is_finite()) {
        return Err(ProbabilityError::InvalidSample);
    }
    Ok(())
}

fn validate_simulation_count(count: usize) -> Result<(), ProbabilityError> {
    if count == 0 {
        Err(ProbabilityError::InvalidSimulationCount)
    } else {
        Ok(())
    }
}

fn two_sample_ks_statistic(samples_a: &[f64], samples_b: &[f64]) -> f64 {
    let mut ordered_a = samples_a.to_vec();
    let mut ordered_b = samples_b.to_vec();
    ordered_a.sort_by(f64::total_cmp);
    ordered_b.sort_by(f64::total_cmp);

    let (size_a, size_b) = (ordered_a.len() as f64, ordered_b.len() as f64);
    let (mut index_a, mut index_b, mut count_a, mut count_b) = (0, 0, 0, 0);
    let mut distance = 0.0_f64;
    while index_a < ordered_a.len() || index_b < ordered_b.len() {
        let value = if index_b >= ordered_b.len()
            || (index_a < ordered_a.len() && ordered_a[index_a] <= ordered_b[index_b])
        {
            ordered_a[index_a]
        } else {
            ordered_b[index_b]
        };
        let before = (count_a as f64 / size_a) - (count_b as f64 / size_b);
        while index_a < ordered_a.len() && ordered_a[index_a] == value {
            index_a += 1;
            count_a += 1;
        }
        while index_b < ordered_b.len() && ordered_b[index_b] == value {
            index_b += 1;
            count_b += 1;
        }
        let after = (count_a as f64 / size_a) - (count_b as f64 / size_b);
        distance = distance.max(before.abs()).max(after.abs());
    }
    distance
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
    fn pdf_mixture_applies_weights_and_rejects_invalid_weights() {
        let left = IntervalPdf::from_base_intervals([BaseInterval::new(0.0, 1.0)]).unwrap();
        let right = IntervalPdf::from_base_intervals([BaseInterval::new(1.0, 2.0)]).unwrap();
        let mixture =
            IntervalPdf::mixture(&[left.clone(), right.clone()], Some(&[3.0, 1.0])).unwrap();

        close(mixture.probability_between(0.0, 1.0).unwrap(), 0.75);
        close(mixture.probability_between(1.0, 2.0).unwrap(), 0.25);
        let equal = IntervalPdf::mixture(&[left.clone(), right.clone()], None).unwrap();
        close(equal.probability_between(0.0, 1.0).unwrap(), 0.5);
        close(equal.probability_between(1.0, 2.0).unwrap(), 0.5);

        assert_eq!(
            IntervalPdf::mixture(&[], None),
            Err(ProbabilityError::EmptyDistribution)
        );
        assert_eq!(
            IntervalPdf::mixture(&[left.clone(), right.clone()], Some(&[1.0])),
            Err(ProbabilityError::WeightCountMismatch)
        );
        assert_eq!(
            IntervalPdf::mixture(&[left.clone(), right.clone()], Some(&[1.0, f64::NAN])),
            Err(ProbabilityError::InvalidWeight)
        );
        assert_eq!(
            IntervalPdf::mixture(&[left.clone(), right], Some(&[0.0, 0.0])),
            Err(ProbabilityError::InvalidTotalMass)
        );
        let scaled =
            IntervalPdf::mixture(&[left.clone(), left], Some(&[f64::MAX, f64::MAX])).unwrap();
        close(scaled.total_mass(), 1.0);
    }

    #[test]
    fn pdf_conditioning_clips_support_and_renormalizes() {
        let pdf =
            IntervalPdf::new([Interval::new(0.0, 2.0, 1.0), Interval::new(4.0, 6.0, 2.0)]).unwrap();
        let conditioned = pdf.condition(1.0, 5.0).unwrap();

        assert_eq!(
            conditioned
                .segments()
                .iter()
                .map(|segment| (segment.start(), segment.stop()))
                .collect::<Vec<_>>(),
            vec![(1.0, 2.0), (4.0, 5.0)]
        );
        close(
            conditioned.probability_between(1.0, 2.0).unwrap(),
            1.0 / 3.0,
        );
        close(
            conditioned.probability_between(4.0, 5.0).unwrap(),
            2.0 / 3.0,
        );
        assert_eq!(conditioned.cumulative(f64::NEG_INFINITY).unwrap(), 0.0);
        assert_eq!(conditioned.cumulative(f64::INFINITY).unwrap(), 1.0);
        assert_eq!(
            pdf.condition(6.0, 7.0),
            Err(ProbabilityError::ZeroProbabilityRange)
        );
        assert_eq!(pdf.condition(2.0, 1.0), Err(ProbabilityError::InvalidRange));
        assert_eq!(
            pdf.condition(1.0, f64::NAN),
            Err(ProbabilityError::InvalidRange)
        );
        assert_eq!(
            pdf.condition(1.0, 1.0),
            Err(ProbabilityError::ZeroProbabilityRange)
        );
    }

    #[test]
    fn pdf_comparison_segments_cover_internal_gaps() {
        let gapped = IntervalPdf::from_base_intervals([
            BaseInterval::new(0.0, 1.0),
            BaseInterval::new(2.0, 3.0),
        ])
        .unwrap();
        let continuous = IntervalPdf::from_base_intervals([BaseInterval::new(0.0, 3.0)]).unwrap();
        let segments = gapped.comparison_segments(&continuous).unwrap();

        assert_eq!(
            segments
                .iter()
                .map(|segment| (segment.0, segment.1))
                .collect::<Vec<_>>(),
            vec![(0.0, 1.0), (1.0, 2.0), (2.0, 3.0)]
        );
        close(segments[1].2, 0.0);
        close(segments[1].3, 1.0 / 3.0);
        close(segments[1].4, 0.5);
        close(segments[1].5, 1.0 / 3.0);
    }

    #[test]
    fn pdf_comparison_metrics_match_identical_disjoint_and_overlapping_uniforms() {
        let uniform_0_1 = IntervalPdf::from_base_intervals([BaseInterval::new(0.0, 1.0)]).unwrap();
        let uniform_1_2 = IntervalPdf::from_base_intervals([BaseInterval::new(1.0, 2.0)]).unwrap();
        close(uniform_0_1.kolmogorov_distance(&uniform_0_1).unwrap(), 0.0);
        close(uniform_0_1.wasserstein_distance(&uniform_0_1).unwrap(), 0.0);
        close(
            uniform_0_1.total_variation_distance(&uniform_0_1).unwrap(),
            0.0,
        );
        close(uniform_0_1.overlap_coefficient(&uniform_0_1).unwrap(), 1.0);
        close(uniform_0_1.hellinger_distance(&uniform_0_1).unwrap(), 0.0);
        close(
            uniform_0_1.jensen_shannon_divergence(&uniform_0_1).unwrap(),
            0.0,
        );
        close(uniform_0_1.kl_divergence(&uniform_0_1).unwrap(), 0.0);

        close(uniform_0_1.kolmogorov_distance(&uniform_1_2).unwrap(), 1.0);
        close(uniform_0_1.wasserstein_distance(&uniform_1_2).unwrap(), 1.0);
        close(
            uniform_0_1.total_variation_distance(&uniform_1_2).unwrap(),
            1.0,
        );
        close(uniform_0_1.overlap_coefficient(&uniform_1_2).unwrap(), 0.0);
        close(uniform_0_1.hellinger_distance(&uniform_1_2).unwrap(), 1.0);
        close(
            uniform_0_1.jensen_shannon_divergence(&uniform_1_2).unwrap(),
            2.0_f64.ln(),
        );
        assert_eq!(uniform_0_1.kl_divergence(&uniform_1_2), Ok(f64::INFINITY));
        assert_eq!(uniform_1_2.kl_divergence(&uniform_0_1), Ok(f64::INFINITY));

        let uniform_0_2 = IntervalPdf::from_base_intervals([BaseInterval::new(0.0, 2.0)]).unwrap();
        let uniform_1_3 = IntervalPdf::from_base_intervals([BaseInterval::new(1.0, 3.0)]).unwrap();
        close(uniform_0_2.kolmogorov_distance(&uniform_1_3).unwrap(), 0.5);
        close(uniform_0_2.wasserstein_distance(&uniform_1_3).unwrap(), 1.0);
        close(
            uniform_0_2.total_variation_distance(&uniform_1_3).unwrap(),
            0.5,
        );
        close(uniform_0_2.overlap_coefficient(&uniform_1_3).unwrap(), 0.5);
        close(
            uniform_0_2.hellinger_distance(&uniform_1_3).unwrap(),
            0.5_f64.sqrt(),
        );
        close(
            uniform_0_2.jensen_shannon_divergence(&uniform_1_3).unwrap(),
            2.0_f64.ln() / 2.0,
        );
        close(
            uniform_0_1.kl_divergence(&uniform_0_2).unwrap(),
            2.0_f64.ln(),
        );
    }

    #[test]
    fn pdf_quantile_differences_and_stochastic_dominance_are_directional() {
        let left = IntervalPdf::from_base_intervals([BaseInterval::new(0.0, 1.0)]).unwrap();
        let right = IntervalPdf::from_base_intervals([BaseInterval::new(1.0, 2.0)]).unwrap();
        assert_eq!(
            left.quantile_difference(&right, &[0.25, 0.5, 0.75])
                .unwrap(),
            vec![(0.25, -1.0), (0.5, -1.0), (0.75, -1.0)]
        );
        assert!(left
            .first_order_stochastically_dominates(&right, true)
            .unwrap());
        assert!(!right
            .first_order_stochastically_dominates(&left, false)
            .unwrap());
        assert!(!left
            .first_order_stochastically_dominates(&left, true)
            .unwrap());
        assert_eq!(
            left.quantile_difference(&right, &[f64::NAN]),
            Err(ProbabilityError::InvalidProbability)
        );
    }

    #[test]
    fn empirical_cdf_distance_matches_known_and_tied_statistics() {
        let uniform = IntervalPdf::from_base_intervals([BaseInterval::new(0.0, 1.0)]).unwrap();
        close(
            uniform.empirical_cdf_distance(&[0.25, 0.5, 0.75]).unwrap(),
            0.25,
        );

        let gapped = IntervalPdf::from_base_intervals([
            BaseInterval::new(0.0, 1.0),
            BaseInterval::new(2.0, 3.0),
        ])
        .unwrap();
        close(
            gapped.empirical_cdf_distance(&[0.5, 0.5, 2.5]).unwrap(),
            5.0 / 12.0,
        );
    }

    #[test]
    fn one_sample_goodness_of_fit_is_seeded_and_uses_plus_one_correction() {
        let uniform = IntervalPdf::from_base_intervals([BaseInterval::new(0.0, 1.0)]).unwrap();
        let observations = [0.1, 0.2, 0.3, 0.4];
        let mut first_rng = StdRng::seed_from_u64(123);
        let mut second_rng = StdRng::seed_from_u64(123);

        let first = uniform
            .goodness_of_fit_test(&observations, 49, &mut first_rng)
            .unwrap();
        let second = uniform
            .goodness_of_fit_test(&observations, 49, &mut second_rng)
            .unwrap();
        assert_eq!(first, second);
        close(
            first.0,
            uniform.empirical_cdf_distance(&observations).unwrap(),
        );
        assert!((1.0 / 50.0..=1.0).contains(&first.1));
    }

    #[test]
    fn two_sample_ks_permutation_test_is_seeded_and_handles_ties() {
        let first_sample = [0.0, 0.0, 1.0];
        let second_sample = [0.0, 1.0, 1.0];
        let mut first_rng = StdRng::seed_from_u64(456);
        let mut second_rng = StdRng::seed_from_u64(456);

        let first =
            IntervalPdf::two_sample_ks_test(&first_sample, &second_sample, 99, &mut first_rng)
                .unwrap();
        let second =
            IntervalPdf::two_sample_ks_test(&first_sample, &second_sample, 99, &mut second_rng)
                .unwrap();
        assert_eq!(first, second);
        close(first.0, 1.0 / 3.0);
        assert!((1.0 / 100.0..=1.0).contains(&first.1));
    }

    #[test]
    fn sample_diagnostics_reject_empty_non_finite_samples_and_zero_iterations() {
        let uniform = IntervalPdf::from_base_intervals([BaseInterval::new(0.0, 1.0)]).unwrap();
        assert_eq!(
            uniform.empirical_cdf_distance(&[]),
            Err(ProbabilityError::EmptySamples)
        );
        assert_eq!(
            uniform.empirical_cdf_distance(&[f64::NAN]),
            Err(ProbabilityError::InvalidSample)
        );
        assert_eq!(
            uniform.empirical_cdf_distance(&[f64::INFINITY]),
            Err(ProbabilityError::InvalidSample)
        );

        let mut rng = StdRng::seed_from_u64(1);
        assert_eq!(
            uniform.goodness_of_fit_test(&[0.5], 0, &mut rng),
            Err(ProbabilityError::InvalidSimulationCount)
        );
        assert_eq!(
            uniform.goodness_of_fit_test(&[f64::NAN], 1, &mut rng),
            Err(ProbabilityError::InvalidSample)
        );
        assert_eq!(
            IntervalPdf::two_sample_ks_test(&[0.0], &[], 1, &mut rng),
            Err(ProbabilityError::EmptySamples)
        );
        assert_eq!(
            IntervalPdf::two_sample_ks_test(&[0.0], &[f64::INFINITY], 1, &mut rng),
            Err(ProbabilityError::InvalidSample)
        );
        assert_eq!(
            IntervalPdf::two_sample_ks_test(&[0.0], &[1.0], 0, &mut rng),
            Err(ProbabilityError::InvalidSimulationCount)
        );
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
