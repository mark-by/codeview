use gpui_kit::component::{
    ActiveTheme, Selectable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::Input,
    v_flex,
};
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, KeybindingKeystroke, Keystroke,
    OperatingSystem, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, TestSupportExt as _, Window, div, prelude::FluentBuilder as _,
};

use super::{ShortcutEditor, model::ShortcutRow};

impl ShortcutEditor {
    fn shortcut_row(&self, row: &ShortcutRow, cx: &Context<'_, Self>) -> Button {
        let command_id = row.id().to_owned();
        let title = row.title().to_owned();
        let binding = row
            .binding()
            .map_or_else(|| "Not assigned".to_owned(), display_binding);
        let selected = self.model.selected_id() == Some(row.id());
        Button::new(SharedString::from(format!("shortcut-row:{command_id}")))
            .small()
            .ghost()
            .w_full()
            .selected(selected)
            .accessibility_label(format!("{}, {}", row.title(), binding))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(div().flex_1().min_w_0().truncate().text_left().child(title))
                    .child(
                        div()
                            .font_family(cx.theme().mono_font_family.clone())
                            .id(SharedString::from(format!("shortcut-binding:{command_id}")))
                            .test_support()
                            .aria_label(binding.clone())
                            .text_xs()
                            .flex_shrink_0()
                            .text_color(if selected {
                                cx.theme().primary
                            } else {
                                cx.theme().muted_foreground
                            })
                            .child(binding),
                    ),
            )
            .on_click(cx.listener(move |editor, _, _, cx| {
                editor.model.select(&command_id);
                cx.notify();
            }))
    }

    fn capture_panel(&self, cx: &Context<'_, Self>) -> Option<AnyElement> {
        if let Some(conflict) = self.model.conflict() {
            let message = format!(
                "{} is already assigned to {}. Replace it for {}?",
                display_binding(conflict.binding()),
                conflict.occupant_title(),
                conflict.target_title()
            );
            return Some(
                v_flex()
                    .id("shortcut-conflict")
                    .test_support()
                    .aria_label(message.clone())
                    .gap_3()
                    .p_3()
                    .rounded(cx.theme().radius)
                    .border_1()
                    .border_color(cx.theme().warning)
                    .child(div().text_sm().child(message))
                    .child(
                        h_flex()
                            .justify_end()
                            .gap_2()
                            .child(
                                Button::new("shortcut-conflict-cancel")
                                    .small()
                                    .ghost()
                                    .label("Cancel")
                                    .on_click(cx.listener(|editor, _, _, cx| {
                                        editor.model.cancel_capture();
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("shortcut-conflict-replace")
                                    .small()
                                    .primary()
                                    .label("Replace")
                                    .on_click(cx.listener(|editor, _, window, cx| {
                                        editor.confirm_conflict(window, cx);
                                    })),
                            ),
                    )
                    .into_any_element(),
            );
        }
        self.model.recording_title().map(|title| {
            v_flex()
                .id("shortcut-recording")
                .test_support()
                .aria_label(format!("Recording shortcut for {title}"))
                .gap_1()
                .p_3()
                .rounded(cx.theme().radius)
                .bg(cx.theme().muted)
                .child(
                    div()
                        .text_sm()
                        .child(format!("Press a shortcut for {title}.")),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child("Esc Cancel · Backspace Disable"),
                )
                .into_any_element()
        })
    }
}

impl Render for ShortcutEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let rows: Vec<_> = self
            .model
            .visible_rows()
            .into_iter()
            .map(|row| self.shortcut_row(row, cx))
            .collect();
        let empty = rows.is_empty();
        v_flex()
            .id("shortcut-editor")
            .test_support()
            .key_context(self.key_context.as_ref())
            .size_full()
            .min_h_0()
            .gap_3()
            .child(Input::new(&self.query).id("shortcut-search").w_full())
            .child(
                div()
                    .id("shortcut-list")
                    .test_support()
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .overflow_hidden()
                    .child(
                        v_flex()
                            .id("shortcut-list-scroll")
                            .test_support()
                            .absolute()
                            .inset_0()
                            .h_full()
                            .w_full()
                            .gap_0()
                            .children(rows)
                            .when(empty, |list| {
                                list.child(
                                    div()
                                        .py_4()
                                        .text_sm()
                                        .text_color(cx.theme().muted_foreground)
                                        .child("No commands match the search."),
                                )
                            })
                            .overflow_y_scroll(),
                    ),
            )
            .children(self.capture_panel(cx))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        h_flex()
                            .gap_2()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("Enter")
                            .child("Edit shortcut…"),
                    )
                    .child(
                        Button::new("shortcuts-restore-defaults")
                            .small()
                            .outline()
                            .label("Restore defaults")
                            .on_click(cx.listener(|editor, _, window, cx| {
                                editor.restore_defaults(window, cx);
                            })),
                    ),
            )
    }
}

fn display_binding(binding: &str) -> String {
    Keystroke::parse_with_os(binding, OperatingSystem::Mac).map_or_else(
        |_| binding.to_owned(),
        |keystroke| {
            KeybindingKeystroke::from_keystroke(keystroke)
                .display(OperatingSystem::Mac)
                .to_string()
        },
    )
}
