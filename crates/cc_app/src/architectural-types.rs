//! In-context creation of wall, door and window types without changing placed elements.

use crate::{actions, state::AppState, t};
use cc_core::{Category, ElementTypeId, WallFunction, WindowOperation};
use cc_engine::commands::{
    architectural_types::{WallTypeCreate, WindowTypeCreate},
    doors::DoorTypeCreate,
};
use egui::Ui;

#[derive(Clone)]
struct TypeDraft {
    name: String,
    width: f64,
    height: f64,
    sill: f64,
    material: String,
    function: WallFunction,
    structural: bool,
    operation: WindowOperation,
    double: bool,
    glazed: bool,
    error: String,
}

impl TypeDraft {
    /// Seed dimensions from the current type, retaining the project's measurement conventions.
    fn from_selection(state: &AppState, type_id: ElementTypeId) -> Self {
        let ty = state.project().element_type(type_id);
        let size = ty.and_then(|ty| ty.opening_size()).unwrap_or((1.2, 1.2));
        Self {
            name: String::new(),
            width: ty.filter(|ty| ty.category() == Category::Wall).map_or(size.0, |ty| ty.thickness()),
            height: size.1,
            sill: ty.map_or(1.0, |ty| ty.default_sill()),
            material: String::new(),
            function: WallFunction::Interior,
            structural: false,
            operation: WindowOperation::Fixed,
            double: false,
            glazed: false,
            error: String::new(),
        }
    }
}

/// Show a compact type authoring form next to the drawing tool's type selector.
/// Draft changes affect no model objects until the user explicitly creates the type.
pub fn button(ui: &mut Ui, state: &mut AppState, category: Category, type_id: ElementTypeId) {
    if !matches!(category, Category::Wall | Category::Door | Category::Window) {
        return;
    }
    let draft_id = egui::Id::new(("architectural-type-draft", type_id));
    let response = ui.button(t!("arch-new-type"));
    let open_id = draft_id.with("open");
    let mut is_open = ui.ctx().data_mut(|storage| storage.get_temp::<bool>(open_id)).unwrap_or(false);
    if response.clicked() {
        is_open = !is_open;
    }
    // A combo selection can fall outside the form's rectangle. Let the child
    // popup handle that click before the form resumes outside-click dismissal.
    let close_behavior = if egui::Popup::is_any_open(ui.ctx()) {
        egui::PopupCloseBehavior::IgnoreClicks
    } else {
        egui::PopupCloseBehavior::CloseOnClickOutside
    };
    // Combo boxes use egui's shared popup slot; keep the form open independently.
    egui::Popup::menu(&response).open_bool(&mut is_open).close_behavior(close_behavior).show(|ui| {
        ui.set_min_width(300.0);
        ui.set_max_width(380.0);
        let mut draft = ui
            .ctx()
            .data_mut(|storage| storage.get_temp::<TypeDraft>(draft_id))
            .unwrap_or_else(|| TypeDraft::from_selection(state, type_id));
        ui.add(egui::Label::new(t!("arch-type-hint")).wrap());
        egui::Grid::new("architectural-type-fields").num_columns(2).show(ui, |ui| {
            ui.label(t!("prop-name"));
            ui.text_edit_singleline(&mut draft.name);
            ui.end_row();
            if category == Category::Wall {
                length(ui, &t!("prop-thickness"), &mut draft.width, 0.01..=2.0);
                ui.label(t!("prop-function"));
                egui::ComboBox::from_id_salt("new-wall-function")
                    .selected_text(crate::i18n::tr(draft.function.key()))
                    .show_ui(ui, |ui| {
                        for function in WallFunction::ALL {
                            ui.selectable_value(&mut draft.function, function, crate::i18n::tr(function.key()));
                        }
                    });
                ui.end_row();
                ui.label(t!("prop-structural"));
                ui.checkbox(&mut draft.structural, "");
                ui.end_row();
            } else {
                let minimum = if category == Category::Door { (0.4, 1.5) } else { (0.2, 0.2) };
                length(ui, &t!("col-width"), &mut draft.width, minimum.0..=6.0);
                length(ui, &t!("prop-height"), &mut draft.height, minimum.1..=6.0);
                if category == Category::Window {
                    length(ui, &t!("prop-sill"), &mut draft.sill, 0.0..=100.0);
                    ui.label(t!("prop-function"));
                    egui::ComboBox::from_id_salt("new-window-operation")
                        .selected_text(crate::i18n::tr(draft.operation.key()))
                        .show_ui(ui, |ui| {
                            for operation in WindowOperation::ALL {
                                ui.selectable_value(&mut draft.operation, operation, crate::i18n::tr(operation.key()));
                            }
                        });
                    ui.end_row();
                } else {
                    ui.label(t!("door-op-double"));
                    ui.checkbox(&mut draft.double, "");
                    ui.end_row();
                    ui.label(t!("tpl-comp-french-door"));
                    ui.checkbox(&mut draft.glazed, "");
                    ui.end_row();
                }
            }
            ui.label(t!("prop-material"));
            egui::ComboBox::from_id_salt("new-type-material")
                .selected_text(if draft.material.is_empty() {
                    t!("arch-material-default")
                } else {
                    draft.material.clone()
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut draft.material, String::new(), t!("arch-material-default"));
                    for material in &state.project().materials {
                        ui.selectable_value(&mut draft.material, material.name.clone(), &material.name);
                    }
                });
            ui.end_row();
        });
        if !draft.error.is_empty() {
            ui.colored_label(crate::theme::PALETTE.danger, &draft.error);
        }
        if ui.add_enabled(!draft.name.trim().is_empty(), egui::Button::new(t!("arch-create-use"))).clicked() {
            if let Some(id) = create(state, category, &draft) {
                state.tool = state.tool.with_type(id);
                state.hosted_sill = None;
                ui.ctx().data_mut(|storage| storage.remove::<TypeDraft>(draft_id));
                ui.close();
                return;
            }
            log::warn!("Architectural type creation failed: {}", state.message);
            draft.error = t!("arch-type-error");
            state.message = draft.error.clone();
        }
        ui.ctx().data_mut(|storage| storage.insert_temp(draft_id, draft));
    });
    ui.ctx().data_mut(|storage| storage.insert_temp(open_id, is_open));
}

