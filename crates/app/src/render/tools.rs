use codeview_canvas::CanvasView;
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme as _, Selectable as _, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    popover::{Popover, PopoverState},
    scroll::ScrollableElement as _,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, AnyElement, App, Context, Div, InteractiveElement as _, IntoElement,
    ParentElement as _, Styled as _, TestSupportExt as _, WeakEntity, div, px, rems,
};

use super::CodeView;

#[derive(Clone, Copy)]
enum Tool {
    Git,
    Quick,
}

impl Tool {
    fn popup(self, owner: &WeakEntity<CodeView>, selected: bool) -> Popover {
        let (id, trigger, title, icon) = match self {
            Self::Git => ("git-tools", "canvas-git", "Git", IconName::GitFork),
            Self::Quick => (
                "quick-tools",
                "canvas-quick-settings",
                "Quick Settings",
                IconName::Settings2,
            ),
        };
        let owner = owner.clone();
        Popover::new(id)
            .anchor(Anchor::BottomCenter)
            .offset(px(12.))
            .trigger(
                Button::new(trigger)
                    .ghost()
                    .small()
                    .icon(icon)
                    .selected(selected)
                    .accessibility_label(title)
                    .tooltip(title),
            )
            .content(move |_, window, cx| {
                let Some(owner) = owner.upgrade() else {
                    return div();
                };
                // Содержимое наблюдает за холстом. Обратная подписка холста на
                // содержимое через use_keyed_state создала бы цикл уведомлений.
                let content = window.with_global_id(id.into(), |key, window| {
                    window.with_element_state(key, |previous: Option<gpui_kit::AnyView>, window| {
                        let panel = previous.unwrap_or_else(|| match self {
                            Self::Git => CodeView::git_controls(&owner, window, cx),
                            Self::Quick => CodeView::quick_controls(&owner, cx),
                        });
                        (panel.clone(), panel)
                    })
                });
                let available = window.viewport_size();
                let height = (f32::from(available.height) - 164.).max(96.);
                let width = (f32::from(available.width) - 48.).clamp(160., 336.);
                v_flex()
                    .w(px(width))
                    .gap_2()
                    .child(header(title, cx))
                    .child(
                        div()
                            .id("tool-scroll")
                            .max_h(px(height))
                            .min_h_0()
                            .overflow_y_scrollbar()
                            .child(content),
                    )
            })
    }
}

fn header(title: &'static str, cx: &Context<'_, PopoverState>) -> Div {
    h_flex()
        .justify_between()
        .pb_2()
        .border_b_1()
        .border_color(cx.theme().border)
        .child(div().font_semibold().child(title))
        .child(
            Button::new("tool-close")
                .ghost()
                .xsmall()
                .icon(IconName::Close)
                .accessibility_label("Close")
                .on_click(cx.listener(|state, _, window, cx| state.dismiss(window, cx))),
        )
}

impl CodeView {
    pub(crate) fn toolbar_settings(
        owner: &WeakEntity<Self>,
        canvas: &CanvasView,
        cx: &App,
    ) -> AnyElement {
        let git = owner
            .upgrade()
            .is_some_and(|view| view.read(cx).changes.has_git());
        h_flex()
            .gap_1()
            .when(git, |tools| {
                tools.child(Tool::Git.popup(owner, canvas.diff_visible()))
            })
            .child(Tool::Quick.popup(owner, false))
            .into_any_element()
    }

    pub(super) fn change_navigation(&self, width: f32, cx: &Context<'_, Self>) -> impl IntoElement {
        h_flex()
            .id("git-block-navigation")
            .test_support()
            .absolute()
            .right_4()
            .bottom(if width < 600. { rems(4.) } else { rems(1.) })
            .block_mouse_except_scroll()
            .p_1()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().popover)
            .shadow_md()
            .child(self.change_block_controls(cx))
    }
}
