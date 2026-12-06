//! Coordinates shared by scenes, projections, and annotations.

/// Angles in geographic coordinates, in radians.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geographic {
    /// Latitude north of the equator.
    pub latitude: f64,
    /// Longitude east of Greenwich in the legacy zero-to-full-turn range.
    pub longitude: f64,
}
