use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Context as _, Result, ensure};
use codeview_persistence::{AppDirectories, WorkspaceStore};
use tokio::process::Command;

#[derive(Clone, Debug)]
pub(in crate::app) struct Dotnet {
    pub(crate) path: PathBuf,
    pub(crate) version: String,
}

impl Dotnet {
    pub(crate) const PREFERENCE: &'static str = "csharp:dotnet";

    pub(crate) async fn select(directories: &AppDirectories, path: &Path) -> Result<Self> {
        let sdk = Self::detect(Some(path)).await?;
        WorkspaceStore::open(directories)?
            .save_server_executable(Self::PREFERENCE, Some((&sdk.path, None)))?;
        Ok(sdk)
    }

    pub(crate) async fn detect(selected: Option<&Path>) -> Result<Self> {
        let search = codeview_lsp::server_path(None).await;
        let path = codeview_lsp::dotnet_host(&search, selected).await?;
        let mut command = Command::new(&path);
        command
            .arg("--list-sdks")
            .env("PATH", search)
            .kill_on_drop(true);
        let output = tokio::time::timeout(Duration::from_secs(8), command.output())
            .await
            .context("dotnet did not respond.")?
            .context("Cannot start dotnet. Locate dotnet or install the .NET SDK.")?;
        ensure!(
            output.status.success(),
            "dotnet --list-sdks failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let version = std::str::from_utf8(&output.stdout)?
            .lines()
            .rev()
            .filter_map(|line| line.split_once(" ["))
            .map(|(version, _)| version)
            .find(|version| version.starts_with(|c: char| c.is_ascii_digit()))
            .context("No .NET SDK found. Install the .NET SDK or locate dotnet.")?;
        Ok(Self {
            path,
            version: version.to_owned(),
        })
    }
}
