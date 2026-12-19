use std::sync::Arc;

use codeview_model::RootRevision;
use codeview_persistence::WorkspaceRoot;
use codeview_workspace::{RevisionSnapshot, combine_snapshots, revision_snapshot};
use gpui_kit::{AppContext as _, Context};

use super::{CodeView, NavigationSection, Revision, git};
use crate::app::runtime::{PreparedSnapshot, prepare_comparison};

struct Request {
    live: Arc<crate::app::git_lines::WorkingChanges>,
    root: WorkspaceRoot,
    sides: (Revision, Revision),
    inputs: Vec<Arc<RevisionSnapshot>>,
    revision: RootRevision,
}

impl Request {
    fn prepare(mut self) -> anyhow::Result<(Arc<RevisionSnapshot>, PreparedSnapshot)> {
        let input = self
            .inputs
            .iter_mut()
            .find(|input| input.root().id() == self.root.id())
            .ok_or_else(|| anyhow::anyhow!("Project closed"))?;
        let sides = (&self.sides.0, &self.sides.1);
        let mut result = git::compare(&self.root, sides, input)?;
        result
            .changes
            .repositories
            .clone_from(&self.live.repositories);
        if let Some(files) = result.target {
            *input = Arc::new(revision_snapshot(self.root, files, self.revision)?);
        }
        let snapshot = Arc::new(combine_snapshots(&self.inputs, self.revision)?);
        let prepared = prepare_comparison(&snapshot, result.changes, None)?;
        Ok((snapshot, prepared))
    }
}

pub(super) enum Selection {
    History((Revision, Revision)),
    Commit(git::Commit),
}

impl CodeView {
    pub(super) fn start_comparison(&mut self, selection: Selection, cx: &Context<'_, Self>) {
        let (sides, commit) = match selection {
            Selection::History(sides) => (sides, None),
            Selection::Commit(commit) => {
                let parent = commit
                    .parent
                    .clone()
                    .map_or(Revision::Empty, Revision::Commit);
                let target = Revision::Commit(commit.oid.clone());
                ((parent, target), Some(commit))
            }
        };
        let Some(root) = self.history_root() else {
            return;
        };
        let Some(settings) = &self.settings else {
            return;
        };
        let inputs = settings
            .roots()
            .iter()
            .filter_map(|root| {
                self.coordinator_for(root.id())
                    .map(|coordinator| coordinator.snapshot())
            })
            .collect();
        let Some(revision) = self
            .snapshot
            .as_ref()
            .and_then(|s| s.root_revision().checked_next())
        else {
            self.history.error = Some("No revision available".into());
            return;
        };
        let request = Request {
            live: Arc::clone(&self.changes.data),
            root,
            sides: sides.clone(),
            inputs,
            revision,
        };
        self.history.busy = true;
        self.history.task = Some(cx.spawn(async move |owner, cx| {
            let result = cx.background_spawn(async move { request.prepare() }).await;
            if let Err(error) = owner.update(cx, |view, cx| {
                view.history.busy = false;
                match result {
                    Ok((snapshot, prepared)) => {
                        view.history.previous_diff.get_or_insert_with(|| {
                            let canvas = view.canvas.read(cx);
                            super::LiveView {
                                visible: canvas.diff_visible(),
                                options: canvas.diff_options().clone(),
                                state: canvas.state().checkpoint(),
                                only_changed: view.changes.only_changed,
                            }
                        });
                        view.history.comparison = Some(sides);
                        view.history.live_branch = None;
                        view.history.snapshot_commit = commit;
                        view.symbols.clear();
                        view.outline = None;
                        view.snapshot = Some(snapshot);
                        view.prepared_revision = None;
                        view.publish_snapshot(prepared, cx);
                        view.canvas
                            .update(cx, |canvas, cx| canvas.set_diff_visible(true, cx));
                        if view.history.snapshot_commit.is_none() {
                            view.set_navigation(NavigationSection::History, cx);
                        }
                    }
                    Err(error) => view.history.error = Some(error.to_string()),
                }
                cx.notify();
            }) {
                tracing::debug!(%error, "Окно закрыто до завершения сравнения");
            }
        }));
    }
}
