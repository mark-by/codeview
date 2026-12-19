use codeview_model::RootId;
use gpui_kit::component::{
    ActiveTheme, Disableable as _, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    h_flex,
    input::{Input, InputEvent, InputState},
    menu::{DropdownMenu as _, PopupMenuItem},
    scroll::ScrollableElement as _,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Div, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _,
    Subscription, TestSupportExt as _, WeakEntity, Window, div,
};
use std::path::Path;

use crate::app::indexing::Rules;

use super::super::shell::CodeView;

#[cfg(test)]
mod tests;

pub(super) struct IndexingEditor {
    owner: WeakEntity<CodeView>,
    root: Option<RootId>,
    draft: Draft,
    pattern: Entity<InputState>,
    error: Option<SharedString>,
    applied: bool,
    _pattern_subscription: Subscription,
}

impl IndexingEditor {
    pub(super) fn new(
        owner: WeakEntity<CodeView>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        let root = owner.upgrade().and_then(|owner| {
            owner.read(cx).settings.as_ref().and_then(|settings| {
                settings
                    .roots()
                    .first()
                    .map(codeview_persistence::WorkspaceRoot::id)
            })
        });
        let draft = rules_for(&owner, root, cx).map_or_else(Draft::empty, Draft::from_rules);
        let pattern = cx.new(|cx| InputState::new(window, cx).placeholder("Exclusion pattern"));
        let pattern_subscription = cx.subscribe_in(&pattern, window, |this, _, event, _, cx| {
            if matches!(event, InputEvent::Change) {
                this.clear_feedback();
                cx.notify();
            }
        });
        Self {
            owner,
            root,
            draft,
            pattern,
            error: None,
            applied: false,
            _pattern_subscription: pattern_subscription,
        }
    }

    pub(super) fn select_root(&mut self, root: RootId, cx: &mut Context<'_, Self>) {
        let Some(rules) = rules_for(&self.owner, Some(root), cx) else {
            return;
        };
        self.root = Some(root);
        self.draft = Draft::from_rules(rules);
        self.clear_feedback();
        cx.notify();
    }

    pub(super) fn add_exclusion(&mut self, pattern: String, cx: &mut Context<'_, Self>) {
        if self.root.is_none() {
            return;
        }
        self.draft.add(pattern);
        self.clear_feedback();
        cx.notify();
    }

    fn remove_exclusion(&mut self, id: u64, cx: &mut Context<'_, Self>) {
        self.draft.patterns.retain(|pattern| pattern.id != id);
        self.clear_feedback();
        cx.notify();
    }

    fn clear_feedback(&mut self) {
        self.error = None;
        self.applied = false;
    }

    fn apply(&mut self, cx: &mut Context<'_, Self>) {
        let (Some(root), Some(owner)) = (self.root, self.owner.upgrade()) else {
            return;
        };
        let rules = self.draft.rules();
        let result = owner.update(cx, |owner, cx| owner.apply_indexing((root, rules), cx));
        match result {
            Ok(()) => {
                self.error = None;
                self.applied = true;
            }
            Err(error) => {
                self.error = Some(error.into());
                self.applied = false;
            }
        }
        cx.notify();
    }

    fn project_menu(&self, cx: &Context<'_, Self>) -> impl IntoElement {
        let roots = self.owner.upgrade().and_then(|owner| {
            owner.read(cx).settings.as_ref().map(|settings| {
                settings
                    .roots()
                    .iter()
                    .map(|root| {
                        let path = root.path();
                        let paths = settings
                            .roots()
                            .iter()
                            .map(codeview_persistence::WorkspaceRoot::path);
                        (
                            root.id(),
                            project_label(path, paths),
                            path.display().to_string(),
                        )
                    })
                    .collect::<Vec<_>>()
            })
        });
        let selected = self.root.and_then(|selected| {
            roots.as_ref().and_then(|roots| {
                roots
                    .iter()
                    .find(|(root, _, _)| *root == selected)
                    .map(|(_, label, path)| (label.clone(), path.clone()))
            })
        });
        let label = selected
            .as_ref()
            .map_or_else(|| "No project open".to_owned(), |(label, _)| label.clone());
        let path = selected.map_or_else(|| "No project open".to_owned(), |(_, path)| path);
        let editor = cx.weak_entity();
        Button::new("indexing-project")
            .outline()
            .w_full()
            .label(label)
            .tooltip(path)
            .disabled(roots.as_ref().is_none_or(Vec::is_empty))
            .dropdown_menu(move |menu, _, _| {
                roots.iter().flatten().fold(menu, |menu, (root, label, _)| {
                    let editor = editor.clone();
                    let root = *root;
                    menu.item(PopupMenuItem::new(label.clone()).on_click(move |_, _, cx| {
                        if let Some(editor) = editor.upgrade() {
                            editor.update(cx, |editor, cx| editor.select_root(root, cx));
                        }
                    }))
                })
            })
    }

