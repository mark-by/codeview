use std::{fs, os::unix::fs::PermissionsExt, time::Duration};

use rustix::process::{Pid, test_kill_process};

use super::*;

const FIXTURE_HASH: &str = concat!(
    "94e950eda4a870e6565d44e14b90f16c0a381cd69304529c81f6bd408af13c51",
    "5516b8417e005fc31093faa4b13de92436456dd25289ab2867c3a576fa948449"
);
const TIMEOUT: Duration = Duration::from_secs(5);

#[tokio::test]
async fn managed_csharp_uses_selected_sdk_and_preserves_local_server() -> Result<()> {
    // Arrange: родительский global.json требует отсутствующий SDK.
    let root = tempfile::tempdir()?;
    let global = root.path().join("global.json");
    let unavailable = r#"{"sdk":{"version":"99.0.100"}}"#;
    fs::write(&global, unavailable)?;
    let sdk = root.path().join("dotnet");
    let local = root.path().join("csharp-ls");
    fs::write(&local, "local")?;
    fs::write(
        &sdk,
        r#"#!/bin/sh
set -eu
if [ "$1" = "--list-sdks" ]; then echo "10.0.101 [/sdk]"; exit; fi
dir=$PWD
while [ "$dir" != / ] && [ ! -f "$dir/global.json" ]; do dir=$(dirname "$dir"); done
if grep -q '99\.0\.100' "$dir/global.json"; then
    echo "The command could not be loaded, possibly because: A compatible .NET SDK was not found." >&2
    exit 155
fi
[ "$1 $2 $3" = "tool install csharp-ls" ]
[ "$4 $5 $6" = "--version 0.28.0 --tool-path" ]
[ "$8" = "--configfile" ] && [ -f "$9" ]
cp /usr/bin/true "$7/csharp-ls"
"#,
    )?;
    fs::set_permissions(&sdk, fs::Permissions::from_mode(0o700))?;
    let support = root.path().join("Application Support");
    let (progress, stage) = watch::channel(Stage::Download);

    // Act: подменный SDK не обращается к NuGet.
    let target = (Package::CSharp, support.clone(), Some(sdk.as_path()));
    let path = install(target, CancellationToken::new(), progress).await?;

    // Assert: опубликован исполняемый файл, локальная установка не изменилась.
    assert_eq!(*stage.borrow(), Stage::Verify);
    assert!(path.starts_with(support.join("servers/csharp-ls")));
    assert!(std::process::Command::new(path).status()?.success());
    assert_eq!(fs::read_to_string(local)?, "local");
    assert_eq!(fs::read_to_string(global)?, unavailable);
    Ok(())
}

#[tokio::test]
async fn reinstall_uses_the_cached_rust_toolchain_with_sources() -> Result<()> {
    let support = tempfile::tempdir()?;
    let servers = support.path().join("servers/rust-analyzer");
    let executable = "toolchain/bin/rust-analyzer";
    for version in ["1.95.0", "1.95.0-rust-src"] {
        let release = servers.join(version);
        fs::create_dir_all(release.join("toolchain/bin"))?;
        fs::copy("/usr/bin/true", release.join(executable))?;
    }

    let target = (Package::Rust, support.path().to_owned(), None);
    let (progress, _stage) = watch::channel(Stage::Download);
    let server = install(target, CancellationToken::new(), progress).await?;

    assert_eq!(server, servers.join("1.95.0-rust-src").join(executable));
    assert!(servers.join("1.95.0").join(executable).exists());
    Ok(())
}

#[tokio::test]
async fn runtime_without_sdk_is_not_a_valid_install_source() -> Result<()> {
    // Arrange: dotnet существует, но не выводит ни одного SDK.
    let root = tempfile::tempdir()?;
    let host = root.path().join("dotnet");
    std::os::unix::fs::symlink("/usr/bin/true", &host)?;

    // Act: проверяем выбранный файл, а не системный dotnet.
    let result = Dotnet::detect(Some(&host)).await;

    // Assert: сообщение объясняет, чего не хватает для установки.
    assert!(result.is_err_and(|error| error.to_string().contains(".NET SDK")));
    Ok(())
}

fn fake_npm(root: &Path, install: &str) -> Result<PathBuf> {
    let npm = root.join("npm");
    let script = format!(
        r#"#!/bin/sh
set -eu
case " $* " in *" --ignore-scripts "*) ;; *) exit 11 ;; esac
case "$1" in
pack) printf fixture > "${{2##*/}}" ;;
install)
    case " $* " in *" --offline "*) ;; *) exit 12 ;; esac
    {install}
    ;;
*) exit 13 ;;
esac
"#
    );
    fs::write(&npm, script)?;
    fs::set_permissions(&npm, fs::Permissions::from_mode(0o700))?;
    Ok(npm)
}

fn installer(npm: &Path) -> (Installer<'_>, watch::Receiver<Stage>) {
    let (progress, receiver) = watch::channel(Stage::Download);
    let cancel = CancellationToken::new();
    (
        Installer {
            npm,
            sha512: FIXTURE_HASH,
            cancel,
            progress,
        },
        receiver,
    )
}

