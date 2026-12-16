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
async fn rust_targets_follow_cargo_projects_but_not_symlinks()
-> Result<(), Box<dyn std::error::Error>> {
    use std::{fs, os::unix::fs::symlink};

    let fixture = Fixture::new("full").await?;
    let outside = tempfile::tempdir()?;
    fs::write(outside.path().join("Cargo.toml"), "[workspace]")?;
    symlink(outside.path(), fixture.root.join("linked"))?;
    fs::create_dir(fixture.root.join("docs"))?;
    for name in ["core", "tools"] {
        let project = fixture.root.join(name);
        fs::create_dir(&project)?;
        fs::write(project.join("Cargo.toml"), "[workspace]")?;
    }

    fixture
        .client
        .connect(fixture.root_id, Language::Rust)
        .await?;
    fixture
        .client
        .shutdown(fixture.root_id, Language::Rust)
        .await?;

    assert!(fixture.root.join("core/target").is_dir());
    assert!(fixture.root.join("tools/target").is_dir());
    assert!(!fixture.root.join("docs/target").exists());
    assert!(!fixture.root.join("target").exists());
    assert!(!outside.path().join("target").exists());
    Ok(())
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn cargo_config_selects_shared_output_without_per_package_targets()
-> Result<(), Box<dyn std::error::Error>> {
    use std::fs;

    let fixture = Fixture::new("full").await?;
    let project = fixture.root.join("services/backend/rust");
    let member = project.join("libs/helper");
    fs::create_dir_all(member.join("src"))?;
    fs::create_dir_all(project.join(".cargo"))?;
    fs::write(
        project.join(".cargo/config.toml"),
        "[build]\ntarget-dir='artifacts'\n",
    )?;
    fs::write(
        project.join("Cargo.toml"),
        "[workspace]\nmembers=['libs/*']\nresolver='2'\n",
    )?;
    fs::write(
        member.join("Cargo.toml"),
        "[package]\nname='helper'\nversion='0.1.0'\n",
    )?;
    fs::write(member.join("src/lib.rs"), "")?;

    fixture
        .client
        .connect(fixture.root_id, Language::Rust)
        .await?;
    fixture
        .client
        .shutdown(fixture.root_id, Language::Rust)
        .await?;

    assert!(project.join("artifacts").is_dir());
    for path in [&fixture.root, &project, &member] {
        assert!(!path.join("target").exists());
    }
    assert!(!project.join("Cargo.lock").exists());
    Ok(())
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn opened_member_reuses_ancestor_workspace_target() -> Result<(), Box<dyn std::error::Error>>
{
    use std::fs;

    let fixture = Fixture::new("full").await?;
    fs::write(
        fixture.cache.join("Cargo.toml"),
        "[workspace]\nmembers=['root']\nresolver='2'\n",
    )?;
    fs::write(
        fixture.root.join("Cargo.toml"),
        "[package]\nname='member'\nversion='0.1.0'\n",
    )?;
    fs::create_dir(fixture.root.join("src"))?;
    fs::write(fixture.root.join("src/lib.rs"), "")?;
    fixture
        .client
        .connect(fixture.root_id, Language::Rust)
        .await?;
    fixture
        .client
        .shutdown(fixture.root_id, Language::Rust)
        .await?;
    assert!(fixture.cache.join("target").is_dir());
    assert!(!fixture.root.join("target").exists());
    Ok(())
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn path_dependency_without_lock_uses_consumers_build_directory()
-> Result<(), Box<dyn std::error::Error>> {
    use std::fs;

    let fixture = Fixture::new("full").await?;
    let consumer = fixture.root.join("app");
    let library = consumer.join("library");
    for (project, name, dependencies) in [
        (
            &consumer,
            "app",
            "[dependencies]\nhelper={path='library'}\n",
        ),
        (&library, "helper", ""),
    ] {
        fs::create_dir_all(project.join("src"))?;
        fs::write(project.join("src/lib.rs"), "")?;
        let manifest = format!("[package]\nname='{name}'\nversion='0.1.0'\n{dependencies}");
        fs::write(project.join("Cargo.toml"), manifest)?;
    }

    fixture
        .client
        .connect(fixture.root_id, Language::Rust)
        .await?;
    fixture
        .client
        .shutdown(fixture.root_id, Language::Rust)
        .await?;

    assert!(consumer.join("target").is_dir());
    assert!(!library.join("target").exists());
    assert!(!library.join("Cargo.lock").exists());
    Ok(())
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn cargo_output_cannot_redirect_writes_to_sources() -> Result<(), Box<dyn std::error::Error>>
{
    use std::fs;

    let fixture = Fixture::new("full").await?;
    fs::write(
        fixture.root.join("Cargo.toml"),
        "[package]\nname='unsafe_output'\nversion='0.1.0'\n",
    )?;
    fs::create_dir(fixture.root.join("src"))?;
    fs::write(fixture.root.join("src/lib.rs"), "")?;
    fs::create_dir(fixture.root.join(".cargo"))?;
    fs::write(
        fixture.root.join(".cargo/config.toml"),
        "[build]\ntarget-dir='src'\n",
    )?;
    assert!(matches!(
        fixture
            .client
            .connect(fixture.root_id, Language::Rust)
            .await,
        Err(LspError::RustSandboxUnavailable { .. })
    ));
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
