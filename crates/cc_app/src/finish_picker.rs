//! The searchable finish picker shared by the room properties palette and
//! editable finish cells of room schedules: the property table's combo box,
//! fixed in height, with a search field, a clear entry and finishes filtered
//! to one surface.

use crate::t;
use cc_core::finish::{FinishDef, SurfaceKind};
use cc_core::{FinishId, Project};

/// Fixed height of a picker popup: a ComboBox shrinks its popup to the content
/// once, and an inner filter that later finds more rows would stay clipped
/// without this. Matches the property table's combo height.
pub(crate) const PICKER_HEIGHT: f32 = 220.0;

/// One choice in a picker: its value, displayed label, folded search text and
/// a tooltip shown on hover.
pub(crate) struct OptionRow<T> {
    pub value: T,
    pub label: String,
    pub search: String,
    pub tip: String,
}

impl<T: Copy + PartialEq> OptionRow<T> {
    fn selected(&self, current: Option<T>) -> bool {
        current == Some(self.value)
    }
}

/// The picker's result: the choice made (if any) and whether the combo box
/// itself was clicked to open the popup.
pub(crate) struct PickerOutcome<T> {
    pub choice: Option<Option<T>>,
    pub clicked: bool,
}

pub(crate) fn finish_label(def: &FinishDef) -> String {
    format!("{} — {}", def.code, def.name)
}

pub(crate) fn finish_search(def: &FinishDef) -> String {
    crate::palette::fold(&format!("{} {} {}", def.code, def.name, def.description))
}

/// All finishes of `surface`, sorted by code, as picker choices.
pub(crate) fn finish_options(project: &Project, surface: &SurfaceKind) -> Vec<OptionRow<FinishId>> {
    let mut list: Vec<&FinishDef> = project.finish_types.values().filter(|d| d.surface == *surface).collect();
    list.sort_by(|a, b| a.code.to_lowercase().cmp(&b.code.to_lowercase()).then(a.id.cmp(&b.id)));
    list.into_iter()
        .map(|d| OptionRow {
            value: d.id,
            label: finish_label(d),
            search: finish_search(d),
            tip: d.description.clone(),
        })
        .collect()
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
/// (label, selected) that clears the assignment; `choice` is `Some(None)` when
/// it is clicked and `Some(Some(value))` for an option.
#[allow(clippy::too_many_arguments)]
pub(crate) fn picker<T: Copy + PartialEq>(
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
) -> PickerOutcome<T> {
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
    let clicked = response.clicked();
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
    PickerOutcome { choice: picked, clicked }
}

/// Make a combo box in a flat cell (a schedule cell) look like a text cell until hovered.
pub(crate) fn flat_cell(ui: &mut egui::Ui, selected: bool) {
    let selection = ui.visuals().selection.bg_fill;
    let v = ui.visuals_mut();
    v.widgets.inactive.bg_stroke = egui::Stroke::NONE;
    v.widgets.inactive.weak_bg_fill = if selected { selection } else { egui::Color32::TRANSPARENT };
    v.widgets.inactive.bg_fill = egui::Color32::TRANSPARENT;
    v.widgets.inactive.fg_stroke.color = crate::theme::PALETTE.text;
    v.extreme_bg_color = egui::Color32::TRANSPARENT;
}