#[tokio::test]
async fn publishes_verified_server_once_for_the_application() -> Result<()> {
    // Arrange: npm создаёт относительную ссылку, как при установке на Unix.
    let root = tempfile::tempdir()?;
    let npm = fake_npm(
        root.path(),
        "mkdir -p node_modules/.bin node_modules/basedpyright
        cp /usr/bin/true node_modules/basedpyright/langserver.index.js
        ln -s ../basedpyright/langserver.index.js node_modules/.bin/basedpyright-langserver",
    )?;
    let (installer, progress) = installer(&npm);
    let target = (Package::Basedpyright, root.path().join("CodeView"));

    // Act: второй проект получает сервер без повторной загрузки.
    let server = installer.run(target.clone()).await?;
    fs::remove_file(&npm)?;
    let reused = installer.run(target.clone()).await?;

    // Assert: после публикации ссылка по-прежнему указывает на исполняемый файл.
    assert_eq!(*progress.borrow(), Stage::Verify);
    assert_eq!(server, reused);
    assert!(server.starts_with(target.1));
    assert!(server.ends_with("basedpyright-langserver"));
    assert!(std::process::Command::new(server).status()?.success());
    Ok(())
}

#[tokio::test]
async fn cached_release_cannot_redirect_to_an_external_directory() -> Result<()> {
    // Arrange: вместо каталога версии находится ссылка на внешний каталог.
    let root = tempfile::tempdir()?;
    let package = Package::Pyright;
    let support = root.path().join("CodeView");
    let parent = support.join("servers/pyright");
    let external = root.path().join("external");
    fs::create_dir_all(&parent)?;
    fs::create_dir_all(external.join(".bin"))?;
    fs::create_dir_all(external.join("pyright"))?;
    fs::copy(
        "/usr/bin/true",
        external.join("pyright/langserver.index.js"),
    )?;
    std::os::unix::fs::symlink(
        "../pyright/langserver.index.js",
        external.join(".bin/pyright-langserver"),
    )?;
    let (version, _) = package.npm_release().context("Нет версии npm")?;
    std::os::unix::fs::symlink(&external, parent.join(version))?;
    let (progress, _) = watch::channel(Stage::Download);

    // Act: проверяем существующую версию без обращения к реестру.
    let result = install((package, support, None), CancellationToken::new(), progress).await;

    // Assert: приложение не возвращает путь к внешнему файлу.
    assert!(result.is_err());
    Ok(())
}

#[tokio::test]
async fn corrupt_download_stops_before_installation() -> Result<()> {
    // Arrange: вместо архива из реестра npm возвращает тестовые данные.
    let root = tempfile::tempdir()?;
    let npm = fake_npm(root.path(), "exit 14")?;
    let (mut installer, progress) = installer(&npm);
    let target = (Package::Pyright, root.path().join("CodeView"));
    installer.sha512 = target.0.npm_release().context("Нет версии npm")?.1;

    // Act: контрольная сумма не совпадает.
    let result = installer.run(target).await;

    // Assert: установка не началась.
    assert!(result.is_err_and(|error| error.to_string().contains("SHA-512")));
    assert_eq!(*progress.borrow(), Stage::Download);
    Ok(())
}

#[tokio::test]
async fn non_executable_replacement_preserves_previous_release() -> Result<()> {
    // Arrange: прежняя версия установлена, а у новой нет права на запуск.
    let root = tempfile::tempdir()?;
    let npm = fake_npm(
        root.path(),
        "mkdir -p node_modules/.bin node_modules/pyright
        touch node_modules/pyright/langserver.index.js
        ln -s ../pyright/langserver.index.js node_modules/.bin/pyright-langserver",
    )?;
    let (installer, progress) = installer(&npm);
    let support = root.path().join("CodeView");
    let previous = support.join("servers/pyright/old/pyright-langserver");
    fs::create_dir_all(support.join("servers/pyright/old"))?;
    fs::write(&previous, "previous")?;

    // Act: npm завершает установку без ошибки.
    let result = installer.run((Package::Pyright, support.clone())).await;

    // Assert: приложение отклоняет файл и не публикует новую версию.
    assert!(result.is_err());
    assert_eq!(*progress.borrow(), Stage::Verify);
    assert_eq!(fs::read_to_string(previous)?, "previous");
    assert_eq!(fs::read_dir(support.join("servers/pyright"))?.count(), 1);
    Ok(())
}

#[tokio::test]
async fn cancel_stops_install_and_its_child_process() -> Result<()> {
    // Arrange: npm ждёт дочерний процесс и сообщает его PID.
    let root = tempfile::tempdir()?;
    let npm = fake_npm(
        root.path(),
        "sleep 30 & echo $! > \"$0.tmp\"; mv \"$0.tmp\" \"$0.pid\"; wait",
    )?;
    let (installer, progress) = installer(&npm);
    let support = root.path().join("CodeView");
    let marker = npm.with_extension("pid");
    let cancel = async {
        while !marker.exists() {
            tokio::task::yield_now().await;
        }
        installer.cancel.cancel();
    };

    // Act: отменяем операцию, пока оба процесса работают.
    let run = installer.run((Package::Pyright, support.clone()));
    let (result, ()) = tokio::time::timeout(TIMEOUT, async { tokio::join!(run, cancel) }).await?;

    // Assert: дочерний процесс завершился, временная установка исчезла.
    assert!(result.is_err());
    assert_eq!(*progress.borrow(), Stage::Install);
    let pid = Pid::from_raw(fs::read_to_string(marker)?.trim().parse()?)
        .context("Не получен PID дочернего процесса")?;
    tokio::time::timeout(TIMEOUT, async {
        while test_kill_process(pid).is_ok() {
            tokio::task::yield_now().await;
        }
    })
    .await?;
    assert_eq!(fs::read_dir(support.join("servers/pyright"))?.count(), 0);
    Ok(())
}
