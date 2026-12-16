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

mod worker;

type Key = (RootId, Language);

pub(super) enum ServerAction {
    Start,
    Stop,
    Restart,
    AutoStart(bool),
    Verify(PathBuf),
    Install(Package),
    Cancel,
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
            Self::Cancel => "Cancel",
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
    pending: Option<CancellationToken>,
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
    fn record(&mut self, message: String) {
        if self.log.len() == 100 {
            self.log.remove(0);
        }
        self.log.push(message);
    }

    fn finish(&mut self, outcome: Result<(), String>) {
        self.pending = None;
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
}

#[derive(Default)]
pub(super) struct ServerControls(BTreeMap<Key, Control>);

impl ServerControls {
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
            self.0.insert((id, language), control);
        }
    }

    pub(crate) fn remove(&mut self, id: RootId) {
        self.0.retain(|(root, _), _| *root != id);
    }

    pub(crate) fn generation(&self, key: Key) -> u64 {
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
    pub(crate) fn selection_server_error(&self, key: Key) -> Option<&'static str> {
        let running = matches!(
            self.servers_for(key.0)
                .and_then(|servers| servers.get(&key.1)),
            Some(ServerState::Running)
        );
        self.roots.controls.selection_error(key, running)
    }

    pub(super) fn server_info(&self, root: RootId, language: Language) -> ServerInfo {
        let state = self
            .servers_for(root)
            .and_then(|servers| servers.get(&language))
            .cloned()
            .unwrap_or(ServerState::NotInstalled);
        let fallback = Control::default();
        let control = self
            .roots
            .controls
            .0
            .get(&(root, language))
            .unwrap_or(&fallback);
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

    pub(super) fn server_action(
        &mut self,
        (key, action): (Key, ServerAction),
        cx: &mut Context<'_, Self>,
    ) {
        self.server_action_with_sdk((key, action, None), cx);
    }

    pub(super) fn server_action_with_sdk(
        &mut self,
        (key, action, dotnet): (Key, ServerAction, Option<PathBuf>),
        cx: &mut Context<'_, Self>,
    ) {
        let Some(lsp) = self.lsp_for(key.0) else {
            return;
        };
        let Some(project) = self
            .coordinator_for(key.0)
            .map(|c| c.root().path().to_owned())
        else {
            return;
        };
        let control = self.roots.controls.0.entry(key).or_default();
        if let Some(cancel) = &control.pending {
            if matches!(action, ServerAction::Cancel) && control.stage.is_some() {
                cancel.cancel();
            }
            return;
        }
        if matches!(action, ServerAction::Cancel) {
            return;
        }
        let cancel = CancellationToken::new();
        control.generation = control.generation.wrapping_add(1);
        let generation = control.generation;
        control.pending = Some(cancel.clone());
        control.cancelled = false;
        control.error = None;
        control.record(action.label().into());
        let (progress, mut stages) = watch::channel(Stage::Download);
        let installing = matches!(action, ServerAction::Install(_));
        control.stage = installing.then_some(Stage::Download);
        let operation = worker::Operation {
            dotnet,
            lsp: Arc::clone(&lsp),
            project,
            directories: self.runtime.directories(),
            language: key.1,
            profile: control.profile.clone(),
            cancel,
            progress,
        };
        cx.notify();
        let worker = match self.runtime.spawn(operation.run(action)) {
            Ok(worker) => worker,
            Err(error) => return control.finish(Err(error)),
        };
        cx.spawn(async move |owner, cx| {
            if installing {
                while stages.changed().await.is_ok() {
                    let stage = *stages.borrow_and_update();
                    if owner
                        .update(cx, |view, cx| {
                            if let Some(control) = view.roots.controls.0.get_mut(&key)
                                && control.generation == generation
                                && control.pending.is_some()
                                && control.stage != Some(stage)
                            {
                                control.stage = Some(stage);
                                control.record(format!("{stage:?}"));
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
                    .lsp_for(key.0)
                    .is_some_and(|active| Arc::ptr_eq(&active, &lsp))
                {
                    return;
                }
                let Some(control) = view.roots.controls.0.get_mut(&key) else {
                    return;
                };
                if control.generation != generation {
                    return;
                }
                match result {
                    Err(error) => control.finish(Err(error.to_string())),
                    Ok(report) => {
                        control.profile = report.profile;
                        control.cancelled = report.cancelled;
                        control.finish(report.status);
                        if let Some(servers) = view.servers_for_mut(key.0) {
                            servers.insert(key.1, report.state);
                        }
                    }
                }
                cx.notify();
            }) {
                tracing::debug!(%error, "Окно закрыто до завершения операции LSP");
            }
        })
        .detach();
    }
}
