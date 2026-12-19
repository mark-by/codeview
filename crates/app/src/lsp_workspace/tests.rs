use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::time::Duration;

use codeview_lsp::{LaunchProfile, ServerState};

use super::*;

mod history;

const LANGUAGE: Language = Language::Python;
const TIMEOUT: Duration = Duration::from_secs(10);

#[tokio::test]
#[ignore = "requires installed gopls"]
async fn historical_server_resolves_a_deleted_variable_in_another_old_file() -> anyhow::Result<()> {
    use codeview_lsp::{QueryKind, QueryStatus, QueryTarget, SymbolQuery};
    use codeview_model::{ByteOffset, Location, QueryId, SourceLocation, TextRange};
    use codeview_persistence::WorkspaceRoot;
    use tokio_util::sync::CancellationToken;

    use crate::app::git_lines::Repository;

    // В базовом коммите переменная объявлена отдельно от удалённого использования.
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("project");
    std::fs::create_dir(&project)?;
    Repository::run_fixture_command(&project, &["init", "-q"]);
    std::fs::write(
        project.join("go.mod"),
        "module example.test/base\n\ngo 1.20\n",
    )?;
    let reference = "package base\n\nfunc Read() int { return removed }\n";
    let definition = "package base\n\n// café\nvar removed = 1\n";
    let use_path = "use.go";
    let definition_path = "definition.go";
    std::fs::write(project.join(use_path), reference)?;
    std::fs::write(project.join(definition_path), definition)?;
    Repository::run_fixture_command(&project, &["add", "--all"]);
    Repository::run_fixture_command(&project, &["commit", "-qm", "base"]);
    let output = std::process::Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(&project)
        .output()?;
    assert!(output.status.success());
    let oid = String::from_utf8(output.stdout)?;
    std::fs::remove_file(project.join(use_path))?;
    let current = "package base\n\nvar replacement = 3\n";
    std::fs::write(project.join(definition_path), current)?;
    let root = WorkspaceRoot::new(RootId::new(), project.canonicalize()?)?;
    let lsp = LspWorkspace::open(root.id(), project.clone(), temp.path()).await?;
    let source = FileId::new(root.id(), use_path.parse()?);
    let destination = FileId::new(root.id(), definition_path.parse()?);
    let revision = RootRevision::INITIAL;
    let offset = ByteOffset::new(u32::try_from(reference.find("removed").unwrap())?);
    let target = QueryTarget::new(source, offset, QueryKind::Definition);
    let query = SymbolQuery::new(QueryId::new(), target, revision);
    let cancellation = CancellationToken::new();

    // Запрашиваем определение в изолированной сессии базового коммита.
    let outcome = tokio::time::timeout(TIMEOUT, async {
        let historical = lsp
            .prepare_historical(
                (root, oid.trim_end().parse()?),
                (query.target().file(), reference),
            )
            .await?;
        let result = historical
            .document
            .session()
            .query(query, &cancellation)
            .await;
        Ok::<_, anyhow::Error>(result)
    })
    .await??;

    // Ответ указывает на старое объявление. Рабочий сервер и файлы не изменились.
    let start = u32::try_from(definition.find("removed").unwrap())?;
    let range = TextRange::new(
        ByteOffset::new(start),
        ByteOffset::new(start.saturating_add(7)),
    )?;
    let expected = SourceLocation::Workspace(Location::new(destination, range));
    let QueryStatus::Success(locations) = outcome.status() else {
        anyhow::bail!("Исторический запрос завершился с ошибкой: {outcome:?}");
    };
    assert_eq!(locations, &[expected]);
    assert!(matches!(
        lsp.state(Language::Go).await?,
        ServerState::Ready { .. }
    ));
    assert_eq!(
        std::fs::read_to_string(project.join(definition_path))?,
        current
    );
    assert!(!project.join(use_path).exists());
    Ok(())
}

async fn workspace(path: &Path) -> anyhow::Result<LspWorkspace> {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../lsp/tests/fake_server.py");
    let arguments = vec![
        script.display().to_string(),
        "--mode".into(),
        "full".into(),
        "--external-uri".into(),
        "file:///external.py".into(),
    ];
    let profile = LaunchProfile::new(LANGUAGE, "python3".into(), arguments.clone())?;
    let other = LaunchProfile::new(Language::Go, "python3".into(), arguments)?;
    let client = LspClient::new().with_profile(profile).with_profile(other);
    LspWorkspace::with_client(RootId::new(), path.to_owned(), client).await
}

