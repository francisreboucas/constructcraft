//! The room properties palette's Finishes section: a Scheme row and the four
//! built-in surface rows (Floor, Wall, Ceiling, Base). Each row opens a
//! searchable picker filtered to finishes of that surface; a surface pick
//! creates an override while a scheme is followed, and "Use scheme" clears
//! it again. Every change runs one `room_finish_set` or `room_finish_clear`
//! command for all selected rooms, one undo step.

use crate::actions;
use crate::state::AppState;
use crate::t;
use crate::table::{row, section};
use cc_core::finish::{FinishDef, FinishScheme, FinishSchemeId, SurfaceKind};
use cc_core::{ElementId, ElementKind, FinishId, Project};
use cc_engine::commands::finishes as cmd;

/// Fixed height of a picker popup: a ComboBox shrinks its popup to the content
/// once, and an inner filter that later finds more rows would stay clipped
/// without this. Matches the property table's combo height.
const PICKER_HEIGHT: f32 = 220.0;

/// One choice in a picker: its value, displayed label, folded search text and
/// a tooltip shown on hover.
struct OptionRow<T> {
    value: T,
    label: String,
    search: String,
    tip: String,
}

impl<T: Copy + PartialEq> OptionRow<T> {
    fn selected(&self, current: Option<T>) -> bool {
        current == Some(self.value)
    }
}

fn finish_label(def: &FinishDef) -> String {
    def.name.clone()
}

fn scheme_label(scheme: &FinishScheme) -> String {
    scheme.name.clone()
}

fn finish_search(def: &FinishDef) -> String {
    crate::palette::fold(&format!("{} {}", def.name, def.description))
}

fn scheme_search(scheme: &FinishScheme) -> String {
    crate::palette::fold(&scheme.name)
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

/// A muted placeholder inside an open picker when nothing matches.
fn no_matches(ui: &mut egui::Ui, empty: bool, empty_key: &str) {
    let key = if empty { empty_key } else { "fm-palette-no-match" };
    ui.label(crate::theme::muted(t_for(key)));
}

/// Localize a runtime-selected key from the picker's fixed set.
fn t_for(key: &str) -> String {
    match key {
        "fm-palette-no-schemes" => t!("fm-palette-no-schemes"),
        "fm-palette-no-finishes" => t!("fm-palette-no-finishes"),
        _ => t!("fm-palette-no-match"),
    }
}

/// The searchable combo box of a row. `clear` is the optional top entry
/// (label, selected) that clears the assignment; returns `Some(None)` when
/// it is clicked, `Some(Some(value))` for an option, or `None` when untouched.
#[allow(clippy::too_many_arguments)]
fn picker<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    combo_id: egui::Id,
    search_id: egui::Id,
    label: &str,
    shown: &str,
    clear: Option<(&str, bool)>,
    options: &[OptionRow<T>],
    current: Option<T>,
    hover: &str,
    empty_key: &str,
) -> Option<Option<T>> {
    let mut picked = None;
    let mut search = ui.ctx().data(|d| d.get_temp::<String>(search_id)).unwrap_or_default();
    let combo = egui::ComboBox::from_id_salt(combo_id)
        .selected_text(shown)
        .width(ui.available_width())
        .height(PICKER_HEIGHT)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show_ui(ui, |ui| {
            ui.set_min_height(PICKER_HEIGHT);
            ui.add(
                egui::TextEdit::singleline(&mut search)
                    .hint_text(t!("fm-search"))
                    .desired_width((ui.available_width() - 4.0).max(180.0)),
            );
            let needle = crate::palette::fold(search.trim());
            if let Some((label, selected)) = clear {
                if ui.selectable_label(selected, label).clicked() {
                    picked = Some(None);
                    ui.close();
                }
            }
            let mut any_option = false;
            for option in options {
                if !needle.is_empty() && !option.search.contains(&needle) {
                    continue;
                }
                any_option = true;
                let response = ui.selectable_label(option.selected(current), &option.label);
                let clicked = response.clicked();
                if !option.tip.trim().is_empty() {
                    response.on_hover_text(&option.tip);
                }
                if clicked {
                    picked = Some(Some(option.value));
                    ui.close();
                }
            }
            if !any_option {
                no_matches(ui, options.is_empty(), empty_key);
            }
        });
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
    if picked.is_some() {
        ui.ctx().data_mut(|d| d.insert_temp(search_id, String::new()));
    } else {
        ui.ctx().data_mut(|d| d.insert_temp(search_id, search));
    }
    picked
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

fn scheme_row(ui: &mut egui::Ui, state: &mut AppState, ids: &[u64]) {
    let (shown, options, clear, current, varies, common, any_usage, any_surfaces) = {
        let p = state.project();
        let selected = rooms(p, ids);
        let schemes: Vec<Option<FinishSchemeId>> = selected.iter().map(|r| r.finishes.scheme).collect();
        let first = schemes.first().copied().flatten();
        let same = schemes.first().is_some_and(|head| schemes.iter().all(|s| s == head));
        let varies = !same;
        let common = if same { first } else { None };
        let shown = if varies {
            t!("props-varies")
        } else {
            common.and_then(|id| p.finish_scheme_by_id(id)).map(scheme_label).unwrap_or_else(|| t!("fm-not-set"))
        };
        let any_usage = selected.iter().any(|r| !r.finishes.is_empty());
        let any_surfaces = selected.iter().any(|r| !r.finishes.surfaces.is_empty());
        let clear_label = t!("fm-not-set");
        let clear_selected = !varies && common.is_none();
        let clear = any_usage.then_some((clear_label, clear_selected));
        let mut list: Vec<&FinishScheme> = p.finish_schemes.values().collect();
        list.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then(a.id.cmp(&b.id)));
        let options: Vec<OptionRow<FinishSchemeId>> = list
            .into_iter()
            .map(|s| OptionRow { value: s.id, label: scheme_label(s), search: scheme_search(s), tip: String::new() })
            .collect();
        let current = if varies { None } else { common };
        (shown, options, clear, current, varies, common, any_usage, any_surfaces)
    };
    let combo_id = egui::Id::new(("finish-palette-combo", "scheme", ids.to_vec()));
    let search_id = egui::Id::new(("finish-palette-search", "scheme", ids.to_vec()));
    let clear_ref = clear.as_ref().map(|(label, selected)| (label.as_str(), *selected));
    let label = t!("fm-scheme");
    let picked = row(ui, &label, |ui| {
        picker(ui, combo_id, search_id, &label, &shown, clear_ref, &options, current, "", "fm-palette-no-schemes")
    });
    let Some(choice) = picked else { return };
    match choice {
        Some(id) => {
            if varies || common != Some(id) || any_surfaces {
                actions::run_command(
                    state,
                    cmd::RoomFinishSet { rooms: ids.to_vec(), surface: None, finish: None, scheme: Some(id.0) },
                );
            }
        }
        None => {
            if any_usage {
                actions::run_command(state, cmd::RoomFinishClear { rooms: ids.to_vec(), surface: None });
            }
        }
    }
}

