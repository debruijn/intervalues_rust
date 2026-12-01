use crate::interval_map::{IntervalMap, IntervalMapCoordinate, IntervalMapError, MapInterval};
use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::HashSet;
use std::fmt;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};

static NEXT_RESOLVER_ID: AtomicU64 = AtomicU64::new(1);

/// A shared interval map that remains live after registration.
pub type SharedIntervalMap<C, Payload> = Rc<RefCell<IntervalMap<C, Payload>>>;

/// A shared priority resolver that remains live after nesting.
pub type SharedPriorityIntervalMap<C, Payload, TieKey = String> =
    Rc<RefCell<PriorityIntervalMap<C, Payload, TieKey>>>;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
/// Unique identity for one source registration.
pub struct PrioritySourceHandle {
    resolver_id: u64,
    source_id: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// Policy for sources with equal numeric priority.
pub enum TiePolicy {
    /// Reject duplicate priorities.
    Error,
    /// Prefer the source registered first.
    First,
    /// Prefer the source registered last.
    Last,
    /// Prefer the source with the greatest tie-break key; registration order
    /// breaks equal-key ties.
    Key,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// Errors raised by priority-map registration, validation, or lookup.
pub enum PriorityIntervalMapError {
    /// A priority or tie-break key must be finite.
    InvalidPriority,
    /// The resolver's `Error` tie policy requires unique priorities.
    DuplicatePriority,
    /// The `Key` tie policy requires a tie-break key for every source.
    MissingTieBreakKey,
    /// Tie-break keys are only accepted with the `Key` policy.
    UnexpectedTieBreakKey,
    /// Nested priority resolvers cannot contain a cycle.
    ResolverCycle,
    /// A handle is not registered with this resolver.
    InvalidHandle,
    /// A shared map is already borrowed mutably by another operation.
    BorrowConflict,
    /// Source maps use incompatible coordinate domains.
    IncompatibleCoordinateDomain,
    /// An underlying interval-map operation failed.
    IntervalMap(IntervalMapError),
}

impl fmt::Display for PriorityIntervalMapError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            Self::InvalidPriority => "priority and tie-break keys must be finite",
            Self::DuplicatePriority => "priority values must be unique when tie policy is Error",
            Self::MissingTieBreakKey => "tie-break key is required with the Key policy",
            Self::UnexpectedTieBreakKey => "tie-break keys are only supported with the Key policy",
            Self::ResolverCycle => "adding this resolver would create a cycle",
            Self::InvalidHandle => "source handle is not registered with this resolver",
            Self::BorrowConflict => "a shared source is currently mutably borrowed",
            Self::IncompatibleCoordinateDomain => {
                "source maps must use the same numeric/datetime domain"
            }
            Self::IntervalMap(error) => return error.fmt(f),
        };
        f.write_str(message)
    }
}

impl std::error::Error for PriorityIntervalMapError {}

impl From<IntervalMapError> for PriorityIntervalMapError {
    fn from(error: IntervalMapError) -> Self {
        Self::IntervalMap(error)
    }
}

/// A direct interval map or a nested live resolver used as a priority source.
pub enum PrioritySourceMap<C, Payload, TieKey = String> {
    /// A shared mutable interval map.
    Interval(SharedIntervalMap<C, Payload>),
    /// A shared mutable priority resolver.
    Resolver(SharedPriorityIntervalMap<C, Payload, TieKey>),
}

impl<C, Payload, TieKey> Clone for PrioritySourceMap<C, Payload, TieKey> {
    fn clone(&self) -> Self {
        match self {
            Self::Interval(map) => Self::Interval(Rc::clone(map)),
            Self::Resolver(resolver) => Self::Resolver(Rc::clone(resolver)),
        }
    }
}

struct Source<C, Payload, TieKey> {
    handle: PrioritySourceHandle,
    source_map: PrioritySourceMap<C, Payload, TieKey>,
    priority: f64,
    tie_break_key: Option<TieKey>,
    order: u64,
}

