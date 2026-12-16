use codeview_canvas::{CanvasMode, CanvasStatus, DisplayFilters};
use gpui_kit::component::{
    ActiveTheme, Disableable as _, Sizable as _, button::Button, switch::Switch, v_flex,
};
use gpui_kit::{
    App, Context, Div, Entity, ParentElement, Styled, assets::IconName as AssetIconName, div,
};

use super::super::{
    shell::CodeView,
    view_state::{SnapshotExpansion, apply_snapshot_expansion},
};
use super::{DisplayFilterControl, setting_row};

impl CodeView {
    pub(super) fn graph_controls(&self, owner: &Entity<Self>, cx: &App) -> Div {
        let (code_only, display, ready) = {
            let canvas = self.canvas.read(cx);
            let filters = canvas.state().filters();
            (
                filters.layout().code_files_only(),
                *filters.display(),
                canvas.status() == CanvasStatus::Ready,
            )
        };
        v_flex()
            .gap_0()
            .child(setting_row(
                "Layout",
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child("Dependencies"),
                cx,
            ))
            .child(setting_row(
                "Code files only",
                self.code_files_only_control(code_only, ready),
                cx,
            ))
            .child(setting_row(
                "Show dependencies",
                self.dependencies_control("settings-dependencies", cx)
                    .small(),
                cx,
            ))
            .child(
                v_flex()
                    .gap_3()
                    .py_4()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(self.ordinary_edge_limit_button("settings-ordinary-edge-limit", cx)),
            )
            .child(setting_row(
                "Highlight selected connections",
                self.display_filter_control(DisplayFilterControl {
                    id: "settings-highlight-selected-connections",
                    label: "Highlight selected connections",
                    checked: display.highlight_selected_connections(),
                    ready,
                    update: DisplayFilters::set_highlight_selected_connections,
                }),
                cx,
            ))
            .child(setting_row(
                "Show file names",
                self.display_filter_control(DisplayFilterControl {
                    id: "settings-show-file-names",
                    label: "Show file names",
                    checked: display.show_file_names(),
                    ready,
                    update: DisplayFilters::set_show_file_names,
                }),
                cx,
            ))
            .child(Self::expand_all_folders_button(owner, ready))
    }

    fn code_files_only_control(&self, code_only: bool, ready: bool) -> Switch {
        let canvas = self.canvas.clone();
        Switch::new("layout-code-files-only")
            .small()
            .accessibility_label("Code files only")
            .checked(code_only)
            .disabled(!ready)
            .on_change(move |checked, _, cx| {
                canvas.update(cx, |canvas, cx| {
                    canvas.set_code_files_only(*checked, cx);
                });
            })
    }

    fn expand_all_folders_button(owner: &Entity<Self>, ready: bool) -> Button {
        let owner = owner.downgrade();
        Button::new("expand-all-folders")
            .small()
            .mt_4()
            .icon(AssetIconName::FolderTree)
            .label("Expand all folders")
            .disabled(!ready)
            .on_click(move |_, _, cx| {
                let Some(owner) = owner.upgrade() else {
                    return;
                };
                owner.update(cx, |view, cx| view.expand_all_folders(cx));
            })
    }

    fn expand_all_folders(&self, cx: &mut Context<'_, Self>) {
        let Some(snapshot) = &self.snapshot else {
            return;
        };
        self.canvas.update(cx, |canvas, cx| {
            let tree = (canvas.mode() == CanvasMode::TreeMap).then_some(snapshot.inventory());
            apply_snapshot_expansion(
                canvas.state_mut().expansion_mut(),
                snapshot
                    .graph()
                    .files()
                    .keys()
                    .chain(tree.into_iter().flat_map(|inventory| inventory.keys())),
                SnapshotExpansion::All,
            );
            canvas.fit_all(cx);
        });
    }
}
