use std::{
    collections::BTreeSet,
    ffi::OsStr,
    path::{Path, PathBuf},
};

use tempfile::TempDir;
use tokio::process::Command;

use super::{LaunchProfile, LspError, root::RootEntry};

#[cfg(target_os = "macos")]
mod projects;

pub(super) struct Launch {
    pub(super) command: Command,
    pub(super) scratch: TempDir,
    pub(super) manifests: BTreeSet<PathBuf>,
}

pub(super) async fn command(
    profile: &LaunchProfile,
    (root, cache): (&RootEntry, Option<&Path>),
    path: &OsStr,
) -> Result<Launch, LspError> {
    #[cfg(target_os = "macos")]
    {
        use std::fmt::Write as _;

        const PROFILE: &str = r#"
            (version 1)
            (allow default)
            (deny file-write*)
            (allow file-write* (subpath (param "SCRATCH")) (literal "/dev/null")
                (subpath (param "REGISTRY"))
                (subpath (param "GIT"))
                (literal (param "LOCK"))
                (literal (param "MUTATE"))
                (literal (param "GLOBAL"))
                (literal (param "JOURNAL")))
            (deny file-write* (subpath (param "ROOT")))
        "#;
        const SANDBOX: &str = "/usr/bin/sandbox-exec";

        let cache = cache
            .filter(|path| path.is_absolute())
            .ok_or_else(|| unavailable("an absolute temporary directory is required"))?;
        let cache = tokio::fs::canonicalize(cache).await.map_err(unavailable)?;
        if cache.starts_with(root.path()) {
            return Err(unavailable("temporary directory is inside the workspace"));
        }
        let home = cargo_home(root.path()).await?;
        let projects = projects::discover(root.path(), path, &home).await?;
        let scratch = tokio::task::spawn_blocking(move || tempfile::tempdir_in(cache))
            .await
            .map_err(unavailable)?
            .map_err(unavailable)?;
        let writable = scratch.path();
        let parameter = |key: &str, path: &Path| {
            let mut value = std::ffi::OsString::from(key);
            value.push(path);
            value
        };
        let mut command = Command::new(SANDBOX);
        let mut policy = PROFILE.to_owned();
        for (index, target) in projects.outputs.iter().enumerate() {
            let key = format!("TARGET{index}");
            command.arg("-D").arg(parameter(&format!("{key}="), target));
            writeln!(policy, "(allow file-write* (subpath (param \"{key}\")))")
                .map_err(unavailable)?;
        }
        for (key, path) in [
            ("SCRATCH=", writable),
            ("ROOT=", root.path()),
            ("REGISTRY=", &home.join("registry")),
            ("GIT=", &home.join("git")),
            ("LOCK=", &home.join(".package-cache")),
            ("MUTATE=", &home.join(".package-cache-mutate")),
            ("GLOBAL=", &home.join(".global-cache")),
            ("JOURNAL=", &home.join(".global-cache-journal")),
        ] {
            command.arg("-D").arg(parameter(key, path));
        }
        command
            .arg("-p")
            .arg(policy)
            .arg(profile.program())
            .env("CARGO_HOME", home)
            .env("TMPDIR", writable);
        Ok(Launch {
            command,
            scratch,
            manifests: projects.manifests,
        })
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (profile, root, cache, path);
        Err(unavailable("this platform has no CodeView Rust sandbox"))
    }
}

#[cfg(target_os = "macos")]
async fn cargo_home(root: &Path) -> Result<std::path::PathBuf, LspError> {
    use std::{env, path::PathBuf};

    let home = env::var_os("CARGO_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|path| PathBuf::from(path).join(".cargo")))
        .filter(|path| path.is_absolute())
        .ok_or_else(|| unavailable("Cargo home must be absolute"))?;
    if !tokio::fs::try_exists(&home).await.map_err(unavailable)? {
        let parent = home
            .parent()
            .ok_or_else(|| unavailable("invalid Cargo home"))?;
        let parent = tokio::fs::canonicalize(parent).await.map_err(unavailable)?;
        if parent.starts_with(root) {
            return Err(unavailable("Cargo home is inside the workspace"));
        }
        tokio::fs::create_dir_all(&home)
            .await
            .map_err(unavailable)?;
    }
    let home = tokio::fs::canonicalize(home).await.map_err(unavailable)?;
    if home.starts_with(root) {
        return Err(unavailable("Cargo home is inside the workspace"));
    }
    Ok(home)
}

pub(super) fn unavailable(reason: impl std::fmt::Display) -> LspError {
    LspError::RustSandboxUnavailable {
        reason: reason.to_string(),
    }
}
