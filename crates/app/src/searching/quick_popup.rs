use std::ops::Range;

use codeview_search::PathId;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{
    ActiveTheme, Icon, Selectable as _, Sizable as _, TITLE_BAR_HEIGHT, h_flex, v_flex,
};
use gpui_kit::{
    Context, Div, InteractiveElement, ParentElement, SharedString, Styled, TestSupportExt, div,
    rems, uniform_list,
};

use super::{CodeView, Target};
use crate::app::searching::result_key;

impl CodeView {
    pub(crate) fn render_path_results(&self, cx: &Context<'_, Self>) -> Div {
        let count = self.quick.len();
        let mut popup = v_flex()
            .id("quick-open")
            .test_support()
            .occlude()
            .capture_any_mouse_down(|_, window, _| window.prevent_default())
            .w(rems(35.))
            .max_w_full()
            .min_w_0()
            .p_1()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().popover)
            .shadow_md();
        let label = if self.search_index.is_none() {
            Some("No workspace files available")
        } else if self.quick.matches.is_none() {
            Some(if count == 0 {
                "No recent targets"
            } else {
                "Recent"
            })
        } else if self.quick.preparing.is_some() || self.quick.matching.is_some() {
            Some("Searching…")
        } else {
            (count == 0).then_some("No matching files, folders or symbols")
        };
        if let Some(label) = label {
            popup = popup.child(
                div()
                    .p_2()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(label),
            );
        }
        if count > 0 {
            let visible = u8::try_from(count).unwrap_or(u8::MAX).min(10);
            let rows = uniform_list(
                "quick-results",
                count,
                cx.processor(|view, range: Range<usize>, _, cx| {
                    range.filter_map(|ix| view.quick_row(ix, cx)).collect()
                }),
            )
            .track_scroll(&self.quick.scroll)
            .w_full()
            .h(rems(2. * f32::from(visible)));
            popup = popup.child(rows);
        }
        h_flex()
            .absolute()
            .top(TITLE_BAR_HEIGHT)
            .left_0()
            .w_full()
            .px_2()
            .justify_center()
            .child(popup)
    }

    fn quick_row(&self, ix: usize, cx: &Context<'_, Self>) -> Option<Button> {
        let target = self.quick.target(ix)?.clone();
        let index = self.search_index.as_ref()?;
        let (icon, id, label, detail) = match &target {
            Target::Path(path) => {
                let icon = match path {
                    PathId::File(_) => IconName::FileText,
                    PathId::Folder(_) => IconName::FolderOpen,
                    _ => return None,
                };
                let key = result_key(index, path.root(), path.path());
                let root = index.root_name(path.root())?;
                let path = path.path().as_str();
                let (parent, name) = path.rsplit_once('/').unwrap_or(("", path));
                (
                    icon,
                    format!("search-path:{key}"),
                    name,
                    target_context(root, parent),
                )
            }
            Target::Symbol {
                name,
                location,
                line,
            } => {
                let file = location.file();
                let key = result_key(index, file.root(), file.path());
                let root = index.root_name(file.root())?;
                let path = target_context(root, file.path().as_str());
                let start = location.range().start().get();
                (
                    IconName::Braces,
                    format!("quick-symbol:{key}:{start}"),
                    name.as_str(),
                    format!("{path}:{line}"),
                )
            }
        };
        let row = h_flex()
            .w_full()
            .min_w_0()
            .gap_2()
            .child(Icon::new(icon).small())
            .child(div().min_w_0().truncate().child(label.to_owned()))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(detail.clone()),
            );
        Some(
            Button::new(SharedString::from(id))
                .ghost()
                .small()
                .tab_stop(false)
                .selected(self.quick.selected == ix)
                .w_full()
                .h_8()
                .accessibility_label(format!("{label} · {detail}"))
                .child(row)
                .on_click(cx.listener(move |view, _, window, cx| {
                    if view.quick.is_open() && view.quick.target(ix) == Some(&target) {
                        view.quick.selected = ix;
                        view.accept_quick(window, cx);
                    }
                })),
        )
    }
}

fn target_context(root: &str, detail: &str) -> String {
    if detail.is_empty() {
        root.to_owned()
    } else {
        format!("{root}/{detail}")
    }
}
