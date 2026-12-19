use std::{collections::BTreeMap, path::PathBuf, sync::Arc};

use codeview_lsp::{Language, ServerState};
use codeview_model::RootId;
use codeview_persistence::ServerPreference;
use gpui_kit::Context;
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

use crate::app::{
    CodeView,
    managed_server::{Package, Stage},
    runtime::RootSession,
};

pub(super) mod sdk;
#[cfg(test)]
mod tests;
mod worker;

type Key = (Option<RootId>, Language);
pub(super) type SessionTarget = (
    RootId,
    PathBuf,
    Arc<crate::app::lsp_workspace::LspWorkspace>,
);

pub(super) enum ServerAction {
    Start,
    Stop,
    Restart,
    AutoStart(bool),
    Verify(PathBuf),
    Install(Package),
    ResetExecutable,
    Cancel,
}

#[derive(Clone, Copy)]
enum PreferenceChange {
    Executable,
    AutoStart,
}

impl ServerAction {
    const fn label(&self) -> &'static str {
        match self {
            Self::Start => "Start",
            Self::Stop => "Stop",
            Self::Restart => "Restart",
            Self::AutoStart(_) => "Change automatic start",
            Self::Verify(_) => "Verify executable",
            Self::Install(_) => "Install server",
            Self::ResetExecutable => "Use automatic server discovery",
            Self::Cancel => "Cancel",
        }
    }

    const fn preference_change(&self) -> Option<PreferenceChange> {
        match self {
            Self::Verify(_) | Self::Install(_) | Self::ResetExecutable => {
                Some(PreferenceChange::Executable)
            }
            Self::AutoStart(_) => Some(PreferenceChange::AutoStart),
            Self::Start | Self::Stop | Self::Restart | Self::Cancel => None,
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct ServerOperation {
    pub(crate) busy: bool,
    pub(crate) generation: u64,
    pub(crate) cancelled: bool,
}

#[derive(Clone, Debug)]
pub(super) struct ServerInfo {
    pub(crate) configured: bool,
    pub(crate) state: ServerState,
    pub(crate) executable: Option<PathBuf>,
    pub(crate) managed: Option<String>,
    pub(crate) auto_start: bool,
    pub(crate) stage: Option<Stage>,
    pub(crate) error: Option<String>,
    pub(crate) log: Vec<String>,

    pub(crate) operation: ServerOperation,
}

#[derive(Default)]
struct Control {
    profile: ServerPreference,
    discovered: Option<PathBuf>,
    generation: u64,
    pending: Option<Arc<CancellationToken>>,
    publication: Option<watch::Receiver<()>>,
    stage: Option<Stage>,
    error: Option<String>,
    log: Vec<String>,
    cancelled: bool,
}

impl Drop for Control {
    fn drop(&mut self) {
        if let Some(cancel) = &self.pending {
            cancel.cancel();
        }
    }
}

impl Control {
    fn owns(&self, action: &Arc<CancellationToken>) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|pending| Arc::ptr_eq(pending, action))
    }

    fn record(&mut self, message: String) {
        if self.log.len() == 100 {
            self.log.remove(0);
        }
        self.log.push(message);
    }

    fn finish(&mut self, outcome: Result<(), String>) {
        self.pending = None;
        self.publication = None;
        let stage = self.stage.take();
        self.error = None;
        match outcome {
            Ok(()) => self.record("OK".into()),
            Err(_) if self.cancelled => self.record("Cancelled".into()),
            Err(details) => {
                let message = match stage {
                    Some(Stage::Download)
                        if ["ENOTFOUND", "ECONNREFUSED", "ETIMEDOUT", "EAI_AGAIN"]
                            .iter()
                            .any(|code| details.contains(code)) =>
                    {
                        "Cannot reach the npm registry. Check your connection."
                    }
                    Some(Stage::Download) if details.contains("SHA-512") => {
                        "The downloaded package failed its integrity check."
                    }
                    _ => details.lines().next().unwrap_or("Language server failed"),
                };
                self.error = Some(message.to_owned());
                self.record(details);
            }
        }
    }

    fn apply_preference(
        &mut self,
        (change, profile): (PreferenceChange, &ServerPreference),
        state: Option<&ServerState>,
    ) {
        match change {
            PreferenceChange::Executable => {
                self.profile.executable.clone_from(&profile.executable);
                self.profile.managed.clone_from(&profile.managed);
                self.discovered = match state {
                    Some(ServerState::Ready { executable }) => Some(executable.clone()),
                    _ => None,
                };
            }
            PreferenceChange::AutoStart => self.profile.auto_start = profile.auto_start,
        }
    }
}

#[derive(Default)]
pub(super) struct ServerControls(BTreeMap<Key, Control>);

struct ServerRun<'a> {
    control: &'a mut Control,
    cancel: Arc<CancellationToken>,
    prerequisite: Option<watch::Receiver<()>>,
    published: Option<watch::Sender<()>>,
}

