mod agent;
mod appearance;
mod connections;
mod graph;
mod indexing;
mod language_servers;
mod shortcuts;
mod view;

#[cfg(test)]
mod tests;

use codeview_canvas::{CanvasStatus, CanvasView, DisplayFilters};
use gpui_kit::component::{
    ActiveTheme, Disableable as _, IconName, Sizable as _, WindowExt as _,
    button::Button,
    h_flex,
    menu::{DropdownMenu as _, PopupMenuItem},
    switch::Switch,
};
use gpui_kit::{
    App, AppContext, Context, Div, Entity, IntoElement, ParentElement, Styled, Window, div, px,
    rems,
};

use super::shell::CodeView;

fn update_display_filters(
    canvas: &Entity<CanvasView>,
    cx: &mut App,
    update: impl FnOnce(&mut DisplayFilters),
) {
    canvas.update(cx, |canvas, cx| {
        let mut filters = *canvas.state().filters().display();
        update(&mut filters);
        canvas.set_display_filters(filters, cx);
    });
}

pub(super) fn control_row(label: &'static str, control: impl IntoElement) -> Div {
    h_flex()
        .w_full()
        .justify_between()
        .gap_3()
        .child(div().flex_1().min_w_0().text_sm().child(label))
        .child(div().flex_shrink_0().child(control))
}

fn setting_row(label: &'static str, control: impl IntoElement, cx: &App) -> Div {
    control_row(label, control)
        .py_4()
        .border_b_1()
        .border_color(cx.theme().border)
}

#[derive(Clone, Copy)]
struct DisplayFilterControl {
    id: &'static str,
    label: &'static str,
    checked: bool,
    ready: bool,
    update: fn(&mut DisplayFilters, bool),
}

impl CodeView {
    fn display_filter_control(&self, control: DisplayFilterControl) -> Switch {
        let canvas = self.canvas.clone();
        Switch::new(control.id)
            .small()
            .accessibility_label(control.label)
            .checked(control.checked)
            .disabled(!control.ready)
            .on_change(move |checked, _, cx| {
                update_display_filters(&canvas, cx, |filters| (control.update)(filters, *checked));
            })
    }

    pub(super) fn open_settings(&self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.show_settings(None, (window, cx));
    }

    pub(crate) fn open_indexing(&self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.show_settings(Some(SettingsTarget::Indexing), (window, cx));
    }

    pub(crate) fn open_root_servers(
        &mut self,
        (root, window): (codeview_model::RootId, &mut Window),
        cx: &mut Context<'_, Self>,
    ) {
        self.root_action((root, crate::app::roots::RootAction::Servers), cx);
        self.show_settings(Some(SettingsTarget::Servers), (window, cx));
    }

    pub(crate) fn open_exclusion(
        &self,
        folder: &codeview_graph::FolderId,
        ui: (&mut Window, &mut Context<'_, Self>),
    ) {
        let mut pattern = String::new();
        for ch in folder.path().as_str().chars() {
            if matches!(ch, '*' | '?' | '[' | ']' | '{' | '}' | '\\') {
                pattern.push('\\');
            }
            pattern.push(ch);
        }
        pattern.push_str("/**");
        self.show_settings(Some(SettingsTarget::Exclude(folder.root(), pattern)), ui);
    }

    fn show_settings(
        &self,
        target: Option<SettingsTarget>,
        (window, cx): (&mut Window, &mut Context<'_, Self>),
    ) {
        if window.has_active_dialog(cx) {
            return;
        }
        if window.focused(cx).is_none() {
            self.focus_handle.focus(window, cx);
        }
        let owner = cx.entity();
        let maximum_code_zoom = self.preferences.appearance.maximum_code_zoom;
        let settings = cx.new(|cx| {
            let mut view =
                view::SettingsView::new((&owner, &self.canvas), maximum_code_zoom, (window, cx));
            match target {
                Some(SettingsTarget::Servers) => view.show_servers(),
                Some(SettingsTarget::Indexing) => view.show_indexing(None),
                Some(SettingsTarget::Exclude(root, pattern)) => {
                    view.show_indexing(Some((root, pattern)));
                }
                None => {}
            }
            view
        });
        let rem_size = window.rem_size();
        let panel_width = rems(46.)
            .to_pixels(rem_size)
            .min(window.viewport_size().width);
        let available =
            f32::from(window.viewport_size().height) - f32::from(rems(4.).to_pixels(rem_size));
        let panel_height = px(available).clamp(rem_size, rems(39.).to_pixels(rem_size));
        window.open_dialog(cx, move |dialog, _, cx| {
            let settings = settings.clone();
            dialog
                .title("Settings")
                .on_ok(|_, _, _| false)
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
                    canvas.set_dependencies_visible(*visible, cx);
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
            .dropdown_menu_with_anchor(gpui_kit::Anchor::BottomLeft, move |menu, _, cx| {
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

enum SettingsTarget {
    Servers,
    Indexing,
    Exclude(codeview_model::RootId, String),
}
