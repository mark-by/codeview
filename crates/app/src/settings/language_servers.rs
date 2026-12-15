use codeview_lsp::{Language, ServerState};
use gpui_kit::component::{ActiveTheme, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::super::shell::CodeView;

impl CodeView {
    pub(super) fn language_servers_controls(&self, cx: &App) -> Div {
        let root = self.server_root();
        let servers = match root {
            Some(root) => self.servers_for(root),
            None => Some(&self.servers),
        };
        let name = self
            .search_index
            .as_ref()
            .filter(|index| index.has_multiple_roots())
            .and_then(|index| index.root_name(root?));
        let content = v_flex()
            .gap_0()
            .children(name.map(|name| div().text_sm().font_semibold().child(name.to_owned())))
            .children(
                servers
                    .into_iter()
                    .flatten()
                    .map(|(language, state)| server_row(*language, state, cx)),
            );
        content.when(
            servers.is_none_or(|servers| servers.is_empty()),
            |content| {
                content.child(
                    div()
                        .py_4()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child("Open a workspace to discover language servers."),
                )
            },
        )
    }
}

fn server_row(language: Language, state: &ServerState, cx: &App) -> Div {
    let failure = match state {
        ServerState::Failed { reason } => Some(reason),
        _ => None,
    };
    let (status, color) = server_status(state, cx);
    let language_name = language_name(language);
    let name_id = format!("language-server-name:{}", language.lsp_id());
    let status_id = format!("language-server-status:{}", language.lsp_id());
    let failure_id = format!("language-server-failure:{}", language.lsp_id());
    v_flex()
        .gap_1()
        .py_3()
        .border_b_1()
        .border_color(cx.theme().border)
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap_3()
                .child(
                    div()
                        .id(name_id)
                        .test_support()
                        .text_sm()
                        .aria_label(language_name.clone())
                        .child(language_name),
                )
                .child(
                    div()
                        .id(status_id)
                        .test_support()
                        .text_sm()
                        .aria_label(status)
                        .text_color(color)
                        .child(status),
                ),
        )
        .children(failure.map(|reason| {
            div()
                .id(failure_id)
                .test_support()
                .text_xs()
                .aria_label(reason.clone())
                .text_color(cx.theme().danger)
                .child(reason.clone())
        }))
}

fn server_status(state: &ServerState, cx: &App) -> (&'static str, Hsla) {
    match state {
        ServerState::NotInstalled => ("Not installed", cx.theme().warning),
        ServerState::Ready { .. } => ("Ready", cx.theme().muted_foreground),
        ServerState::Starting => ("Starting", cx.theme().info),
        ServerState::Running => ("Running", cx.theme().success),
        ServerState::Failed { .. } => ("Failed", cx.theme().danger),
        _ => {
            tracing::warn!("unknown language-server state");
            ("Unavailable", cx.theme().muted_foreground)
        }
    }
}

fn language_name(language: Language) -> String {
    match language {
        Language::CSharp => "C#".to_owned(),
        _ => format!("{language:?}"),
    }
}
