//! Linked models in 2D views (see [`cc_geom::link`]): a floor or ceiling
//! plan draws the plan of the linked model's level at its cut, an
//! elevation, a section or a 3D view on a sheet draws the linked model seen
//! through the same frame put in the linked model's coordinates. What they
//! draw belongs to no element of the host (it is not picked nor snapped
//! to), and a link set to halftone draws faint.

use crate::projected::{self, CutStyle, Frame, Look};
use crate::{Drawing2D, LineStyle, Prim};
use cc_core::link::ModelLink;
use cc_core::{Project, View, ViewKind};
use cc_geom::ModelGeometry;
use cc_geom::link::LinkedModel;
use glam::DVec2;

/// Add the visible linked models of `geom` to `d`, the drawing of `view`
/// of `project`.
pub(crate) fn draw(d: &mut Drawing2D, project: &Project, geom: &ModelGeometry, view: &View) {
    for linked in geom.links.iter().filter(|l| l.link.visible) {
        let prims = match &view.kind {
            ViewKind::FloorPlan { level, cut_height, .. } | ViewKind::CeilingPlan { level, cut_height, .. } => {
                let ceiling = matches!(view.kind, ViewKind::CeilingPlan { .. });
                let cut_z = project.level_elevation(*level) + cut_height;
                plan(linked, view, cut_z, ceiling)
            }
            ViewKind::Elevation { .. }
            | ViewKind::Section { .. }
            | ViewKind::ThreeD { analytical: false, rebar: false, .. } => {
                let Some(frame) = projected::view_frame(view) else { continue };
                seen(linked, view, &frame)
            }
            _ => continue,
        };
        let halftone = linked.link.halftone;
        d.prims.extend(prims.into_iter().filter_map(|p| take(p, halftone)));
    }
}

/// A primitive of a linked model as the host draws it: its model's lines,
/// fills and texts, belonging to no element (faint when `halftone`).
fn take(prim: Prim, halftone: bool) -> Option<Prim> {
    prim.element()?;
    Some(match prim {
        Prim::Line { a, b, style, pen, .. } => {
            let style = if halftone { LineStyle::Faint } else { style };
            Prim::Line { a, b, style, element: None, pen: if halftone { None } else { pen } }
        }
        Prim::Fill { pts, mut color, cut, .. } => {
            if halftone {
                for c in color.iter_mut().take(3) {
                    *c = (f64::from(*c) + (255.0 - f64::from(*c)) * 0.66).round() as u8;
                }
            }
            Prim::Fill { pts, color, element: None, cut }
        }
        Prim::Text { pos, text, size, anchor, angle, color, font, .. } => {
            Prim::Text { pos, text, size, anchor, angle, element: None, color, font }
        }
        Prim::Image { .. } => return None,
    })
}

/// The plan of the linked model's level at the host's cut (`cut_z`, meters
/// above the host's origin): the highest level of the linked model at or
/// under the cut, or its lowest; put in the host's plan.
fn plan(linked: &LinkedModel, view: &View, cut_z: f64, ceiling: bool) -> Vec<Prim> {
    let (p, link) = (&*linked.project, &linked.link);
    let z = cut_z - link.offset.z;
    let level = p.levels.iter().filter(|l| l.elevation <= z + 1e-6).max_by(|a, b| a.elevation.total_cmp(&b.elevation));
    let Some(level) = level.or_else(|| p.levels.first()) else { return Vec::new() };
    let drawn = (view.detail, view.style());
    let d = crate::plan::plan_of(p, &linked.geom, level.id, z - level.elevation, (ceiling, false), view.scale, drawn);
    let turn = link.rotation.to_radians();
    d.prims
        .iter()
        .map(|prim| {
            let mut moved = prim.mapped(|q: DVec2| link.plan_to_host(q));
            if let Prim::Text { angle, .. } = &mut moved {
                *angle += turn;
            }
            moved
        })
        .collect()
}

/// `frame` of the host put in the coordinates of `link`.
fn frame_in(link: &ModelLink, frame: &Frame) -> Frame {
    let mut f = *frame;
    f.origin = link.to_link(frame.origin);
    f.right = link.dir_to_link(frame.right);
    f.up = link.dir_to_link(frame.up);
    f.forward = link.dir_to_link(frame.forward);
    if let Some(eye) = &mut f.eye {
        eye.position = link.to_link(eye.position);
    }
    f
}

/// The linked model seen through the host view's `frame`: cut by its near
/// plane in sections.
fn seen(linked: &LinkedModel, view: &View, frame: &Frame) -> Vec<Prim> {
    let (p, g) = (&*linked.project, &*linked.geom);
    let frame = frame_in(&linked.link, frame);
    let look = Look {
        detail: view.detail,
        style: view.style(),
        spacing: crate::cut::spacing(view.scale),
        light: None,
        shadows: None,
        shading: Default::default(),
        patterns: !matches!(view.kind, ViewKind::ThreeD { .. }),
    };
    let cut = matches!(view.kind, ViewKind::Section { .. }).then_some(CutStyle { project: p, spacing: look.spacing });
    projected::render(g, &frame, cut, look, &p.fill_patterns).prims
}
