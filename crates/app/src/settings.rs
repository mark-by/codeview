mod connections;
mod graph;
mod language_servers;
mod view;

use codeview_canvas::{CanvasStatus, DisplayFilters};
use gpui_kit::component::{
    ActiveTheme, Disableable as _, IconName, Sizable as _, WindowExt as _,
    button::Button,
    menu::{DropdownMenu as _, PopupMenuItem},
    switch::Switch,
};
use gpui_kit::*;

use super::shell::CodeView;

impl CodeView {
    pub(super) fn open_settings(&self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if window.has_active_dialog(cx) {
            return;
        }
        if window.focused(cx).is_none() {
            self.focus_handle.focus(window, cx);
        }
        let owner = cx.entity();
        let canvas = self.canvas.clone();
        let settings = cx.new(|cx| view::SettingsView::new(owner, canvas, cx));
        let rem_size = window.rem_size();
        let panel_width = rems(46.).to_pixels(rem_size);
        let panel_height = rems(29.).to_pixels(rem_size);
        window.open_dialog(cx, move |dialog, _, cx| {
            let settings = settings.clone();
            dialog
                .title("Settings")
                .w(panel_width)
                .h(panel_height)
                .bg(cx.theme().popover)
                .content(move |content, _, _| content.pl_0().pr_0().child(settings.clone()))
        });
    }

    pub(super) fn dependencies_control(&self, id: &'static str, cx: &App) -> Switch {
        let current = self.canvas.read(cx);
        let visible = current.state().filters().display().dependencies_visible();
        let ready = current.status() == CanvasStatus::Ready;
        let canvas = self.canvas.clone();
        Switch::new(id)
            .accessibility_label("Show dependencies")
            .checked(visible)
            .disabled(!ready)
            .on_change(move |visible, _, cx| {
                canvas.update(cx, |canvas, cx| {
                    canvas.set_dependencies_visible(*visible, cx)
                });
            })
    }

    pub(super) fn ordinary_edge_limit_button(
        &self,
        id: &'static str,
        cx: &App,
    ) -> impl IntoElement {
        let canvas = self.canvas.read(cx);
        let limit = canvas.state().filters().display().ordinary_edge_limit();
        let entity = self.canvas.clone();
        Button::new(id)
            .small()
            .outline()
            .label(format!("Max visible edges: {limit}"))
            .icon(IconName::ChevronDown)
            .disabled(canvas.status() != CanvasStatus::Ready)
            .tooltip("Zoomed-out bundles count as one line. Selected files show all their edges.")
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
            })
    }
}
