//! The Finish Manager (*Manage → Standards → Room Finishes*): the project's
//! finish definitions and schemes. Every change runs a `finish_*` engine
//! command inside one undoable dialog session; OK keeps the edits and Cancel
//! undoes them all. The measurement convention lives in the Measurements &
//! Quantities dialog, which the footer links to.

use crate::dialog::Dialog;
use crate::graphics_dialog::Edits;
use crate::i18n::tr;
use crate::icons::Icon;
use crate::properties;
use crate::settings;
use crate::state::AppState;
use crate::t;
use crate::theme::PALETTE;
use cc_core::finish::{
    FinishAttribute, FinishBuildUp, FinishDef, FinishLayer, FinishLayerRole, FinishScheme, FinishUnit, FinishValue,
    SurfaceKind,
};
use cc_core::{BuildUpId, FinishId, FinishSchemeId, Uid};
use cc_engine::Ref;
use cc_engine::commands::finishes as cmd;
use egui::{Context, RichText, TextEdit, Ui};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

/// Width of the Finish Manager body.
const WIDTH: f32 = 1080.0;
/// Height of the sidebar page body.
const HEIGHT: f32 = 580.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Finishes,
    Schemes,
}

/// The open Finish Manager.
pub struct FinishManagerDialog {
    page: Page,
    selected_finish: Option<FinishId>,
    finish_draft: Option<FinishDef>,
    finish_search: String,
    selected_scheme: Option<FinishSchemeId>,
    /// The selected scheme's draft; `id = None` is an unsaved new scheme.
    scheme_draft: Option<SchemeDraft>,
    scheme_search: String,
    error: Option<String>,
    /// A short status line from the last action (e.g. a detached scheme).
    status: Option<String>,
    /// A finish whose deletion was refused as in use, waiting for a replacement.
    replace_pending: Option<FinishId>,
    replace_with: Option<FinishId>,
    custom_surface: String,
    /// Temporary text buffers for attribute fields and layer product refs of the selected finish.
    attr_allowed: BTreeMap<usize, String>,
    attr_min: BTreeMap<usize, String>,
    attr_max: BTreeMap<usize, String>,
    layer_thickness: BTreeMap<usize, String>,
    revision: u64,
    edits: Edits,
}

#[derive(Clone)]
struct SchemeDraft {
    id: Option<FinishSchemeId>,
    def: FinishScheme,
}

impl FinishManagerDialog {
    fn new(state: &AppState, edits: Edits) -> Self {
        let selected_finish = first_finish(state);
        let finish_draft = selected_finish.and_then(|id| state.project().finish_by_id(id).cloned());
        let selected_scheme = first_scheme(state);
        let scheme_draft = selected_scheme
            .and_then(|id| state.project().finish_scheme_by_id(id).cloned())
            .map(|def| SchemeDraft { id: Some(def.id), def });
        Self {
            page: Page::Finishes,
            selected_finish,
            finish_draft,
            finish_search: String::new(),
            selected_scheme,
            scheme_draft,
            scheme_search: String::new(),
            error: None,
            status: None,
            replace_pending: None,
            replace_with: None,
            custom_surface: String::new(),
            attr_allowed: BTreeMap::new(),
            attr_min: BTreeMap::new(),
            attr_max: BTreeMap::new(),
            layer_thickness: BTreeMap::new(),
            revision: state.session.doc.revision(),
            edits,
        }
    }

    fn reload(&mut self, state: &AppState) {
        self.revision = state.session.doc.revision();
        self.status = None;
        self.attr_allowed.clear();
        self.attr_min.clear();
        self.attr_max.clear();
        self.layer_thickness.clear();
        self.custom_surface.clear();
        if self.replace_pending.is_some_and(|id| state.project().finish_by_id(id).is_none()) {
            self.replace_pending = None;
            self.replace_with = None;
        }
        if let Some(id) = self.selected_finish
            && let Some(def) = state.project().finish_by_id(id)
        {
            self.finish_draft = Some(def.clone());
        } else {
            self.selected_finish = first_finish(state);
            self.finish_draft = self.selected_finish.and_then(|id| state.project().finish_by_id(id).cloned());
        }
        if self.scheme_draft.as_ref().is_none_or(|p| p.id.is_some()) {
            if let Some(id) = self.selected_scheme
                && let Some(def) = state.project().finish_scheme_by_id(id)
            {
                self.scheme_draft = Some(SchemeDraft { id: Some(def.id), def: def.clone() });
            } else {
                self.selected_scheme = first_scheme(state);
                self.scheme_draft = self
                    .selected_scheme
                    .and_then(|id| state.project().finish_scheme_by_id(id).cloned())
                    .map(|def| SchemeDraft { id: Some(def.id), def });
            }
        }
    }
}

fn first_finish(state: &AppState) -> Option<FinishId> {
    state
        .project()
        .finish_types
        .values()
        .min_by(|a, b| a.code.to_lowercase().cmp(&b.code.to_lowercase()).then(a.id.cmp(&b.id)))
        .map(|f| f.id)
}

fn first_scheme(state: &AppState) -> Option<FinishSchemeId> {
    state
        .project()
        .finish_schemes
        .values()
        .min_by(|a, b| a.code.to_lowercase().cmp(&b.code.to_lowercase()).then(a.id.cmp(&b.id)))
        .map(|p| p.id)
}

/// Open the Finish Manager (as a new, undoable dialog session).
pub fn open(state: &mut AppState) {
    if state.dialogs.finishes.is_some() {
        return;
    }
    let edits = Edits::begin(state);
    state.dialogs.finishes = Some(FinishManagerDialog::new(state, edits));
}

