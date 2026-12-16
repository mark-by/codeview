use codeview_canvas::DiffMode;
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Selectable as _, Sizable as _, StyledExt as _,
    button::{Button, ButtonGroup, ButtonVariants as _},
    h_flex,
    input::{InputEvent, InputState, NumberInput},
    popover::{Popover, PopoverState},
    switch::Switch,
    v_flex,
};
use gpui_kit::{
    Anchor, App, AppContext, Context, Div, Entity, IntoElement, ParentElement, SharedString,
    Styled, WeakEntity, Window, div,
};

use super::{ChangeAction, CodeView};
use crate::app::commands::AppCommand;

impl CodeView {
    pub(super) fn diff_modes(&self, cx: &Context<'_, Self>) -> ButtonGroup {
        let current = self.canvas.read(cx).diff_options().mode;
        let keys = [
            self.shortcuts.keycap(AppCommand::NextDiffMode),
            self.shortcuts.keycap(AppCommand::PreviousDiffMode),
        ];
        let tooltip: SharedString = keys
            .into_iter()
            .flatten()
            .fold(String::from("Switch diff mode"), |text, key| {
                format!("{text} · {key}")
            })
            .into();
        let modes = [
            (DiffMode::Changes, "git-diff-mode-changes", "Changes"),
            (DiffMode::Unified, "git-diff-mode-unified", "Unified"),
            (DiffMode::Split, "git-diff-mode-split", "Split"),
        ];
        ButtonGroup::new("git-diff-mode")
            .small()
            .outline()
            .flex_shrink_0()
            .children(modes.map(|(mode, id, label)| {
                Button::new(id)
                    .label(label)
                    .selected(mode == current)
                    .tooltip(tooltip.clone())
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.change_action(ChangeAction::Mode(mode), cx);
                    }))
            }))
    }

    pub(super) fn diff_options_popover(cx: &Context<'_, Self>) -> Popover {
        let owner = cx.weak_entity();
        Popover::new("git-diff-options-popover")
            .anchor(Anchor::TopRight)
            .trigger(
                Button::new("git-diff-options")
                    .ghost()
                    .small()
                    .icon(IconName::SlidersHorizontal)
                    .accessibility_label("Diff options")
                    .tooltip("Diff options"),
            )
            .content(move |_, window, cx| {
                owner.upgrade().map_or_else(
                    || div().into_any_element(),
                    |owner| diff_options_content(&owner, window, cx).into_any_element(),
                )
            })
    }
}

fn diff_options_content(
    owner: &Entity<CodeView>,
    window: &mut Window,
    cx: &mut Context<'_, PopoverState>,
) -> Div {
    let view = owner.read(cx);
    let options = view.canvas.read(cx).diff_options();
    let highlight = options.highlight;
    let collapse = options.collapse;
    let lines = options.context;
    let collapse_tooltip: SharedString = view
        .shortcuts
        .keycap(AppCommand::ToggleContext)
        .map_or_else(
            || "Toggle context".into(),
            |key| format!("Toggle context ({key})").into(),
        );
    let highlight_owner = owner.downgrade();
    let collapse_owner = owner.downgrade();
    let input = context_input((owner.downgrade(), lines), window, cx);

    v_flex()
        .gap_3()
        .text_sm()
        .child(div().font_semibold().child("Diff options"))
        .child(option_row(
            "Highlight changes",
            Switch::new("git-diff-highlight")
                .small()
                .checked(highlight)
                .accessibility_label("Highlight changes")
                .on_change(move |checked, _, cx| {
                    if let Some(owner) = highlight_owner.upgrade() {
                        owner.update(cx, |view, cx| {
                            view.change_action(ChangeAction::Highlight(*checked), cx);
                        });
                    }
                }),
        ))
        .child(option_row(
            "Collapse unchanged",
            Switch::new("git-diff-collapse")
                .small()
                .checked(collapse)
                .accessibility_label("Collapse unchanged")
                .tooltip(collapse_tooltip)
                .on_change(move |checked, _, cx| {
                    if let Some(owner) = collapse_owner.upgrade() {
                        owner.update(cx, |view, cx| {
                            view.change_action(ChangeAction::Collapse(*checked), cx);
                        });
                    }
                }),
        ))
        .child(option_row(
            "Context lines",
            NumberInput::new(&input)
                .small()
                .w_24()
                .accessibility_label("Context lines"),
        ))
}

fn option_row(label: &'static str, control: impl IntoElement) -> Div {
    h_flex()
        .justify_between()
        .gap_4()
        .child(label)
        .child(control)
}

fn context_input(
    (owner, lines): (WeakEntity<CodeView>, usize),
    window: &mut Window,
    cx: &mut App,
) -> Entity<InputState> {
    let state = window.use_keyed_state("git-diff-context", cx, |window, cx| {
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(lines.to_string())
                .min(0.)
        });
        let subscription = window.subscribe(&input, cx, move |input, event, window, cx| {
            let Some(owner) = owner.upgrade() else {
                return;
            };
            let live = owner.read(cx).canvas.read(cx).diff_options().context;
            let value = input.read(cx).value().parse::<usize>();
            match event {
                InputEvent::Change => {
                    if let Ok(value) = value
                        && value != live
                    {
                        owner.update(cx, |view, cx| {
                            view.change_action(ChangeAction::Context(value), cx);
                        });
                    }
                }
                InputEvent::Blur if value != Ok(live) => input.update(cx, |input, cx| {
                    input.set_value(live.to_string(), window, cx);
                }),
                InputEvent::PressEnter { .. } | InputEvent::Focus | InputEvent::Blur => {}
            }
        });
        (input, subscription)
    });
    state.read(cx).0.clone()
}
