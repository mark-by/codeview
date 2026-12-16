//! Запуск из Finder без пользовательского shell и его PATH.
#![cfg(unix)]

use std::{env, fs, os::unix::fs::PermissionsExt as _, process::Command};

use codeview_lsp::{Language, LaunchProfile, LspClient, LspError, ServerState};
use codeview_model::RootId;

#[tokio::test]
async fn missing_selected_dotnet_does_not_silently_switch_to_system_sdk()
-> Result<(), Box<dyn std::error::Error>> {
    // Arrange: пользователь выбрал SDK, который затем удалили.
    let temp = tempfile::tempdir()?;
    let server = temp.path().join("csharp-ls");
    std::os::unix::fs::symlink("/usr/bin/true", &server)?;
    let language = Language::CSharp;
    let profile =
        LaunchProfile::local(language, server)?.with_dotnet(Some(temp.path().join("dotnet")));
    let client = LspClient::new().with_profile(profile);
    let root = RootId::new();
    client.register_root(root, temp.path().to_owned()).await?;

    // Act: запускаем сервер с сохранённой настройкой.
    let result = client.connect(root, language).await;

    // Assert: пользователь узнаёт о пропавшем SDK, а не об ошибке транспорта.
    assert!(matches!(result, Err(LspError::MissingDotnet)));
    Ok(())
}

#[tokio::test]
async fn desktop_discovers_server_and_supplies_dotnet_to_initialize()
-> Result<(), Box<dyn std::error::Error>> {
    // Arrange: изолируем HOME и PATH дочернего теста от остальных тестов.
    if env::var_os("CODEVIEW_DESKTOP_FIXTURE").is_none() {
        let home = tempfile::tempdir()?;
        let sdk = home.path().join(".dotnet");
        fs::create_dir_all(sdk.join("tools"))?;
        let server = sdk.join("tools/csharp-ls");
        fs::write(&server, "#!/bin/sh\nexec dotnet\n")?;
        fs::set_permissions(server, fs::Permissions::from_mode(0o700))?;
        let dotnet = sdk.join("dotnet");
        fs::write(
            &dotnet,
            concat!(
                "#!/bin/sh\nexec python3 '",
                env!("CARGO_MANIFEST_DIR"),
                "/tests/fake_server.py' --mode full --external-uri file:///other.cs\n"
            ),
        )?;
        fs::set_permissions(dotnet, fs::Permissions::from_mode(0o700))?;
        let status = Command::new(env::current_exe()?)
            .arg("--exact")
            .arg("desktop_discovers_server_and_supplies_dotnet_to_initialize")
            .env("CODEVIEW_DESKTOP_FIXTURE", "1")
            .env("HOME", home.path())
            .env_remove("DOTNET_ROOT")
            .env("PATH", "/usr/bin:/bin")
            .status()?;
        assert!(status.success());
        return Ok(());
    }

    // Act: клиент ищет сервер, который сам запускает dotnet по имени.
    let client = LspClient::new();
    let root = RootId::new();
    let home = std::path::PathBuf::from(env::var_os("HOME").ok_or("HOME не задан")?);
    client.register_root(root, home.clone()).await?;
    let language = Language::CSharp;
    assert_eq!(
        client.state(root, language).await?,
        ServerState::Ready {
            executable: home.join(".dotnet/tools/csharp-ls")
        }
    );
    client.connect(root, language).await?;

    // Assert: сервер ответил на initialize.
    assert_eq!(client.state(root, language).await?, ServerState::Running);
    client.shutdown(root, language).await?;
    Ok(())
}