impl ServerControls {
    fn update_stage(
        &mut self,
        (key, cancel): (Key, &Arc<CancellationToken>),
        stage: Stage,
    ) -> bool {
        let Some(control) = self.0.get_mut(&key) else {
            return false;
        };
        if !control.owns(cancel) || control.stage == Some(stage) {
            return false;
        }
        control.stage = Some(stage);
        control.record(format!("{stage:?}"));
        true
    }

    fn begin(&mut self, key: Key, action: &ServerAction) -> Option<ServerRun<'_>> {
        let change = action.preference_change();
        let mut prerequisite = None;
        for (&other, control) in &self.0 {
            if other == key || other.1 != key.1 || control.pending.is_none() {
                continue;
            }
            if change.is_some() {
                return None;
            }
            if let Some(publication) = &control.publication {
                prerequisite = Some(publication.clone());
            }
        }
        let control = self.0.entry(key).or_default();
        if matches!(action, ServerAction::Cancel) {
            if control.stage.is_some()
                && let Some(cancel) = &control.pending
            {
                cancel.cancel();
            }
            return None;
        }
        if control.pending.is_some() {
            return None;
        }
        let cancel = Arc::new(CancellationToken::new());
        control.generation = control.generation.wrapping_add(1);
        control.pending = Some(Arc::clone(&cancel));
        control.cancelled = false;
        control.error = None;
        control.record(action.label().into());
        control.stage = matches!(action, ServerAction::Install(_)).then_some(Stage::Download);
        let published = change.map(|_| {
            let (sender, receiver) = watch::channel(());
            control.publication = Some(receiver);
            sender
        });
        Some(ServerRun {
            control,
            cancel,
            prerequisite,
            published,
        })
    }

    pub(crate) fn attach(&mut self, session: &mut RootSession) {
        let profiles = std::mem::take(&mut session.profiles);
        self.load(
            (session.coordinator.root().id(), profiles),
            &session.servers,
        );
    }

    pub(crate) fn load(
        &mut self,
        (id, profiles): (RootId, BTreeMap<Language, ServerPreference>),
        servers: &BTreeMap<Language, ServerState>,
    ) {
        for (language, profile) in profiles {
            let mut control = Control::default();
            control.profile = profile;
            if let Some(ServerState::Ready { executable }) = servers.get(&language) {
                control.discovered = Some(executable.clone());
            }
            self.0.insert((Some(id), language), control);
        }
    }

    pub(crate) fn remove(&mut self, id: RootId) {
        self.0.retain(|(root, _), _| *root != Some(id));
    }

    pub(crate) fn generation(&self, (root, language): (RootId, Language)) -> u64 {
        let key = (Some(root), language);
        self.0.get(&key).map_or(0, |control| control.generation)
    }

    fn selection_error(&self, key: Key, running: bool) -> Option<&'static str> {
        let control = self.0.get(&key)?;
        if control.pending.is_some() {
            return Some("Wait for the language server operation to finish");
        }
        (!running && !control.profile.auto_start).then_some("Start the language server in Settings")
    }
}

