use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    AppContext as _, Context, Entity, KeybindingKeystroke, Keystroke, OperatingSystem,
    SharedString, Subscription, WeakEntity, Window,
};

use super::super::shell::CodeView;
use model::{EditorModel, RecordOutcome, ShortcutChange, ShortcutRow};

mod model;
mod view;

pub(super) struct ShortcutEditor {
    owner: WeakEntity<CodeView>,
    query: Entity<InputState>,
    model: EditorModel,
    key_context: SharedString,
    _subscriptions: Vec<Subscription>,
}

impl ShortcutEditor {
    pub(super) fn new(
        owner: WeakEntity<CodeView>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder("Search commands"));
        let rows = owner
            .upgrade()
            .map(|owner| shortcut_rows(owner.read(cx)))
            .unwrap_or_default();
        let editor = cx.weak_entity();
        let key_context = SharedString::from(format!(
            "ShortcutEditor-{}",
            cx.entity().entity_id().as_non_zero_u64()
        ));
        let interceptor_context = key_context.clone();
        let editor_window = window.window_handle();
        let interceptor = cx.intercept_keystrokes(move |event, window, cx| {
            if window.window_handle() != editor_window {
                return;
            }
            let Some(editor) = editor.upgrade() else {
                return;
            };
            let target = event
                .context_stack
                .iter()
                .find(|context| context.contains(interceptor_context.as_ref()));
            let capturing = editor.read(cx).model.is_capturing();
            let starts_recording = target.is_some()
                && event.keystroke.key == "enter"
                && !event.keystroke.modifiers.modified();
            if !capturing && !starts_recording {
                return;
            }
            cx.stop_propagation();
            window.prevent_default();
            editor.update(cx, |editor, cx| {
                if capturing {
                    editor.capture_key(&event.keystroke, (window, cx));
                } else {
                    let command_id = target
                        .and_then(|context| context.get(interceptor_context.as_ref()))
                        .map(SharedString::as_ref);
                    editor.start_recording(command_id, cx);
                }
            });
        });
        let query_subscription =
            cx.subscribe_in(&query, window, |editor, query, event, _, cx| match event {
                InputEvent::Change => {
                    editor.model.set_query(query.read(cx).value().to_string());
                    cx.notify();
                }
                InputEvent::PressEnter { .. } | InputEvent::Focus | InputEvent::Blur => {}
            });
        Self {
            owner,
            query,
            model: EditorModel::new(rows),
            key_context,
            _subscriptions: vec![interceptor, query_subscription],
        }
    }

    fn start_recording(&mut self, command_id: Option<&str>, cx: &mut Context<'_, Self>) {
        if let Some(command_id) = command_id {
            self.model.select(command_id);
        }
        self.model.start_recording();
        cx.notify();
    }

    fn capture_key(
        &mut self,
        keystroke: &Keystroke,
        (window, cx): (&mut Window, &mut Context<'_, Self>),
    ) {
        if keystroke.key == "escape" {
            self.model.cancel_capture();
            cx.notify();
            return;
        }
        if self.model.conflict().is_some() || keystroke.is_modifier_key() {
            return;
        }
        let outcome = if matches!(keystroke.key.as_str(), "backspace" | "delete") {
            self.model.record(None)
        } else {
            let binding = KeybindingKeystroke::from_keystroke(keystroke.clone())
                .unparse(OperatingSystem::Mac);
            self.model.record(Some(binding))
        };
        match outcome {
            RecordOutcome::Apply(changes) => self.apply_changes(&changes, (window, cx)),
            RecordOutcome::Conflict => cx.notify(),
            RecordOutcome::Ignored => {}
        }
    }

    fn confirm_conflict(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let changes = self.model.confirm_conflict();
        self.apply_changes(&changes, (window, cx));
    }

    fn apply_changes(
        &mut self,
        changes: &[ShortcutChange],
        (window, cx): (&mut Window, &mut Context<'_, Self>),
    ) {
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        owner.update(cx, |view, cx| {
            for change in changes {
                view.preferences.shortcuts.insert(
                    change.command_id().to_owned(),
                    change.binding().unwrap_or_default().to_owned(),
                );
            }
            view.apply_shortcuts(window, cx);
            view.save_preferences(cx);
            self.model.replace_rows(shortcut_rows(view));
        });
        cx.notify();
    }

    fn restore_defaults(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        owner.update(cx, |view, cx| {
            view.preferences.shortcuts.clear();
            view.apply_shortcuts(window, cx);
            view.save_preferences(cx);
            self.model.replace_rows(shortcut_rows(view));
        });
        cx.notify();
    }
}

fn shortcut_rows(view: &CodeView) -> Vec<ShortcutRow> {
    view.shortcut_rows()
        .iter()
        .map(|(id, title, binding)| ShortcutRow::new(id, title, binding.as_deref()))
        .collect()
}
