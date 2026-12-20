use super::super::shell::CodeView;
use super::agent::AgentEditor;
use super::appearance::zoom::ZoomLimitSlider;
use super::indexing::IndexingEditor;
use super::language_servers::ServerEditor;
use super::shortcuts::ShortcutEditor;
use codeview_canvas::CanvasView;
use codeview_persistence::CodeZoomLimit;
use gpui_kit::component::{
    ActiveTheme, Disableable as _, Selectable as _, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    scroll::ScrollableElement as _,
    v_flex,
};
use gpui_kit::{
    App, AppContext, Context, Div, Entity, InteractiveElement, IntoElement, ParentElement, Render,
    Styled, Subscription, TestSupportExt, WeakEntity, Window, assets::IconName as AssetIconName,
    div, prelude::FluentBuilder as _, rems,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    Graph,
    LanguageServers,
    Indexing,
    Appearance,
    Shortcuts,
    Agent,
    Updates,
}

impl Section {
    const fn spec(self) -> (&'static str, &'static str, AssetIconName) {
        match self {
            Self::Graph => ("settings-nav-graph", "Graph", AssetIconName::Workflow),
            Self::LanguageServers => (
                "settings-nav-language-servers",
                "Language servers",
                AssetIconName::Server,
            ),
            Self::Indexing => ("settings-nav-indexing", "Indexing", AssetIconName::Database),
            Self::Appearance => (
                "settings-nav-appearance",
                "Appearance",
                AssetIconName::Palette,
            ),
            Self::Shortcuts => (
                "settings-nav-shortcuts",
                "Shortcuts",
                AssetIconName::Keyboard,
            ),
            Self::Agent => ("settings-nav-agent", "Agent & MCP", AssetIconName::Server),
            Self::Updates => ("settings-nav-updates", "Updates", AssetIconName::RefreshCw),
        }
    }

    const fn id(self) -> &'static str {
        self.spec().0
    }

    const fn label(self) -> &'static str {
        self.spec().1
    }

    const fn icon(self) -> AssetIconName {
        self.spec().2
    }
}

pub(super) struct SettingsView {
    owner: WeakEntity<CodeView>,
    section: Section,
    shortcuts: Option<Entity<ShortcutEditor>>,
    indexing: Option<Entity<IndexingEditor>>,
    servers: Option<Entity<ServerEditor>>,
    agent: Option<Entity<AgentEditor>>,
    maximum_code_zoom: ZoomLimitSlider,
    exclusion: Option<(codeview_model::RootId, String)>,
    _owner_subscription: Subscription,
    _canvas_subscription: Subscription,
}

impl SettingsView {
    pub(super) const fn show_servers(&mut self) {
        self.section = Section::LanguageServers;
    }

    pub(super) fn show_indexing(&mut self, exclusion: Option<(codeview_model::RootId, String)>) {
        self.section = Section::Indexing;
        self.exclusion = exclusion;
    }

    fn create_indexing(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let owner = self.owner.clone();
        let exclusion = self.exclusion.take();
        self.indexing = Some(cx.new(|cx| {
            let mut editor = IndexingEditor::new(owner, window, cx);
            if let Some((id, pattern)) = exclusion {
                editor.select_root(id, cx);
                editor.add_exclusion(pattern, cx);
            }
            editor
        }));
    }

