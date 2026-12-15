use codeview_canvas::CanvasView;
use gpui_kit::component::{
    ActiveTheme, Selectable as _, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    scroll::ScrollableElement as _,
    v_flex,
};
use gpui_kit::{assets::IconName as AssetIconName, prelude::FluentBuilder as _, *};

use super::super::shell::CodeView;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    Graph,
    LanguageServers,
}

impl Section {
    fn id(self) -> &'static str {
        match self {
            Self::Graph => "settings-nav-graph",
            Self::LanguageServers => "settings-nav-language-servers",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Graph => "Graph",
            Self::LanguageServers => "Language servers",
        }
    }

    fn icon(self) -> AssetIconName {
        match self {
            Self::Graph => AssetIconName::Workflow,
            Self::LanguageServers => AssetIconName::Server,
        }
    }
}

pub(super) struct SettingsView {
    owner: WeakEntity<CodeView>,
    section: Section,
    _owner_subscription: Subscription,
    _canvas_subscription: Subscription,
}

impl SettingsView {
    pub(super) fn new(
        owner: Entity<CodeView>,
        canvas: Entity<CanvasView>,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        let owner_subscription = cx.observe(&owner, |_, _, cx| cx.notify());
        let canvas_subscription = cx.observe(&canvas, |_, _, cx| cx.notify());
        Self {
            owner: owner.downgrade(),
            section: Section::Graph,
            _owner_subscription: owner_subscription,
            _canvas_subscription: canvas_subscription,
        }
    }

    fn navigation(&self, narrow: bool, cx: &mut Context<'_, Self>) -> Div {
        v_flex()
            .gap_1()
            .bg(cx.theme().sidebar)
            .when(narrow, |navigation| {
                navigation
                    .flex_row()
                    .w_full()
                    .gap_2()
                    .p_3()
                    .border_b_1()
                    .border_color(cx.theme().border)
            })
            .when(!narrow, |navigation| {
                navigation
                    .w(rems(13.))
                    .h_full()
                    .flex_shrink_0()
                    .p_3()
                    .border_r_1()
                    .border_color(cx.theme().border)
            })
            .child(self.navigation_button(Section::Graph, cx))
            .child(self.navigation_button(Section::LanguageServers, cx))
    }

    fn navigation_button(&self, section: Section, cx: &mut Context<'_, Self>) -> Button {
        Button::new(section.id())
            .small()
            .ghost()
            .w_full()
            .icon(section.icon())
            .label(section.label())
            .selected(self.section == section)
            .when(section == Section::LanguageServers, |button| {
                button.tooltip(
                    "Servers start on symbol selection. Each workspace root has isolated sessions.",
                )
            })
            .on_click(cx.listener(move |view, _, _, cx| {
                view.section = section;
                cx.notify();
            }))
    }

    fn content(&self, narrow: bool, cx: &App) -> impl IntoElement {
        let section = self.owner.upgrade().map(|owner| {
            let view = owner.read(cx);
            match self.section {
                Section::Graph => view.graph_controls(&owner, cx),
                Section::LanguageServers => view.language_servers_controls(cx),
            }
        });
        let body = v_flex()
            .p_5()
            .when(narrow, |content| content.p_4())
            .child(
                div()
                    .pb_2()
                    .text_lg()
                    .font_semibold()
                    .child(match self.section {
                        Section::Graph => "Graph",
                        Section::LanguageServers => "Language servers",
                    }),
            )
            .children(section)
            .overflow_y_scrollbar();
        v_flex()
            .id("settings-content")
            .test_support()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .h_full()
            .child(body)
    }
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let narrow = window.viewport_size().width < rems(36.).to_pixels(window.rem_size());
        let navigation = self.navigation(narrow, cx);
        let content = self.content(narrow, cx);
        if narrow {
            v_flex()
                .size_full()
                .gap_0()
                .child(navigation)
                .child(content)
                .into_any_element()
        } else {
            h_flex()
                .items_stretch()
                .size_full()
                .child(navigation)
                .child(content)
                .into_any_element()
        }
    }
}
