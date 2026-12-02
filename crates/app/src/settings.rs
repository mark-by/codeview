use codeview_canvas::{CanvasStatus, DisplayFilters};
use gpui_kit::component::{
    ActiveTheme, Disableable as _, IconName, Sizable as _, StyledExt as _, WindowExt as _,
    button::Button,
    checkbox::Checkbox,
    menu::{DropdownMenu as _, PopupMenuItem},
    v_flex,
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
                    )
                    .child(self.ordinary_edge_limit_control("settings-ordinary-edge-limit", cx)),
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

    pub(super) fn ordinary_edge_limit_control(
        &self,
        id: &'static str,
        cx: &App,
    ) -> impl IntoElement {
        let canvas = self.canvas.read(cx);
        let limit = canvas.state().filters().display().ordinary_edge_limit();
        let entity = self.canvas.clone();
        v_flex()
            .gap_1()
            .child(
                Button::new(id)
                    .small()
                    .outline()
                    .label(format!("Max visible edges: {limit}"))
                    .icon(IconName::ChevronDown)
                    .disabled(canvas.status() != CanvasStatus::Ready)
                    .dropdown_menu(move |menu, _, cx| {
                        let current = entity
                            .read(cx)
                            .state()
                            .filters()
                            .display()
                            .ordinary_edge_limit();
                        DisplayFilters::ORDINARY_EDGE_LIMIT_PRESETS
                            .into_iter()
                            .fold(menu, |menu, preset| {
                                let canvas = entity.clone();
                                menu.item(
                                    PopupMenuItem::new(preset.to_string())
                                        .checked(preset == current)
                                        .on_click(move |_, _, cx| {
                                            canvas.update(cx, |canvas, cx| {
                                                canvas.set_ordinary_edge_limit(preset, cx);
                                            });
                                        }),
                                )
                            })
                    }),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child("Zoomed-out bundles count as one line. Selected files show all their edges."),
            )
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