    pub(super) fn new(
        (owner, canvas): (&Entity<CodeView>, &Entity<CanvasView>),
        zoom: CodeZoomLimit,
        (window, cx): (&mut Window, &mut Context<'_, Self>),
    ) -> Self {
        let maximum_code_zoom = ZoomLimitSlider::new(owner, zoom, cx);
        let owner_subscription = cx.observe_in(owner, window, |view, owner, window, cx| {
            let zoom = owner.read(cx).preferences.appearance.maximum_code_zoom;
            view.maximum_code_zoom.sync(zoom, (window, cx));
            cx.notify();
        });
        let canvas_subscription = cx.observe(canvas, |_, _, cx| cx.notify());
        Self {
            owner: owner.downgrade(),
            section: Section::Graph,
            shortcuts: None,
            indexing: None,
            servers: None,
            agent: None,
            maximum_code_zoom,
            exclusion: None,
            _owner_subscription: owner_subscription,
            _canvas_subscription: canvas_subscription,
        }
    }

    fn navigation(&self, narrow: bool, cx: &Context<'_, Self>) -> Div {
        let groups: [(&str, &str, &[Section]); 2] = [
            (
                "settings-project",
                "This project",
                &[Section::Graph, Section::Indexing],
            ),
            (
                "settings-global",
                "All projects",
                &[
                    Section::Appearance,
                    Section::LanguageServers,
                    Section::Shortcuts,
                    Section::Agent,
                    Section::Updates,
                ],
            ),
        ];
        v_flex()
            .gap_4()
            .p_3()
            .bg(cx.theme().sidebar)
            .when(narrow, |navigation| {
                navigation
                    .w_full()
                    .gap_2()
                    .border_b_1()
                    .border_color(cx.theme().border)
            })
            .when(!narrow, |navigation| {
                navigation
                    .w(rems(13.))
                    .h_full()
                    .flex_shrink_0()
                    .border_r_1()
                    .border_color(cx.theme().border)
            })
            .children(groups.into_iter().map(|(id, label, sections)| {
                v_flex()
                    .gap_1()
                    .child(
                        div()
                            .id(id)
                            .test_support()
                            .px_2()
                            .text_xs()
                            .font_semibold()
                            .text_color(cx.theme().muted_foreground)
                            .child(label),
                    )
                    .child(
                        v_flex()
                            .gap_1()
                            .when(narrow, |buttons| buttons.flex_row().flex_wrap())
                            .children(
                                sections
                                    .iter()
                                    .map(|&section| self.navigation_button((section, narrow), cx)),
                            ),
                    )
            }))
    }

    fn navigation_button(
        &self,
        (section, narrow): (Section, bool),
        cx: &Context<'_, Self>,
    ) -> Button {
        let needs_preferences = matches!(section, Section::Appearance | Section::Shortcuts);
        let ready = self
            .owner
            .upgrade()
            .is_some_and(|owner| owner.read(cx).preferences_ready);
        Button::new(section.id())
            .small()
            .ghost()
            .when(!narrow, gpui_kit::Styled::w_full)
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
                Section::LanguageServers => {
                    v_flex().flex_1().min_h_0().children(self.servers.clone())
                }
                Section::Indexing => v_flex().flex_1().min_h_0().children(self.indexing.clone()),
                Section::Appearance => {
                    view.appearance_controls((&owner, &self.maximum_code_zoom), cx)
                }
                Section::Updates => view.update_controls(&owner, cx),
                Section::Shortcuts => v_flex()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .children(self.shortcuts.clone()),
                Section::Agent => v_flex()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .children(self.agent.clone()),
            }
        });
        let body = v_flex()
            .size_full()
            .min_h_0()
            .p_5()
            .when(narrow, gpui_kit::Styled::p_4)
            .child(
                div()
                    .pb_2()
                    .text_lg()
                    .font_semibold()
                    .child(match self.section {
                        Section::Graph => "Graph",
                        Section::LanguageServers => "Language servers",
                        Section::Indexing => "Indexing",
                        Section::Appearance => "Appearance",
                        Section::Shortcuts => "Keyboard shortcuts",
                        Section::Agent => "Agent & MCP",
                        Section::Updates => "Updates",
                    }),
            )
            .children(section);
        let body = if matches!(self.section, Section::Shortcuts | Section::Indexing) {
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
        if self.section == Section::Indexing && self.indexing.is_none() {
            self.create_indexing(window, cx);
        }
        if self.section == Section::LanguageServers && self.servers.is_none() {
            let owner = self.owner.clone();
            self.servers = Some(cx.new(|cx| ServerEditor::new(owner, window, cx)));
        }
        if self.section == Section::Agent && self.agent.is_none() {
            self.agent = Some(cx.new(|_| AgentEditor::new(self.owner.clone())));
        }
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
