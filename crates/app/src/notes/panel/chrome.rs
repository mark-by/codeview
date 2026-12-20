use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Selectable as _, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    menu::{DropdownMenu as _, PopupMenuItem},
};
use gpui_kit::{
    Context, InteractiveElement, IntoElement, ParentElement, Role, StatefulInteractiveElement,
    Styled, TestSupportExt, div,
};

use super::{CodeView, NoteAction, NoteFilter, dispatch_note, menu::note_menu_action};

impl CodeView {
    pub(in crate::app) fn note_fragment_warning(
        &self,
        cx: &Context<'_, Self>,
    ) -> Option<impl IntoElement> {
        self.notes.stale_fragments?;
        let message = "Код изменился. Попросите агента обновить фрагменты заметки.";
        Some(
            h_flex()
                .id("note-fragments-stale")
                .role(Role::Status)
                .aria_label(message)
                .test_support()
                .absolute()
                .top_3()
                .right_3()
                .max_w_full()
                .gap_2()
                .px_3()
                .py_2()
                .rounded(cx.theme().radius)
                .bg(cx.theme().popover)
                .border_1()
                .border_color(cx.theme().border)
                .text_sm()
                .child(message)
                .child(
                    Button::new("dismiss-note-fragment-warning")
                        .ghost()
                        .small()
                        .icon(IconName::Close)
                        .accessibility_label("Закрыть предупреждение")
                        .tooltip("Закрыть предупреждение")
                        .on_click(cx.listener(|view, _, window, cx| {
                            view.notes.stale_fragments = None;
                            view.focus_handle.focus(window, cx);
                            cx.notify();
                        })),
                ),
        )
    }

