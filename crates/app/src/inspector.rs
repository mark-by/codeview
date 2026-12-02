use codeview_canvas::CanvasStatus;
use gpui_kit::component::{
    ActiveTheme, Disableable as _, Sizable as _, StyledExt as _, button::Button,
    checkbox::Checkbox, v_flex,
};
use gpui_kit::*;

use super::shell::CodeView;

fn section(title: &'static str, cx: &App) -> Div {
    v_flex()
        .gap_3()
        .p_4()
        .border_b_1()
        .border_color(cx.theme().border)
        .child(div().text_sm().font_semibold().child(title))
}

fn server_state(state: &codeview_lsp::ServerState) -> String {
    match state {
        codeview_lsp::ServerState::NotInstalled => "Not installed".to_owned(),
        codeview_lsp::ServerState::Ready { executable } => {
            format!("Ready · {}", executable.display())
        }
        codeview_lsp::ServerState::Starting => "Starting".to_owned(),
        codeview_lsp::ServerState::Running => "Running".to_owned(),
        codeview_lsp::ServerState::Failed { reason } => format!("Failed · {reason}"),
        _ => {
            tracing::warn!("unknown language-server state");
            "Unavailable".to_owned()
        }
    }
}

impl CodeView {
    pub(super) fn render_inspector(&self, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let (code_only, ready) = {
            let canvas = self.canvas.read(cx);
            let state = canvas.state();
            (
                state.filters().layout().code_files_only(),
                canvas.status() == CanvasStatus::Ready,
            )
        };

        v_flex()
            .w_72()
            .h_full()
            .flex_shrink_0()
            .border_l_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().sidebar)
            .child(
                div()
                    .p_4()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .text_sm()
                    .font_semibold()
                    .child("Inspector"),
            )
            .child(
                section("Layout", cx)
                    .child(
                        Button::new("expand-all-folders")
                            .small()
                            .label("Expand all folders")
                            .disabled(!ready)
                            .on_click(cx.listener(|view, _, _, cx| {
                                let Some(snapshot) = &view.snapshot else {
                                    return;
                                };
                                view.canvas.update(cx, |canvas, cx| {
                                    let tree = (canvas.mode()
                                        == codeview_canvas::CanvasMode::TreeMap)
                                        .then_some(snapshot.inventory());
                                    super::view_state::apply_snapshot_expansion(
                                        canvas.state_mut().expansion_mut(),
                                        snapshot.graph().files().keys().chain(
                                            tree.into_iter().flat_map(|inventory| inventory.keys()),
                                        ),
                                        super::view_state::SnapshotExpansion::Fresh,
                                    );
                                    canvas.fit_all(cx);
                                });
                            })),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("Dependency-driven layout"),
                    )
                    .child(
                        Checkbox::new("layout-code-files-only")
                            .small()
                            .label("Code files only")
                            .checked(code_only)
                            .disabled(!ready)
                            .on_click({
                                let canvas = self.canvas.clone();
                                move |checked, _, cx| {
                                    canvas.update(cx, |canvas, cx| {
                                        canvas
                                            .state_mut()
                                            .filters_mut()
                                            .layout_mut()
                                            .set_code_files_only(*checked);
                                        cx.notify();
                                    });
                                }
                            }),
                    ),
            )
            .child(
                section("Edges", cx)
                    .child(
                        self.dependencies_checkbox("display-dependencies", ready, cx)
                            .small(),
                    )
                    .child(self.ordinary_edge_limit_control("inspector-ordinary-edge-limit", cx)),
            )
            .child(self.render_selected_symbols(cx))
            .child(
                section("Language servers", cx)
                    .children(self.servers.iter().map(|(language, state)| {
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(format!("{language:?}: {}", server_state(state)))
                    }))
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("Starts on symbol selection · isolated per-root sessions"),
                    ),
            )
    }
}
