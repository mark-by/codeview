use std::{env, path::Path, process::Stdio, time::Duration};

use anyhow::{Context as _, Result, bail};
use rustix::process::{Pid, Signal, kill_process_group};
use tokio::{fs, io::AsyncReadExt as _, process::Command};

use super::Installer;

const TIMEOUT: Duration = Duration::from_secs(180);

impl Installer<'_> {
    pub(super) async fn npm(&self, staging: &Path, args: &[&str]) -> Result<()> {
        self.check_cancelled()?;
        let path = env::var_os("PATH").context("Не задан PATH для npm")?;
        let search = env::split_paths(&path)
            .filter(|dir| dir.is_absolute() && !dir.ends_with("node_modules/.bin"));
        let stderr = staging.join("npm.stderr");
        let log = fs::File::create(&stderr).await?.into_std().await;
        let mut child = Command::new(self.npm)
            .current_dir(staging)
            .env_clear()
            .env("PATH", env::join_paths(search)?)
            .env("HOME", staging)
            .env("TMPDIR", staging)
            .env("NPM_CONFIG_USERCONFIG", staging.join("user.npmrc"))
            .env("NPM_CONFIG_GLOBALCONFIG", staging.join("global.npmrc"))
            .env("NPM_CONFIG_CACHE", staging.join("cache"))
            .args(args)
            .args([
                "--ignore-scripts",
                "--no-audit",
                "--no-fund",
                "--no-update-notifier",
                "--registry=https://registry.npmjs.org/",
                "--prefix",
            ])
            .arg(staging)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(log)
            .process_group(0)
            .kill_on_drop(true)
            .spawn()
            .context("Не удалось запустить npm")?;

        let pid = child.id().context("Нет PID процесса npm")?;
        let mut group = ProcessGroup(Pid::from_raw(i32::try_from(pid)?));
        let reason = tokio::select! {
            biased;
            () = self.cancel.cancelled() => "Установка отменена",
            () = tokio::time::sleep(TIMEOUT) => "Истекло время ожидания npm",
            status = child.wait() => {
                let status = status?;
                group.0 = None;
                if status.success() {
                    return Ok(());
                }
                let mut bytes = Vec::new();
                fs::File::open(stderr).await?.take(4096).read_to_end(&mut bytes).await?;
                bail!("npm ({status}): {}", String::from_utf8_lossy(&bytes).trim());
            }
        };
        group.kill()?;
        child.wait().await?;
        bail!(reason)
    }
}

// При сбросе future завершаем всю группу до того, как Tokio освободит PID npm.
struct ProcessGroup(Option<Pid>);

impl ProcessGroup {
    fn kill(&mut self) -> rustix::io::Result<()> {
        if let Some(pid) = self.0.take() {
            kill_process_group(pid, Signal::KILL)?;
        }
        Ok(())
    }
}

impl Drop for ProcessGroup {
    fn drop(&mut self) {
        if let Err(error) = self.kill() {
            tracing::warn!(%error, "Не удалось остановить группу процессов npm");
        }
    }
}