impl<C, Payload, TieKey: Clone> Clone for Source<C, Payload, TieKey> {
    fn clone(&self) -> Self {
        Self {
            handle: self.handle,
            source_map: self.source_map.clone(),
            priority: self.priority,
            tie_break_key: self.tie_break_key.clone(),
            order: self.order,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
/// Resolved payload and the source metadata responsible for it.
pub struct PriorityLookupResult<Payload> {
    /// Explicit payload or configured default.
    pub value: Option<Payload>,
    /// Winning registration, or `None` when the resolver default was used.
    pub source: Option<PrioritySourceHandle>,
    /// Winning priority, or `None` when the resolver default was used.
    pub priority: Option<f64>,
}

impl<Payload> PriorityLookupResult<Payload> {
    /// Return whether no explicit source covered the coordinate.
    pub fn used_default(&self) -> bool {
        self.source.is_none()
    }
}

#[derive(Clone, Debug, PartialEq)]
/// Resolution result and higher-precedence sources skipped as gaps.
pub struct PriorityResolutionExplanation<C, Payload> {
    /// The coordinate that was resolved.
    pub coordinate: C,
    /// Explicit payload or resolver default.
    pub value: Option<Payload>,
    /// Winning registration, or `None` when the resolver default was used.
    pub source: Option<PrioritySourceHandle>,
    /// Winning priority, or `None` when the resolver default was used.
    pub priority: Option<f64>,
    /// Higher-precedence sources that did not cover the coordinate.
    pub uncovered_sources: Vec<PrioritySourceHandle>,
}

impl<C, Payload> PriorityResolutionExplanation<C, Payload> {
    /// Return whether no explicit source covered the coordinate.
    pub fn used_default(&self) -> bool {
        self.source.is_none()
    }
}

/// Resolve live interval maps by numeric priority.
///
/// Larger finite priorities win. Registered maps and nested resolvers remain
/// live through their [`Rc<RefCell<_>>`](Rc) handles. Defaults in source maps
/// never mask lower-priority explicit coverage.
pub struct PriorityIntervalMap<C = f64, Payload = (), TieKey = String> {
    id: u64,
    next_source_id: u64,
    default: Option<Payload>,
    tie_policy: TiePolicy,
    sources: Vec<Source<C, Payload, TieKey>>,
}

impl<C, Payload, TieKey> PriorityIntervalMap<C, Payload, TieKey>
where
    C: IntervalMapCoordinate,
    Payload: Clone + PartialEq,
    TieKey: Ord + Clone,
{
    /// Create an empty resolver with an optional default and tie policy.
    pub fn new(default: Option<Payload>, tie_policy: TiePolicy) -> Self {
        Self {
            id: NEXT_RESOLVER_ID.fetch_add(1, AtomicOrdering::Relaxed),
            next_source_id: 0,
            default,
            tie_policy,
            sources: Vec::new(),
        }
    }

    /// Return the configured resolver default.
    pub fn default_value(&self) -> Option<&Payload> {
        self.default.as_ref()
    }

    /// Replace the resolver default.
    pub fn set_default(&mut self, default: Option<Payload>) {
        self.default = default;
    }

    /// Return the tie policy.
    pub fn tie_policy(&self) -> TiePolicy {
        self.tie_policy
    }

    /// Return the number of registered sources.
    pub fn len(&self) -> usize {
        self.sources.len()
    }

    /// Return whether no sources are registered.
    pub fn is_empty(&self) -> bool {
        self.sources.is_empty()
    }

    /// Register a live source and return its handle and current active status.
    pub fn add(
        &mut self,
        source_map: PrioritySourceMap<C, Payload, TieKey>,
        priority: f64,
        tie_break_key: Option<TieKey>,
    ) -> Result<(PrioritySourceHandle, bool), PriorityIntervalMapError> {
        validate_priority(priority)?;
        self.validate_tie_key(tie_break_key.as_ref())?;
        self.validate_unique_priority(priority, None)?;
        self.validate_source(&source_map)?;

        let handle = PrioritySourceHandle {
            resolver_id: self.id,
            source_id: self.next_source_id,
        };
        let mut proposed = self.sources.clone();
        proposed.push(Source {
            handle,
            source_map,
            priority,
            tie_break_key,
            order: self.next_source_id,
        });
        self.validate_source_domains(&proposed)?;
        let active = !self.winning_regions(handle, &proposed)?.is_empty();
        self.sources = proposed;
        self.next_source_id += 1;
        Ok((handle, active))
    }

    /// Register a shared interval map as a live source.
    pub fn add_interval_map(
        &mut self,
        source_map: SharedIntervalMap<C, Payload>,
        priority: f64,
        tie_break_key: Option<TieKey>,
    ) -> Result<(PrioritySourceHandle, bool), PriorityIntervalMapError> {
        self.add(
            PrioritySourceMap::Interval(source_map),
            priority,
            tie_break_key,
        )
    }

    /// Register a shared priority resolver as a nested live source.
    pub fn add_resolver(
        &mut self,
        resolver: SharedPriorityIntervalMap<C, Payload, TieKey>,
        priority: f64,
        tie_break_key: Option<TieKey>,
    ) -> Result<(PrioritySourceHandle, bool), PriorityIntervalMapError> {
        self.add(
            PrioritySourceMap::Resolver(resolver),
            priority,
            tie_break_key,
        )
    }

    /// Remove a source and permanently invalidate its handle.
    pub fn remove(&mut self, handle: PrioritySourceHandle) -> Result<(), PriorityIntervalMapError> {
        let index = self.source_index(handle)?;
        self.sources.remove(index);
        Ok(())
    }

    /// Replace a source map while preserving registration order and priority.
    pub fn replace(
        &mut self,
        handle: PrioritySourceHandle,
        source_map: PrioritySourceMap<C, Payload, TieKey>,
    ) -> Result<(), PriorityIntervalMapError> {
        let index = self.source_index(handle)?;
        self.validate_source(&source_map)?;
        let mut proposed = self.sources.clone();
        proposed[index].source_map = source_map;
        self.validate_source_domains(&proposed)?;
        self.sources = proposed;
        Ok(())
    }

    /// Replace a source's live interval map.
    pub fn replace_interval_map(
        &mut self,
        handle: PrioritySourceHandle,
        source_map: SharedIntervalMap<C, Payload>,
    ) -> Result<(), PriorityIntervalMapError> {
        self.replace(handle, PrioritySourceMap::Interval(source_map))
    }

    /// Change a source's priority and return whether it wins any region.
    ///
    /// In `Key` mode, `None` preserves the registered key and `Some` replaces
    /// it. For other policies, a supplied key is rejected.
    pub fn update_priority(
        &mut self,
        handle: PrioritySourceHandle,
        priority: f64,
        tie_break_key: Option<TieKey>,
    ) -> Result<bool, PriorityIntervalMapError> {
        validate_priority(priority)?;
        let index = self.source_index(handle)?;
        let key = match (self.tie_policy, tie_break_key) {
            (TiePolicy::Key, Some(key)) => Some(key),
            (TiePolicy::Key, None) => self.sources[index].tie_break_key.clone(),
            (_, Some(_)) => return Err(PriorityIntervalMapError::UnexpectedTieBreakKey),
            (_, None) => None,
        };
        self.validate_tie_key(key.as_ref())?;
        self.validate_unique_priority(priority, Some(handle))?;

        let mut proposed = self.sources.clone();
        proposed[index].priority = priority;
        proposed[index].tie_break_key = key;
        let active = !self.winning_regions(handle, &proposed)?.is_empty();
        self.sources = proposed;
        Ok(active)
    }

    /// Return a snapshot of a source's half-open winning regions.
    pub fn active_regions(
        &self,
        handle: PrioritySourceHandle,
    ) -> Result<Vec<MapInterval<C>>, PriorityIntervalMapError> {
        self.source_index(handle)?;
        self.winning_regions(handle, &self.sources)
    }

    /// Return the winning payload or the resolver default.
    pub fn lookup(&self, coordinate: &C) -> Result<Option<Payload>, PriorityIntervalMapError> {
        Ok(self.lookup_result(coordinate)?.value)
    }

    /// Return the winning payload together with source and priority metadata.
    pub fn lookup_with_priority(
        &self,
        coordinate: &C,
    ) -> Result<PriorityLookupResult<Payload>, PriorityIntervalMapError> {
        self.lookup_result(coordinate)
    }

    /// Resolve coordinates in input order, preserving duplicates.
    ///
    /// All coordinates are validated before the first result is computed.
    pub fn lookup_many(
        &self,
        coordinates: impl IntoIterator<Item = C>,
    ) -> Result<Vec<Option<Payload>>, PriorityIntervalMapError> {
        let coordinates: Vec<_> = coordinates.into_iter().collect();
        self.validate_coordinates(&coordinates)?;
        coordinates
            .iter()
            .map(|coordinate| self.lookup(coordinate))
            .collect()
    }

    /// Resolve coordinates in input order and return provenance for each.
    pub fn lookup_many_with_priority(
        &self,
        coordinates: impl IntoIterator<Item = C>,
    ) -> Result<Vec<PriorityLookupResult<Payload>>, PriorityIntervalMapError> {
        let coordinates: Vec<_> = coordinates.into_iter().collect();
        self.validate_coordinates(&coordinates)?;
        coordinates
            .iter()
            .map(|coordinate| self.lookup_result(coordinate))
            .collect()
    }

    /// Explain the winning source and higher-priority sources skipped as gaps.
    pub fn explain(
        &self,
        coordinate: &C,
    ) -> Result<PriorityResolutionExplanation<C, Payload>, PriorityIntervalMapError> {
        self.validate_query_coordinate(coordinate)?;
        let mut uncovered = Vec::new();
        for source in self.ordered_sources(&self.sources) {
            if self.source_is_explicit(&source.source_map, coordinate)? {
                let result = self.source_lookup(&source.source_map, coordinate)?;
                return Ok(PriorityResolutionExplanation {
                    coordinate: coordinate.clone(),
                    value: result.1,
                    source: Some(source.handle),
                    priority: Some(source.priority),
                    uncovered_sources: uncovered,
                });
            }
            uncovered.push(source.handle);
        }
        Ok(PriorityResolutionExplanation {
            coordinate: coordinate.clone(),
            value: self.default.clone(),
            source: None,
            priority: None,
            uncovered_sources: uncovered,
        })
    }

    /// Return whether any registered source explicitly covers a coordinate.
    pub fn contains(&self, coordinate: &C) -> Result<bool, PriorityIntervalMapError> {
        self.validate_query_coordinate(coordinate)?;
        for source in &self.sources {
            if self.source_is_explicit(&source.source_map, coordinate)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Materialize current precedence into an independent interval map.
    pub fn snapshot(&self) -> Result<IntervalMap<C, Payload>, PriorityIntervalMapError> {
        let boundaries = self.all_boundaries(&self.sources)?;
        let mut snapshot = IntervalMap::new(self.default.clone());
        for bounds in boundaries.windows(2) {
            let (start, stop) = (&bounds[0], &bounds[1]);
            let result = self.lookup_result(start)?;
            if result.source.is_some() {
                if let Some(value) = result.value {
                    snapshot.assign(start.clone(), stop.clone(), value)?;
                }
            }
        }
        Ok(snapshot)
    }

    fn lookup_result(
        &self,
        coordinate: &C,
    ) -> Result<PriorityLookupResult<Payload>, PriorityIntervalMapError> {
        self.validate_query_coordinate(coordinate)?;
        for source in self.ordered_sources(&self.sources) {
            let (explicit, value) = self.source_lookup(&source.source_map, coordinate)?;
            if explicit {
                return Ok(PriorityLookupResult {
                    value,
                    source: Some(source.handle),
                    priority: Some(source.priority),
                });
            }
        }
        Ok(PriorityLookupResult {
            value: self.default.clone(),
            source: None,
            priority: None,
        })
    }

    fn source_lookup(
        &self,
        source: &PrioritySourceMap<C, Payload, TieKey>,
        coordinate: &C,
    ) -> Result<(bool, Option<Payload>), PriorityIntervalMapError> {
        match source {
            PrioritySourceMap::Interval(map) => {
                let map = map
                    .try_borrow()
                    .map_err(|_| PriorityIntervalMapError::BorrowConflict)?;
                let explicit = map.contains(coordinate)?;
                let value = if explicit {
                    map.get(coordinate)?.cloned()
                } else {
                    None
                };
                Ok((explicit, value))
            }
            PrioritySourceMap::Resolver(resolver) => {
                let resolver = resolver
                    .try_borrow()
                    .map_err(|_| PriorityIntervalMapError::BorrowConflict)?;
                let result = resolver.lookup_result(coordinate)?;
                Ok((result.source.is_some(), result.value))
            }
        }
    }

    fn source_is_explicit(
        &self,
        source: &PrioritySourceMap<C, Payload, TieKey>,
        coordinate: &C,
    ) -> Result<bool, PriorityIntervalMapError> {
        match source {
            PrioritySourceMap::Interval(map) => Ok(map
                .try_borrow()
                .map_err(|_| PriorityIntervalMapError::BorrowConflict)?
                .contains(coordinate)?),
            PrioritySourceMap::Resolver(resolver) => Ok(resolver
                .try_borrow()
                .map_err(|_| PriorityIntervalMapError::BorrowConflict)?
                .lookup_result(coordinate)?
                .source
                .is_some()),
        }
    }

    fn ordered_sources<'a>(
        &self,
        sources: &'a [Source<C, Payload, TieKey>],
    ) -> Vec<&'a Source<C, Payload, TieKey>> {
        let mut ordered: Vec<_> = sources.iter().collect();
        ordered.sort_by(|left, right| {
            if left.priority == right.priority {
                match self.tie_policy {
                    TiePolicy::Last => right.order.cmp(&left.order),
                    TiePolicy::Key => right
                        .tie_break_key
                        .cmp(&left.tie_break_key)
                        .then_with(|| left.order.cmp(&right.order)),
                    TiePolicy::Error | TiePolicy::First => left.order.cmp(&right.order),
                }
            } else {
                right
                    .priority
                    .partial_cmp(&left.priority)
                    .unwrap_or(Ordering::Equal)
            }
        });
        ordered
    }

    fn winning_regions(
        &self,
        handle: PrioritySourceHandle,
        sources: &[Source<C, Payload, TieKey>],
    ) -> Result<Vec<MapInterval<C>>, PriorityIntervalMapError> {
        let boundaries = self.all_boundaries(sources)?;
        let ordered = self.ordered_sources(sources);
        let mut regions: Vec<MapInterval<C>> = Vec::new();
        for pair in boundaries.windows(2) {
            let (start, stop) = (&pair[0], &pair[1]);
            if start.try_cmp(stop)? != Ordering::Less {
                continue;
            }
            let mut winner = None;
            for source in &ordered {
                if self.source_is_explicit(&source.source_map, start)? {
                    winner = Some(source.handle);
                    break;
                }
            }
            if winner == Some(handle) {
                if regions
                    .last()
                    .is_some_and(|region| region.stop().try_cmp(start) == Ok(Ordering::Equal))
                {
                    let previous = regions.pop().expect("last active region exists");
                    regions.push(MapInterval::new(previous.start().clone(), stop.clone())?);
                } else {
                    regions.push(MapInterval::new(start.clone(), stop.clone())?);
                }
            }
        }
        Ok(regions)
    }

    fn all_boundaries(
        &self,
        sources: &[Source<C, Payload, TieKey>],
    ) -> Result<Vec<C>, PriorityIntervalMapError> {
        let mut coordinates = Vec::new();
        for source in sources {
            coordinates.extend(self.source_boundaries(&source.source_map)?);
        }
        sort_unique_coordinates(coordinates)
    }

    fn source_boundaries(
        &self,
        source: &PrioritySourceMap<C, Payload, TieKey>,
    ) -> Result<Vec<C>, PriorityIntervalMapError> {
        match source {
            PrioritySourceMap::Interval(map) => Ok(map
                .try_borrow()
                .map_err(|_| PriorityIntervalMapError::BorrowConflict)?
                .items()
                .iter()
                .flat_map(|(interval, _)| [interval.start().clone(), interval.stop().clone()])
                .collect()),
            PrioritySourceMap::Resolver(resolver) => {
                let resolver = resolver
                    .try_borrow()
                    .map_err(|_| PriorityIntervalMapError::BorrowConflict)?;
                resolver.all_boundaries(&resolver.sources)
            }
        }
    }

    fn validate_source_domains(
        &self,
        sources: &[Source<C, Payload, TieKey>],
    ) -> Result<(), PriorityIntervalMapError> {
        let mut coordinates = Vec::new();
        for source in sources {
            coordinates.extend(self.source_boundaries(&source.source_map)?);
        }
        validate_coordinate_domain(&coordinates)
    }

    fn validate_query_coordinate(&self, coordinate: &C) -> Result<(), PriorityIntervalMapError> {
        coordinate.try_cmp(coordinate)?;
        let mut boundaries = Vec::new();
        for source in &self.sources {
            boundaries.extend(self.source_boundaries(&source.source_map)?);
        }
        validate_coordinate_domain(&boundaries)?;
        if let Some(reference) = boundaries.first() {
            if reference.try_cmp(coordinate).is_err() {
                return Err(PriorityIntervalMapError::IncompatibleCoordinateDomain);
            }
        }
        Ok(())
    }

    fn validate_coordinates(&self, coordinates: &[C]) -> Result<(), PriorityIntervalMapError> {
        validate_coordinate_domain(coordinates)?;
        for coordinate in coordinates {
            self.validate_query_coordinate(coordinate)?;
        }
        Ok(())
    }

    fn validate_source(
        &self,
        source: &PrioritySourceMap<C, Payload, TieKey>,
    ) -> Result<(), PriorityIntervalMapError> {
        if let PrioritySourceMap::Resolver(resolver) = source {
            let mut visited = HashSet::new();
            if resolver
                .try_borrow()
                .map_err(|_| PriorityIntervalMapError::BorrowConflict)?
                .contains_resolver(self.id, &mut visited)?
            {
                return Err(PriorityIntervalMapError::ResolverCycle);
            }
        }
        Ok(())
    }

    fn contains_resolver(
        &self,
        target_id: u64,
        visited: &mut HashSet<u64>,
    ) -> Result<bool, PriorityIntervalMapError> {
        if self.id == target_id {
            return Ok(true);
        }
        if !visited.insert(self.id) {
            return Ok(false);
        }
        for source in &self.sources {
            if let PrioritySourceMap::Resolver(resolver) = &source.source_map {
                if resolver
                    .try_borrow()
                    .map_err(|_| PriorityIntervalMapError::BorrowConflict)?
                    .contains_resolver(target_id, visited)?
                {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    fn validate_tie_key(
        &self,
        tie_break_key: Option<&TieKey>,
    ) -> Result<(), PriorityIntervalMapError> {
        match (self.tie_policy, tie_break_key) {
            (TiePolicy::Key, None) => Err(PriorityIntervalMapError::MissingTieBreakKey),
            (TiePolicy::Key, Some(_)) => Ok(()),
            (_, Some(_)) => Err(PriorityIntervalMapError::UnexpectedTieBreakKey),
            (_, None) => Ok(()),
        }
    }

    fn validate_unique_priority(
        &self,
        priority: f64,
        excluding: Option<PrioritySourceHandle>,
    ) -> Result<(), PriorityIntervalMapError> {
        if self.tie_policy == TiePolicy::Error
            && self
                .sources
                .iter()
                .any(|source| Some(source.handle) != excluding && source.priority == priority)
        {
            return Err(PriorityIntervalMapError::DuplicatePriority);
        }
        Ok(())
    }

    fn source_index(
        &self,
        handle: PrioritySourceHandle,
    ) -> Result<usize, PriorityIntervalMapError> {
        if handle.resolver_id != self.id {
            return Err(PriorityIntervalMapError::InvalidHandle);
        }
        self.sources
            .iter()
            .position(|source| source.handle == handle)
            .ok_or(PriorityIntervalMapError::InvalidHandle)
    }
}

impl<C, Payload, TieKey> Default for PriorityIntervalMap<C, Payload, TieKey>
where
    C: IntervalMapCoordinate,
    Payload: Clone + PartialEq,
    TieKey: Ord + Clone,
{
    fn default() -> Self {
        Self::new(None, TiePolicy::First)
    }
}

fn validate_priority(priority: f64) -> Result<(), PriorityIntervalMapError> {
    if priority.is_finite() {
        Ok(())
    } else {
        Err(PriorityIntervalMapError::InvalidPriority)
    }
}

fn validate_coordinate_domain<C: IntervalMapCoordinate>(
    coordinates: &[C],
) -> Result<(), PriorityIntervalMapError> {
    if let Some(reference) = coordinates.first() {
        for coordinate in &coordinates[1..] {
            if reference.try_cmp(coordinate).is_err() {
                return Err(PriorityIntervalMapError::IncompatibleCoordinateDomain);
            }
        }
    }
    Ok(())
}

fn sort_unique_coordinates<C: IntervalMapCoordinate>(
    mut coordinates: Vec<C>,
) -> Result<Vec<C>, PriorityIntervalMapError> {
    validate_coordinate_domain(&coordinates)?;
    let mut sort_error = None;
    coordinates.sort_by(|left, right| {
        left.try_cmp(right).unwrap_or_else(|error| {
            sort_error = Some(error);
            Ordering::Equal
        })
    });
    if let Some(error) = sort_error {
        return Err(error.into());
    }
    let mut unique = Vec::with_capacity(coordinates.len());
    for coordinate in coordinates {
        if unique
            .last()
            .is_none_or(|previous: &C| previous.try_cmp(&coordinate) != Ok(Ordering::Equal))
        {
            unique.push(coordinate);
        }
    }
    Ok(unique)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DateTimeCoordinate;
    use chrono::TimeZone;

    fn shared_map<Payload: Clone + PartialEq>(
        start: i64,
        stop: i64,
        value: Payload,
    ) -> SharedIntervalMap<i64, Payload> {
        let mut map = IntervalMap::default();
        map.assign(start, stop, value).unwrap();
        Rc::new(RefCell::new(map))
    }

    fn bounds(intervals: &[MapInterval<i64>]) -> Vec<(i64, i64)> {
        intervals
            .iter()
            .map(|interval| (*interval.start(), *interval.stop()))
            .collect()
    }

    #[test]
    fn highest_priority_explicit_coverage_wins_before_resolver_default() {
        let mut resolver =
            PriorityIntervalMap::<i64, &str>::new(Some("resolver gap"), TiePolicy::First);
        let low = shared_map(0, 5, "low");
        low.borrow_mut().set_default(Some("source default"));
        let high = shared_map(2, 4, "high");
        let (low_handle, low_active) = resolver.add_interval_map(low, 1.0, None).unwrap();
        let (high_handle, high_active) = resolver.add_interval_map(high, 2.0, None).unwrap();

        assert!(low_active && high_active);
        assert_eq!(
            (-1..=5)
                .map(|coordinate| resolver.lookup(&coordinate).unwrap())
                .collect::<Vec<_>>(),
            vec![
                Some("resolver gap"),
                Some("low"),
                Some("low"),
                Some("high"),
                Some("high"),
                Some("low"),
                Some("resolver gap"),
            ]
        );
        let result = resolver.lookup_with_priority(&3).unwrap();
        assert_eq!(result.source, Some(high_handle));
        assert_eq!(result.priority, Some(2.0));
        assert!(!result.used_default());
        assert_ne!(low_handle, high_handle);
        assert!(!resolver.contains(&5).unwrap());
    }

    #[test]
    fn tie_policies_apply_registration_order_or_explicit_keys() {
        let first = shared_map(0, 2, "first");
        let last = shared_map(0, 2, "last");
        let mut first_wins = PriorityIntervalMap::<i64, &str>::default();
        first_wins
            .add_interval_map(first.clone(), 1.0, None)
            .unwrap();
        first_wins
            .add_interval_map(last.clone(), 1.0, None)
            .unwrap();
        assert_eq!(first_wins.lookup(&1).unwrap(), Some("first"));

        let mut last_wins = PriorityIntervalMap::<i64, &str>::new(None, TiePolicy::Last);
        last_wins
            .add_interval_map(first.clone(), 1.0, None)
            .unwrap();
        last_wins.add_interval_map(last.clone(), 1.0, None).unwrap();
        assert_eq!(last_wins.lookup(&1).unwrap(), Some("last"));

        let mut reject_ties = PriorityIntervalMap::<i64, &str>::new(None, TiePolicy::Error);
        reject_ties
            .add_interval_map(first.clone(), 1.0, None)
            .unwrap();
        assert_eq!(
            reject_ties.add_interval_map(last.clone(), 1.0, None),
            Err(PriorityIntervalMapError::DuplicatePriority)
        );

        let mut keyed = PriorityIntervalMap::<i64, &str, String>::new(None, TiePolicy::Key);
        keyed
            .add_interval_map(first, 1.0, Some("a".to_owned()))
            .unwrap();
        keyed
            .add_interval_map(last, 1.0, Some("z".to_owned()))
            .unwrap();
        assert_eq!(keyed.lookup(&1).unwrap(), Some("last"));
    }

    #[test]
    fn live_sources_priority_updates_and_active_regions_track_changes() {
        let low = shared_map(0, 10, "low");
        let high = shared_map(3, 7, "high");
        let mut resolver = PriorityIntervalMap::<i64, &str>::default();
        let (low_handle, _) = resolver.add_interval_map(low, 1.0, None).unwrap();
        let (high_handle, _) = resolver.add_interval_map(high.clone(), 2.0, None).unwrap();

        assert_eq!(
            bounds(&resolver.active_regions(low_handle).unwrap()),
            vec![(0, 3), (7, 10)]
        );
        assert_eq!(
            bounds(&resolver.active_regions(high_handle).unwrap()),
            vec![(3, 7)]
        );
        assert!(!resolver.update_priority(high_handle, 0.0, None).unwrap());
        assert_eq!(
            bounds(&resolver.active_regions(low_handle).unwrap()),
            vec![(0, 10)]
        );

        resolver.update_priority(high_handle, 3.0, None).unwrap();
        high.borrow_mut().reset_range(5, 7).unwrap();
        assert_eq!(resolver.lookup(&4).unwrap(), Some("high"));
        assert_eq!(resolver.lookup(&6).unwrap(), Some("low"));
        assert_eq!(
            bounds(&resolver.active_regions(low_handle).unwrap()),
            vec![(0, 3), (5, 10)]
        );
    }

    #[test]
    fn nested_resolvers_are_live_and_defaults_do_not_mask_parent_fallbacks() {
        let child_source = shared_map(0, 2, "child");
        let child = Rc::new(RefCell::new(PriorityIntervalMap::<i64, &str>::new(
            Some("child default"),
            TiePolicy::First,
        )));
        child
            .borrow_mut()
            .add_interval_map(child_source.clone(), 10.0, None)
            .unwrap();

        let mut parent =
            PriorityIntervalMap::<i64, &str>::new(Some("parent default"), TiePolicy::First);
        let fallback = shared_map(0, 4, "fallback");
        let (fallback_handle, _) = parent.add_interval_map(fallback, 1.0, None).unwrap();
        let (child_handle, _) = parent.add_resolver(child.clone(), 2.0, None).unwrap();
        assert_eq!(parent.lookup(&1).unwrap(), Some("child"));
        assert_eq!(parent.lookup(&3).unwrap(), Some("fallback"));
        assert_eq!(
            bounds(&parent.active_regions(child_handle).unwrap()),
            vec![(0, 2)]
        );
        assert_eq!(
            bounds(&parent.active_regions(fallback_handle).unwrap()),
            vec![(2, 4)]
        );

        let snapshot = parent.snapshot().unwrap();
        child_source.borrow_mut().assign(2, 3, "new child").unwrap();
        assert_eq!(parent.lookup(&2).unwrap(), Some("new child"));
        assert_eq!(snapshot.get(&2).unwrap(), Some(&"fallback"));
    }

    #[test]
    fn explanations_batches_and_snapshots_preserve_precedence_provenance() {
        let mut resolver = PriorityIntervalMap::<i64, &str>::new(Some("gap"), TiePolicy::First);
        let low = shared_map(0, 5, "low");
        let high = shared_map(2, 4, "high");
        let (low_handle, _) = resolver.add_interval_map(low, 1.0, None).unwrap();
        let (high_handle, _) = resolver.add_interval_map(high, 3.0, None).unwrap();

        assert_eq!(
            resolver.lookup_many([4, 1, 2, 7, 2]).unwrap(),
            vec![
                Some("low"),
                Some("low"),
                Some("high"),
                Some("gap"),
                Some("high"),
            ]
        );
        let explanation = resolver.explain(&2).unwrap();
        assert_eq!(explanation.source, Some(high_handle));
        assert_eq!(explanation.priority, Some(3.0));
        assert_eq!(
            explanation.uncovered_sources,
            Vec::<PrioritySourceHandle>::new()
        );
        let gap = resolver.explain(&6).unwrap();
        assert!(gap.used_default());
        assert_eq!(gap.uncovered_sources, vec![high_handle, low_handle]);

        let snapshot = resolver.snapshot().unwrap();
        resolver.remove(high_handle).unwrap();
        assert_eq!(resolver.lookup(&2).unwrap(), Some("low"));
        assert_eq!(snapshot.get(&2).unwrap(), Some(&"high"));
    }

    #[test]
    fn registration_validation_and_borrow_conflicts_are_explicit() {
        let mut resolver = PriorityIntervalMap::<i64, &str>::default();
        let shared = shared_map(0, 1, "value");
        let (handle, _) = resolver
            .add_interval_map(shared.clone(), 1.0, None)
            .unwrap();
        assert_eq!(
            resolver.add_interval_map(shared.clone(), f64::INFINITY, None),
            Err(PriorityIntervalMapError::InvalidPriority)
        );
        assert_eq!(
            resolver.replace_interval_map(
                PrioritySourceHandle {
                    resolver_id: handle.resolver_id + 1,
                    source_id: handle.source_id,
                },
                shared.clone()
            ),
            Err(PriorityIntervalMapError::InvalidHandle)
        );
        let _mutable_borrow = shared.borrow_mut();
        assert_eq!(
            resolver.lookup(&0),
            Err(PriorityIntervalMapError::BorrowConflict)
        );
    }

    #[test]
    fn tie_key_configuration_and_priority_updates_validate_atomically() {
        let mut keyed = PriorityIntervalMap::<i64, &str, i32>::new(None, TiePolicy::Key);
        let first = shared_map(0, 2, "first");
        let second = shared_map(0, 2, "second");
        assert_eq!(
            keyed.add_interval_map(first.clone(), 1.0, None),
            Err(PriorityIntervalMapError::MissingTieBreakKey)
        );
        let (handle, _) = keyed.add_interval_map(first, 1.0, Some(1)).unwrap();
        let (other, _) = keyed.add_interval_map(second, 2.0, Some(0)).unwrap();
        assert_eq!(keyed.update_priority(other, 1.0, Some(2)), Ok(true));
        assert_eq!(keyed.lookup(&1).unwrap(), Some("second"));
        assert_eq!(keyed.update_priority(handle, 1.0, Some(2)), Ok(true));
        assert_eq!(keyed.lookup(&1).unwrap(), Some("first"));
    }

    #[test]
    fn datetime_priority_resolution_compares_aware_instants() {
        let utc_start = chrono::Utc.with_ymd_and_hms(2024, 1, 1, 0, 0, 0).unwrap();
        let start = DateTimeCoordinate::Iana(utc_start.with_timezone(&chrono_tz::UTC));
        let local_start = DateTimeCoordinate::Iana(
            (utc_start + chrono::TimeDelta::minutes(15))
                .with_timezone(&chrono_tz::America::Los_Angeles),
        );
        let baseline = Rc::new(RefCell::new(IntervalMap::default()));
        baseline
            .borrow_mut()
            .assign(
                start.clone(),
                start.checked_add(chrono::TimeDelta::hours(1)).unwrap(),
                "baseline",
            )
            .unwrap();
        let override_map = Rc::new(RefCell::new(IntervalMap::default()));
        override_map
            .borrow_mut()
            .assign(
                local_start.clone(),
                local_start
                    .checked_add(chrono::TimeDelta::minutes(30))
                    .unwrap(),
                "override",
            )
            .unwrap();

        let mut resolver = PriorityIntervalMap::<DateTimeCoordinate, &str>::default();
        resolver.add_interval_map(baseline, 1.0, None).unwrap();
        resolver.add_interval_map(override_map, 2.0, None).unwrap();
        let query = DateTimeCoordinate::Iana(
            chrono::Utc
                .with_ymd_and_hms(2024, 1, 1, 0, 20, 0)
                .unwrap()
                .with_timezone(&chrono_tz::America::Los_Angeles),
        );
        assert_eq!(resolver.lookup(&query).unwrap(), Some("override"));
    }

    #[test]
    fn live_datetime_sources_cannot_diverge_between_awareness_domains() {
        let naive_start = DateTimeCoordinate::Naive(
            chrono::NaiveDate::from_ymd_opt(2024, 1, 1)
                .unwrap()
                .and_hms_opt(0, 0, 0)
                .unwrap(),
        );
        let naive_map = Rc::new(RefCell::new(IntervalMap::default()));
        naive_map
            .borrow_mut()
            .assign(
                naive_start.clone(),
                naive_start
                    .checked_add(chrono::TimeDelta::hours(1))
                    .unwrap(),
                "first",
            )
            .unwrap();
        let second_map = Rc::new(RefCell::new(IntervalMap::default()));
        second_map
            .borrow_mut()
            .assign(
                naive_start.clone(),
                naive_start
                    .checked_add(chrono::TimeDelta::hours(1))
                    .unwrap(),
                "second",
            )
            .unwrap();

        let mut resolver = PriorityIntervalMap::<DateTimeCoordinate, &str>::default();
        resolver.add_interval_map(naive_map, 1.0, None).unwrap();
        resolver
            .add_interval_map(second_map.clone(), 2.0, None)
            .unwrap();

        second_map.borrow_mut().clear();
        let aware_start = chrono::Utc.with_ymd_and_hms(2024, 1, 1, 0, 0, 0).unwrap();
        let aware_start = DateTimeCoordinate::Iana(aware_start.with_timezone(&chrono_tz::UTC));
        second_map
            .borrow_mut()
            .assign(
                aware_start.clone(),
                aware_start
                    .checked_add(chrono::TimeDelta::hours(1))
                    .unwrap(),
                "second",
            )
            .unwrap();

        assert_eq!(
            resolver.lookup(&aware_start),
            Err(PriorityIntervalMapError::IncompatibleCoordinateDomain)
        );
    }

    #[test]
    fn nested_resolver_cycles_are_rejected_without_panicking() {
        let parent = Rc::new(RefCell::new(PriorityIntervalMap::<i64, &str>::default()));
        let child = Rc::new(RefCell::new(PriorityIntervalMap::<i64, &str>::default()));
        parent
            .borrow_mut()
            .add_resolver(child.clone(), 1.0, None)
            .unwrap();

        assert_eq!(
            child.borrow_mut().add_resolver(parent.clone(), 1.0, None),
            Err(PriorityIntervalMapError::BorrowConflict)
        );
        assert!(child.borrow().is_empty());
    }
}
