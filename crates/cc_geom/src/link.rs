//! Linked models (see [`cc_core::link`]) as the views of the host take them:
//! the linked project and its geometry, read by the engine and attached to
//! the host's [`ModelGeometry::links`], with where the link places them.

use crate::{ModelGeometry, Solid};
use cc_core::link::ModelLink;
use cc_core::{ElementId, Project};
use std::sync::Arc;

/// The element the solids of linked models carry in the host: none of the
/// host's elements has it, so they draw in their own colors and cannot be
/// picked, selected or changed.
pub const LINKED_ELEMENT: ElementId = ElementId(u64::MAX);

/// A linked model read from its file.
#[derive(Debug, Clone)]
pub struct LinkedModel {
    /// The link, as the host keeps it.
    pub link: ModelLink,
    pub project: Arc<Project>,
    pub geom: Arc<ModelGeometry>,
}

impl LinkedModel {
    /// The linked model's solids placed in the host, carrying
    /// [`LINKED_ELEMENT`] (their category, colors and materials kept).
    pub fn host_solids(&self) -> impl Iterator<Item = Solid> + '_ {
        let link = &self.link;
        self.geom.solids.iter().map(move |s| {
            let mut s = s.clone();
            s.element = LINKED_ELEMENT;
            for f in s.faces.iter_mut().chain(s.joined.iter_mut()) {
                for v in &mut f.verts {
                    *v = link.to_host(*v);
                }
                f.normal = link.dir_to_host(f.normal);
            }
            s
        })
    }
}

impl ModelGeometry {
    /// The solids of the visible linked models, placed in the host.
    pub fn linked_solids(&self) -> Vec<Solid> {
        self.links.iter().filter(|l| l.link.visible).flat_map(LinkedModel::host_solids).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::DVec3;

    #[test]
    fn linked_solids_stand_where_the_link_places_them() {
        let doc = crate::build::tests::sample_house();
        let linked = ModelGeometry::build(&doc.project);
        let (lo, hi) = linked.solids[0].bounds().unwrap();
        let (dx, dy) = (hi.x - lo.x, hi.y - lo.y);
        let link = ModelLink {
            id: cc_core::LinkId(1),
            name: "A".into(),
            path: "a.ccad".into(),
            offset: DVec3::new(100.0, 0.0, 10.0),
            rotation: 90.0,
            visible: true,
            halftone: false,
        };
        let mut host = ModelGeometry::default();
        host.links.push(LinkedModel { link, project: Arc::new(doc.project.clone()), geom: Arc::new(linked) });
        let solids = host.linked_solids();
        assert_eq!(solids.len(), host.links[0].geom.solids.len());
        let (a, b) = solids[0].bounds().unwrap();
        // Turned a quarter: X runs along Y, 100 m east and 10 m up.
        assert!((a.z - (lo.z + 10.0)).abs() < 1e-9 && (b.z - (hi.z + 10.0)).abs() < 1e-9);
        assert!((b.y - a.y - dx).abs() < 1e-9 && (b.x - a.x - dy).abs() < 1e-9, "{a} {b}");
        assert!((a.x - (100.0 - hi.y)).abs() < 1e-9 && (a.y - lo.x).abs() < 1e-9, "{a}");
        assert!(solids.iter().all(|s| s.element == LINKED_ELEMENT));
        host.links[0].link.visible = false;
        assert!(host.linked_solids().is_empty());
    }
}