#[tokio::test]
async fn stop_waits_for_in_flight_document_preparation() -> anyhow::Result<()> {
    // Arrange: сервер ещё не запускался.
    let project = tempfile::tempdir()?;
    let lsp = workspace(project.path()).await?;

    // Act: ставим остановку в очередь сразу после начала подготовки.
    let (prepared, stopped) = tokio::time::timeout(TIMEOUT, async {
        tokio::join!(biased; prepare(&lsp), lsp.shutdown(LANGUAGE))
    })
    .await?;

    // Assert: подготовка завершилась до остановки, не оставив запущенный сервер.
    prepared?;
    stopped?;
    assert!(matches!(
        lsp.state(LANGUAGE).await?,
        ServerState::Ready { .. }
    ));
    Ok(())
}

#[tokio::test]
async fn restart_keeps_documents_of_other_languages_and_projects() -> anyhow::Result<()> {
    // Arrange: в двух проектах открыты одноимённые документы Python.
    let first = tempfile::tempdir()?;
    let second = tempfile::tempdir()?;
    let project = workspace(first.path()).await?;
    let neighbor = workspace(second.path()).await?;
    prepare(&project).await?;
    prepare(&neighbor).await?;
    let go = FileId::new(project.root, "main.go".parse()?);
    let text = Arc::<str>::from("package main");
    let revision = RootRevision::new(1);
    project
        .prepare_document((go.clone(), Arc::clone(&text)), revision)
        .await?;

    // Act: перезапускаем только Python первого проекта.
    project.restart(LANGUAGE).await?;

    // Assert: остальные сессии по-прежнему работают без повторного didOpen.
    assert_eq!(neighbor.state(LANGUAGE).await?, ServerState::Running);
    assert_eq!(project.state(Language::Go).await?, ServerState::Running);
    prepare(&neighbor).await?;
    project.prepare_document((go, text), revision).await?;
    project.shutdown(Language::Go).await?;
    project.shutdown(LANGUAGE).await?;
    neighbor.shutdown(LANGUAGE).await?;
    Ok(())
}

#[tokio::test]
async fn verify_rejects_relative_paths_and_shell_commands() -> anyhow::Result<()> {
    // Arrange: относительный путь указывает на реальную программу.
    let current = std::env::current_dir()?;
    let relative: PathBuf = current.ancestors().map(|_| "..").collect();
    let program = relative.join("bin/sh");
    assert!(program.is_file());

    // Act и Assert: ни путь от cwd, ни команда с аргументами не подходят.
    for invalid in [program, "python3 --version".into(), "./python3".into()] {
        assert!(LspWorkspace::verify(LANGUAGE, invalid).await.is_err());
    }
    Ok(())
}

async fn prepare(lsp: &LspWorkspace) -> anyhow::Result<PreparedDocument> {
    let file = FileId::new(lsp.root, "main.py".parse()?);
    lsp.prepare_document((file, Arc::from("x = 1")), RootRevision::new(1))
        .await
}

#[tokio::test]
async fn stop_closes_documents_and_next_selection_reopens_unchanged_text() -> anyhow::Result<()> {
    // Arrange: сервер требует закрыть документы до shutdown.
    let project = tempfile::tempdir()?;
    let lsp = workspace(project.path()).await?;
    prepare(&lsp).await?;

    // Act: повторный выбор передаёт ту же ревизию новому процессу.
    lsp.shutdown(LANGUAGE).await?;
    let prepared = prepare(&lsp).await?;

    // Assert: изменение возможно только после нового didOpen.
    let file = FileId::new(lsp.root, "main.py".parse()?);
    let change = ChangeDocument::new(file, "x = 2".into(), RootRevision::new(2));
    assert_eq!(prepared.session().change(change).await?.version().get(), 2);
    lsp.shutdown(LANGUAGE).await?;
    Ok(())
}