/// Show the Finish Manager if it is open.
pub fn show(ctx: &Context, state: &mut AppState) {
    let Some(mut d) = state.dialogs.finishes.take() else { return };
    if d.revision != state.session.doc.revision() {
        d.reload(state);
    }
    let (mut ok, mut measurements) = (0, 0);
    let response = Dialog::new("finish-manager", t!("cmd-finishes")).width(WIDTH).flush().show(
        ctx,
        |ui| {
            settings::sidebar_layout(ui, &t!("cmd-finishes"), HEIGHT, |ui, pane| match pane {
                settings::Pane::Sidebar => {
                    if settings::nav_item(ui, Icon::Finishes, &t!("fm-page-finishes"), d.page == Page::Finishes)
                        .clicked()
                    {
                        d.page = Page::Finishes;
                    }
                    if settings::nav_item(ui, Icon::FinishScheme, &t!("fm-page-schemes"), d.page == Page::Schemes)
                        .clicked()
                    {
                        d.page = Page::Schemes;
                    }
                }
                settings::Pane::Page => match d.page {
                    Page::Finishes => finishes_page(ui, state, &mut d),
                    Page::Schemes => schemes_page(ui, state, &mut d),
                },
            });
        },
        |f| {
            measurements = f.extra(t!("cmd-measurements"));
            ok = f.primary(t!("action-ok"));
            f.secondary(t!("action-cancel"));
        },
    );
    if response.clicked == Some(measurements) {
        if commit_pending(state, &mut d) {
            state.dialogs.finishes = Some(d);
        } else {
            d.edits.finish(state, true);
            state.dialogs.finishes = None;
            crate::measurements_dialog::open(state);
        }
        return;
    }
    let mut keep = match response.clicked {
        Some(i) => Some(i == ok),
        None if response.dismissed => Some(false),
        None => None,
    };
    if keep == Some(true) && commit_pending(state, &mut d) {
        // A refusal keeps the dialog open with its error shown.
        keep = None;
    }
    if let Some(keep) = keep {
        d.edits.finish(state, keep);
        state.dialogs.finishes = None;
    } else {
        state.dialogs.finishes = Some(d);
    }
}

/// Commit uncommitted finish/scheme drafts when OK is pressed. Returns
/// whether a refusal kept the dialog open.
fn commit_pending(state: &mut AppState, d: &mut FinishManagerDialog) -> bool {
    let finish_changed = d.finish_draft.as_ref().is_some_and(|def| state.project().finish_by_id(def.id) != Some(def));
    if finish_changed
        && let Some(def) = d.finish_draft.clone()
        && !commit_finish_def(state, d, &def)
    {
        return true;
    }
    let scheme_changed = d
        .scheme_draft
        .as_ref()
        .is_some_and(|p| p.id.is_some_and(|id| state.project().finish_scheme_by_id(id) != Some(&p.def)));
    if scheme_changed
        && let Some(draft) = d.scheme_draft.clone()
        && !commit_scheme(state, d, &draft)
    {
        return true;
    }
    false
}

fn run<C: cc_engine::Command + serde::Serialize>(
    state: &mut AppState,
    error: &mut Option<String>,
    command: C,
) -> Option<serde_json::Value> {
    match state.session.run(command) {
        Ok(out) => {
            *error = None;
            Some(out)
        }
        Err(e) => {
            *error = Some(e.message);
            None
        }
    }
}

fn unit_arg(u: FinishUnit) -> cmd::UnitArg {
    match u {
        FinishUnit::SquareMetre => cmd::UnitArg::SquareMetre,
        FinishUnit::Metre => cmd::UnitArg::Metre,
        FinishUnit::Each => cmd::UnitArg::Each,
    }
}

fn finish_set_from(def: &FinishDef) -> cmd::FinishSet {
    cmd::FinishSet {
        finish: def.id.0,
        code: Some(def.code.clone()),
        name: Some(def.name.clone()),
        description: Some(def.description.clone()),
        surface: Some(def.surface.as_str().to_string()),
        unit: Some(unit_arg(def.unit)),
        material: Some(def.material.as_ref().map(|m| Ref::Name(m.clone()))),
        attributes: Some(json!(def.attributes)),
        build_up: Some(Some(def.build_up.as_ref().map_or(serde_json::Value::Null, |b| json!({"layers": b.layers})))),
    }
}

fn commit_finish_def(state: &mut AppState, d: &mut FinishManagerDialog, def: &FinishDef) -> bool {
    let command = finish_set_from(def);
    if run(state, &mut d.error, command).is_none() {
        return false;
    }
    d.revision = state.session.doc.revision();
    if let Some(saved) = state.project().finish_by_id(def.id) {
        d.finish_draft = Some(saved.clone());
    }
    d.attr_allowed.clear();
    d.attr_min.clear();
    d.attr_max.clear();
    d.layer_thickness.clear();
    true
}

fn commit_scheme(state: &mut AppState, d: &mut FinishManagerDialog, draft: &SchemeDraft) -> bool {
    match draft.id {
        Some(id) => {
            let command = cmd::FinishSchemeSet {
                scheme: id.0,
                code: Some(draft.def.code.clone()),
                name: Some(draft.def.name.clone()),
                surfaces: Some(json!(draft.def.surfaces)),
            };
            if run(state, &mut d.error, command).is_none() {
                return false;
            }
            d.revision = state.session.doc.revision();
            if let Some(saved) = state.project().finish_scheme_by_id(id) {
                d.scheme_draft = Some(SchemeDraft { id: Some(id), def: saved.clone() });
            }
            true
        }
        None => false,
    }
}

fn unique_code(prefix: &str, taken: impl Iterator<Item = String>) -> String {
    let taken: BTreeSet<String> = taken.map(|s| s.to_lowercase()).collect();
    for n in 1..100_000 {
        let code = format!("{prefix}{n}");
        if !taken.contains(&code.to_lowercase()) {
            return code;
        }
    }
    format!("{prefix}1")
}

fn unique_dup_code(base: &str, taken: impl Iterator<Item = String>) -> String {
    let taken: BTreeSet<String> = taken.map(|s| s.to_lowercase()).collect();
    for n in 2..100_000 {
        let code = format!("{base}-{n}");
        if !taken.contains(&code.to_lowercase()) {
            return code;
        }
    }
    format!("{base}-copy")
}