    pub(crate) fn note_return_bar(&self, cx: &Context<'_, Self>) -> Option<impl IntoElement> {
        let id = self.notes.active?;
        let note = self
            .settings
            .as_ref()?
            .notes()
            .iter()
            .find(|note| note.id() == id)?;
        let title = super::menu::note_menu_title(note.title());
        Some(
            h_flex()
                .absolute()
                .top_3()
                .left_3()
                .gap_1()
                .p_1()
                .rounded(cx.theme().radius)
                .bg(cx.theme().popover)
                .border_1()
                .border_color(cx.theme().border)
                .child(
                    Button::new("note-open-active")
                        .ghost()
                        .small()
                        .label(title)
                        .tooltip("Open in Notes")
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.open_in_notes(id, cx);
                        })),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(super::file_count(note)),
                )
                .child(
                    Button::new("note-return")
                        .small()
                        .ghost()
                        .label("Restore previous view")
                        .on_click(cx.listener(|view, _, window, cx| {
                            view.focus_handle.focus(window, cx);
                            view.leave_note_focus(cx);
                        })),
                ),
        )
    }

    pub(super) fn notes_header(&self, count: usize, cx: &Context<'_, Self>) -> impl IntoElement {
        h_flex()
            .w_full()
            .flex_shrink_0()
            .gap_1()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(cx.theme().sidebar_border)
            .child(
                Icon::new(IconName::MessageSquare)
                    .small()
                    .text_color(cx.theme().muted_foreground),
            )
            .child(div().text_sm().font_semibold().child("Notes"))
            .child(
                div()
                    .flex_1()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(count.to_string()),
            )
            .child(
                Button::new("notes-add")
                    .ghost()
                    .small()
                    .icon(IconName::Plus)
                    .accessibility_label("Add note…")
                    .tooltip("Add note…")
                    .on_click(cx.listener(|_, _, window, cx| {
                        Self::new_note_dialog(String::new(), (window, cx));
                    })),
            )
            .child(self.notes_filter(cx))
            .child(
                Button::new("notes-close")
                    .ghost()
                    .small()
                    .icon(IconName::Close)
                    .accessibility_label("Close Notes")
                    .tooltip("Close Notes")
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.focus_handle.focus(window, cx);
                        view.run_note_action(NoteAction::Close, cx);
                    })),
            )
    }

    fn notes_filter(&self, cx: &Context<'_, Self>) -> impl IntoElement {
        let owner = cx.weak_entity();
        let current = self.notes.filter;
        Button::new("notes-filter")
            .ghost()
            .small()
            .icon(IconName::ListFilter)
            .accessibility_label(format!("Filter notes: {}", filter_label(current)))
            .tooltip("Filter notes")
            .dropdown_menu(move |menu, _, _| {
                [
                    NoteFilter::All,
                    NoteFilter::Human,
                    NoteFilter::Agent,
                    NoteFilter::Trash,
                ]
                .into_iter()
                .fold(menu.accessibility_label("Filter notes"), |menu, filter| {
                    menu.item(
                        PopupMenuItem::new(filter_label(filter))
                            .checked(filter == current)
                            .on_click(note_menu_action(&owner, NoteAction::Filter(filter))),
                    )
                })
            })
    }

    pub(super) fn notes_toolbar(
        &self,
        has_notes: bool,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let highlights = self.note_highlights();
        let highlight_icon = if highlights {
            IconName::Eye
        } else {
            IconName::EyeOff
        };
        let highlight_label = if highlights {
            "Hide all highlights"
        } else {
            "Show all highlights"
        };
        h_flex()
            .w_full()
            .flex_shrink_0()
            .gap_1()
            .px_3()
            .py_1()
            .border_b_1()
            .border_color(cx.theme().sidebar_border)
            .child(toolbar_button(
                ToolbarButton {
                    id: "notes-expand-all",
                    icon: IconName::ChevronsDownUp,
                    label: "Expand all notes",
                    enabled: has_notes,
                    action: NoteAction::CollapseAll(false),
                },
                cx,
            ))
            .child(toolbar_button(
                ToolbarButton {
                    id: "notes-collapse-all",
                    icon: IconName::ChevronsUpDown,
                    label: "Collapse all notes",
                    enabled: has_notes,
                    action: NoteAction::CollapseAll(true),
                },
                cx,
            ))
            .child(
                Button::new("notes-highlights")
                    .ghost()
                    .disabled(self.settings.is_none())
                    .xsmall()
                    .icon(highlight_icon)
                    .selected(highlights)
                    .accessibility_label(highlight_label)
                    .tooltip(highlight_label)
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.run_note_action(NoteAction::Highlights(!highlights), cx);
                    })),
            )
            .child(div().flex_1())
            .child(
                Button::new("notes-trash-all")
                    .ghost()
                    .xsmall()
                    .icon(IconName::Trash)
                    .accessibility_label("Move all notes to Trash…")
                    .tooltip("Move all notes to Trash…")
                    .disabled(!has_notes || self.notes.filter == NoteFilter::Trash)
                    .on_click(cx.listener(|_, _, window, cx| {
                        Self::confirm_trash_all((window, cx));
                    })),
            )
    }
}

struct ToolbarButton {
    id: &'static str,
    icon: IconName,
    label: &'static str,
    enabled: bool,
    action: NoteAction,
}

fn toolbar_button(button: ToolbarButton, cx: &Context<'_, CodeView>) -> Button {
    let ToolbarButton {
        id,
        icon,
        label,
        enabled,
        action,
    } = button;
    let owner = cx.weak_entity();
    Button::new(id)
        .ghost()
        .xsmall()
        .icon(icon)
        .accessibility_label(label)
        .tooltip(label)
        .disabled(!enabled)
        .on_click(move |_, _, cx| dispatch_note(&owner, action.clone(), cx))
}

const fn filter_label(filter: NoteFilter) -> &'static str {
    match filter {
        NoteFilter::All => "All",
        NoteFilter::Human => "Human",
        NoteFilter::Agent => "Agent",
        NoteFilter::Trash => "Trash",
    }
}
