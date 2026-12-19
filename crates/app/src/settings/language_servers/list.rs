use codeview_lsp::{Language, ServerState};
use codeview_model::RootId;
use gpui_kit::{
    App, Context, Div, ElementId, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled, TestSupportExt as _,
    component::{
        ActiveTheme, Icon, IconName, Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        menu::{DropdownMenu as _, PopupMenuItem},
        v_flex,
    },
    div,
};

use super::{CodeView, ServerEditor};

impl ServerEditor {
    pub(super) fn list(&self, owner: &CodeView, cx: &Context<'_, Self>) -> Div {
        let project = self.project(owner);
        let mut list = v_flex()
            .w_full()
            .gap_0()
            .children(self.project_menu(owner, cx))
            .children(self.preferences_error.as_ref().map(|error| {
                text_label("language-server-preferences-error", error.clone())
                    .text_color(cx.theme().danger)
            }));
        for language in crate::app::runtime::LANGUAGES {
            let name = language_name(language);
            let server = (project, language);
            let info = owner.server_info(project, language);
            let row = labels((language, &info.state), &name, cx);
            list = list.child(
                v_flex()
                    .w_full()
                    .py_2()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(
                        Button::new(format!("language-server-open:{}", language.lsp_id()))
                            .ghost()
                            .w_full()
                            .accessibility_label(format!("Open {name} language server settings"))
                            .child(
                                h_flex().flex_1().gap_3().child(row.flex_1()).child(
                                    Icon::new(IconName::ChevronRight)
                                        .xsmall()
                                        .text_color(cx.theme().muted_foreground),
                                ),
                            )
                            .on_click(cx.listener(move |editor, _, window, cx| {
                                editor.open(server, (window, cx));
                            })),
                    )
                    .children(failure_label((project, language, &info.state), cx)),
            );
        }
        list
    }

    fn project_menu(&self, owner: &CodeView, cx: &Context<'_, Self>) -> Option<Div> {
        let settings = owner.settings.as_ref()?;
        let roots = settings.roots();
        if roots.len() < 2 {
            return None;
        }
        let items: Vec<_> = roots
            .iter()
            .map(|root| (root.id(), project_name(owner, root.id())))
            .collect();
        let selected = self
            .project(owner)
            .map_or_else(|| "Choose project".to_owned(), |id| project_name(owner, id));
        let editor = cx.weak_entity();
        Some(
            v_flex()
                .gap_2()
                .pb_4()
                .child(div().text_sm().font_semibold().child("Project"))
                .child(
                    Button::new("language-server-project")
                        .small()
                        .outline()
                        .w_full()
                        .label(selected)
                        .dropdown_menu(move |menu, _, _| {
                            items.iter().fold(menu, |menu, (root, label)| {
                                let editor = editor.clone();
                                let root = *root;
                                menu.item(PopupMenuItem::new(label.clone()).on_click(
                                    move |_, _, cx| {
                                        if let Some(editor) = editor.upgrade() {
                                            editor.update(cx, |editor, cx| {
                                                editor.project = Some(root);
                                                cx.notify();
                                            });
                                        }
                                    },
                                ))
                            })
                        }),
                ),
        )
    }
}

fn failure_label(
    (project, language, state): (Option<RootId>, Language, &ServerState),
    cx: &App,
) -> Option<impl IntoElement> {
    let (None, ServerState::Failed { reason }) = (project, state) else {
        return None;
    };
    let label = if reason.contains(['/', '\\', '\n']) {
        "Language server failed".to_owned()
    } else {
        reason.clone()
    };
    Some(
        text_label(
            format!("language-server-failure:{}", language.lsp_id()),
            label,
        )
        .text_color(cx.theme().danger),
    )
}

pub(super) fn project_name(owner: &CodeView, id: RootId) -> String {
    let Some(settings) = &owner.settings else {
        return "Project".to_owned();
    };
    let roots = settings.roots();
    let Some((index, root)) = roots.iter().enumerate().find(|(_, root)| root.id() == id) else {
        return "Project".to_owned();
    };
    let name = root.path().file_name();
    let label = name.map_or_else(|| "Project".into(), |name| name.to_string_lossy());
    if roots
        .iter()
        .filter(|root| root.path().file_name() == name)
        .take(2)
        .count()
        > 1
    {
        format!("{label} ({})", index.saturating_add(1))
    } else {
        label.into_owned()
    }
}

fn labels((language, state): (Language, &ServerState), name: &str, cx: &App) -> Div {
    let (status, color) = server_status(state, cx);
    let language = language.lsp_id();
    h_flex()
        .w_full()
        .items_center()
        .justify_between()
        .gap_3()
        .child(text_label(
            format!("language-server-name:{language}"),
            name.to_owned(),
        ))
        .child(text_label(format!("language-server-status:{language}"), status).text_color(color))
}

pub(super) fn text_label(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
) -> impl IntoElement + Styled {
    let text = text.into();
    div()
        .id(id)
        .test_support()
        .text_sm()
        .aria_label(text.clone())
        .child(text)
}

pub(super) fn server_status(state: &ServerState, cx: &App) -> (&'static str, Hsla) {
    match state {
        ServerState::NotInstalled => ("Not installed", cx.theme().warning),
        ServerState::Ready { .. } => ("Ready", cx.theme().muted_foreground),
        ServerState::Starting => ("Starting", cx.theme().info),
        ServerState::Running => ("Running", cx.theme().success),
        ServerState::Failed { .. } => ("Failed", cx.theme().danger),
        _ => ("Unavailable", cx.theme().muted_foreground),
    }
}

pub(super) fn language_name(language: Language) -> String {
    match language {
        Language::CSharp => "C#".to_owned(),
        _ => format!("{language:?}"),
    }
}
