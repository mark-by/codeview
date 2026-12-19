use std::{fs, os::unix::fs::PermissionsExt as _, path::Path};

use super::*;
use crate::app::managed_server::Dotnet;

fn script(path: &Path, body: &str) -> std::io::Result<()> {
    fs::write(path, format!("#!/bin/sh\nset -eu\n{body}"))?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o700))
}

#[cfg(target_os = "macos")]
#[tokio::test]
#[ignore = "Требуются rustup и сеть для загрузки toolchain"]
async fn installed_rust_server_loads_standard_library() -> anyhow::Result<()> {
    let support = tempfile::tempdir()?;
    let target = (
        managed_server::Package::Rust,
        support.path().to_owned(),
        None,
    );
    let (progress, _stage) = watch::channel(Stage::Download);
    let server = managed_server::install(target, CancellationToken::new(), progress).await?;
    super::probe(LaunchProfile::local(Language::Rust, server)?).await
}

#[cfg(target_os = "macos")]
#[tokio::test]
#[ignore = "Требуется установленный rust-analyzer"]
async fn verify_real_rust_server_outside_open_project() -> anyhow::Result<()> {
    super::probe(LaunchProfile::standard(Language::Rust)).await
}

#[tokio::test]
#[ignore = "Требуются установленные csharp-ls и .NET SDK"]
async fn verify_real_csharp_server_outside_open_project() -> anyhow::Result<()> {
    super::probe(LaunchProfile::standard(Language::CSharp)).await
}

#[tokio::test]
async fn manual_csharp_verification_restores_server_and_sdk_in_another_project()
-> anyhow::Result<()> {
    // Arrange: сервер требует SDK из каталога, которого нет в PATH.
    let temp = tempfile::tempdir()?;
    let home = temp.path();
    let project = home.join("project");
    fs::create_dir(&project)?;
    let another_project = home.join("another-project");
    fs::create_dir(&another_project)?;
    let dirs = AppDirectories::from_roots(&home.join("support"), &home.join("cache"));
    let host = home.join("dotnet");
    let server = home.join("csharp-ls");
    script(&host, r"echo '10.0.101 [/sdk]'")?;
    let fake = Path::new(env!("CARGO_MANIFEST_DIR")).join("../lsp/tests/fake_server.py");
    let dotnet_root = home.canonicalize()?;
    let body = format!(
        r#"[ "${{PATH%%:*}}" = "{}" ]
[ "$(command -v dotnet)" = "{}" ]
[ "$DOTNET_ROOT" = "{}" ]
exec python3 "{}" --mode full --external-uri file:///other.cs"#,
        home.display(),
        host.display(),
        dotnet_root.display(),
        fake.display()
    );
    script(&server, &body)?;
    let root = RootId::new();
    let lsp = LspWorkspace::open(root, project.clone(), dirs.cache_dir()).await?;
    let language = Language::CSharp;
    Dotnet::save_selection(&dirs, Some(&host))?;
    let operation = Operation {
        lsp: Some(Arc::new(lsp)),
        project: Some(project.clone()),
        peers: Vec::new(),
        directories: dirs.clone(),
        language,
        profile: ServerPreference::default(),
        cancel: CancellationToken::new(),
        progress: watch::channel(Stage::Download).0,
    };

    // Act: проверяем через initialize, затем читаем настройки для другого проекта.
    let report = operation.run(ServerAction::Verify(server.clone())).await;
    report.status.map_err(anyhow::Error::msg)?;
    assert_eq!(
        report.state,
        ServerState::Ready {
            executable: server.clone()
        }
    );
    let saved = WorkspaceStore::open(&dirs)?.load_servers(&another_project)?;
    let executable = saved
        .get(language.lsp_id())
        .and_then(|p| p.executable.clone());
    let sdk = saved
        .get(Dotnet::PREFERENCE)
        .and_then(|p| p.executable.clone());
    assert_eq!(executable, Some(server.clone()));
    assert_eq!(sdk, Some(host));
    let root = codeview_persistence::WorkspaceRoot::new(RootId::new(), another_project)?;
    let settings = codeview_persistence::WorkspaceSettings::new(root);
    let restored = crate::app::runtime::start_root(settings.root(), &dirs, &settings).await?;

    // Assert: реальный дочерний процесс получил сохранённый путь к SDK.
    restored.lsp.start(language).await?;
    assert_eq!(restored.lsp.state(language).await?, ServerState::Running);
    restored.lsp.shutdown(language).await?;
    assert_eq!(fs::read_dir(project)?.count(), 0);
    Ok(())
}
