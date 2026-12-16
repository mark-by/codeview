use codeview_canvas::{CanvasLens, LensMetric};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme, Disableable as _, Icon, Selectable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Context, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement,
    Styled, TestSupportExt, div, rems,
};

use crate::CodeView;

const SOURCE: &str = "Git working tree vs HEAD · added + deleted lines";

impl CodeView {
    pub(crate) fn lenses_panel(&self, cx: &Context<'_, Self>) -> impl IntoElement {
        use LensMetric::{FileSize, Incoming, Outgoing, RecentChanges};
        let active = self.lenses.metric;
        let dependencies = matches!(active, Some(Incoming | Outgoing));
        let row = |id, label, metric, selected| {
            let nested = matches!(id, "lens-incoming" | "lens-outgoing");
            let content = h_flex()
                .w_full()
                .justify_between()
                .when(nested, Styled::pl_3)
                .child(label)
                .when(nested && selected, |row| {
                    row.child(Icon::new(IconName::Check).xsmall())
                });
            Button::new(id)
                .ghost()
                .small()
                .w_full()
                .flex_shrink_0()
                .h_8()
                .selected(selected && !nested)
                .accessibility_label(label)
                .child(content)
                .on_click(cx.listener(move |view, _, _, cx| view.select_lens(metric, cx)))
        };
        v_flex()
            .flex_1()
            .min_h_0()
            .gap_2()
            .child(
                div()
                    .px_1()
                    .pb_2()
                    .border_b_1()
                    .border_color(cx.theme().sidebar_border)
                    .child("Lenses"),
            )
            .child(
                v_flex()
                    .id("lens-controls")
                    .test_support()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .gap_1()
                    .child(row("lens-none", "No lens", None, active.is_none()))
                    .child(row(
                        "lens-size",
                        "File size",
                        Some(FileSize),
                        active == Some(FileSize),
                    ))
                    .child(
                        row(
                            "lens-recent",
                            "Recent changes",
                            Some(RecentChanges),
                            active == Some(RecentChanges),
                        )
                        .tooltip(SOURCE),
                    )
                    .child(row(
                        "lens-dependencies",
                        "Dependencies",
                        if dependencies { None } else { Some(Incoming) },
                        dependencies,
                    ))
                    .child(row(
                        "lens-incoming",
                        "Incoming",
                        Some(Incoming),
                        active == Some(Incoming),
                    ))
                    .child(row(
                        "lens-outgoing",
                        "Outgoing",
                        Some(Outgoing),
                        active == Some(Outgoing),
                    ))
                    .child(self.scope_button(cx))
                    .child(row("lens-clear", "Clear lens", None, false).disabled(active.is_none())),
            )
    }

    fn scope_button(&self, cx: &Context<'_, Self>) -> Button {
        let scope = self.lenses.scope.as_ref();
        let folder = self.selected_folder(cx);
        let hint = match (scope, &folder) {
            (Some(_), _) => "Show all folders".to_owned(),
            (None, Some(folder)) => format!("Limit to {}/", folder.path().as_str()),
            (None, None) => "Select a folder or a file inside it on the canvas".to_owned(),
        };
        let label = scope.map_or_else(
            || "All folders".to_owned(),
            |folder| format!("{}/", folder.path().as_str()),
        );
        Button::new("lens-scope")
            .ghost()
            .small()
            .w_full()
            .h_8()
            .flex_shrink_0()
            .disabled(scope.is_none() && folder.is_none())
            .accessibility_label(format!("Scope: {label}"))
            .tooltip(hint)
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .justify_between()
                    .child("Scope")
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(label),
                    ),
            )
            .on_click(cx.listener(|view, _, _, cx| view.toggle_lens_scope(cx)))
    }

    pub(crate) fn lens_legend(&self, cx: &App) -> Option<impl IntoElement> {
        let metric = self.lenses.metric?;
        let (title, superlative, unit) = match metric {
            LensMetric::Incoming => ("Incoming dependencies", "Most connected", ""),
            LensMetric::Outgoing => ("Outgoing dependencies", "Most connected", ""),
            LensMetric::FileSize => ("File size", "Largest file", " B"),
            LensMetric::RecentChanges => ("Recent changes", "Most changed", " lines"),
            _ => return None,
        };
        let legend = v_flex()
            .id("lens-legend")
            .test_support()
            .absolute()
            .top(rems(2.))
            .right(rems(1.75))
            .w(rems(18.25))
            .max_w_full()
            .occlude()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(cx.theme().sidebar_border)
            .bg(cx.theme().sidebar)
            .child(
                div()
                    .p_3()
                    .border_b_1()
                    .border_color(cx.theme().sidebar_border)
                    .child(title),
            );
        let mut body = v_flex().p_3().gap_2().text_sm();
        if metric == LensMetric::RecentChanges {
            body = body.child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(SOURCE),
            );
        }
        let maximum = self.canvas.read(cx).lens().and_then(CanvasLens::maximum);
        if let Some((file, max)) = maximum.filter(|(_, max)| *max > 0) {
            let path = file.path().as_str();
            let name = path.rsplit('/').next().unwrap_or(path).to_owned();
            let scale = h_flex().w_full().children(
                CanvasLens::scale()
                    .iter()
                    .map(|&colour| div().flex_1().h_1().bg(colour)),
            );
            body = body
                .child(
                    v_flex()
                        .child(
                            h_flex()
                                .justify_between()
                                .child("0")
                                .when(max > 1, |row| row.child((max / 2).to_string()))
                                .child(format!("{max}{unit}")),
                        )
                        .child(scale),
                )
                .child(
                    h_flex().justify_between().gap_2().child(superlative).child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(name),
                    ),
                );
        } else {
            body = body.child(self.lens_status(metric, maximum.is_some()));
        }
        Some(legend.child(body))
    }

    const fn lens_status(&self, metric: LensMetric, has_files: bool) -> &'static str {
        if self.lenses.task.is_some() {
            return "Calculating…";
        }
        match (metric, has_files) {
            (LensMetric::RecentChanges, _) if self.history.comparison.is_some() => {
                "Return to the working tree to see changes."
            }
            (LensMetric::RecentChanges, false) => "No Git working diff against HEAD in scope.",
            (_, false) => "No files in scope.",
            (_, true) => "All files in scope: 0",
        }
    }
}