fn surface_label(surface: &SurfaceKind) -> String {
    match surface.as_str() {
        SurfaceKind::FLOOR => tr("fm-surface-floor"),
        SurfaceKind::WALL => tr("fm-surface-wall"),
        SurfaceKind::CEILING => tr("fm-surface-ceiling"),
        SurfaceKind::BASE => tr("fm-surface-base"),
        _ => surface.as_str().to_string(),
    }
}

fn unit_label(unit: FinishUnit) -> String {
    match unit {
        FinishUnit::SquareMetre => tr("fm-unit-square-metre"),
        FinishUnit::Metre => tr("fm-unit-metre"),
        FinishUnit::Each => tr("fm-unit-each"),
    }
}

fn role_label(role: FinishLayerRole) -> String {
    let key = format!("fm-role-{}", role.code().replace('_', "-"));
    tr(&key)
}

fn surface_options(state: &AppState, include: Option<&SurfaceKind>) -> Vec<SurfaceKind> {
    let mut out: Vec<SurfaceKind> =
        [SurfaceKind::floor(), SurfaceKind::wall(), SurfaceKind::ceiling(), SurfaceKind::base()].into_iter().collect();
    let p = state.project();
    for s in p.finish_surfaces.iter().chain(p.finish_types.values().map(|f| &f.surface)) {
        if !out.contains(s) {
            out.push(s.clone());
        }
    }
    if let Some(s) = include
        && !out.contains(s)
    {
        out.push(s.clone());
    }
    out
}

