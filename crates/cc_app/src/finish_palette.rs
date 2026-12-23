//! The room properties palette's Finishes section: a Scheme row and the four
//! built-in surface rows (Floor, Wall, Ceiling, Base). Each row opens a
//! searchable picker filtered to finishes of that surface; a surface pick
//! creates an override (marked in its row) while a scheme is followed, and
//! "Use scheme" clears it again. Picking the value a room already has leaves
//! that room as it is. Every change runs one `room_finish_set` or
//! `room_finish_clear` command, one undo step.

use crate::actions;
use crate::finish_manager::surface_label;
use crate::state::AppState;
use crate::t;
use crate::table::{row, section};
use cc_core::finish::{FinishDef, FinishScheme, FinishSchemeId, FinishSource, SurfaceKind};
use cc_core::{ElementId, ElementKind, FinishId, Project};
use cc_engine::commands::finishes as cmd;

/// Height of the scrolled list of a picker. It is fixed: a ComboBox shrinks its
/// popup to the content once, and a filter that later finds more rows would
/// stay clipped.
const LIST_HEIGHT: f32 = 190.0;
/// Room for the search field above the list, so that only the list scrolls.
const SEARCH_HEIGHT: f32 = 50.0;

/// What was clicked in a picker.
#[derive(Clone, Copy, PartialEq)]
enum Pick<T> {
    /// The entry that clears the assignment.
    Clear,
    /// The entry that drops the overrides of the followed scheme.
    ClearOverrides,
    Value(T),
}

/// One choice in a picker: its value, displayed label and a tooltip shown on
/// hover, which the search also reads.
struct OptionRow<T> {
    value: T,
    label: String,
    tip: String,
}

/// A picker's texts and the entries above its options (label, selected).
struct Picker<'a, T> {
    /// Tells the pickers of the section apart.
    key: &'a str,
    label: &'a str,
    shown: &'a str,
    hover: &'a str,
    /// Shown when there is nothing to pick.
    empty: String,
    entries: Vec<(Pick<T>, String, bool)>,
    current: Option<T>,
}

fn room(project: &Project, id: u64) -> Option<&cc_core::Room> {
    match &project.element(ElementId(id))?.kind {
        ElementKind::Room(room) => Some(room),
        _ => None,
    }
}

fn rooms<'a>(project: &'a Project, ids: &[u64]) -> Vec<&'a cc_core::Room> {
    ids.iter().filter_map(|id| room(project, *id)).collect()
}

/// The value every item shares, or `None` when they differ.
fn shared<T: Copy + PartialEq>(values: &[T]) -> Option<T> {
    let first = *values.first()?;
    values.iter().all(|v| *v == first).then_some(first)
}

