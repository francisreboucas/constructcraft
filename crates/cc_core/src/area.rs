//! Area plans: areas measured by a scheme (a gross building area, a
//! rentable area, or one of the project's own), apart from rooms. An area
//! scheme names a way of measuring; its area boundary lines, drawn on a
//! level, enclose its areas, and an area plan (a floor plan with the
//! scheme, see [`crate::ViewKind::FloorPlan`]) shows them filled in color.
//! The boundaries are derived in `cc_geom` from the scheme's lines alone:
//! walls do not bound areas, but an area plan can start with lines along
//! the outside of its level's walls.

use crate::{AreaSchemeId, Project};
use glam::DVec2;
use serde::{Deserialize, Serialize};

/// The most area schemes a project holds.
pub const MAX_SCHEMES: usize = 100;
/// The longest scheme name or description, area name or number, in characters.
pub const MAX_TEXT: usize = 200;

/// A way of measuring areas, with its own boundary lines and areas.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AreaScheme {
    pub id: AreaSchemeId,
    /// Unique in the project (case ignored), not empty.
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
}

impl AreaScheme {
    /// What is wrong with it on its own, if anything.
    pub fn check(&self) -> Option<String> {
        let long = |t: &str| t.chars().count() > MAX_TEXT;
        if self.name.trim().is_empty() {
            return Some("the name is empty".into());
        }
        if long(&self.name) || long(&self.description) {
            return Some(format!("names and descriptions have at most {MAX_TEXT} characters"));
        }
        None
    }
}

/// The schemes a project starts with when it makes its first area plan
/// (name keys, translated when they are made).
pub const DEFAULT_SCHEMES: [&str; 2] = ["area-scheme-gross", "area-scheme-rentable"];

/// An area boundary line: a straight line on its level that bounds the
/// areas of its scheme (like a room separation line bounds rooms). Walls do
/// not bound areas; only these lines do.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AreaBoundary {
    pub start: DVec2,
    pub end: DVec2,
    pub scheme: AreaSchemeId,
}

impl AreaBoundary {
    /// Shortest line kept, meters.
    pub const MIN_LENGTH: f64 = 1e-3;

    pub fn length(&self) -> f64 {
        self.start.distance(self.end)
    }

    pub fn is_valid(&self) -> bool {
        self.start.is_finite() && self.end.is_finite() && self.length() >= Self::MIN_LENGTH
    }
}

/// An area: the space the boundary lines of its scheme enclose around
/// `position` on its level, with a name and a number.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Area {
    /// A point inside the area; also where its tag is drawn.
    pub position: DVec2,
    pub scheme: AreaSchemeId,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub number: String,
}

impl Project {
    /// The area scheme `id`.
    pub fn area_scheme(&self, id: AreaSchemeId) -> Option<&AreaScheme> {
        self.area_schemes.iter().find(|s| s.id == id)
    }

    /// The area scheme named `name` (case and surrounding spaces ignored).
    pub fn area_scheme_named(&self, name: &str) -> Option<&AreaScheme> {
        let name = name.trim();
        self.area_schemes.iter().find(|s| s.name.trim().eq_ignore_ascii_case(name))
    }

    /// The scheme of an area or an area boundary.
    pub fn scheme_of(e: &crate::Element) -> Option<AreaSchemeId> {
        match &e.kind {
            crate::ElementKind::Area(a) => Some(a.scheme),
            crate::ElementKind::AreaBoundary(b) => Some(b.scheme),
            _ => None,
        }
    }

    /// Schemes within their limits (names unique and valid); areas, lines
    /// and plans of a scheme gone are removed or turned into plain plans.
    /// Returns how many things changed.
    pub(crate) fn repair_area_schemes(&mut self) -> usize {
        let before = self.area_schemes.len();
        let mut ids = std::collections::BTreeSet::new();
        let mut names = std::collections::BTreeSet::new();
        self.area_schemes
            .retain(|s| s.check().is_none() && ids.insert(s.id) && names.insert(s.name.trim().to_lowercase()));
        self.area_schemes.truncate(MAX_SCHEMES);
        let mut repairs = before - self.area_schemes.len();
        let known: std::collections::BTreeSet<AreaSchemeId> = self.area_schemes.iter().map(|s| s.id).collect();
        let before = self.elements.len();
        self.elements.retain(|_, e| Self::scheme_of(e).is_none_or(|s| known.contains(&s)));
        repairs += before - self.elements.len();
        for v in self.views.values_mut() {
            if let crate::ViewKind::FloorPlan { area_scheme, .. } = &mut v.kind
                && area_scheme.is_some_and(|s| !known.contains(&s))
            {
                *area_scheme = None;
                repairs += 1;
            }
        }
        repairs
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schemes_are_checked() {
        let s = |name: &str| AreaScheme { id: AreaSchemeId(1), name: name.into(), description: String::new() };
        assert!(s("Gross").check().is_none());
        assert!(s("  ").check().is_some());
        assert!(s(&"x".repeat(MAX_TEXT + 1)).check().is_some());
        let line = AreaBoundary { start: DVec2::ZERO, end: DVec2::X, scheme: AreaSchemeId(1) };
        assert!(line.is_valid());
        assert!(!AreaBoundary { end: DVec2::ZERO, ..line }.is_valid());
        assert!(!AreaBoundary { end: DVec2::NAN, ..line }.is_valid());
    }
}
