use gpui_kit::component::{
    ActiveTheme, Disableable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    scroll::ScrollableElement as _,
    switch::Switch,
    v_flex,
};
use gpui_kit::{
    App, ClipboardItem, Context, InteractiveElement, IntoElement, ParentElement, Render,
    StatefulInteractiveElement, Styled, TestSupportExt, WeakEntity, Window, assets::IconName, div,
    prelude::FluentBuilder as _,
};

use super::{super::shell::CodeView, setting_row};

pub(super) struct AgentEditor {
    owner: WeakEntity<CodeView>,
    permissions_open: bool,
}

impl AgentEditor {
    pub(super) const fn new(owner: WeakEntity<CodeView>) -> Self {
        Self {
            owner,
            permissions_open: false,
        }
    }

    fn copy_button(id: &'static str, text: String) -> Button {
        Button::new(id)
            .small()
            .ghost()
            .icon(IconName::Copy)
            .label("Copy")
            .on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
            })
    }

    fn client_row(&self, (id, name): (u64, String), cx: &App) -> impl IntoElement {
        let owner = self.owner.clone();
        h_flex()
            .id(("agent-client", id))
            .test_support()
            .w_full()
            .items_center()
            .justify_between()
            .gap_3()
            .py_3()
            .pl_3()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(div().flex_1().min_w_0().truncate().text_sm().child(name))
            .child(
                Button::new(("agent-disconnect", id))
                    .small()
                    .ghost()
                    .label("Disconnect")
                    .on_click(move |_, _, cx| {
                        if let Some(owner) = owner.upgrade() {
                            owner.update(cx, |view, cx| view.disconnect_mcp(id, cx));
                        }
                    }),
            )
    }

    fn connection_controls<T: ParentElement>(
        &self,
        content: T,
        (view, cx): (&CodeView, &App),
    ) -> T {
        let enabled = view.mcp.enabled();
        let starting = view.mcp.starting();
        let error = view.mcp.error().map(str::to_owned);
        let instructions = view.mcp.instructions();
        let config = view.mcp.config();
        let status = if starting {
            "Starting local MCP server…"
        } else if enabled {
            "Local MCP server is running"
        } else {
            "Local MCP server is off"
        };
        let toggle_owner = self.owner.clone();
        content
            .child(setting_row(
                "Local MCP server",
                Switch::new("agent-mcp-toggle")
                    .small()
                    .accessibility_label("Local MCP server")
                    .checked(view.preferences.mcp_enabled)
                    .disabled(!view.preferences_ready || starting)
                    .on_change(move |enabled, _, cx| {
                        if let Some(owner) = toggle_owner.upgrade() {
                            owner.update(cx, |view, cx| view.set_mcp_enabled(*enabled, cx));
                        }
                    }),
                cx,
            ))
            .child(
                div()
                    .id("agent-status")
                    .test_support()
                    .aria_label(status)
                    .pb_2()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(status),
            )
            .children(error.map(|error| {
                div()
                    .id("agent-error")
                    .test_support()
                    .aria_label(error.clone())
                    .pb_3()
                    .text_sm()
                    .text_color(cx.theme().danger)
                    .child(error)
            }))
            .child(setting_row(
                "Transport",
                div().text_sm().child("Streamable HTTP"),
                cx,
            ))
            .children(
                view.mcp
                    .url()
                    .map(|url| setting_row("Endpoint", div().text_sm().child(url), cx)),
            )
            .children(instructions.map(|instructions| {
                setting_row(
                    "Setup prompt",
                    Self::copy_button("agent-copy-instructions", instructions),
                    cx,
                )
            }))
            .children(config.map(|config| {
                setting_row(
                    "Configuration",
                    Self::copy_button("agent-copy-config", config),
                    cx,
                )
            }))
    }

    fn permissions(cx: &App) -> impl IntoElement {
        v_flex()
            .id("agent-permissions")
            .test_support()
            .w_full()
            .gap_2()
            .py_4()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child("Inspect the project graph and source code.")
            .child("Search project files.")
            .child("Focus files on the canvas.")
            .child("List notes, publish notes and update notes created in this connection.")
            .child("Project files are read-only through MCP.")
    }
}

impl Render for AgentEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let Some(owner) = self.owner.upgrade() else {
            return v_flex().into_any_element();
        };
        let view = owner.read(cx);
        let enabled = view.mcp.enabled();
        let starting = view.mcp.starting();
        let clients = view.mcp.clients();

        let client_rows = clients
            .into_iter()
            .map(|client| self.client_row(client, cx))
            .collect::<Vec<_>>();
        let client_count = client_rows.len();

        v_flex()
            .id("agent-editor")
            .test_support()
            .size_full()
            .min_h_0()
            .gap_0()
            .map(|content| self.connection_controls(content, (view, cx)))
            .child(setting_row(
                "Connected agents",
                div()
                    .id("agent-clients")
                    .test_support()
                    .aria_label(client_count.to_string())
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(client_count.to_string()),
                cx,
            ))
            .children(client_rows)
            .when(enabled && !starting && client_count == 0, |content| {
                content.child(
                    div()
                        .id("agent-no-clients")
                        .test_support()
                        .py_3()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child("No agents connected."),
                )
            })
            .child(setting_row(
                "Project file access",
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child("Read only"),
                cx,
            ))
            .when(self.permissions_open, |content| {
                content.child(Self::permissions(cx))
            })
            .child(
                h_flex().w_full().justify_end().pt_4().child(
                    Button::new("agent-view-permissions")
                        .small()
                        .outline()
                        .label(if self.permissions_open {
                            "Hide permissions…"
                        } else {
                            "View permissions…"
                        })
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.permissions_open = !view.permissions_open;
                            cx.notify();
                        })),
                ),
            )
            .overflow_y_scrollbar()
            .into_any_element()
    }
}
