use std::collections::BTreeMap;

use codeview_canvas::CanvasCommand;
use codeview_commands::{CommandId, CommandOrigin, HumanOrigin};
use gpui_kit::component::WindowExt as _;
use gpui_kit::{
    Context, KeyDownEvent, KeybindingKeystroke, Keystroke, OperatingSystem, SharedString, Window,
};

use crate::app::commands::{AppCommand, app_commands};
use crate::app::shell::CodeView;

struct Binding {
    id: CommandId,
    key: KeybindingKeystroke,
    label: String,
}

/// Привязки принадлежат окну. Глобальная карта GPUI остаётся у компонентов.
#[derive(Default)]
pub(super) struct Shortcuts(BTreeMap<&'static str, Binding>);

pub(super) fn label(key: &str) -> String {
    let mut result = String::new();
    let mut rest = key;
    while let Some((modifier, tail)) = rest.split_once('-') {
        if modifier.is_empty() {
            break;
        }
        result.push_str(match modifier {
            "cmd" => "Cmd+",
            "ctrl" => "Ctrl+",
            "alt" => "Alt+",
            "shift" => "Shift+",
            "fn" => "Fn+",
            _ => break,
        });
        rest = tail;
    }
    result.push_str(&rest.to_uppercase());
    result
}

impl Shortcuts {
    pub(super) fn keycap(&self, command: AppCommand) -> Option<String> {
        let binding = self.0.get(command.id())?;
        Some(binding.key.display(OperatingSystem::Mac).to_string())
    }

    pub(super) fn label(&self, id: &str) -> Option<&str> {
        self.0.get(id).map(|binding| binding.label.as_str())
    }

    pub(super) fn tooltip(&self, command: AppCommand, title: &'static str) -> SharedString {
        self.keycap(command)
            .map_or_else(|| title.into(), |label| format!("{title} ({label})").into())
    }
}

impl CodeView {
    pub(crate) fn shortcut_rows(&self) -> Vec<(String, String, Option<String>)> {
        let origin = CommandOrigin::Human(HumanOrigin::Shortcut);
        self.commands
            .iter()
            .flat_map(|commands| commands.descriptors_for(origin))
            .map(|descriptor| {
                let id = descriptor.id().as_str();
                let key = self
                    .shortcuts
                    .0
                    .get(id)
                    .map(|binding| binding.key.unparse(OperatingSystem::Mac));
                (id.to_owned(), descriptor.title().to_owned(), key)
            })
            .collect()
    }

    pub(crate) fn apply_shortcuts(&mut self, _: &mut Window, cx: &mut Context<'_, Self>) {
        let mut shortcuts = Shortcuts::default();
        for command in app_commands() {
            let id = command.id();
            let key = self
                .preferences
                .shortcuts
                .get(id)
                .map(String::as_str)
                .or_else(|| command.shortcut());
            let Some(key) = key.filter(|key| !key.is_empty()) else {
                continue;
            };
            let parsed = match Keystroke::parse_with_os(key, OperatingSystem::Mac) {
                Ok(parsed) => parsed,
                Err(error) => {
                    tracing::warn!(%error, id, "Не удалось прочитать сочетание клавиш");
                    continue;
                }
            };
            let command_id = match CommandId::new(id) {
                Ok(command_id) => command_id,
                Err(error) => {
                    tracing::warn!(%error, id, "Неверный идентификатор команды");
                    continue;
                }
            };
            shortcuts.0.insert(
                id,
                Binding {
                    id: command_id,
                    label: label(key),
                    key: KeybindingKeystroke::from_keystroke(parsed),
                },
            );
        }
        self.shortcuts = shortcuts;
        let labels = CanvasCommand::ALL.into_iter().filter_map(|control| {
            let id = AppCommand::Canvas(control).id();
            Some((control, self.shortcuts.label(id)?.to_owned().into()))
        });
        self.canvas
            .update(cx, |canvas, cx| canvas.set_shortcut_labels(labels, cx));
        cx.notify();
    }

    pub(super) fn handle_shortcut(
        &mut self,
        event: &KeyDownEvent,
        (window, cx): (&mut Window, &mut Context<'_, Self>),
    ) {
        if window.has_active_dialog(cx) || self.canvas_menu.is_some() || window.default_prevented()
        {
            return;
        }
        let Some(binding) = self
            .shortcuts
            .0
            .values()
            .find(|binding| event.keystroke.should_match(&binding.key))
        else {
            return;
        };
        // Поля ввода сначала обрабатывают редактирование. Из остальных клавиш
        // пропускаем только команды с Cmd, чтобы текст и Enter остались полю.
        if window
            .context_stack()
            .iter()
            .any(|context| context.contains("Input"))
            && (!event.keystroke.modifiers.platform
                || matches!(
                    event.keystroke.key.as_str(),
                    "a" | "c"
                        | "v"
                        | "x"
                        | "z"
                        | "y"
                        | "enter"
                        | "escape"
                        | "backspace"
                        | "delete"
                        | "left"
                        | "right"
                        | "up"
                        | "down"
                ))
        {
            return;
        }
        let origin = HumanOrigin::Shortcut;
        if self.command_enabled(&binding.id, (&self.command_context(origin), cx)) {
            let id = binding.id.clone();
            cx.stop_propagation();
            window.prevent_default();
            self.dispatch_id(&id, (origin, window, cx));
        }
    }
}
