use codeview_canvas::CanvasStatus;
use gpui_kit::component::{
    ActiveTheme, Disableable as _, StyledExt as _, WindowExt as _, checkbox::Checkbox, v_flex,
};
use gpui_kit::*;

use super::shell::{CodeView, PanelSide};

impl CodeView {
    pub(super) fn open_settings(&self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if window.has_active_dialog(cx) {
            return;
        }
        if window.focused(cx).is_none() {
            self.focus_handle.focus(window, cx);
        }
        let owner = cx.weak_entity();
        window.open_dialog(cx, move |dialog, _, _| {
            let owner = owner.clone();
            dialog.title("Settings").content(move |content, _, cx| {
                let Some(owner) = owner.upgrade() else {
                    return content;
                };
                content.child(owner.read(cx).settings_controls(&owner, cx))
            })
        });
    }

    fn settings_controls(&self, owner: &Entity<Self>, cx: &App) -> impl IntoElement {
        let canvas = self.canvas.read(cx);
        v_flex()
            .gap_4()
            .child(
                v_flex()
                    .gap_2()
                    .child(div().text_sm().font_semibold().child("Panels"))
                    .child(panel_checkbox(owner, PanelSide::Left, self.left_visible))
                    .child(panel_checkbox(owner, PanelSide::Right, self.right_visible)),
            )
            .child(
                v_flex()
                    .gap_2()
                    .pt_4()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .child(div().text_sm().font_semibold().child("Edges"))
                    .child(self.dependencies_checkbox(
                        "settings-dependencies",
                        canvas.status() == CanvasStatus::Ready,
                        cx,
                    ))
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("Hides dependency lines without rearranging files."),
                    ),
            )
    }

    pub(super) fn dependencies_checkbox(
        &self,
        id: &'static str,
        ready: bool,
        cx: &App,
    ) -> Checkbox {
        let visible = self
            .canvas
            .read(cx)
            .state()
            .filters()
            .display()
            .dependencies_visible();
        let canvas = self.canvas.clone();
        Checkbox::new(id)
            .label("Show dependencies")
            .checked(visible)
            .disabled(!ready)
            .on_change(move |visible, _, cx| {
                canvas.update(cx, |canvas, cx| {
                    canvas.set_dependencies_visible(*visible, cx)
                });
            })
    }
}

fn panel_checkbox(owner: &Entity<CodeView>, side: PanelSide, visible: bool) -> Checkbox {
    let (id, label) = match side {
        PanelSide::Left => ("settings-explore-panel", "Show Explore panel"),
        PanelSide::Right => ("settings-inspector-panel", "Show Inspector panel"),
    };
    let owner = owner.downgrade();
    Checkbox::new(id)
        .label(label)
        .checked(visible)
        .on_change(move |visible, _, cx| {
            let _ = owner.update(cx, |view, cx| {
                let current = match side {
                    PanelSide::Left => view.left_visible,
                    PanelSide::Right => view.right_visible,
                };
                if current != *visible {
                    view.toggle_panel(side, cx);
                }
            });
        })
}