/// Use the shared unit-aware editor so metric and imperial projects accept their usual input.
fn length(ui: &mut Ui, label: &str, value: &mut f64, range: std::ops::RangeInclusive<f64>) {
    ui.label(label);
    ui.add(crate::properties::length_drag(value).speed(0.01).range(range));
    ui.end_row();
}

/// Dispatch through the same atomic commands used by CLI and automation.
fn create(state: &mut AppState, category: Category, draft: &TypeDraft) -> Option<ElementTypeId> {
    let material = (!draft.material.is_empty()).then(|| draft.material.clone());
    let result = match category {
        Category::Wall => actions::run_command(
            state,
            WallTypeCreate {
                name: draft.name.clone(),
                thickness: draft.width,
                material,
                function: serde_json::to_value(draft.function).ok().and_then(|value| value.as_str().map(str::to_owned)),
                structural: draft.structural,
            },
        ),
        Category::Door => actions::run_command(
            state,
            DoorTypeCreate {
                name: Some(draft.name.clone()),
                width: Some(draft.width),
                height: Some(draft.height),
                leaves: Some(if draft.double { 2 } else { 1 }),
                style: Some(if draft.glazed { "french" } else { "swing" }.into()),
                material,
                ..Default::default()
            },
        ),
        Category::Window => actions::run_command(
            state,
            WindowTypeCreate {
                name: draft.name.clone(),
                width: draft.width,
                height: draft.height,
                sill: draft.sill,
                material,
                operation: serde_json::to_value(draft.operation)
                    .ok()
                    .and_then(|value| value.as_str().map(str::to_owned)),
            },
        ),
        _ => None,
    }?;
    result.get("id").and_then(|id| id.as_u64()).map(ElementTypeId)
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::{Harness, kittest::Queryable};

    /// Creating from each drawing tool selects the new type without replacing existing types.
    #[test]
    fn architectural_type_menu_creates_and_selects() {
        for category in [Category::Wall, Category::Door, Category::Window] {
            let mut state = AppState::new(cc_core::Document::new(cc_core::Project::from_template()));
            let type_id = state.project().types_of(category).next().unwrap().id;
            state.tool = if category == Category::Wall {
                crate::tools::Tool::Wall { type_id }
            } else {
                crate::tools::Tool::Hosted { category, type_id }
            };
            let count = state.project().types.len();
            let mut draft = TypeDraft::from_selection(&state, type_id);
            draft.name = "Custom architecture".into();
            let mut harness = Harness::builder()
                .with_size(egui::vec2(800.0, 600.0))
                .build_ui_state(move |ui, state| button(ui, state, category, type_id), state);
            harness
                .ctx
                .data_mut(|storage| storage.insert_temp(egui::Id::new(("architectural-type-draft", type_id)), draft));
            harness.get_by_label(&t!("arch-new-type")).click();
            harness.run();
            if category == Category::Window {
                harness.get_by_value(&crate::i18n::tr(WindowOperation::Fixed.key())).click();
                harness.run();
                harness.get_by_label(&crate::i18n::tr(WindowOperation::Sliding.key())).click();
                harness.run();
                assert!(harness.query_by_label(&t!("arch-create-use")).is_some());
            }
            harness.get_by_label(&t!("arch-create-use")).click();
            harness.run();
            assert_eq!(harness.state().project().types.len(), count + 1);
            assert_ne!(harness.state().tool.type_id(), Some(type_id));
            if category == Category::Window {
                let selected = harness.state().tool.type_id().unwrap();
                assert_eq!(
                    harness.state().project().element_type(selected).unwrap().window_operation(),
                    WindowOperation::Sliding
                );
            }
            assert!(harness.state().project().element_type(type_id).is_some());
        }
    }
}