fn finishes_page(ui: &mut Ui, state: &mut AppState, d: &mut FinishManagerDialog) {
    settings::page(ui, "fm-finishes", &t!("fm-finishes-title"), &t!("fm-finishes-desc"), false, |ui| {
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(235.0);
                ui.add(TextEdit::singleline(&mut d.finish_search).hint_text(t!("fm-search")).desired_width(235.0));
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if settings::button(ui, true, &t!("fm-new")).clicked() {
                        let code = unique_code("F", state.project().finish_types.values().map(|f| f.code.clone()));
                        let surface = SurfaceKind::floor();
                        let command = cmd::FinishCreate {
                            code,
                            name: t!("fm-new-finish"),
                            surface: surface.as_str().to_string(),
                            unit: cmd::UnitArg::SquareMetre,
                            material: None,
                            description: None,
                            attributes: None,
                            build_up: None,
                        };
                        if let Some(out) = run(state, &mut d.error, command)
                            && let Some(id) = out["id"].as_u64()
                        {
                            let id = FinishId(id);
                            d.selected_finish = Some(id);
                            d.finish_draft = state.project().finish_by_id(id).cloned();
                            d.replace_pending = None;
                            d.status = None;
                            d.revision = state.session.doc.revision();
                        }
                    }
                    let can_dup = d.finish_draft.is_some();
                    if settings::button(ui, can_dup, &t!("fm-duplicate")).clicked()
                        && let Some(src) = d.finish_draft.clone()
                    {
                        let code =
                            unique_dup_code(&src.code, state.project().finish_types.values().map(|f| f.code.clone()));
                        let command = cmd::FinishCreate {
                            code,
                            name: src.name.clone(),
                            surface: src.surface.as_str().to_string(),
                            unit: unit_arg(src.unit),
                            material: src.material.as_ref().map(|m| Ref::Name(m.clone())),
                            description: Some(src.description.clone()),
                            attributes: Some(json!(src.attributes)),
                            build_up: Some(
                                src.build_up.as_ref().map_or(serde_json::Value::Null, |b| json!({"layers": b.layers})),
                            ),
                        };
                        if let Some(out) = run(state, &mut d.error, command)
                            && let Some(id) = out["id"].as_u64()
                        {
                            let id = FinishId(id);
                            d.selected_finish = Some(id);
                            d.finish_draft = state.project().finish_by_id(id).cloned();
                            d.replace_pending = None;
                            d.status = None;
                            d.revision = state.session.doc.revision();
                        }
                    }
                    let can_del = d.finish_draft.is_some();
                    if settings::button(ui, can_del, &t!("action-delete")).clicked()
                        && let Some(def) = d.finish_draft.clone()
                    {
                        if run(state, &mut d.error, cmd::FinishDelete { finish: def.id.0, replace_with: None })
                            .is_some()
                        {
                            d.revision = state.session.doc.revision();
                            d.selected_finish = first_finish(state);
                            d.finish_draft = d.selected_finish.and_then(|id| state.project().finish_by_id(id).cloned());
                            d.replace_pending = None;
                        } else if !state.project().finish_users(def.id).is_empty() {
                            d.replace_pending = Some(def.id);
                            d.replace_with = None;
                            d.error = None;
                        }
                    }
                });
                ui.add_space(6.0);
                let search = d.finish_search.to_lowercase();
                let mut rows: Vec<FinishDef> = state
                    .project()
                    .finish_types
                    .values()
                    .filter(|f| {
                        search.is_empty()
                            || f.code.to_lowercase().contains(&search)
                            || f.name.to_lowercase().contains(&search)
                            || f.description.to_lowercase().contains(&search)
                    })
                    .cloned()
                    .collect();
                rows.sort_by(|a, b| a.code.to_lowercase().cmp(&b.code.to_lowercase()).then(a.id.cmp(&b.id)));
                egui::ScrollArea::vertical()
                    .id_salt("fm-finish-list")
                    .max_height(395.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        if rows.is_empty() {
                            ui.label(crate::theme::muted(t!("fm-none")));
                        }
                        for row in rows {
                            let label = format!("{}  {} — {}", row.code, surface_label(&row.surface), row.name);
                            if ui.selectable_label(d.selected_finish == Some(row.id), label).clicked() {
                                d.selected_finish = Some(row.id);
                                d.finish_draft = Some(row.clone());
                                d.replace_pending = None;
                                d.status = None;
                                d.error = None;
                                d.attr_allowed.clear();
                                d.attr_min.clear();
                                d.attr_max.clear();
                                d.layer_thickness.clear();
                            }
                        }
                    });
            });
            ui.separator();
            ui.vertical(|ui| {
                ui.set_width((ui.available_width() - 4.0).max(320.0));
                if let Some(pid) = d.replace_pending {
                    let p = state.project();
                    let code = p.finish_by_id(pid).map(|f| f.code.clone()).unwrap_or_default();
                    let surface = p.finish_by_id(pid).map(|f| f.surface.clone());
                    let users = p.finish_users(pid);
                    let rooms: Vec<String> = users
                        .rooms
                        .iter()
                        .filter_map(|id| p.element(*id))
                        .map(|e| match &e.kind {
                            cc_core::ElementKind::Room(r) => format!("{} — {}", r.number, r.name),
                            _ => e.id.to_string(),
                        })
                        .collect();
                    let schemes: Vec<String> = users
                        .schemes
                        .iter()
                        .filter_map(|id| p.finish_scheme_by_id(*id))
                        .map(|x| format!("{} — {}", x.code, x.name))
                        .collect();
                    let mut candidates: Vec<(FinishId, String)> = p
                        .finish_types
                        .values()
                        .filter(|f| f.id != pid && surface.as_ref() == Some(&f.surface))
                        .map(|f| (f.id, format!("{} — {}", f.code, f.name)))
                        .collect();
                    candidates.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()).then(a.0.cmp(&b.0)));
                    ui.group(|ui| {
                        ui.label(
                            RichText::new(t!("fm-delete-in-use", "code" => code)).size(13.0).color(PALETTE.danger),
                        );
                        ui.label(
                            RichText::new(t!(
                                "fm-delete-in-use-detail",
                                "rooms" => if rooms.is_empty() { "—".to_string() } else { rooms.join(", ") },
                                "schemes" => if schemes.is_empty() { "—".to_string() } else { schemes.join(", ") }
                            ))
                            .size(12.0)
                            .color(PALETTE.text_muted),
                        );
                        if candidates.is_empty() {
                            ui.label(t!("fm-no-replacement"));
                        } else {
                            let current = d.replace_with;
                            let shown = candidates
                                .iter()
                                .find(|(id, _)| Some(*id) == current)
                                .map(|(_, l)| l.clone())
                                .unwrap_or_else(|| t!("fm-select-replacement"));
                            ui.horizontal(|ui| {
                                ui.label(t!("fm-replace-with"));
                                egui::ComboBox::from_id_salt("fm-replace-with")
                                    .width(240.0)
                                    .selected_text(shown)
                                    .show_ui(ui, |ui| {
                                        for (id, label) in &candidates {
                                            ui.selectable_value(&mut d.replace_with, Some(*id), label);
                                        }
                                    });
                            });
                        }
                        ui.horizontal(|ui| {
                            if settings::button(ui, d.replace_with.is_some(), &t!("fm-replace-delete")).clicked()
                                && let Some(rep) = d.replace_with
                                && run(
                                    state,
                                    &mut d.error,
                                    cmd::FinishDelete { finish: pid.0, replace_with: Some(rep.0) },
                                )
                                .is_some()
                            {
                                d.revision = state.session.doc.revision();
                                d.replace_pending = None;
                                d.replace_with = None;
                                d.selected_finish = first_finish(state);
                                d.finish_draft =
                                    d.selected_finish.and_then(|id| state.project().finish_by_id(id).cloned());
                                d.status = Some(t!("fm-finish-replaced"));
                            }
                            if settings::button(ui, true, &t!("fm-cancel-delete")).clicked() {
                                d.replace_pending = None;
                                d.replace_with = None;
                                d.error = None;
                            }
                        });
                    });
                    ui.add_space(6.0);
                }
                if let Some(message) = &d.error {
                    ui.add_space(2.0);
                    ui.label(RichText::new(message).size(12.0).color(PALETTE.danger));
                }
                if let Some(status) = &d.status {
                    ui.label(RichText::new(status).size(12.0).color(PALETTE.text_muted));
                }
                if let Some(def) = d.finish_draft.take() {
                    let mut def = def;
                    let mut commit = false;
                    finish_editor(ui, state, d, &mut def, &mut commit);
                    let committed = commit && commit_finish_def(state, d, &def);
                    if !committed {
                        d.finish_draft = Some(def);
                    }
                } else {
                    settings::empty_state(ui, Icon::Finishes, &t!("fm-select-finish"));
                }
            });
        });
    });
}

