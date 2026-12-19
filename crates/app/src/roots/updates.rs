use std::sync::Arc;

use codeview_model::RootRevision;
use codeview_workspace::{RevisionSnapshot, combine_snapshots};
use gpui_kit::{AppContext as _, Context};

use crate::app::{
    runtime::RootSession,
    shell::{CodeView, NavigationSection},
    snapshot::prepare_live,
};

impl CodeView {
    pub(in crate::app) fn attach_roots(
        &mut self,
        additional: Vec<RootSession>,
        cx: &mut Context<'_, Self>,
    ) {
        for mut session in additional {
            self.roots.controls.attach(&mut session);
            self.roots
                .additional
                .insert(session.coordinator.root().id(), session);
        }
        if let Some(settings) = &self.settings {
            for root in settings.roots() {
                if settings
                    .options_for(root.id())
                    .is_some_and(|options| !options.sync_changes())
                    && let Some(coordinator) = self.coordinator_for(root.id())
                    && let Err(error) = coordinator.set_sync_changes(false)
                {
                    self.error = Some(error.to_string().into());
                }
            }
        }
        if self.roots.additional.is_empty() {
            if let Some(root) = &self.coordinator {
                self.remember_folder(root.root().path().to_owned(), cx);
            }
        } else {
            self.navigation = NavigationSection::Workspace;
        }
        self.subscribe_roots(cx);
    }

    pub(crate) fn subscribe_roots(&mut self, cx: &mut Context<'_, Self>) {
        self.snapshot_task = None;
        self.roots.subscriptions.clear();
        if self.roots.additional.is_empty() {
            self.roots.snapshots.clear();
            self.subscribe_primary(cx);
            return;
        }
        let coordinators = self.coordinator.iter().chain(
            self.roots
                .additional
                .values()
                .map(|session| &session.coordinator),
        );
        for coordinator in coordinators {
            let id = coordinator.root().id();
            let mut receiver = coordinator.subscribe();
            let current = receiver.borrow_and_update().clone();
            self.roots.snapshots.insert(id, current);
            let task = cx.spawn(async move |owner, cx| {
                while receiver.changed().await.is_ok() {
                    let next = receiver.borrow_and_update().clone();
                    let updated = owner.update(cx, |view, cx| {
                        view.indexing_completed(&next, cx);
                        let previous = view.roots.snapshots.insert(id, Arc::clone(&next));
                        if previous.as_ref().is_none_or(|old| changed(old, &next)) {
                            view.combine_roots(cx);
                        } else {
                            cx.notify();
                        }
                    });
                    if updated.is_err() {
                        break;
                    }
                }
            });
            self.roots.subscriptions.push(task);
        }
        self.combine_roots(cx);
    }

    fn combine_roots(&mut self, cx: &mut Context<'_, Self>) {
        let Some(settings) = &self.settings else {
            return;
        };
        let snapshots: Vec<_> = settings
            .roots()
            .iter()
            .filter_map(|root| self.roots.snapshots.get(&root.id()).cloned())
            .collect();
        let previous = self
            .roots
            .revision
            .or_else(|| self.snapshot.as_ref().map(|s| s.root_revision()))
            .unwrap_or(RootRevision::new(0));
        let Some(revision) = previous.checked_next() else {
            self.root_error("Исчерпан счётчик ревизий рабочей области", cx);
            return;
        };
        self.roots.revision = Some(revision);
        let branch = self.history.live_branch.clone();
        self.snapshot_task = Some(cx.spawn(async move |owner, cx| {
            let prepared = cx
                .background_spawn(async move {
                    let snapshot = Arc::new(combine_snapshots(&snapshots, revision)?);
                    let prepared = prepare_live(&snapshot, branch.as_ref(), None)?;
                    Ok::<_, anyhow::Error>((snapshot, prepared))
                })
                .await;
            if let Err(error) = owner.update(cx, |view, cx| {
                if view.roots.revision != Some(revision) {
                    return;
                }
                match prepared {
                    Ok((snapshot, prepared)) => {
                        view.accept_snapshot(&snapshot, cx);
                        view.apply_prepared(Ok(prepared), cx);
                    }
                    Err(error) => view.root_error(&error, cx),
                }
            }) {
                tracing::debug!(%error, "Окно закрыто до объединения папок");
            }
        }));
    }
}

fn changed(old: &RevisionSnapshot, next: &RevisionSnapshot) -> bool {
    old.root_revision() != next.root_revision()
        || old.graph().revision() != next.graph().revision()
        || !Arc::ptr_eq(old.inventory(), next.inventory())
        || old.status().is_terminal() != next.status().is_terminal()
        || old.status().operation_id() != next.status().operation_id()
}
