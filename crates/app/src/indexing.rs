use codeview_model::RootId;
use codeview_persistence::WorkspaceSettings;
use gpui_kit::Context;

use crate::CodeView;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Rules {
    pub(crate) respect_gitignore: bool,
    pub(crate) watch: bool,
    pub(crate) patterns: Vec<String>,
}

impl Rules {
    pub(crate) fn from_settings(settings: &WorkspaceSettings, id: RootId) -> Self {
        Self {
            respect_gitignore: settings.respect_gitignore(id),
            watch: settings
                .options_for(id)
                .is_some_and(codeview_persistence::RootOptions::sync_changes),
            patterns: settings.excluded_patterns(id).to_vec(),
        }
    }
}

impl CodeView {
    pub(super) fn apply_indexing(
        &mut self,
        (id, rules): (RootId, Rules),
        cx: &mut Context<'_, Self>,
    ) -> Result<(), String> {
        let mut settings = self.settings.clone().ok_or("Open a folder first")?;
        let coordinator = self.coordinator_for(id).ok_or("Folder no longer open")?;
        let previous = Rules::from_settings(&settings, id);
        settings
            .set_indexing(id, (rules.respect_gitignore, rules.patterns.clone()))
            .map_err(|error| error.to_string())?;
        let options = settings
            .options_for_mut(id)
            .ok_or("Folder no longer open")?;
        options.set_sync_changes(rules.watch);
        if rules.watch != previous.watch {
            coordinator
                .set_sync_changes(rules.watch)
                .map_err(|error| error.to_string())?;
        }
        if rules.patterns != previous.patterns
            || rules.respect_gitignore != previous.respect_gitignore
        {
            match coordinator.set_indexing(rules.respect_gitignore, rules.patterns) {
                Ok(operation) => {
                    self.roots.pending_rules.insert(id, (operation, previous));
                }
                Err(error) => {
                    if rules.watch != previous.watch
                        && let Err(restore) = coordinator.set_sync_changes(previous.watch)
                    {
                        return Err(format!("{error}; {restore}"));
                    }
                    return Err(error.to_string());
                }
            }
        }
        self.runtime.persist(settings.clone())?;
        self.last_persisted = Some(settings.clone());
        self.settings = Some(settings);
        cx.notify();
        Ok(())
    }

    pub(crate) fn indexing_completed(
        &mut self,
        snapshot: &codeview_workspace::RevisionSnapshot,
        cx: &mut Context<'_, Self>,
    ) {
        let id = snapshot.root().id();
        let status = snapshot.status();
        if !status.is_terminal()
            || self
                .roots
                .pending_rules
                .get(&id)
                .is_none_or(|(operation, _)| *operation != status.operation_id())
        {
            return;
        }
        let Some((_, previous)) = self.roots.pending_rules.remove(&id) else {
            return;
        };
        if !matches!(
            status,
            codeview_workspace::WorkspaceStatus::Cancelled { .. }
        ) {
            return;
        }
        let Some(settings) = self.settings.as_mut() else {
            return;
        };
        match settings.set_indexing(id, (previous.respect_gitignore, previous.patterns)) {
            Ok(()) => self.view_state_changed(cx),
            Err(error) => self.error = Some(error.to_string().into()),
        }
        cx.notify();
    }

    pub(crate) fn retry_root(&mut self, id: RootId, cx: &mut Context<'_, Self>) {
        let Some(coordinator) = self.coordinator_for(id).cloned() else {
            return;
        };
        let worker = match self
            .runtime
            .spawn(async move { coordinator.rescan().await })
        {
            Ok(worker) => worker,
            Err(error) => {
                self.error = Some(error.into());
                cx.notify();
                return;
            }
        };
        cx.spawn(async move |owner, cx| {
            let result = worker
                .await
                .map_err(anyhow::Error::from)
                .and_then(|result| result.map_err(anyhow::Error::from));
            if let Err(error) = result
                && let Err(closed) = owner.update(cx, |view, cx| {
                    if view.coordinator_for(id).is_some() {
                        view.error = Some(error.to_string().into());
                        cx.notify();
                    }
                })
            {
                tracing::debug!(%closed, "Окно закрыто до повтора анализа");
            }
        })
        .detach();
    }

    pub(crate) fn cancel_root(&self, id: RootId, cx: &mut Context<'_, Self>) {
        if let Some(coordinator) = self.coordinator_for(id) {
            coordinator.cancel_current();
            cx.notify();
        }
    }
}
