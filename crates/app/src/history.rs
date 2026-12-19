use std::collections::BTreeSet;

use codeview_model::RootId;
use codeview_persistence::WorkspaceRoot;
use gpui_kit::{AnyWindowHandle, AppContext as _, Context, Task, Window};

use crate::app::{
    CodeView,
    git_lines::history::{self as git, Commit, Revision},
    shell::NavigationSection,
};

mod comparison;
mod panel;
mod picker;

#[derive(Default)]
pub(super) struct History {
    picker: Option<picker::Picker>,
    pub(crate) live_branch: Option<git::picker::Branch>,
    pub(crate) snapshot_commit: Option<Commit>,
    pub(crate) root: Option<RootId>,
    branch: Option<String>,
    branches: Vec<String>,
    pub(crate) commits: Vec<Commit>,
    selected: BTreeSet<String>,
    more: bool,
    pub(crate) busy: bool,
    pub(crate) error: Option<String>,
    pub(crate) comparison: Option<(Revision, Revision)>,
    task: Option<Task<()>>,
    dialog: Option<AnyWindowHandle>,
    previous_diff: Option<LiveView>,
}

struct LiveView {
    visible: bool,
    options: codeview_canvas::DiffOptions,
    state: codeview_canvas::CanvasState,
    only_changed: bool,
}

pub(super) enum HistoryAction {
    Project(RootId),
    Branch(String),
    More,
    Select(String),
    Snapshot,
    Compare(Revision, Revision),
    Exit,
}

impl History {
    fn sides(&self) -> (Revision, Revision) {
        if let Some(pair) = &self.comparison {
            return pair.clone();
        }
        let mut selected = self
            .commits
            .iter()
            .filter(|commit| self.selected.contains(&commit.oid));
        if let Some(newest) = selected.next() {
            let oldest = selected.next_back().unwrap_or(newest);
            let base = oldest
                .parent
                .clone()
                .map_or(Revision::Empty, Revision::Commit);
            return (base, Revision::Commit(newest.oid.clone()));
        }
        let base = self
            .branch
            .clone()
            .map(Revision::Branch)
            .or_else(|| {
                self.commits
                    .first()
                    .map(|commit| Revision::Commit(commit.oid.clone()))
            })
            .unwrap_or(Revision::Empty);
        (base, Revision::Working)
    }

    pub(crate) fn label(&self) -> String {
        if let Some(commit) = &self.snapshot_commit {
            let hash = &commit.oid[..7];
            let base = commit
                .parent
                .as_ref()
                .map_or_else(|| "Empty tree".to_owned(), |_| format!("{hash}^"));
            return format!("{base} → {hash}");
        }
        if let Some(branch) = &self.live_branch {
            return format!("{} → Working tree", branch.name());
        }
        self.comparison.as_ref().map_or_else(
            || "HEAD → Working tree".to_owned(),
            |(base, target)| format!("{} → {}", base.label(), target.label()),
        )
    }

    pub(crate) const fn previewing(&self) -> bool {
        self.comparison.is_some()
    }
}

impl CodeView {
    fn history_project(&self) -> Option<RootId> {
        let repositories = &self.changes.data.repositories;
        self.history
            .root
            .filter(|id| repositories.contains_key(id))
            .or_else(|| {
                self.settings
                    .as_ref()?
                    .roots()
                    .iter()
                    .find(|root| repositories.contains_key(&root.id()))
                    .map(WorkspaceRoot::id)
            })
    }

    pub(crate) fn show_history(&mut self, cx: &mut Context<'_, Self>) {
        self.set_navigation(NavigationSection::History, cx);
        if self.history.busy || self.history.comparison.is_some() {
            return;
        }
        if let Some(root) = self.history_project() {
            self.history_action(HistoryAction::Project(root), cx);
        }
    }

