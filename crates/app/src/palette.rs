use codeview_commands::{CommandDescriptor, HumanOrigin};
use gpui_kit::component::{
    ActiveTheme, Disableable as _, WindowExt as _,
    command::{Command, CommandItem, CommandState},
    h_flex,
};
use gpui_kit::*;

use super::shell::CodeView;

const ORIGIN: HumanOrigin = HumanOrigin::Palette;

actions!(codeview, [DismissCommandPalette]);

pub(super) fn bind_keys(cx: &mut App) {
    // У обычного Command Escape сначала очищает запрос; палитра сразу закрывается.
    cx.bind_keys([KeyBinding::new(
        "escape",
        DismissCommandPalette,
        Some("CodeViewPalette > Command"),
    )]);
}

impl CodeView {
    pub(super) fn open_command_palette(&self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.commands.is_none() || window.has_active_dialog(cx) {
            return;
        }
        if window.focused(cx).is_none() {
            self.focus_handle.focus(window, cx);
        }
        let owner = cx.weak_entity();
        let state = cx.new(|cx| CommandState::new(window, cx));
        let focus = state.clone();
        window.open_dialog(cx, move |dialog, _, _| {
            let owner = owner.clone();
            let state = state.clone();
            dialog
                .title("Command palette")
                .content(move |content, _, cx| {
                    let Some(owner) = owner.upgrade() else {
                        return content;
                    };
                    content.child(
                        div()
                            .key_context("CodeViewPalette")
                            .on_action(|_: &DismissCommandPalette, window, cx| {
                                window.close_dialog(cx);
                            })
                            .child(
                                owner
                                    .read(cx)
                                    .command_palette(&state, owner.downgrade(), cx),
                            ),
                    )
                })
        });
        window.on_next_frame(move |window, cx| {
            if window.has_active_dialog(cx) {
                focus.update(cx, |state, cx| state.focus(window, cx));
            }
        });
    }

    fn command_palette(
        &self,
        state: &Entity<CommandState>,
        owner: WeakEntity<Self>,
        cx: &App,
    ) -> Command {
        let context = self.command_context(ORIGIN);
        let descriptors = self
            .commands
            .iter()
            .flat_map(|registry| registry.descriptors_for(context.origin()));
        let (ids, items): (Vec<_>, Vec<_>) = descriptors
            .map(|descriptor| {
                let id = descriptor.id();
                (
                    id.clone(),
                    command_item(descriptor, self.command_enabled(id, &context, cx)),
                )
            })
            .unzip();

        Command::new(state)
            .bordered(false)
            .placeholder("Find a command by name or purpose")
            .items(items)
            .on_confirm(move |index, window, cx| {
                let Some(id) = ids.get(index.row) else { return };
                let _ = owner.update(cx, |view, cx| {
                    if view.command_enabled(id, &view.command_context(ORIGIN), cx) {
                        window.close_dialog(cx);
                        view.dispatch_id(id, ORIGIN, window, cx);
                    }
                });
            })
            .footer(|_, _, cx| {
                h_flex()
                    .gap_3()
                    .px_2()
                    .py_2()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child("↑ ↓ Navigate")
                    .child("↵ Run")
                    .child("Esc Close")
            })
    }
}

fn command_item(descriptor: &CommandDescriptor, enabled: bool) -> CommandItem {
    let title: SharedString = descriptor.title().to_owned().into();
    let detail: Option<SharedString> = if enabled {
        descriptor
            .shortcut()
            .map(|shortcut| shortcut.to_owned().into())
    } else {
        Some("Unavailable".into())
    };
    CommandItem::new()
        .label(title.clone())
        .keywords(
            descriptor
                .id()
                .as_str()
                .split(['.', '_'])
                .map(str::to_owned),
        )
        .disabled(!enabled)
        .child(move |_, cx| {
            h_flex()
                .w_full()
                .gap_3()
                .justify_between()
                .child(title.clone())
                .children(detail.iter().cloned().map(|detail| {
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(detail)
                }))
        })
}
