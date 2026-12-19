use codeview_canvas::DiffMode;
use gpui_kit::component::{
    Disableable as _, Selectable as _, Sizable as _,
    button::{Button, ButtonGroup},
    input::{InputEvent, InputState, NumberInput},
    v_flex,
};
use gpui_kit::{
    App, AppContext, Context, Div, Entity, InteractiveElement as _, ParentElement, SharedString,
    Styled, Subscription, TestSupportExt as _, Window, div,
};

use super::{ChangeAction, CodeView, GitControls, row};
use crate::app::commands::AppCommand;

impl GitControls {
    pub(super) fn diff_view(&self, view: &CodeView, cx: &Context<'_, Self>) -> Div {
        let canvas = view.canvas.read(cx);
        let options = canvas.diff_options();
        let visible = canvas.diff_visible();
        let highlight = "Highlight changes";
        let collapse = "Collapse unchanged";
        let highlight_switch = Self::switch(
            ("git-diff-highlight", highlight, ChangeAction::Highlight),
            (options.highlight, !visible),
            cx,
        );
        let collapse_switch = Self::switch(
            ("git-diff-collapse", collapse, ChangeAction::Collapse),
            (options.collapse, !visible),
            cx,
        );
        let collapse_tooltip: SharedString = view
            .shortcuts
            .keycap(AppCommand::ToggleContext)
            .map_or_else(
                || "Toggle context".into(),
                |key| format!("Toggle context ({key})").into(),
            );
        v_flex()
            .gap_2()
            .child(super::section_title("Diff view", cx))
            .child(row(
                "Mode",
                Self::diff_modes(view, (options.mode, visible), cx),
            ))
            .child(row(highlight, highlight_switch))
            .child(row(collapse, collapse_switch.tooltip(collapse_tooltip)))
            .child(row("Context lines", self.context_lines.control(visible)))
    }

    fn diff_modes(
        view: &CodeView,
        (current, visible): (DiffMode, bool),
        cx: &Context<'_, Self>,
    ) -> ButtonGroup {
        let keys = [
            view.shortcuts.keycap(AppCommand::NextDiffMode),
            view.shortcuts.keycap(AppCommand::PreviousDiffMode),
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
            .disabled(!visible)
            .children(modes.map(|(mode, id, label)| {
                Button::new(id)
                    .label(label)
                    .selected(mode == current)
                    .tooltip(tooltip.clone())
                    .on_click(cx.listener(move |controls, _, _, cx| {
                        controls.change(ChangeAction::Mode(mode), cx);
                    }))
            }))
    }
}

pub(super) struct ContextLines {
    input: Entity<InputState>,
    last_committed: usize,
    _subscription: Subscription,
}

impl ContextLines {
    pub(super) fn new(owner: &Entity<CodeView>, window: &mut Window, cx: &mut App) -> Self {
        let lines = owner.read(cx).canvas.read(cx).diff_options().context;
        let owner = owner.downgrade();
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
        Self {
            input,
            last_committed: lines,
            _subscription: subscription,
        }
    }

    pub(super) fn sync(&mut self, live: usize, (window, cx): (&mut Window, &mut App)) {
        if self.last_committed != live {
            self.last_committed = live;
            if self.input.read(cx).value().parse::<usize>() != Ok(live) {
                self.input.update(cx, |input, cx| {
                    input.set_value(live.to_string(), window, cx);
                });
            }
        }
    }

    fn control(&self, visible: bool) -> impl gpui_kit::IntoElement {
        div().id("git-diff-context").test_support().child(
            NumberInput::new(&self.input)
                .small()
                .w_24()
                .disabled(!visible)
                .accessibility_label("Context lines"),
        )
    }
}