    pub(crate) fn open_comparison(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.history.root.is_some() && !self.history.busy {
            self.compare_dialog(window, cx);
        } else {
            self.show_history(cx);
            if self.history.busy {
                self.history.dialog = Some(window.window_handle());
            }
        }
    }

    pub(super) fn history_action(&mut self, action: HistoryAction, cx: &mut Context<'_, Self>) {
        self.history.error = None;
        match action {
            HistoryAction::Project(root) => {
                if self.history.comparison.is_some() {
                    self.exit_comparison(cx);
                }
                self.history.root = Some(root);
                self.history.branch = self
                    .changes
                    .data
                    .repositories
                    .get(&root)
                    .filter(|repo| repo.branch != "(detached)" && repo.head.is_some())
                    .map(|repo| repo.branch.clone());
                self.load_history(false, cx);
            }
            HistoryAction::Branch(branch) => {
                self.history.branch = Some(branch);
                self.load_history(false, cx);
            }
            HistoryAction::More => self.load_history(true, cx),
            HistoryAction::Select(oid) => {
                if !self.history.selected.remove(&oid) {
                    self.history.selected.insert(oid);
                }
            }
            HistoryAction::Snapshot => {
                let pair = self.history.sides();
                self.start_comparison(comparison::Selection::History(pair), cx);
            }
            HistoryAction::Compare(base, target) => {
                self.start_comparison(comparison::Selection::History((base, target)), cx);
            }
            HistoryAction::Exit => self.exit_comparison(cx),
        }
        cx.notify();
    }

    fn history_root(&self) -> Option<WorkspaceRoot> {
        let id = self.history.root?;
        self.settings
            .as_ref()?
            .roots()
            .iter()
            .find(|root| root.id() == id)
            .cloned()
    }

    fn load_history(&mut self, more: bool, cx: &Context<'_, Self>) {
        let Some(root) = self.history_root() else {
            return;
        };
        if !more {
            self.history.selected.clear();
            self.history.commits.clear();
            self.history.branches.clear();
            self.history.more = false;
        }
        let skip = self.history.commits.len();
        let branch = self.history.branch.clone();
        self.history.busy = true;
        self.history.task = Some(cx.spawn(async move |owner, cx| {
            let page = cx
                .background_spawn(async move { git::page(&root, branch.as_deref(), skip) })
                .await;
            let result = owner.update(cx, |view, cx| {
                let history = &mut view.history;
                history.busy = false;
                match page {
                    Ok(page) => {
                        history.more = page.more;
                        history.branches = page.branches;
                        history.commits.extend(page.commits);
                    }
                    Err(error) => history.error = Some(error.to_string()),
                }
                cx.notify();
                history.dialog.take().filter(|_| history.error.is_none())
            });
            if let Ok(Some(handle)) = result {
                let opened = cx.update_window(handle, |_, window, cx| {
                    owner.update(cx, |view, cx| view.compare_dialog(window, cx))
                });
                if let Err(error) = opened {
                    tracing::debug!(%error, "Окно закрыто до выбора ревизий");
                }
            }
        }));
    }

    fn exit_comparison(&mut self, cx: &mut Context<'_, Self>) {
        self.history.task = None;
        self.history.busy = false;
        self.history.dialog = None;
        self.history.selected.clear();
        self.history.snapshot_commit = None;
        if self.history.live_branch.take().is_some() {
            self.prepared_revision = None;
            self.subscribe_roots(cx);
            return;
        }
        if self.history.comparison.take().is_none() {
            return;
        }
        self.prepared_revision = None;
        self.snapshot = None;
        self.outline = None;
        self.symbols.clear();
        if let Some(previous) = self.history.previous_diff.take() {
            self.changes.only_changed = previous.only_changed;
            self.canvas.update(cx, |canvas, cx| {
                canvas.restore_checkpoint(previous.state);
                canvas.set_diff_options(previous.options, cx);
                canvas.set_diff_visible(previous.visible, cx);
            });
        }
        self.subscribe_roots(cx);
        cx.notify();
    }
}