impl<T: Copy + PartialEq> Picker<'_, T> {
    /// The searchable combo box of a row, and what was clicked in it. `options`
    /// is only called while the picker is open.
    fn show(self, ui: &mut egui::Ui, ids: &[u64], options: impl FnOnce() -> Vec<OptionRow<T>>) -> Option<Pick<T>> {
        let Self { key, label, shown, hover, empty, entries, current } = self;
        let search_id = egui::Id::new(("finish-palette-search", key, ids));
        let mut picked = None;
        let combo = egui::ComboBox::from_id_salt(("finish-palette-combo", key, ids))
            .selected_text(shown)
            .width(ui.available_width())
            .height(LIST_HEIGHT + SEARCH_HEIGHT)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show_ui(ui, |ui| {
                let mut search = ui.ctx().data(|d| d.get_temp::<String>(search_id)).unwrap_or_default();
                ui.add(
                    egui::TextEdit::singleline(&mut search)
                        .hint_text(t!("fm-search"))
                        .desired_width((ui.available_width() - 4.0).max(180.0)),
                );
                let needle = crate::palette::fold(search.trim());
                ui.ctx().data_mut(|d| d.insert_temp(search_id, search));
                egui::ScrollArea::vertical()
                    .id_salt("finish-palette-list")
                    .max_height(LIST_HEIGHT)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for (pick, label, selected) in entries {
                            if ui.selectable_label(selected, label).clicked() {
                                picked = Some(pick);
                            }
                        }
                        let options = options();
                        let mut any_option = false;
                        for option in &options {
                            if !needle.is_empty()
                                && !crate::palette::fold(&format!("{} {}", option.label, option.tip)).contains(&needle)
                            {
                                continue;
                            }
                            any_option = true;
                            let mut response = ui.selectable_label(current == Some(option.value), &option.label);
                            if !option.tip.trim().is_empty() {
                                response = response.on_hover_text(&option.tip);
                            }
                            if response.clicked() {
                                picked = Some(Pick::Value(option.value));
                            }
                        }
                        if !any_option {
                            let text = if options.is_empty() { empty } else { t!("fm-palette-no-match") };
                            ui.label(crate::theme::muted(text));
                        }
                    });
                if picked.is_some() {
                    ui.close();
                }
            });
        // However it was closed (a pick, Esc, a click outside), it opens unfiltered the next time.
        if !egui::ComboBox::is_open(ui.ctx(), combo.response.id) {
            ui.ctx().data_mut(|d| d.remove::<String>(search_id));
        }
        let response = combo.response;
        response.widget_info(|| {
            let mut info = egui::WidgetInfo::new(egui::WidgetType::ComboBox);
            info.enabled = ui.is_enabled();
            info.label = Some(label.to_string());
            info.current_text_value = Some(shown.to_string());
            info
        });
        if !hover.trim().is_empty() {
            response.on_hover_text(hover);
        }
        picked
    }
}

/// The Finishes section for one selected room or a multi-room selection.
pub(crate) fn show(ui: &mut egui::Ui, state: &mut AppState, selection: &[ElementId]) {
    let ids: Vec<u64> = selection.iter().map(|id| id.0).collect();
    if rooms(state.project(), &ids).is_empty() {
        return;
    }
    section(ui, "finishes-room", t!("section-finishes"), |ui| {
        scheme_row(ui, state, &ids);
        for surface in [SurfaceKind::floor(), SurfaceKind::wall(), SurfaceKind::ceiling(), SurfaceKind::base()] {
            surface_row(ui, state, &ids, &surface);
        }
    });
}

fn scheme_options(p: &Project) -> Vec<OptionRow<FinishSchemeId>> {
    let mut list: Vec<&FinishScheme> = p.finish_schemes.values().collect();
    list.sort_by_cached_key(|s| (s.name.to_lowercase(), s.id));
    list.into_iter().map(|s| OptionRow { value: s.id, label: s.name.clone(), tip: String::new() }).collect()
}

fn finish_options(p: &Project, surface: &SurfaceKind) -> Vec<OptionRow<FinishId>> {
    let mut list: Vec<&FinishDef> = p.finish_types.values().filter(|d| d.surface == *surface).collect();
    list.sort_by_cached_key(|d| (d.name.to_lowercase(), d.id));
    list.into_iter().map(|d| OptionRow { value: d.id, label: d.name.clone(), tip: d.description.clone() }).collect()
}

/// The rooms of `ids` whose scheme is not `scheme`: those a pick of it changes.
fn rooms_off_scheme(project: &Project, ids: &[u64], scheme: Option<FinishSchemeId>) -> Vec<u64> {
    ids.iter().copied().filter(|id| room(project, *id).is_some_and(|r| r.finishes.scheme != scheme)).collect()
}

