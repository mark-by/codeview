use std::path::Path;

use tempfile::TempDir;
use tokio::process::Command;

use super::{LaunchProfile, LspError, root::RootEntry};

pub(super) async fn command(
    profile: &LaunchProfile,
    root: &RootEntry,
    cache: Option<&Path>,
) -> Result<(Command, Option<TempDir>), LspError> {
    #[cfg(target_os = "macos")]
    {
        use std::path::PathBuf;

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
            (allow file-write* (subpath (param "TARGET")))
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
        let target = root.path().join("target");
        prepare_target(root.path(), &target).await?;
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
        let mut command = Command::new(PathBuf::from(SANDBOX));
        for (key, path) in [
            ("SCRATCH=", writable),
            ("ROOT=", root.path()),
            ("TARGET=", &target),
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
            .arg(PROFILE)
            .arg(profile.program())
            .env("CARGO_HOME", home)
            .env("TMPDIR", writable);
        Ok((command, Some(scratch)))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let (_profile, _root, _cache) = (profile, root, cache);
        Err(unavailable("this platform has no CodeView Rust sandbox"))
    }
}

#[cfg(target_os = "macos")]
async fn prepare_target(root: &Path, target: &Path) -> Result<(), LspError> {
    use tokio::fs;

    // При первом запуске Cargo создаёт временный каталог рядом с target.
    // Создаём только сам target, не разрешая запись в корень проекта.
    if fs::try_exists(root.join("Cargo.toml"))
        .await
        .map_err(unavailable)?
    {
        fs::create_dir_all(target).await.map_err(unavailable)?;
    }
    if fs::symlink_metadata(target)
        .await
        .is_ok_and(|entry| entry.is_symlink())
    {
        return Err(unavailable("Cargo target directory must not be a symlink"));
    }
    Ok(())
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