fn finish_editor(
    ui: &mut Ui,
    state: &mut AppState,
    d: &mut FinishManagerDialog,
    def: &mut FinishDef,
    commit: &mut bool,
) {
    egui::ScrollArea::vertical().id_salt("fm-finish-editor").max_height(430.0).auto_shrink([false, true]).show(
        ui,
        |ui| {
            ui.set_width(ui.available_width());
            egui::Grid::new("fm-finish-main").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                ui.label(t!("fm-code"));
                if ui.add(TextEdit::singleline(&mut def.code).desired_width(220.0)).lost_focus() {
                    *commit = true;
                }
                ui.end_row();
                ui.label(t!("fm-name"));
                if ui.add(TextEdit::singleline(&mut def.name).desired_width(320.0)).lost_focus() {
                    *commit = true;
                }
                ui.end_row();
                ui.label(t!("fm-description"));
                if ui.add(TextEdit::multiline(&mut def.description).desired_rows(2).desired_width(360.0)).lost_focus() {
                    *commit = true;
                }
                ui.end_row();
                ui.label(t!("fm-surface"));
                ui.vertical(|ui| {
                    let options = surface_options(state, Some(&def.surface));
                    let mut chosen = def.surface.clone();
                    let before = chosen.clone();
                    egui::ComboBox::from_id_salt("fm-surface-combo")
                        .width(180.0)
                        .selected_text(surface_label(&chosen))
                        .show_ui(ui, |ui| {
                            for option in &options {
                                ui.selectable_value(&mut chosen, option.clone(), surface_label(option));
                            }
                        });
                    if chosen != before {
                        def.surface = chosen;
                        *commit = true;
                    }
                    ui.horizontal(|ui| {
                        ui.add(
                            TextEdit::singleline(&mut d.custom_surface)
                                .hint_text(t!("fm-custom-surface"))
                                .desired_width(130.0),
                        );
                        if settings::button(ui, true, &t!("fm-use-custom")).clicked() {
                            match SurfaceKind::parse(&d.custom_surface) {
                                Some(s) => {
                                    def.surface = s;
                                    d.custom_surface.clear();
                                    *commit = true;
                                }
                                None => d.error = Some(t!("fm-bad-surface")),
                            }
                        }
                    });
                });
                ui.end_row();
                ui.label(t!("fm-unit"));
                let mut unit = def.unit;
                let before = unit;
                egui::ComboBox::from_id_salt("fm-unit-combo").width(140.0).selected_text(unit_label(unit)).show_ui(
                    ui,
                    |ui| {
                        for option in FinishUnit::ALL {
                            ui.selectable_value(&mut unit, option, unit_label(option));
                        }
                    },
                );
                if unit != before {
                    def.unit = unit;
                    *commit = true;
                }
                ui.end_row();
            });
            ui.add_space(4.0);
            ui.label(RichText::new(format!("{}: {}", t!("fm-id"), def.id)).size(11.0).color(PALETTE.text_muted));
            ui.add_space(8.0);

            // Project material that represents the finish product
            ui.label(RichText::new(t!("fm-material")).family(crate::theme::semibold()));
            let materials: Vec<String> = state.project().materials.iter().map(|m| m.name.clone()).collect();
            let current = def.material.clone().unwrap_or_default();
            let mut chosen = current.clone();
            egui::ComboBox::from_id_salt("fm-finish-material")
                .width(220.0)
                .selected_text(if chosen.is_empty() { t!("fm-not-set") } else { chosen.clone() })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut chosen, String::new(), t!("fm-not-set"));
                    for name in &materials {
                        ui.selectable_value(&mut chosen, name.clone(), name);
                    }
                });
            if chosen != current {
                def.material = if chosen.is_empty() { None } else { Some(chosen) };
                *commit = true;
            }
            if materials.is_empty() {
                ui.label(RichText::new(t!("fm-no-materials")).size(11.5).color(PALETTE.text_muted));
            } else {
                ui.label(RichText::new(t!("fm-material-hint")).size(11.0).color(PALETTE.text_muted));
            }
            if let Some(m) = def.material.as_deref().and_then(|name| state.project().material(name)) {
                ui.label(
                    RichText::new(format!(
                        "{}: {}  •  {}: {}",
                        t!("fm-material-class"),
                        tr(m.identity.class.key()),
                        t!("fm-appearance"),
                        tr(m.appearance.finish.key())
                    ))
                    .size(11.5)
                    .color(PALETTE.text_muted),
                );
                let mut product = Vec::new();
                if !m.identity.manufacturer.is_empty() {
                    product.push(m.identity.manufacturer.clone());
                }
                if !m.identity.model.is_empty() {
                    product.push(m.identity.model.clone());
                }
                if !m.identity.url.is_empty() {
                    product.push(m.identity.url.clone());
                }
                if !product.is_empty() {
                    ui.label(RichText::new(product.join(" · ")).size(11.0).color(PALETTE.text_muted));
                }
            }
            ui.add_space(8.0);

            // Attributes
            ui.horizontal(|ui| {
                ui.label(RichText::new(t!("fm-attributes")).family(crate::theme::semibold()));
                if settings::button(ui, true, &t!("fm-add-attribute")).clicked() {
                    def.attributes.push(FinishAttribute {
                        name: String::new(),
                        definition: String::new(),
                        source: String::new(),
                        value: FinishValue::Text { value: String::new() },
                        allowed: Vec::new(),
                        min: None,
                        max: None,
                    });
                    d.attr_allowed.clear();
                    d.attr_min.clear();
                    d.attr_max.clear();
                    *commit = true;
                }
            });
            let mut remove_attr = None;
            for (i, attr) in def.attributes.iter_mut().enumerate() {
                ui.group(|ui| {
                    ui.horizontal(|ui| {
                        if ui
                            .add(TextEdit::singleline(&mut attr.name).hint_text(t!("fm-name")).desired_width(130.0))
                            .lost_focus()
                        {
                            *commit = true;
                        }
                        let mut kind = match attr.value {
                            FinishValue::Text { .. } => 0u8,
                            FinishValue::Number { .. } => 1,
                            FinishValue::Bool { .. } => 2,
                            FinishValue::Choice { .. } => 3,
                        };
                        let before = kind;
                        egui::ComboBox::from_id_salt(("fm-attr-kind", i))
                            .width(90.0)
                            .selected_text(tr(match kind {
                                0 => "fm-kind-text",
                                1 => "fm-kind-number",
                                2 => "fm-kind-bool",
                                _ => "fm-kind-choice",
                            }))
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut kind, 0, tr("fm-kind-text"));
                                ui.selectable_value(&mut kind, 1, tr("fm-kind-number"));
                                ui.selectable_value(&mut kind, 2, tr("fm-kind-bool"));
                                ui.selectable_value(&mut kind, 3, tr("fm-kind-choice"));
                            });
                        if kind != before {
                            attr.value = match kind {
                                0 => FinishValue::Text { value: String::new() },
                                1 => FinishValue::Number { value: 0.0, unit: String::new() },
                                2 => FinishValue::Bool { value: false },
                                _ => FinishValue::Choice { value: attr.allowed.first().cloned().unwrap_or_default() },
                            };
                            *commit = true;
                        }
                        match &mut attr.value {
                            FinishValue::Text { value } => {
                                if ui
                                    .add(TextEdit::singleline(value).hint_text(t!("fm-value")).desired_width(110.0))
                                    .lost_focus()
                                {
                                    *commit = true;
                                }
                            }
                            FinishValue::Number { value, unit } => {
                                let r = ui.add(egui::DragValue::new(value).speed(0.1));
                                if r.changed() {
                                    *commit = true;
                                }
                                if ui
                                    .add(TextEdit::singleline(unit).hint_text(t!("fm-unit")).desired_width(55.0))
                                    .lost_focus()
                                {
                                    *commit = true;
                                }
                            }
                            FinishValue::Bool { value } => {
                                if ui.checkbox(value, t!("fm-yes")).changed() {
                                    *commit = true;
                                }
                            }
                            FinishValue::Choice { value } => {
                                if attr.allowed.is_empty() {
                                    if ui
                                        .add(TextEdit::singleline(value).hint_text(t!("fm-value")).desired_width(110.0))
                                        .lost_focus()
                                    {
                                        *commit = true;
                                    }
                                } else {
                                    let mut current = value.clone();
                                    egui::ComboBox::from_id_salt(("fm-attr-choice", i))
                                        .width(110.0)
                                        .selected_text(current.clone())
                                        .show_ui(ui, |ui| {
                                            for option in &attr.allowed {
                                                ui.selectable_value(&mut current, option.clone(), option);
                                            }
                                        });
                                    if current != *value {
                                        *value = current;
                                        *commit = true;
                                    }
                                }
                            }
                        }
                        if settings::button(ui, true, &t!("action-delete")).clicked() {
                            remove_attr = Some(i);
                        }
                    });
                    ui.horizontal(|ui| {
                        if ui
                            .add(
                                TextEdit::singleline(&mut attr.definition)
                                    .hint_text(t!("fm-attribute-definition"))
                                    .desired_width(170.0),
                            )
                            .lost_focus()
                        {
                            *commit = true;
                        }
                        if ui
                            .add(TextEdit::singleline(&mut attr.source).hint_text(t!("fm-source")).desired_width(150.0))
                            .lost_focus()
                        {
                            *commit = true;
                        }
                    });
                    if matches!(attr.value, FinishValue::Number { .. } | FinishValue::Choice { .. }) {
                        ui.horizontal(|ui| {
                            if matches!(attr.value, FinishValue::Choice { .. }) {
                                let mut text = d.attr_allowed.remove(&i).unwrap_or_else(|| attr.allowed.join(", "));
                                let r = ui.add(
                                    TextEdit::singleline(&mut text).hint_text(t!("fm-allowed")).desired_width(190.0),
                                );
                                if r.changed() {
                                    d.attr_allowed.insert(i, text);
                                } else if r.lost_focus() {
                                    attr.allowed = text
                                        .split(',')
                                        .map(|s| s.trim().to_string())
                                        .filter(|s| !s.is_empty())
                                        .collect();
                                    *commit = true;
                                } else {
                                    d.attr_allowed.insert(i, text);
                                }
                            } else {
                                let mut min = d
                                    .attr_min
                                    .remove(&i)
                                    .unwrap_or_else(|| attr.min.map(|v| v.to_string()).unwrap_or_default());
                                let r =
                                    ui.add(TextEdit::singleline(&mut min).hint_text(t!("fm-min")).desired_width(80.0));
                                if r.lost_focus() {
                                    attr.min = if min.trim().is_empty() {
                                        None
                                    } else {
                                        match min.trim().parse::<f64>() {
                                            Ok(v) if v.is_finite() => Some(v),
                                            _ => {
                                                d.error = Some(t!("fm-bad-number"));
                                                attr.min
                                            }
                                        }
                                    };
                                    *commit = true;
                                } else {
                                    d.attr_min.insert(i, min);
                                }
                                let mut max = d
                                    .attr_max
                                    .remove(&i)
                                    .unwrap_or_else(|| attr.max.map(|v| v.to_string()).unwrap_or_default());
                                let r =
                                    ui.add(TextEdit::singleline(&mut max).hint_text(t!("fm-max")).desired_width(80.0));
                                if r.lost_focus() {
                                    attr.max = if max.trim().is_empty() {
                                        None
                                    } else {
                                        match max.trim().parse::<f64>() {
                                            Ok(v) if v.is_finite() => Some(v),
                                            _ => {
                                                d.error = Some(t!("fm-bad-number"));
                                                attr.max
                                            }
                                        }
                                    };
                                    *commit = true;
                                } else {
                                    d.attr_max.insert(i, max);
                                }
                            }
                        });
                    }
                });
            }
            if let Some(i) = remove_attr {
                def.attributes.remove(i);
                d.attr_allowed.clear();
                d.attr_min.clear();
                d.attr_max.clear();
                *commit = true;
            }
            ui.add_space(8.0);

            // Build-up layers
            ui.horizontal(|ui| {
                ui.label(RichText::new(t!("fm-build-up")).family(crate::theme::semibold()));
                if def.build_up.is_none() && settings::button(ui, true, &t!("fm-add-build-up")).clicked() {
                    def.build_up = Some(FinishBuildUp { id: BuildUpId(0), uid: Uid::default(), layers: Vec::new() });
                    *commit = true;
                }
            });
            let mut add_layer = false;
            let mut remove_build_up = false;
            if let Some(build) = &mut def.build_up {
                let mut remove_layer = None;
                let mut move_layer: Option<(usize, usize)> = None;
                let count = build.layers.len();
                for (i, layer) in build.layers.iter_mut().enumerate() {
                    ui.group(|ui| {
                        ui.horizontal(|ui| {
                            if ui
                                .add(
                                    TextEdit::singleline(&mut layer.name)
                                        .hint_text(t!("fm-layer-name"))
                                        .desired_width(110.0),
                                )
                                .lost_focus()
                            {
                                *commit = true;
                            }
                            let before = layer.role;
                            egui::ComboBox::from_id_salt(("fm-layer-role", i))
                                .width(95.0)
                                .selected_text(role_label(layer.role))
                                .show_ui(ui, |ui| {
                                    for role in FinishLayerRole::ALL {
                                        ui.selectable_value(&mut layer.role, role, role_label(role));
                                    }
                                });
                            if layer.role != before {
                                *commit = true;
                            }
                            let mut has = layer.thickness.is_some();
                            if ui.checkbox(&mut has, t!("fm-thickness")).changed() {
                                layer.thickness = if has { Some(0.01) } else { None };
                                *commit = true;
                            }
                            if let Some(t) = &mut layer.thickness {
                                let r = ui.add(properties::length_drag(t));
                                if r.changed() {
                                    *commit = true;
                                }
                            }
                            if i > 0 && ui.small_button("↑").clicked() {
                                move_layer = Some((i, i - 1));
                            }
                            if i + 1 < count && ui.small_button("↓").clicked() {
                                move_layer = Some((i, i + 1));
                            }
                            if settings::button(ui, true, &t!("action-delete")).clicked() {
                                remove_layer = Some(i);
                            }
                        });
                        ui.horizontal(|ui| {
                            let materials: Vec<String> =
                                state.project().materials.iter().map(|m| m.name.clone()).collect();
                            let before = layer.material.clone();
                            egui::ComboBox::from_id_salt(("fm-layer-material", i))
                                .width(160.0)
                                .selected_text(if before.is_empty() { t!("fm-not-set") } else { before.clone() })
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(&mut layer.material, String::new(), t!("fm-not-set"));
                                    for name in &materials {
                                        ui.selectable_value(&mut layer.material, name.clone(), name);
                                    }
                                });
                            if layer.material != before {
                                *commit = true;
                            }
                            if ui
                                .add(
                                    TextEdit::singleline(&mut layer.note).hint_text(t!("fm-note")).desired_width(220.0),
                                )
                                .lost_focus()
                            {
                                *commit = true;
                            }
                        });
                    });
                }
                if let Some((a, b)) = move_layer {
                    build.layers.swap(a, b);
                    *commit = true;
                }
                if let Some(i) = remove_layer {
                    build.layers.remove(i);
                    *commit = true;
                }
                ui.horizontal(|ui| {
                    if settings::button(ui, true, &t!("fm-add-layer")).clicked() {
                        add_layer = true;
                    }
                    if settings::button(ui, true, &t!("fm-remove-build-up")).clicked() {
                        remove_build_up = true;
                    }
                });
            }
            if add_layer && let Some(build) = &mut def.build_up {
                build.layers.push(FinishLayer { name: String::new(), ..Default::default() });
                *commit = true;
            }
            if remove_build_up {
                def.build_up = None;
                *commit = true;
            }
        },
    );
}

