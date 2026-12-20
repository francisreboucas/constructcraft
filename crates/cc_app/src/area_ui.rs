//! Area plans in the application: the Area Plan command, the Area Boundary
//! and Area tools (they work in the scheme of the active area plan), and the
//! properties of areas and their lines. Every change goes through the
//! engine's commands (see `cc_engine::commands::areas`).

use crate::paint::{PREVIEW, Xf};
use crate::properties::{field_label, key};
use crate::state::AppState;
use crate::t;
use crate::table::{readonly_row, row, section};
use crate::tools::run_create;
use cc_core::area::{Area, AreaBoundary};
use cc_core::{AreaSchemeId, ElementId, ElementKind, LevelId, ScheduleField};
use cc_engine::Ref;
use cc_engine::commands::areas as cmd;
use cc_views::format;
use egui::{Painter, Pos2, Response, Stroke, Ui};

/// The scheme of the active view, when it is an area plan.
pub fn active_scheme(state: &AppState) -> Option<AreaSchemeId> {
    let view = state.active_view?;
    state.project().view(view)?.kind.area_scheme()
}

/// Make an area plan of the active plan's level (or the lowest level) in
/// the first scheme (the default ones when the project has none) and open it.
pub fn create_plan(state: &mut AppState) {
    let level = state.active_level().map(|l| Ref::Id(l.0));
    let command = cmd::AreaPlanCreate { level, ..Default::default() };
    if let Some(out) = crate::actions::run_command(state, command)
        && let Some(view) = out["id"].as_u64()
    {
        state.open_view(cc_core::ViewId(view));
    }
}

/// Two clicks per line, chained: area boundary lines of the active area plan's scheme.
pub fn boundary_tool(ui: &Ui, resp: &Response, painter: &Painter, state: &mut AppState, level: LevelId, xf: &Xf) {
    let Some(scheme) = active_scheme(state) else {
        if resp.clicked() {
            state.message = t!("why-area-plan");
        }
        return;
    };
    let Some((a, b)) = crate::tools::chained_segment(ui, resp, painter, state, level, xf) else { return };
    let command = cmd::AreaBoundaryCreate {
        start: a.to_array(),
        end: b.to_array(),
        scheme: Ref::Id(scheme.0),
        level: Some(Ref::Id(level.0)),
    };
    run_create(state, command);
}

/// A click inside the lines of the active area plan's scheme places an area.
pub fn area_tool(resp: &Response, painter: &Painter, state: &mut AppState, level: LevelId, xf: &Xf) {
    let Some(scheme) = active_scheme(state) else {
        if resp.clicked() {
            state.message = t!("why-area-plan");
        }
        return;
    };
    let Some(p) = resp.hover_pos().map(|p| xf.to_world(p)) else { return };
    let boundary = cc_geom::ModelGeometry::area_at(state.project(), level, scheme, p);
    if let Some(b) = &boundary {
        let pts: Vec<Pos2> = b.iter().map(|q| xf.to_screen(*q)).collect();
        crate::paint::fill_polygon(painter, pts.clone(), PREVIEW.gamma_multiply(0.18));
        painter.add(egui::Shape::closed_line(pts, Stroke::new(1.5, PREVIEW)));
    }
    if resp.clicked() {
        if boundary.is_none() {
            state.message = t!("msg-area-not-enclosed");
            return;
        }
        let command = cmd::AreaCreate {
            point: p.to_array(),
            scheme: Ref::Id(scheme.0),
            level: Some(Ref::Id(level.0)),
            name: None,
            number: None,
        };
        run_create(state, command);
    }
}

/// The scheme's name, or nothing when it is gone.
fn scheme_name(state: &AppState, scheme: AreaSchemeId) -> String {
    state.project().area_scheme(scheme).map(|s| s.name.clone()).unwrap_or_default()
}

/// An area boundary line: its scheme and length.
pub fn boundary_props(ui: &mut Ui, state: &mut AppState, l: &AreaBoundary) {
    section(ui, "dimensions", t!("section-dimensions"), |ui| {
        readonly_row(ui, &t!("col-area-scheme"), scheme_name(state, l.scheme));
        readonly_row(ui, &t!("prop-length"), format::length(l.length()));
    });
}

/// An area: its number and name (edited), scheme, area and perimeter.
pub fn area_props(ui: &mut Ui, state: &mut AppState, id: ElementId, a: &Area) {
    section(ui, "identity-area", t!("section-identity"), |ui| {
        for (label, field, value) in
            [(t!("col-number"), "number", a.number.clone()), (t!("col-name"), "name", a.name.clone())]
        {
            let mut text = value;
            let r = row(ui, &label, |ui| {
                crate::table::live_text(ui, ("area-text", id.0, field), &mut text, |ui, t| ui.text_edit_singleline(t))
            });
            if r.changed() {
                crate::engine_edit::element(state, id, Some(key((id, field))), |e| {
                    if let ElementKind::Area(a) = &mut e.kind {
                        if field == "number" {
                            a.number = text;
                        } else {
                            a.name = text;
                        }
                    }
                });
            }
            if r.lost_focus() {
                state.session.doc.break_merge();
            }
        }
        readonly_row(ui, &t!("col-area-scheme"), scheme_name(state, a.scheme));
    });
    section(ui, "dimensions", t!("section-dimensions"), |ui| match state.session.geom().areas.get(&id).cloned() {
        Some(boundary) => {
            readonly_row(ui, &field_label(ScheduleField::Area), format::area(cc_geom::polygon::area(&boundary)));
            readonly_row(
                ui,
                &field_label(ScheduleField::Perimeter),
                format::length(cc_geom::polygon::perimeter(&boundary)),
            );
        }
        None => readonly_row(ui, &field_label(ScheduleField::Area), t!("area-not-enclosed")),
    });
}