fn scheme_row(ui: &mut egui::Ui, state: &mut AppState, ids: &[u64]) {
    let p = state.project();
    let selected = rooms(p, ids);
    // `None`: the rooms differ; `Some(None)`: no room follows a scheme.
    let common = shared(&selected.iter().map(|r| r.finishes.scheme).collect::<Vec<_>>());
    let current = common.flatten();
    let shown = match common {
        None => t!("props-varies"),
        Some(id) => {
            id.and_then(|id| p.finish_scheme_by_id(id)).map(|s| s.name.clone()).unwrap_or_else(|| t!("fm-not-set"))
        }
    };
    let mut entries = vec![(Pick::Clear, t!("fm-not-set"), common == Some(None))];
    if current.is_some() && selected.iter().any(|r| !r.finishes.surfaces.is_empty()) {
        entries.push((Pick::ClearOverrides, t!("fm-palette-clear-overrides"), false));
    }
    let label = t!("fm-scheme");
    let picker = Picker {
        key: "scheme",
        label: &label,
        shown: &shown,
        hover: "",
        empty: t!("fm-palette-no-schemes"),
        entries,
        current,
    };
    let picked = row(ui, &label, |ui| picker.show(ui, ids, || scheme_options(p)));
    let (rooms, scheme) = match picked {
        None => return,
        Some(Pick::Clear) => (rooms_off_scheme(p, ids, None), None),
        // Applying the followed scheme again is what drops the overrides.
        Some(Pick::ClearOverrides) => (ids.to_vec(), current),
        Some(Pick::Value(id)) => (rooms_off_scheme(p, ids, Some(id)), Some(id)),
    };
    if rooms.is_empty() {
        return;
    }
    match scheme {
        Some(id) => {
            actions::run_command(state, cmd::RoomFinishSet { rooms, surface: None, finish: None, scheme: Some(id.0) });
        }
        None => {
            actions::run_command(state, cmd::RoomFinishClear { rooms, surface: None });
        }
    }
}

fn surface_row(ui: &mut egui::Ui, state: &mut AppState, ids: &[u64], surface: &SurfaceKind) {
    let p = state.project();
    let selected = rooms(p, ids);
    let resolved: Vec<_> = selected.iter().map(|r| r.finishes.resolved(p, surface)).collect();
    // `None`: the rooms differ; `Some(None)`: no room has a finish here.
    let common = shared(&resolved.iter().map(|r| r.map(|(id, _)| id)).collect::<Vec<_>>());
    let current = common.flatten();
    let overridden = resolved.iter().flatten().any(|(_, source)| *source == FinishSource::Override);
    let def = current.and_then(|id| p.finish_by_id(id));
    let shown = match (common, def) {
        (None, _) => t!("props-varies"),
        (_, None) => t!("fm-not-set"),
        (_, Some(def)) if overridden => t!("fm-palette-override", "name" => def.name.clone()),
        (_, Some(def)) => def.name.clone(),
    };
    let mut hover = def.map(|d| d.description.trim().to_string()).unwrap_or_default();
    if overridden {
        // The name is there too: a long one hides the mark in a narrow palette.
        hover = format!("{shown}\n{hover}").trim().to_string();
    }
    let mut entries = Vec::new();
    if selected.iter().any(|r| r.finishes.surfaces.contains_key(surface)) {
        let follows = selected.iter().any(|r| r.finishes.scheme.is_some());
        let text = if follows { t!("fm-palette-use-scheme") } else { t!("fm-not-set") };
        entries.push((Pick::Clear, text, false));
    }
    let label = surface_label(surface);
    let picker = Picker {
        key: surface.as_str(),
        label: &label,
        shown: &shown,
        hover: &hover,
        empty: t!("fm-palette-no-finishes"),
        entries,
        current,
    };
    let picked = row(ui, &label, |ui| picker.show(ui, ids, || finish_options(p, surface)));
    let (rooms, surface) = (ids.to_vec(), Some(surface.as_str().to_string()));
    match picked {
        Some(Pick::Value(id)) if current != Some(id) => {
            actions::run_command(state, cmd::RoomFinishSet { rooms, surface, finish: Some(id.0), scheme: None });
        }
        Some(Pick::Clear) => {
            actions::run_command(state, cmd::RoomFinishClear { rooms, surface });
        }
        _ => {}
    }
}
