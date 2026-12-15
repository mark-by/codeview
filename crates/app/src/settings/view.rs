use codeview_canvas::CanvasView;
use gpui_kit::component::{
    ActiveTheme, Disableable as _, Selectable as _, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    scroll::ScrollableElement as _,
    v_flex,
};
use gpui_kit::{assets::IconName as AssetIconName, prelude::FluentBuilder as _, *};

use super::super::shell::CodeView;
use super::shortcuts::ShortcutEditor;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    Graph,
    LanguageServers,
    Appearance,
    Shortcuts,
}

impl Section {
    fn id(self) -> &'static str {
        match self {
            Self::Graph => "settings-nav-graph",
            Self::LanguageServers => "settings-nav-language-servers",
            Self::Appearance => "settings-nav-appearance",
            Self::Shortcuts => "settings-nav-shortcuts",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Graph => "Graph",
            Self::LanguageServers => "Language servers",
            Self::Appearance => "Appearance",
            Self::Shortcuts => "Shortcuts",
        }
    }

    fn icon(self) -> AssetIconName {
        match self {
            Self::Graph => AssetIconName::Workflow,
            Self::LanguageServers => AssetIconName::Server,
            Self::Appearance => AssetIconName::Palette,
            Self::Shortcuts => AssetIconName::Keyboard,
        }
    }
}

pub(super) struct SettingsView {
    owner: WeakEntity<CodeView>,
    section: Section,
    shortcuts: Option<Entity<ShortcutEditor>>,
    _owner_subscription: Subscription,
    _canvas_subscription: Subscription,
}

impl SettingsView {
    pub(super) fn show_servers(&mut self) {
        self.section = Section::LanguageServers;
    }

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
            shortcuts: None,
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
                    .flex_wrap()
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
            .children(
                [
                    Section::Graph,
                    Section::LanguageServers,
                    Section::Appearance,
                    Section::Shortcuts,
                ]
                .into_iter()
                .map(|section| self.navigation_button((section, narrow), cx)),
            )
    }

    fn navigation_button(
        &self,
        (section, narrow): (Section, bool),
        cx: &mut Context<'_, Self>,
    ) -> Button {
        let needs_preferences = matches!(section, Section::Appearance | Section::Shortcuts);
        let ready = self
            .owner
            .upgrade()
            .is_some_and(|owner| owner.read(cx).preferences_ready);
        Button::new(section.id())
            .small()
            .ghost()
            .when(!narrow, |button| button.w_full())
            .disabled(needs_preferences && !ready)
            .icon(section.icon())
            .label(section.label())
            .selected(self.section == section)
            .when(section == Section::LanguageServers, |button| {
                button.tooltip(
                    "Servers start on symbol selection. Each workspace root has isolated sessions.",
                )
            })
            .on_click(cx.listener(move |view, _, window, cx| {
                if view.section == section {
                    return;
                }
                view.shortcuts = (section == Section::Shortcuts).then(|| {
                    let owner = view.owner.clone();
                    cx.new(|cx| ShortcutEditor::new(owner, window, cx))
                });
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
                Section::Appearance => view.appearance_controls(&owner, cx),
                Section::Shortcuts => v_flex()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .children(self.shortcuts.clone()),
            }
        });
        let body = v_flex()
            .size_full()
            .min_h_0()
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
                        Section::Appearance => "Appearance",
                        Section::Shortcuts => "Keyboard shortcuts",
                    }),
            )
            .children(section);
        let body = if self.section == Section::Shortcuts {
            body.into_any_element()
        } else {
            body.overflow_y_scrollbar().into_any_element()
        };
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
