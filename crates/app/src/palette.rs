use codeview_commands::{CommandDescriptor, HumanOrigin};
use gpui_kit::component::{
    ActiveTheme, Disableable as _, WindowExt as _,
    command::{Command, CommandItem, CommandState},
    h_flex,
};
use gpui_kit::{
    App, AppContext, Context, Entity, InteractiveElement, KeyBinding, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt, WeakEntity, Window, actions, div,
};

use super::shell::CodeView;

const ORIGIN: HumanOrigin = HumanOrigin::Palette;

actions!(
    codeview,
    [
        #[derive(Eq)]
        DismissCommandPalette
    ]
);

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
        self.focus_handle.focus(window, cx);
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
                                    .command_palette((&state, owner.downgrade()), cx),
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
        (state, owner): (&Entity<CommandState>, WeakEntity<Self>),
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
                let disabled_reason = self.command_disabled_reason(id, (&context, cx));
                let shortcut = self.shortcuts.label(id.as_str());
                (
                    id.clone(),
                    command_item(descriptor, disabled_reason, shortcut),
                )
            })
            .unzip();

        Command::new(state)
            .bordered(false)
            .placeholder("Find a command by name or purpose")
            .items(items)
            .on_confirm(move |index, window, cx| {
                let Some(id) = ids.get(index.row) else { return };
                if let Err(error) = owner.update(cx, |view, cx| {
                    if view.command_enabled(id, (&view.command_context(ORIGIN), cx)) {
                        window.close_dialog(cx);
                        view.dispatch_id(id, (ORIGIN, window, cx));
                    }
                }) {
                    tracing::debug!(%error, "Палитра закрыта до подтверждения команды");
                }
            })
            .footer(|_, _, cx| {
                h_flex()
                    .w_full()
                    .justify_between()
                    .gap_3()
                    .px_2()
                    .py_2()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child("↑ ↓ Navigate")
                    .child(h_flex().gap_3().child("Enter Run").child("Esc Close"))
            })
    }
}

fn command_item(
    descriptor: &CommandDescriptor,
    disabled_reason: Option<&'static str>,
    shortcut: Option<&str>,
) -> CommandItem {
    let title: SharedString = descriptor.title().to_owned().into();
    let scope = command_scope(descriptor.id());
    let detail = match (disabled_reason, shortcut) {
        (Some(reason), Some(key)) => Some(format!("{reason} · {key}")),
        (reason, key) => reason.or(key).map(str::to_owned),
    };
    let accessible_name = detail.as_ref().map_or_else(
        || format!("{title} — {scope}"),
        |detail| format!("{title} — {scope} — {detail}"),
    );
    let row_id: SharedString = format!("palette-command:{}", descriptor.id()).into();
    CommandItem::new()
        .label(title.clone())
        .keywords(
            descriptor
                .id()
                .as_str()
                .split(['.', '_'])
                .map(str::to_owned),
        )
        .disabled(disabled_reason.is_some())
        .child(move |_, cx| {
            h_flex()
                .id(row_id.clone())
                .aria_label(accessible_name.clone())
                .test_support()
                .w_full()
                .gap_3()
                .justify_between()
                .child(div().min_w_0().truncate().child(title.clone()))
                .child(
                    h_flex()
                        .flex_shrink_0()
                        .gap_2()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(scope.clone())
                        .children(
                            detail
                                .iter()
                                .cloned()
                                .map(|detail| h_flex().gap_2().child("·").child(detail)),
                        ),
                )
        })
}

fn command_scope(id: &codeview_commands::CommandId) -> SharedString {
    let namespace = id.as_str().split('.').next().unwrap_or_default();
    let mut characters = namespace.chars();
    let Some(first) = characters.next() else {
        return SharedString::default();
    };
    first
        .to_uppercase()
        .chain(characters)
        .collect::<String>()
        .into()
}

#[cfg(test)]
mod tests;
