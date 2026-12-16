use std::{env, path::Path, process::Stdio, time::Duration};

use anyhow::{Context as _, Result, bail};
use rustix::process::{Pid, Signal, kill_process_group};
use tokio::{fs, io::AsyncReadExt as _, process::Command};
use tokio_util::sync::CancellationToken;

const TIMEOUT: Duration = Duration::from_secs(180);

pub(super) async fn isolated(
    program: &Path,
    staging: &Path,
    preferred: Option<&Path>,
) -> Result<Command> {
    let path = codeview_lsp::server_path(preferred).await;
    let search = env::split_paths(&path).filter(|dir| !dir.ends_with("node_modules/.bin"));
    let mut command = Command::new(program);
    command
        .current_dir(staging)
        .env_clear()
        .env("PATH", env::join_paths(search)?)
        .env("HOME", staging)
        .env("TMPDIR", staging);
    Ok(command)
}

pub(super) async fn run(
    mut command: Command,
    staging: &Path,
    cancel: &CancellationToken,
) -> Result<()> {
    let name = command
        .as_std()
        .get_program()
        .to_string_lossy()
        .into_owned();
    let stderr = staging.join("install.log");
    let log = fs::File::create(&stderr).await?.into_std().await;
    let mut child = command
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log)
        .process_group(0)
        .kill_on_drop(true)
        .spawn()
        .with_context(|| format!("Cannot start {name}. Check that it is installed."))?;

    let pid = child.id().context("Нет PID процесса установки")?;
    let mut group = ProcessGroup(Pid::from_raw(i32::try_from(pid)?));
    let reason = tokio::select! {
        biased;
        () = cancel.cancelled() => "Установка отменена",
        () = tokio::time::sleep(TIMEOUT) => "Истекло время ожидания установки",
        status = child.wait() => {
            let status = status?;
            group.0 = None;
            if status.success() {
                return Ok(());
            }
            let mut bytes = Vec::new();
            fs::File::open(stderr).await?.take(4096).read_to_end(&mut bytes).await?;
            bail!("{name} ({status}): {}", String::from_utf8_lossy(&bytes).trim());
        }
    };
    group.kill()?;
    child.wait().await?;
    bail!(reason)
}

// При сбросе future завершаем всю группу до того, как Tokio освободит PID.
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
            tracing::warn!(%error, "Не удалось остановить группу процессов установки");
        }
    }
}
