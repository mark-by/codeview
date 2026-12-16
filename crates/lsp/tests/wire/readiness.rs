use std::time::Duration;

use codeview_lsp::{Language, LspError, RequestError, ServerState};

use super::support::Fixture;

#[cfg(target_os = "macos")]
#[tokio::test]
async fn rust_server_never_runs_with_cache_inside_workspace()
-> Result<(), Box<dyn std::error::Error>> {
    use codeview_lsp::{LaunchProfile, LspClient};
    use std::path::PathBuf;

    let fixture = Fixture::new("full").await?;
    let marker = fixture.root.join("Cargo.lock");
    let profile = LaunchProfile::new(
        Language::Rust,
        PathBuf::from("/usr/bin/touch"),
        vec![marker.to_string_lossy().into_owned()],
    )?;
    let client = LspClient::new()
        .with_cache_dir(fixture.root.clone())
        .with_profile(profile);
    client
        .register_root(fixture.root_id, fixture.root.clone())
        .await?;
    assert!(matches!(
        client.connect(fixture.root_id, Language::Rust).await,
        Err(LspError::RustSandboxUnavailable { .. })
    ));
    assert!(!marker.exists());
    Ok(())
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn rust_server_rejects_redirected_target() -> Result<(), Box<dyn std::error::Error>> {
    let fixture = Fixture::new("full").await?;
    let outside = tempfile::tempdir()?;
    std::os::unix::fs::symlink(outside.path(), fixture.root.join("target"))?;
    assert!(matches!(
        fixture
            .client
            .connect(fixture.root_id, Language::Rust)
            .await,
        Err(LspError::RustSandboxUnavailable { .. })
    ));
    assert!(outside.path().read_dir()?.next().is_none());
    Ok(())
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn rust_sandbox_restricts_descendant_writes() -> Result<(), Box<dyn std::error::Error>> {
    use std::{env, fs, process::Command};

    if env::var_os("CODEVIEW_CARGO_FIXTURE").is_none() {
        let storage = tempfile::tempdir()?;
        let home = storage.path().join("cargo");
        let status = Command::new(env::current_exe()?)
            .arg("--exact")
            .arg("wire::readiness::rust_sandbox_restricts_descendant_writes")
            .env("CODEVIEW_CARGO_FIXTURE", "1")
            .env("HOME", storage.path())
            .env("CARGO_HOME", &home)
            .env_remove("CARGO_TARGET_DIR")
            .status()?;
        assert!(status.success());
        assert!(home.join("registry/src/allocator-api2-0.2.21").is_dir());
        assert!(!home.join("config.toml").exists());
        return Ok(());
    }

    let fixture = Fixture::new("sandbox-probe").await?;
    let session = fixture
        .client
        .connect(fixture.root_id, Language::Rust)
        .await?;
    let artifact = fixture.root.join("target/descendant-probe");
    assert!(artifact.is_file());
    fixture
        .client
        .shutdown(fixture.root_id, Language::Rust)
        .await?;
    assert!(!fixture.root.join("Cargo.lock").exists());
    assert!(!fixture.root.join("Cargo.toml").exists());
    assert!(artifact.is_file());
    assert!(
        fs::read_dir(&fixture.cache)?
            .all(|entry| entry.is_ok_and(|e| e.path() == fixture.root || e.path().is_file()))
    );
    drop(session);
    Ok(())
}

#[tokio::test]
async fn rust_analyzer_connects_after_quiescent_status() -> Result<(), Box<dyn std::error::Error>> {
    let fixture = Fixture::new("ready").await?;
    tokio::time::timeout(
        Duration::from_secs(5),
        fixture.client.connect(fixture.root_id, Language::Rust),
    )
    .await??;
    fixture
        .client
        .shutdown(fixture.root_id, Language::Rust)
        .await?;
    Ok(())
}

#[tokio::test]
async fn rust_analyzer_disconnects_before_workspace_is_ready()
-> Result<(), Box<dyn std::error::Error>> {
    let fixture = Fixture::new("closed-during-load").await?;
    let result = tokio::time::timeout(
        Duration::from_secs(5),
        fixture.client.connect(fixture.root_id, Language::Rust),
    )
    .await?;
    assert!(matches!(
        result,
        Err(LspError::Request(RequestError::Closed))
    ));
    assert!(matches!(
        fixture.client.state(fixture.root_id, Language::Rust).await,
        Ok(ServerState::Failed { .. })
    ));
    Ok(())
}
