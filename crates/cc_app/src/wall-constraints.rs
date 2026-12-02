//! Placement constraints for walls, independent of the properties of existing elements.

use crate::{state::AppState, t};
use egui::{Response, Ui};

/// Edit the offsets applied to walls drawn next without modifying existing walls.
/// Top offsets are relevant only when the wall is constrained to a level.
pub fn options(ui: &mut Ui, state: &mut AppState) {
    let response = ui.button(t!("section-constraints"));
    egui::Popup::menu(&response).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        ui.set_min_width(290.0);
        egui::Grid::new("wall-placement-offsets").num_columns(2).show(ui, |ui| {
            offset_field(ui, &t!("prop-base-offset"), &mut state.wall_base_offset, true);
            offset_field(ui, &t!("prop-top-offset"), &mut state.wall_top_offset, state.wall_top_level.is_some());
        });
        if state.wall_top_level.is_none() {
            ui.label(crate::theme::muted(t!("top-unconnected")));
        }
    });
}

/// Render a signed, unit-aware length field with an accessible label.
/// The UI limits placement offsets to ±100 meters; engine validation remains authoritative.
fn offset_field(ui: &mut Ui, label: &str, value: &mut f64, enabled: bool) -> Response {
    let label_response = ui.label(label);
    let response = ui
        .add_enabled(enabled, crate::properties::length_drag(value).speed(0.01).range(-100.0..=100.0))
        .labelled_by(label_response.id);
    response.widget_info(|| {
        let mut info = egui::WidgetInfo::drag_value(enabled, *value);
        info.label = Some(label.to_owned());
        info
    });
    ui.end_row();
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::accesskit::Role;
    use egui_kittest::{
        Harness,
        kittest::{NodeT, Queryable},
    };

    /// Edit a focused dimension through the same accessible spin control used in the app.
    fn type_offset(harness: &mut Harness<'static, AppState>, label: &str, value: &str) {
        harness.get_by_role_and_label(Role::SpinButton, label).focus();
        harness.run();
        harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
        harness.query_all_by_role(Role::SpinButton).find(|node| node.is_focused()).unwrap().type_text(value);
        harness.key_press(egui::Key::Enter);
        harness.run();
    }

    /// Offset fields stay open while edited and affect only later placement defaults.
    #[test]
    fn placement_offsets_accept_signed_lengths_without_editing_the_model() {
        let mut state = AppState::new(cc_core::Document::new(cc_core::Project::from_template()));
        state.wall_top_level = state.project().levels.last().map(|level| level.id);
        let revision = state.session.doc.revision();
        let mut harness = Harness::builder().with_size(egui::vec2(700.0, 400.0)).build_ui_state(
            |ui, state: &mut AppState| {
                cc_views::format::set_units(&state.project().units);
                options(ui, state);
            },
            state,
        );
        harness.get_by_label(&t!("section-constraints")).click();
        harness.run();
        type_offset(&mut harness, &t!("prop-base-offset"), "0.25 m");
        type_offset(&mut harness, &t!("prop-top-offset"), "-0.15 m");
        assert!((harness.state().wall_base_offset - 0.25).abs() < 1e-9);
        assert!((harness.state().wall_top_offset + 0.15).abs() < 1e-9);
        assert_eq!(harness.state().session.doc.revision(), revision);
        assert!(harness.query_by_role_and_label(Role::SpinButton, &t!("prop-base-offset")).is_some());
    }

    /// An unconnected wall cannot apply a top-level offset, but switching modes keeps its draft.
    #[test]
    fn unconnected_walls_disable_the_top_offset() {
        let state = AppState::new(cc_core::Document::new(cc_core::Project::from_template()));
        let mut harness = Harness::builder()
            .with_size(egui::vec2(700.0, 400.0))
            .build_ui_state(|ui, state: &mut AppState| options(ui, state), state);
        harness.get_by_label(&t!("section-constraints")).click();
        harness.run();
        assert!(harness.get_by_role_and_label(Role::SpinButton, &t!("prop-top-offset")).accesskit_node().is_disabled());
        assert!(
            !harness.get_by_role_and_label(Role::SpinButton, &t!("prop-base-offset")).accesskit_node().is_disabled()
        );
    }
}