fn schemes_page(ui: &mut Ui, state: &mut AppState, d: &mut FinishManagerDialog) {
    settings::page(ui, "fm-schemes", &t!("fm-schemes-title"), &t!("fm-schemes-desc"), false, |ui| {
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(235.0);
                ui.add(TextEdit::singleline(&mut d.scheme_search).hint_text(t!("fm-search")).desired_width(235.0));
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if settings::button(ui, true, &t!("fm-new")).clicked() {
                        let code = unique_code("FS", state.project().finish_schemes.values().map(|p| p.code.clone()));
                        let def = FinishScheme {
                            id: FinishSchemeId(0),
                            uid: Uid::default(),
                            code,
                            name: t!("fm-new-scheme"),
                            surfaces: BTreeMap::new(),
                        };
                        d.scheme_draft = Some(SchemeDraft { id: None, def });
                        d.selected_scheme = None;
                        d.error = None;
                        d.status = None;
                    }
                    let can_dup = d.scheme_draft.as_ref().is_some_and(|p| p.id.is_some());
                    if settings::button(ui, can_dup, &t!("fm-duplicate")).clicked()
                        && let Some(src) = d.scheme_draft.clone().filter(|p| p.id.is_some())
                    {
                        let code = unique_dup_code(
                            &src.def.code,
                            state.project().finish_schemes.values().map(|p| p.code.clone()),
                        );
                        let command = cmd::FinishSchemeCreate {
                            code,
                            name: src.def.name.clone(),
                            surfaces: json!(src.def.surfaces),
                        };
                        if let Some(out) = run(state, &mut d.error, command)
                            && let Some(id) = out["id"].as_u64()
                        {
                            let id = FinishSchemeId(id);
                            d.selected_scheme = Some(id);
                            d.scheme_draft = state
                                .project()
                                .finish_scheme_by_id(id)
                                .cloned()
                                .map(|def| SchemeDraft { id: Some(id), def });
                            d.status = None;
                            d.revision = state.session.doc.revision();
                        }
                    }
                    let can_del = d.scheme_draft.as_ref().is_some_and(|p| p.id.is_some());
                    if settings::button(ui, can_del, &t!("action-delete")).clicked()
                        && let Some(id) = d.scheme_draft.as_ref().and_then(|p| p.id)
                    {
                        let detached = state.project().finish_scheme_rooms(id).len();
                        if run(state, &mut d.error, cmd::FinishSchemeDelete { scheme: id.0 }).is_some() {
                            d.revision = state.session.doc.revision();
                            d.selected_scheme = first_scheme(state);
                            d.scheme_draft = d
                                .selected_scheme
                                .and_then(|id| state.project().finish_scheme_by_id(id).cloned())
                                .map(|def| SchemeDraft { id: Some(def.id), def });
                            d.status = Some(t!("fm-scheme-detached", "count" => detached.to_string()));
                        }
                    }
                });
                ui.add_space(6.0);
                let search = d.scheme_search.to_lowercase();
                let mut rows: Vec<FinishScheme> = state
                    .project()
                    .finish_schemes
                    .values()
                    .filter(|p| {
                        search.is_empty()
                            || p.code.to_lowercase().contains(&search)
                            || p.name.to_lowercase().contains(&search)
                    })
                    .cloned()
                    .collect();
                rows.sort_by(|a, b| a.code.to_lowercase().cmp(&b.code.to_lowercase()).then(a.id.cmp(&b.id)));
                egui::ScrollArea::vertical()
                    .id_salt("fm-scheme-list")
                    .max_height(395.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        if rows.is_empty() {
                            ui.label(crate::theme::muted(t!("fm-none")));
                        }
                        for row in rows {
                            let label = format!("{} — {}", row.code, row.name);
                            if ui.selectable_label(d.selected_scheme == Some(row.id), label).clicked() {
                                d.selected_scheme = Some(row.id);
                                d.scheme_draft = Some(SchemeDraft { id: Some(row.id), def: row.clone() });
                                d.error = None;
                                d.status = None;
                            }
                        }
                    });
            });
            ui.separator();
            ui.vertical(|ui| {
                ui.set_width((ui.available_width() - 4.0).max(320.0));
                if let Some(message) = &d.error {
                    ui.label(RichText::new(message).size(12.0).color(PALETTE.danger));
                }
                if let Some(status) = &d.status {
                    ui.label(RichText::new(status).size(12.0).color(PALETTE.text_muted));
                }
                if let Some(draft) = d.scheme_draft.take() {
                    let mut draft = draft;
                    let mut commit = false;
                    scheme_editor(ui, state, &mut draft, &mut commit);
                    if draft.id.is_none() {
                        ui.add_space(8.0);
                        let ready = !draft.def.code.trim().is_empty()
                            && !draft.def.name.trim().is_empty()
                            && !draft.def.surfaces.is_empty();
                        if settings::button(ui, ready, &t!("fm-create-scheme")).clicked() {
                            let command = cmd::FinishSchemeCreate {
                                code: draft.def.code.clone(),
                                name: draft.def.name.clone(),
                                surfaces: json!(draft.def.surfaces),
                            };
                            if let Some(out) = run(state, &mut d.error, command)
                                && let Some(id) = out["id"].as_u64()
                            {
                                let id = FinishSchemeId(id);
                                d.selected_scheme = Some(id);
                                d.scheme_draft = state
                                    .project()
                                    .finish_scheme_by_id(id)
                                    .cloned()
                                    .map(|def| SchemeDraft { id: Some(id), def });
                                d.revision = state.session.doc.revision();
                                return;
                            }
                        }
                        d.scheme_draft = Some(draft);
                    } else {
                        let committed = commit && commit_scheme(state, d, &draft);
                        if !committed {
                            d.scheme_draft = Some(draft);
                        }
                    }
                } else {
                    settings::empty_state(ui, Icon::FinishScheme, &t!("fm-select-scheme"));
                }
            });
        });
    });
}