impl CodeView {
    pub(crate) fn selection_server_error(&self, key: (RootId, Language)) -> Option<&'static str> {
        let running = matches!(
            self.servers_for(key.0)
                .and_then(|servers| servers.get(&key.1)),
            Some(ServerState::Running)
        );
        self.roots
            .controls
            .selection_error((Some(key.0), key.1), running)
    }

    pub(super) fn server_info(
        &self,
        root: impl Into<Option<RootId>>,
        language: Language,
    ) -> ServerInfo {
        let root = root.into();
        let fallback = Control::default();
        let control = self
            .roots
            .controls
            .0
            .get(&(root, language))
            .unwrap_or(&fallback);
        let state = root
            .map_or_else(
                || {
                    self.servers.get(&language).cloned().or_else(|| {
                        control
                            .profile
                            .executable
                            .as_ref()
                            .map(|executable| ServerState::Ready {
                                executable: executable.clone(),
                            })
                    })
                },
                |root| {
                    self.servers_for(root)
                        .and_then(|servers| servers.get(&language))
                        .cloned()
                },
            )
            .unwrap_or(ServerState::NotInstalled);
        ServerInfo {
            configured: control.profile.executable.is_some(),
            state,
            executable: control
                .profile
                .executable
                .clone()
                .or_else(|| control.discovered.clone()),
            managed: control.profile.managed.clone(),
            auto_start: control.profile.auto_start,
            stage: control.stage,
            error: control.error.clone(),
            log: control.log.clone(),
            operation: ServerOperation {
                busy: control.pending.is_some(),
                generation: control.generation,
                cancelled: control.cancelled,
            },
        }
    }

    pub(super) fn server_targets(&self) -> Vec<SessionTarget> {
        self.settings.as_ref().map_or_else(Vec::new, |settings| {
            settings
                .roots()
                .iter()
                .filter_map(|root| {
                    Some((root.id(), root.path().to_owned(), self.lsp_for(root.id())?))
                })
                .collect()
        })
    }

    pub(super) fn load_global_server_controls(
        &mut self,
        mut saved: BTreeMap<String, ServerPreference>,
    ) {
        for language in crate::app::runtime::LANGUAGES {
            let control = self.roots.controls.0.entry((None, language)).or_default();
            if control.generation == 0 {
                control.profile = saved.remove(language.lsp_id()).unwrap_or_default();
            }
        }
    }

    pub(super) fn server_action(
        &mut self,
        ((root, language), action): ((impl Into<Option<RootId>>, Language), ServerAction),
        cx: &mut Context<'_, Self>,
    ) {
        let key = (root.into(), language);
        let lsp = key.0.and_then(|id| self.lsp_for(id));
        if key.0.is_some() && lsp.is_none() {
            return;
        }
        let project = key
            .0
            .and_then(|id| self.coordinator_for(id))
            .map(|coordinator| coordinator.root().path().to_owned());
        let change = action.preference_change();
        let peers = if matches!(change, Some(PreferenceChange::Executable)) {
            self.server_targets()
                .into_iter()
                .filter(|(root, _, _)| Some(*root) != key.0)
                .collect()
        } else {
            Vec::new()
        };
        let Some(ServerRun {
            control,
            cancel,
            prerequisite,
            published,
        }) = self.roots.controls.begin(key, &action)
        else {
            return;
        };
        let generation = control.generation;
        let (progress, mut stages) = watch::channel(Stage::Download);
        let installing = control.stage.is_some();
        let directories = self.runtime.directories();
        let csharp = (language == Language::CSharp).then(|| sdk::profile_writes(&directories, cx));
        let operation = worker::Operation {
            lsp: lsp.clone(),
            project,
            peers,
            directories,
            language: key.1,
            profile: control.profile.clone(),
            cancel: cancel.as_ref().clone(),
            progress,
        };
        cx.notify();
        let worker = match self.runtime.spawn(async move {
            // Локальный запуск ждёт применения глобального профиля и снимка состояний.
            if let Some(mut prerequisite) = prerequisite {
                while prerequisite.changed().await.is_ok() {}
            }
            let _guard = match &csharp {
                Some(writes) => Some(writes.lock().await),
                None => None,
            };
            operation.run(action).await
        }) {
            Ok(worker) => worker,
            Err(error) => return control.finish(Err(error)),
        };
        cx.spawn(async move |owner, cx| {
            if installing {
                while stages.changed().await.is_ok() {
                    let stage = *stages.borrow_and_update();
                    if owner
                        .update(cx, |view, cx| {
                            if view.roots.controls.update_stage((key, &cancel), stage) {
                                cx.notify();
                            }
                        })
                        .is_err()
                    {
                        return;
                    }
                }
            }
            let result = worker.await;
            if let Err(error) = owner.update(cx, |view, cx| {
                if !view
                    .roots
                    .controls
                    .0
                    .get(&key)
                    .is_some_and(|control| control.owns(&cancel))
                {
                    return;
                }
                if let Some(root) = key.0
                    && !view
                        .lsp_for(root)
                        .zip(lsp.as_ref())
                        .is_some_and(|(active, lsp)| Arc::ptr_eq(&active, lsp))
                {
                    return;
                }
                if view.finish_server_action((key, generation, change), result) {
                    cx.notify();
                }
            }) {
                tracing::debug!(%error, "Окно закрыто до завершения операции LSP");
            }
            drop(published);
        })
        .detach();
    }

    fn finish_server_action(
        &mut self,
        (key, generation, change): (Key, u64, Option<PreferenceChange>),
        result: Result<worker::Report, tokio::task::JoinError>,
    ) -> bool {
        let Some(control) = self.roots.controls.0.get_mut(&key) else {
            return false;
        };
        if control.generation != generation {
            return false;
        }
        let report = match result {
            Ok(report) => report,
            Err(error) => {
                control.finish(Err(error.to_string()));
                return true;
            }
        };
        let change = change.filter(|_| report.status.is_ok());
        if let Some(change) = change {
            control.apply_preference((change, &report.profile), Some(&report.state));
        }
        control.cancelled = report.cancelled;
        control.finish(report.status);
        if let Some(servers) = key.0.and_then(|root| self.servers_for_mut(root)) {
            servers.insert(key.1, report.state);
        }
        if let Some(change) = change {
            let peer_states = report
                .updated_peers
                .into_iter()
                .filter_map(|(root, (lsp, state))| {
                    let active = self.lsp_for(root)?;
                    Arc::ptr_eq(&active, &lsp).then_some((root, state))
                })
                .collect();
            self.apply_global_server_change((key, change), (&report.profile, peer_states));
        }
        true
    }

    fn apply_global_server_change(
        &mut self,
        (key, change): (Key, PreferenceChange),
        (profile, peer_states): (&ServerPreference, BTreeMap<RootId, ServerState>),
    ) {
        for (&(root, language), control) in &mut self.roots.controls.0 {
            if (root, language) == key || language != key.1 {
                continue;
            }
            control.apply_preference(
                (change, profile),
                root.and_then(|root| peer_states.get(&root)),
            );
        }
        for (root, state) in peer_states {
            if let Some(servers) = self.servers_for_mut(root) {
                servers.insert(key.1, state);
            }
        }
    }
}