    fn exclusions(&self, cx: &Context<'_, Self>) -> Div {
        v_flex()
            .w_full()
            .gap_2()
            .child(
                div()
                    .text_sm()
                    .font_semibold()
                    .child("Excluded files and folders"),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child("Use *_gen.go for matches at any depth and /mock/ for a folder at the project root."),
            )
            .children(self.draft.patterns.iter().map(|pattern| {
                let id = pattern.id;
                h_flex()
                    .id(("indexing-exclusion", id))
                    .w_full()
                    .items_center()
                    .gap_3()
                    .py_2()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .child(pattern.value.clone()),
                    )
                    .child(
                        Button::new(("indexing-exclusion-remove", id))
                            .small()
                            .ghost()
                            .label("Remove")
                            .accessibility_label(format!("Remove {}", pattern.value))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.remove_exclusion(id, cx);
                            })),
                    )
            }))
            .when(self.draft.patterns.is_empty(), |list| {
                list.child(
                    div()
                        .py_2()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child("No exclusion patterns"),
                )
            })
    }
}

impl Render for IndexingEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        v_flex()
            .id("indexing-editor")
            .test_support()
            .size_full()
            .min_h_0()
            .gap_5()
            .child(
                v_flex()
                    .w_full()
                    .gap_2()
                    .child(div().text_sm().font_semibold().child("Project"))
                    .child(self.project_menu(cx)),
            )
            .child(
                Checkbox::new("indexing-respect-gitignore")
                    .label("Respect .gitignore")
                    .checked(self.draft.respect_gitignore)
                    .on_change(cx.listener(|this, checked, _, cx| {
                        this.draft.respect_gitignore = *checked;
                        this.clear_feedback();
                        cx.notify();
                    })),
            )
            .child(
                Checkbox::new("indexing-watch")
                    .label("Watch for changes")
                    .checked(self.draft.watch)
                    .on_change(cx.listener(|this, checked, _, cx| {
                        this.draft.watch = *checked;
                        this.clear_feedback();
                        cx.notify();
                    })),
            )
            .child(self.exclusions(cx))
            .child(
                h_flex()
                    .w_full()
                    .items_end()
                    .gap_2()
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&self.pattern)
                                .id("indexing-new-pattern")
                                .w_full(),
                        ),
                    )
                    .child(
                        Button::new("indexing-add-pattern")
                            .small()
                            .outline()
                            .label("Add pattern")
                            .disabled(self.root.is_none())
                            .on_click(cx.listener(|this, _, window, cx| {
                                let pattern = this.pattern.read(cx).value().to_string();
                                this.pattern.update(cx, |input, cx| {
                                    input.set_value("", window, cx);
                                });
                                this.add_exclusion(pattern, cx);
                            })),
                    ),
            )
            .children(self.error.clone().map(|error| {
                div()
                    .id("indexing-error")
                    .test_support()
                    .aria_label(error.clone())
                    .text_sm()
                    .text_color(cx.theme().danger)
                    .child(error)
            }))
            .when(self.applied, |editor| {
                editor.child(
                    div()
                        .id("indexing-status")
                        .test_support()
                        .aria_label("Indexing rules applied.")
                        .text_sm()
                        .text_color(cx.theme().success)
                        .child("Indexing rules applied."),
                )
            })
            .child(
                div().pt_2().child(
                    Button::new("indexing-apply")
                        .primary()
                        .label("Apply and reindex")
                        .disabled(self.root.is_none())
                        .on_click(cx.listener(|this, _, _, cx| this.apply(cx))),
                ),
            )
            .overflow_y_scrollbar()
    }
}

struct Draft {
    respect_gitignore: bool,
    watch: bool,
    patterns: Vec<Exclusion>,
    next_id: u64,
}

impl Draft {
    const fn empty() -> Self {
        Self {
            respect_gitignore: true,
            watch: true,
            patterns: Vec::new(),
            next_id: 0,
        }
    }

    fn from_rules(rules: Rules) -> Self {
        let mut draft = Self {
            respect_gitignore: rules.respect_gitignore,
            watch: rules.watch,
            patterns: Vec::with_capacity(rules.patterns.len()),
            next_id: 0,
        };
        for pattern in rules.patterns {
            draft.add(pattern);
        }
        draft
    }

    fn add(&mut self, pattern: String) {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        self.patterns.push(Exclusion { id, value: pattern });
    }

    fn rules(&self) -> Rules {
        Rules {
            respect_gitignore: self.respect_gitignore,
            watch: self.watch,
            patterns: self
                .patterns
                .iter()
                .map(|pattern| pattern.value.clone())
                .collect(),
        }
    }
}

struct Exclusion {
    id: u64,
    value: String,
}

fn project_label<'a>(path: &Path, paths: impl Iterator<Item = &'a Path>) -> String {
    let name = path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    );
    let parents: Vec<_> = paths
        .filter(|candidate| *candidate != path && candidate.file_name() == path.file_name())
        .filter_map(Path::parent)
        .collect();
    let Some(parent) = path.parent().filter(|_| !parents.is_empty()) else {
        return name;
    };
    let qualifier = parent
        .ancestors()
        .skip(1)
        .filter_map(|ancestor| parent.strip_prefix(ancestor).ok())
        .find(|suffix| parents.iter().all(|other| !other.ends_with(suffix)))
        .unwrap_or(parent);
    format!("{name} · {}", qualifier.display())
}

fn rules_for(owner: &WeakEntity<CodeView>, root: Option<RootId>, cx: &App) -> Option<Rules> {
    let owner = owner.upgrade()?;
    let view = owner.read(cx);
    let settings = view.settings.as_ref()?;
    let root = root?;
    settings
        .roots()
        .iter()
        .any(|candidate| candidate.id() == root)
        .then(|| Rules::from_settings(settings, root))
}
