//! AI Integrate: a window (not modal) with a chat whose model works on the open project through the
//! engine's commands (see `cc_ai`). The model, the provider and the API key are set in the window; the
//! key stays in memory (or comes from the provider's environment variable) and is never saved.

use crate::state::AppState;
use crate::t;
use crate::theme::{self, PALETTE};
use cc_ai::{Chat, Event, Provider, Settings};
use egui::{Context, RichText};
use std::sync::Arc;

/// Most lines kept in the window.
const MAX_LINES: usize = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    You,
    Assistant,
    Tool,
    ToolFailed,
    Error,
}

/// The window's state.
pub struct AiState {
    pub open: bool,
    settings: Settings,
    chat: Chat,
    lines: Vec<(Kind, String)>,
    input: String,
    show_settings: bool,
}

impl Default for AiState {
    fn default() -> Self {
        let settings = Settings::new(Provider::Anthropic);
        // Without a key the settings are the first thing the person needs.
        let show_settings = settings.check().is_err();
        AiState { open: false, settings, chat: Chat::default(), lines: Vec::new(), input: String::new(), show_settings }
    }
}

impl std::fmt::Debug for AiState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never the key.
        f.debug_struct("AiState").field("open", &self.open).field("lines", &self.lines.len()).finish()
    }
}

impl AiState {
    fn push(&mut self, kind: Kind, text: impl Into<String>) {
        self.lines.push((kind, text.into()));
        if self.lines.len() > MAX_LINES {
            self.lines.remove(0);
        }
    }
}

/// Open or close the window.
pub fn toggle(state: &mut AppState) {
    state.ai.open = !state.ai.open;
}

/// Take the model's answers and run its tool calls; every frame, open or not, so work goes on.
pub fn poll(ctx: &Context, state: &mut AppState) {
    if !state.ai.chat.busy() {
        return;
    }
    let events = state.ai.chat.poll(&mut state.session);
    for event in events {
        match event {
            Event::Assistant(text) => state.ai.push(Kind::Assistant, text),
            Event::Tool { detail, ok, .. } => state.ai.push(if ok { Kind::Tool } else { Kind::ToolFailed }, detail),
            Event::Done => {}
            Event::Failed(error) => state.ai.push(Kind::Error, error),
        }
    }
    // The elapsed seconds tick while waiting.
    if state.ai.chat.busy() {
        ctx.request_repaint_after(std::time::Duration::from_millis(500));
    }
}

fn submit(ctx: &Context, ai: &mut AiState) {
    let prompt = ai.input.trim().to_string();
    if prompt.is_empty() || ai.chat.busy() {
        return;
    }
    let repaint_ctx = ctx.clone();
    match ai.chat.send(&prompt, &ai.settings, Arc::new(move || repaint_ctx.request_repaint())) {
        Ok(()) => {
            ai.push(Kind::You, prompt);
            ai.input.clear();
        }
        Err(e) => {
            ai.show_settings = true;
            ai.push(Kind::Error, e);
        }
    }
}

/// The window, when open.
pub fn show(ctx: &Context, state: &mut AppState) {
    if !state.ai.open {
        return;
    }
    let mut open = true;
    let frame = egui::Frame::window(&ctx.style_of(ctx.theme()))
        .fill(PALETTE.panel)
        .stroke(egui::Stroke::new(1.0, PALETTE.border));
    egui::Window::new(t!("action-ai-assistant"))
        .id(egui::Id::new("ai-assistant"))
        .open(&mut open)
        .frame(frame)
        .collapsible(false)
        .resizable(true)
        .default_size([460.0, 520.0])
        .show(ctx, |ui| body(ui, &mut state.ai));
    if !open {
        state.ai.open = false;
    }
}

fn settings_form(ui: &mut egui::Ui, ai: &mut AiState) {
    let s = &mut ai.settings;
    egui::Grid::new("ai-settings").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
        ui.label(t!("ai-provider"));
        let before = s.provider;
        egui::ComboBox::from_id_salt("ai-provider").selected_text(s.provider.label()).show_ui(ui, |ui| {
            for p in Provider::ALL {
                ui.selectable_value(&mut s.provider, p, p.label());
            }
        });
        if s.provider != before {
            *s = Settings::new(s.provider);
        }
        ui.end_row();
        ui.label(t!("ai-model"));
        ui.text_edit_singleline(&mut s.model);
        ui.end_row();
        if s.provider == Provider::Ollama {
            ui.label(t!("ai-endpoint"));
            ui.text_edit_singleline(&mut s.endpoint);
            ui.end_row();
        } else {
            ui.label(t!("ai-key"));
            ui.add(egui::TextEdit::singleline(&mut s.api_key).password(true));
            ui.end_row();
        }
    });
    let note = match s.provider.key_variable() {
        Some(variable) => t!("ai-key-note", "variable" => variable),
        None => t!("ai-local-note"),
    };
    ui.label(theme::muted(note));
}

fn body(ui: &mut egui::Ui, ai: &mut AiState) {
    let ctx = ui.ctx().clone();
    ui.horizontal(|ui| {
        if ui.button(t!("ai-settings")).clicked() {
            ai.show_settings = !ai.show_settings;
        }
        if ui.button(t!("ai-new")).clicked() {
            ai.chat.reset();
            ai.lines.clear();
        }
        if ai.chat.busy() {
            let seconds = ai.chat.elapsed().unwrap_or(0);
            ui.label(theme::muted(t!("ai-working", "seconds" => seconds)));
            if ui.button(t!("ai-stop")).clicked() {
                ai.chat.stop();
                ai.push(Kind::Error, t!("ai-stopped"));
            }
        }
    });
    if ai.show_settings {
        ui.separator();
        settings_form(ui, ai);
    }
    ui.separator();
    let height = ui.available_height() - 74.0;
    egui::ScrollArea::vertical()
        .id_salt("ai-lines")
        .max_height(height.max(80.0))
        .auto_shrink([false, false])
        .stick_to_bottom(true)
        .show(ui, |ui| {
            if ai.lines.is_empty() {
                ui.label(theme::muted(t!("ai-empty")));
            }
            for (kind, text) in &ai.lines {
                let (color, prefix) = match kind {
                    Kind::You => (PALETTE.accent, "› "),
                    Kind::Assistant => (PALETTE.text, ""),
                    Kind::Tool => (PALETTE.text_muted, "✓ "),
                    Kind::ToolFailed => (PALETTE.danger, "✗ "),
                    Kind::Error => (PALETTE.danger, "! "),
                };
                let size = if matches!(kind, Kind::Tool | Kind::ToolFailed) { 12.0 } else { 14.0 };
                ui.label(RichText::new(format!("{prefix}{text}")).size(size).color(color));
            }
        });
    ui.separator();
    let edit = ui.add(
        egui::TextEdit::multiline(&mut ai.input)
            .id(egui::Id::new("ai-input"))
            .desired_rows(2)
            .desired_width(f32::INFINITY)
            .hint_text(t!("ai-placeholder")),
    );
    // Enter sends; Shift+Enter is a new line.
    let enter = edit.has_focus() && ctx.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift);
    if enter {
        ai.input = ai.input.trim_end_matches('\n').to_string();
        submit(&ctx, ai);
    }
    ui.horizontal(|ui| {
        if ui.add_enabled(!ai.chat.busy(), egui::Button::new(t!("ai-send"))).clicked() {
            submit(&ctx, ai);
        }
    });
}
