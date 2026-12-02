use crate::{DateTimeIntervalError, DiscreteIntervalError};
use std::fmt;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// An error returned by meter statistics and threshold-region queries.
pub enum MeterAnalyticsError {
    /// Statistics without a domain require represented support.
    EmptySupport,
    /// A statistical domain must have positive measure.
    ZeroMeasureDomain,
    /// Thresholds must be finite numbers.
    InvalidThreshold,
    /// A meter value is not a finite representable number.
    InvalidValue,
    /// A measured span is not a positive finite number.
    InvalidMeasure,
    /// A datetime query mixed naive and timezone-aware coordinates.
    MixedDateTimeAwareness,
    /// A coordinate calculation exceeded its supported range.
    CoordinateOverflow,
    /// The requested domain or interval data is invalid.
    InvalidDomain,
}

impl fmt::Display for MeterAnalyticsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            Self::EmptySupport => {
                "value statistics require non-empty support or an explicit domain"
            }
            Self::ZeroMeasureDomain => "the statistical domain must have positive measure",
            Self::InvalidThreshold => "threshold must be a finite number",
            Self::InvalidValue => "meter values must be finite representable numbers",
            Self::InvalidMeasure => "measured spans must have positive finite measure",
            Self::MixedDateTimeAwareness => "naive and timezone-aware datetimes cannot be mixed",
            Self::CoordinateOverflow => "coordinate calculation exceeds the supported range",
            Self::InvalidDomain => "the requested domain or interval data is invalid",
        };
        f.write_str(message)
    }
}

impl std::error::Error for MeterAnalyticsError {}

impl From<DiscreteIntervalError> for MeterAnalyticsError {
    fn from(error: DiscreteIntervalError) -> Self {
        match error {
            DiscreteIntervalError::MixedDateTimeAwareness => Self::MixedDateTimeAwareness,
            DiscreteIntervalError::CoordinateOverflow => Self::CoordinateOverflow,
            DiscreteIntervalError::InvalidValue => Self::InvalidValue,
            _ => Self::InvalidDomain,
        }
    }
}

impl From<DateTimeIntervalError> for MeterAnalyticsError {
    fn from(error: DateTimeIntervalError) -> Self {
        match error {
            DateTimeIntervalError::MixedAwareness => Self::MixedDateTimeAwareness,
            DateTimeIntervalError::CoordinateOverflow => Self::CoordinateOverflow,
            DateTimeIntervalError::InvalidValue => Self::InvalidValue,
            _ => Self::InvalidDomain,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct ValueStatistics {
    measures: Vec<(f64, f64)>,
    total_measure: f64,
}

impl ValueStatistics {
    pub(crate) fn from_measures(
        measures: impl IntoIterator<Item = (f64, f64)>,
    ) -> Result<Self, MeterAnalyticsError> {
        let mut grouped: Vec<(f64, f64)> = Vec::new();
        for (value, measure) in measures {
            add_measure(&mut grouped, value, measure)?;
        }

        if grouped.is_empty() {
            return Err(MeterAnalyticsError::EmptySupport);
        }
        grouped.sort_by(|left, right| left.0.total_cmp(&right.0));
        let total_measure: f64 = grouped.iter().map(|(_, measure)| measure).sum();
        if !total_measure.is_finite() || total_measure <= 0.0 {
            return Err(MeterAnalyticsError::InvalidMeasure);
        }
        Ok(Self {
            measures: grouped,
            total_measure,
        })
    }

    pub(crate) fn average(&self) -> Result<f64, MeterAnalyticsError> {
        let weighted_sum: f64 = self
            .measures
            .iter()
            .map(|(value, measure)| value * measure)
            .sum();
        if !weighted_sum.is_finite() {
            return Err(MeterAnalyticsError::InvalidValue);
        }
        Ok(weighted_sum / self.total_measure)
    }

    pub(crate) fn minimum(&self) -> f64 {
        self.measures[0].0
    }

    pub(crate) fn maximum(&self) -> f64 {
        self.measures[self.measures.len() - 1].0
    }

    pub(crate) fn median(&self) -> f64 {
        let half_measure = self.total_measure / 2.0;
        let mut cumulative = 0.0;
        for (index, (value, measure)) in self.measures.iter().enumerate() {
            cumulative += measure;
            if cumulative > half_measure {
                return *value;
            }
            if cumulative == half_measure && index + 1 < self.measures.len() {
                return value / 2.0 + self.measures[index + 1].0 / 2.0;
            }
        }
        self.maximum()
    }

    pub(crate) fn mode(&self) -> Vec<f64> {
        let greatest_measure = self
            .measures
            .iter()
            .map(|(_, measure)| *measure)
            .fold(0.0, f64::max);
        self.measures
            .iter()
            .filter_map(|(value, measure)| (*measure == greatest_measure).then_some(*value))
            .collect()
    }
}

pub(crate) fn validate_threshold(threshold: f64) -> Result<(), MeterAnalyticsError> {
    if threshold.is_finite() {
        Ok(())
    } else {
        Err(MeterAnalyticsError::InvalidThreshold)
    }
}

pub(crate) fn add_measure(
    measures: &mut Vec<(f64, f64)>,
    value: f64,
    measure: f64,
) -> Result<(), MeterAnalyticsError> {
    if !value.is_finite() {
        return Err(MeterAnalyticsError::InvalidValue);
    }
    if !measure.is_finite() || measure < 0.0 {
        return Err(MeterAnalyticsError::InvalidMeasure);
    }
    if measure == 0.0 {
        return Ok(());
    }
    if let Some((_, accumulated)) = measures.iter_mut().find(|(key, _)| *key == value) {
        *accumulated += measure;
        if !accumulated.is_finite() {
            return Err(MeterAnalyticsError::InvalidMeasure);
        }
    } else {
        measures.push((value, measure));
    }
    Ok(())
}