fn surface_row(ui: &mut egui::Ui, state: &mut AppState, ids: &[u64], surface: &SurfaceKind) {
    let (shown, options, clear, current, varies, common, has_direct, hover) = {
        let p = state.project();
        let selected = rooms(p, ids);
        let resolved: Vec<Option<FinishId>> =
            selected.iter().map(|r| r.finishes.resolved(p, surface).map(|(id, _)| id)).collect();
        let first = resolved.first().copied().flatten();
        let same = resolved.first().is_some_and(|head| resolved.iter().all(|f| f == head));
        let varies = !same;
        let common = if same { first } else { None };
        let def = common.and_then(|id| p.finish_by_id(id));
        let shown = if varies { t!("props-varies") } else { def.map(finish_label).unwrap_or_else(|| t!("fm-not-set")) };
        let hover = def.map(|d| d.description.clone()).unwrap_or_default();
        let has_direct = selected.iter().any(|r| r.finishes.surfaces.contains_key(surface));
        let any_scheme = selected.iter().any(|r| r.finishes.scheme.is_some());
        let clear = has_direct.then(|| {
            let label = if any_scheme { t!("fm-palette-use-scheme") } else { t!("fm-not-set") };
            (label, !varies && common.is_none())
        });
        let mut list: Vec<&FinishDef> = p.finish_types.values().filter(|d| d.surface == *surface).collect();
        list.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then(a.id.cmp(&b.id)));
        let options: Vec<OptionRow<FinishId>> = list
            .into_iter()
            .map(|d| OptionRow {
                value: d.id,
                label: finish_label(d),
                search: finish_search(d),
                tip: d.description.clone(),
            })
            .collect();
        let current = if varies { None } else { common };
        (shown, options, clear, current, varies, common, has_direct, hover)
    };
    let surface_label = surface_name(surface);
    let combo_id = egui::Id::new(("finish-palette-combo", surface.as_str(), ids.to_vec()));
    let search_id = egui::Id::new(("finish-palette-search", surface.as_str(), ids.to_vec()));
    let clear_ref = clear.as_ref().map(|(label, selected)| (label.as_str(), *selected));
    let picked = row(ui, &surface_label, |ui| {
        picker(
            ui,
            combo_id,
            search_id,
            &surface_label,
            &shown,
            clear_ref,
            &options,
            current,
            &hover,
            "fm-palette-no-finishes",
        )
    });
    let Some(choice) = picked else { return };
    match choice {
        Some(id) => {
            if varies || common != Some(id) {
                actions::run_command(
                    state,
                    cmd::RoomFinishSet {
                        rooms: ids.to_vec(),
                        surface: Some(surface.as_str().to_string()),
                        finish: Some(id.0),
                        scheme: None,
                    },
                );
            }
        }
        None => {
            if has_direct {
                actions::run_command(
                    state,
                    cmd::RoomFinishClear { rooms: ids.to_vec(), surface: Some(surface.as_str().to_string()) },
                );
            }
        }
    }
}

fn surface_name(surface: &SurfaceKind) -> String {
    match surface.as_str() {
        SurfaceKind::FLOOR => t!("fm-surface-floor"),
        SurfaceKind::WALL => t!("fm-surface-wall"),
        SurfaceKind::CEILING => t!("fm-surface-ceiling"),
        SurfaceKind::BASE => t!("fm-surface-base"),
        _ => surface.as_str().to_string(),
    }
}
