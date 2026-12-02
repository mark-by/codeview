use std::path::Path;

use tokio::process::Command;

use crate::{LaunchProfile, LspError, root::RootEntry};

pub(crate) async fn command(
    profile: &LaunchProfile,
    root: &RootEntry,
    cache: Option<&Path>,
) -> Result<Command, LspError> {
    #[cfg(target_os = "macos")]
    {
        use std::{io::ErrorKind, path::PathBuf};

        const PROFILE: &str = r#"
            (version 1)
            (allow default)
            (deny file-write*)
            (allow file-write* (subpath (param "CACHE")) (literal "/dev/null"))
            (deny file-write* (subpath (param "ROOT")))
        "#;
        const SANDBOX: &str = "/usr/bin/sandbox-exec";

        let cache = cache
            .filter(|path| path.is_absolute())
            .ok_or_else(|| unavailable("an absolute application cache directory is required"))?;
        let cache = tokio::fs::canonicalize(cache).await.map_err(unavailable)?;
        if cache.starts_with(root.path()) {
            return Err(unavailable("application cache is inside the workspace"));
        }
        let writable = cache.join(format!("rust-lsp-{}", root.id().as_uuid()));
        if root.path().starts_with(&writable) {
            return Err(unavailable("workspace is inside the Rust LSP cache"));
        }
        match tokio::fs::create_dir(&writable).await {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => return Err(unavailable(error)),
        }
        let metadata = tokio::fs::symlink_metadata(&writable)
            .await
            .map_err(unavailable)?;
        if !metadata.is_dir() {
            return Err(unavailable(
                "Rust LSP cache must be a directory, not a symlink",
            ));
        }
        let parameter = |key: &str, path: &Path| {
            let mut value = std::ffi::OsString::from(key);
            value.push(path);
            value
        };
        let mut command = Command::new(PathBuf::from(SANDBOX));
        command
            .arg("-D")
            .arg(parameter("CACHE=", &writable))
            .arg("-D")
            .arg(parameter("ROOT=", root.path()))
            .arg("-p")
            .arg(PROFILE)
            .arg(profile.program())
            .env("CARGO_TARGET_DIR", writable.join("target"))
            .env("CARGO_BUILD_BUILD_DIR", writable.join("build"))
            .env("TMPDIR", &writable);
        Ok(command)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let (_profile, _root, _cache) = (profile, root, cache);
        Err(unavailable(
            "this platform has no CodeView read-only Rust sandbox",
        ))
    }
}

pub(crate) fn unavailable(reason: impl std::fmt::Display) -> LspError {
    LspError::RustSandboxUnavailable {
        reason: reason.to_string(),
    }
}
