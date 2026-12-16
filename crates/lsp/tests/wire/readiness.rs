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
async fn rust_sandbox_restricts_descendant_writes() -> Result<(), Box<dyn std::error::Error>> {
    let fixture = Fixture::new("sandbox-probe").await?;
    fixture
        .client
        .connect(fixture.root_id, Language::Rust)
        .await?;
    fixture
        .client
        .shutdown(fixture.root_id, Language::Rust)
        .await?;
    assert!(!fixture.root.join("Cargo.lock").exists());
    assert!(
        fixture
            .cache
            .join(format!("rust-lsp-{}", fixture.root_id.as_uuid()))
            .join("target/descendant-probe")
            .is_file()
    );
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