#[tokio::test]
async fn failed_handshake_preserves_running_session_and_bindings() -> anyhow::Result<()> {
    // Arrange: документ открыт в исходном процессе.
    let project = tempfile::tempdir()?;
    let lsp = workspace(project.path()).await?;
    prepare(&lsp).await?;

    // Act: программа существует, но завершится без ответа на initialize.
    let candidate = LspWorkspace::verify(LANGUAGE, "false".into()).await?;
    let result = lsp.replace(LANGUAGE, candidate).await;

    // Assert: исходный процесс принимает изменение без повторного didOpen.
    assert!(result.is_err());
    assert_eq!(lsp.state(LANGUAGE).await?, ServerState::Running);
    let file = FileId::new(lsp.root, "main.py".parse()?);
    lsp.prepare_document((file, Arc::from("x = 2")), RootRevision::new(2))
        .await?;
    lsp.shutdown(LANGUAGE).await?;
    Ok(())
}

#[tokio::test]
async fn configured_missing_server_can_be_replaced_without_starting() -> anyhow::Result<()> {
    // Arrange: сохранённый путь больше не существует.
    let project = tempfile::tempdir()?;
    let storage = tempfile::tempdir()?;
    let root = (RootId::new(), project.path().to_owned());
    let executable = storage.path().join("server link");
    symlink("/bin/sh", &executable)?;
    let overrides = BTreeMap::from([
        (LANGUAGE, storage.path().join("missing")),
        (Language::Rust, executable.clone()),
    ]);
    let lsp = LspWorkspace::open_configured(root, storage.path(), overrides).await?;
    assert_eq!(lsp.state(LANGUAGE).await?, ServerState::NotInstalled);
    let selected = ServerState::Ready {
        executable: executable.clone(),
    };
    assert_eq!(lsp.state(Language::Rust).await?, selected);

    // Act: замена проверяет файл, но не запускает его.
    lsp.replace(LANGUAGE, executable).await?;

    // Assert: сохраняется путь ссылки, а не её цели.
    assert_eq!(lsp.state(LANGUAGE).await?, selected);
    Ok(())
}

#[tokio::test]
async fn running_replacement_and_restart_use_standard_arguments() -> anyhow::Result<()> {
    // Arrange: новый сервер принимает только стандартный аргумент Python.
    let project = tempfile::tempdir()?;
    let storage = tempfile::tempdir()?;
    let lsp = workspace(project.path()).await?;
    let program = storage.path().join("server");
    let server = include_str!("../../../lsp/tests/fake_server.py");
    let script = format!(
        "#!/usr/bin/env python3\nimport sys\nassert sys.argv[1:] == ['--stdio']\nsys.argv[1:] = ['--mode', 'limited', '--external-uri', 'file:///other.py']\n{server}"
    );
    std::fs::write(&program, script)?;
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700))?;
    lsp.start(LANGUAGE).await?;
    assert_eq!(lsp.state(LANGUAGE).await?, ServerState::Running);
    prepare(&lsp).await?;

    // Act: меняем работающий сервер, затем перезапускаем его с открытым файлом.
    lsp.replace(LANGUAGE, program.clone()).await?;
    assert_eq!(lsp.state(LANGUAGE).await?, ServerState::Running);
    let before = prepare(&lsp).await?;
    let file = FileId::new(lsp.root, "main.py".parse()?);
    let change = ChangeDocument::new(file.clone(), "x = 2".into(), RootRevision::new(1));
    before.session().change(change).await?;
    lsp.restart(LANGUAGE).await?;

    // Assert: новый процесс получил тот же документ и использует выбранный файл.
    assert_eq!(lsp.state(LANGUAGE).await?, ServerState::Running);
    let prepared = prepare(&lsp).await?;
    let change = ChangeDocument::new(file, "x = 3".into(), RootRevision::new(2));
    assert_eq!(prepared.session().change(change).await?.version().get(), 2);
    assert_eq!(
        prepared.session().capabilities().position_encoding(),
        codeview_lsp::PositionEncoding::Utf16
    );
    lsp.shutdown(LANGUAGE).await?;
    assert_eq!(
        lsp.state(LANGUAGE).await?,
        ServerState::Ready {
            executable: program
        }
    );
    Ok(())
}
