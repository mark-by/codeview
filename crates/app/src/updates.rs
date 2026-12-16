mod client;
mod install;
mod preferences;
mod toolbar;

use std::path::PathBuf;

use gpui_kit::{App, AppContext as _, Context};

use crate::CodeView;
use client::{Client, Release, Transfer};

#[derive(Default)]
pub(super) struct Updates {
    phase: Phase,
    open: bool,
}

#[derive(Default)]
enum Phase {
    #[default]
    Idle,
    Checking,
    Current,
    CheckFailed(&'static str),
    Available(Release),
    Installing(String, Transfer),
    Failed(Release, Failure),
    Ready(String, PathBuf),
}

#[derive(Clone, Copy)]
enum Failure {
    Download,
    Install,
}

impl Phase {
    const fn can_check(&self) -> bool {
        matches!(
            self,
            Self::Idle
                | Self::CheckFailed(_)
                | Self::Current
                | Self::Available(_)
                | Self::Failed(..)
        )
    }
}

impl CodeView {
    fn automatic_updates(&self) -> bool {
        self.preferences.automatic_updates.unwrap_or(true)
    }

    pub(super) fn check_updates_at_startup(&mut self, cx: &mut Context<'_, Self>) {
        if !self.automatic_updates() {
            return;
        }
        if let Some(client) = Client::configured() {
            self.check_updates(Some(client), cx);
        }
    }

    fn check_updates(&mut self, client: Option<Client>, cx: &mut Context<'_, Self>) {
        if !self.preferences_ready || !self.updates.phase.can_check() {
            return;
        }
        self.updates.open = false;
        let Some(client) = client else {
            self.updates.phase = Phase::CheckFailed("Updates aren’t configured for this build.");
            cx.notify();
            return;
        };
        self.updates.phase = Phase::Checking;
        cx.notify();
        let request = cx.background_spawn(async move { client.check() });
        cx.spawn(async move |owner, cx| {
            let result = request.await;
            if let Err(error) = owner.update(cx, |view, cx| match result {
                Ok(release) => {
                    view.updates.phase = release.map_or(Phase::Current, Phase::Available);
                    view.preferences.updates_checked_at = Some(jiff::Timestamp::now().as_second());
                    view.save_preferences(cx);
                }
                Err(error) => {
                    tracing::warn!(%error, "Не удалось проверить обновления");
                    view.updates.phase = Phase::CheckFailed("Can’t reach the update server.");
                    cx.notify();
                }
            }) {
                tracing::debug!(%error, "Окно закрыто до завершения проверки");
            }
        })
        .detach();
    }

    fn install_update(&mut self, cx: &mut Context<'_, Self>) {
        let (Phase::Available(release) | Phase::Failed(release, _)) = &self.updates.phase else {
            return;
        };
        let release = release.clone();
        self.updates.phase = Phase::Installing(
            release.version.to_string(),
            Transfer {
                received: 0,
                total: release.size,
            },
        );
        cx.notify();
        let (progress, mut events) = tokio::sync::watch::channel(None);
        let work = cx.background_spawn(async move {
            let result = download_and_install(&release, &progress);
            (release, result)
        });
        cx.spawn(async move |owner, cx| {
            while events.changed().await.is_ok() {
                let Some(transfer) = *events.borrow_and_update() else {
                    continue;
                };
                if owner
                    .update(cx, |view, cx| {
                        if let Phase::Installing(_, current) = &mut view.updates.phase {
                            *current = transfer;
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    return;
                }
            }
            let (release, result) = work.await;
            if let Err(error) = owner.update(cx, |view, cx| {
                view.updates.phase = match result {
                    Ok(path) => Phase::Ready(release.version.to_string(), path),
                    Err(failure) => Phase::Failed(release, failure),
                };
                cx.notify();
            }) {
                tracing::debug!(%error, "Окно закрыто до завершения установки");
            }
        })
        .detach();
    }

    fn restart_updated(&self, cx: &mut App) {
        if let Phase::Ready(_, bundle) = &self.updates.phase {
            cx.set_restart_path(bundle.clone());
            cx.restart();
        }
    }
}

fn download_and_install(
    release: &Release,
    events: &tokio::sync::watch::Sender<Option<Transfer>>,
) -> Result<PathBuf, Failure> {
    let mut last = None;
    let package = release
        .download(|progress| {
            let value = progress
                .percent()
                .map_or_else(|| progress.received >> 20, u64::from);
            if last != Some(value) {
                last = Some(value);
                events.send_replace(Some(progress));
            }
        })
        .map_err(|error| {
            tracing::warn!(%error, "Не удалось загрузить или проверить обновление");
            Failure::Download
        })?;
    install::replace(package).map_err(|error| {
        tracing::warn!(%error, "Не удалось заменить приложение");
        Failure::Install
    })
}