fn scheme_editor(ui: &mut Ui, state: &mut AppState, draft: &mut SchemeDraft, commit: &mut bool) {
    egui::ScrollArea::vertical().id_salt("fm-scheme-editor").max_height(430.0).auto_shrink([false, true]).show(
        ui,
        |ui| {
            ui.set_width(ui.available_width());
            egui::Grid::new("fm-scheme-main").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                ui.label(t!("fm-code"));
                if ui.add(TextEdit::singleline(&mut draft.def.code).desired_width(220.0)).lost_focus() {
                    *commit = true;
                }
                ui.end_row();
                ui.label(t!("fm-name"));
                if ui.add(TextEdit::singleline(&mut draft.def.name).desired_width(320.0)).lost_focus() {
                    *commit = true;
                }
                ui.end_row();
            });
            ui.add_space(10.0);
            let mut surfaces = surface_options(state, None);
            for key in draft.def.surfaces.keys() {
                if !surfaces.contains(key) {
                    surfaces.push(key.clone());
                }
            }
            let finishes: Vec<(FinishId, String)> = {
                let mut list: Vec<&FinishDef> = state.project().finish_types.values().collect();
                list.sort_by(|a, b| a.code.to_lowercase().cmp(&b.code.to_lowercase()).then(a.id.cmp(&b.id)));
                list.into_iter().map(|f| (f.id, format!("{} — {}", f.code, f.name))).collect()
            };
            for surface in surfaces {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(surface_label(&surface)).strong());
                    let current = draft.def.surfaces.get(&surface).copied().unwrap_or(FinishId(0));
                    let mut chosen = current;
                    let label = finishes
                        .iter()
                        .find(|(id, _)| *id == current)
                        .map(|(_, l)| l.clone())
                        .unwrap_or_else(|| t!("fm-not-set"));
                    egui::ComboBox::from_id_salt(("fm-pkg-surface", surface.as_str()))
                        .width(280.0)
                        .selected_text(label)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut chosen, FinishId(0), t!("fm-not-set"));
                            for (id, label) in &finishes {
                                if state.project().finish_by_id(*id).is_some_and(|f| f.surface == surface) {
                                    ui.selectable_value(&mut chosen, *id, label);
                                }
                            }
                        });
                    if chosen != current {
                        if chosen.0 == 0 {
                            draft.def.surfaces.remove(&surface);
                        } else {
                            draft.def.surfaces.insert(surface.clone(), chosen);
                        }
                        *commit = true;
                    }
                });
            }
            if draft.id.is_some() {
                ui.add_space(8.0);
                let rooms = draft.id.map_or(0, |id| state.project().finish_scheme_rooms(id).len());
                ui.label(
                    RichText::new(t!("fm-scheme-used-by", "count" => rooms.to_string()))
                        .size(11.5)
                        .color(PALETTE.text_muted),
                );
            }
        },
    );
}
