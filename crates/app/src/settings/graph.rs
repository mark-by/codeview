use codeview_canvas::{CanvasMode, CanvasStatus};
use gpui_kit::component::{
    ActiveTheme, Disableable as _, Sizable as _, button::Button, h_flex, switch::Switch, v_flex,
};
use gpui_kit::{assets::IconName as AssetIconName, *};

use super::super::{
    shell::CodeView,
    view_state::{SnapshotExpansion, apply_snapshot_expansion},
};

impl CodeView {
    pub(super) fn graph_controls(&self, owner: &Entity<Self>, cx: &App) -> Div {
        let (code_only, ready) = {
            let canvas = self.canvas.read(cx);
            (
                canvas.state().filters().layout().code_files_only(),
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
            .child(self.expand_all_folders_button(owner, ready))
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
                    canvas
                        .state_mut()
                        .filters_mut()
                        .layout_mut()
                        .set_code_files_only(*checked);
                    cx.notify();
                });
            })
    }

    fn expand_all_folders_button(&self, owner: &Entity<Self>, ready: bool) -> Button {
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

    fn expand_all_folders(&mut self, cx: &mut Context<'_, Self>) {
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
                SnapshotExpansion::Fresh,
            );
            canvas.fit_all(cx);
        });
    }
}

fn setting_row(label: &'static str, control: impl IntoElement, cx: &App) -> Div {
    h_flex()
        .w_full()
        .items_center()
        .justify_between()
        .gap_3()
        .py_4()
        .border_b_1()
        .border_color(cx.theme().border)
        .child(div().flex_1().min_w_0().text_sm().child(label))
        .child(div().flex_shrink_0().child(control))
}
