use codeview_lsp::{ChangeDocument, Language, LspError, OpenDocument, ServerState};
use codeview_model::{FileId, RootRevision};
use codeview_persistence::WorkspaceRoot;

use super::{LANGUAGE, TIMEOUT, workspace};
use crate::app::git_lines::{Repository, history::page};
use crate::app::lsp_workspace::PreparedDocument;

const PYTHON_TEXT: &str = "x = 1\n";
const GO_TEXT: &str = "package main\n";

#[tokio::test]
async fn historical_stop_waits_for_in_flight_preparation() -> anyhow::Result<()> {
    // Arrange: исторический процесс ещё не запущен.
    let repo = repository()?;
    let lsp = workspace(repo.path()).await?;
    let root = WorkspaceRoot::new(lsp.root, repo.path().canonicalize()?)?;
    let commit = page(&root, None, 0)?.commits.remove(0).oid.parse()?;
    let python = FileId::new(root.id(), "main.py".parse()?);

    // Act: ставим Stop в очередь после начала подготовки снимка.
    let (prepared, stopped) = tokio::time::timeout(TIMEOUT, async {
        tokio::join!(
            biased;
            lsp.prepare_historical((root, commit), (&python, PYTHON_TEXT)),
            lsp.shutdown(LANGUAGE)
        )
    })
    .await?;

    // Assert: остановленная сессия больше не принимает изменения документа.
    stopped?;
    assert_stopped(&prepared?.document, python).await;
    Ok(())
}

#[tokio::test]
async fn historical_restart_stops_evicted_session_and_keeps_other_languages() -> anyhow::Result<()>
{
    // Arrange: три ответа удерживают снимки, хотя кэш вмещает только два.
    let repo = repository()?;
    let lsp = workspace(repo.path()).await?;
    let root = WorkspaceRoot::new(lsp.root, repo.path().canonicalize()?)?;
    let python = FileId::new(root.id(), "main.py".parse()?);
    let go = FileId::new(root.id(), "main.go".parse()?);
    let commits = page(&root, None, 0)?.commits;
    let mut python_answers = Vec::new();
    for commit in commits {
        let revision = (root.clone(), commit.oid.parse()?);
        let answer = lsp
            .prepare_historical(revision, (&python, PYTHON_TEXT))
            .await?;
        python_answers.push(answer);
    }
    let cached = &python_answers.last().unwrap().project;
    let other = lsp
        .prepare_historical((root, cached.commit().clone()), (&go, GO_TEXT))
        .await?;

    // Act: перезапускаем рабочий сервер Python.
    tokio::time::timeout(TIMEOUT, lsp.restart(LANGUAGE)).await??;

    // Assert: Python закрыт во всех снимках. Сессия Go продолжает работу.
    assert_eq!(lsp.state(LANGUAGE).await?, ServerState::Running);
    for answer in &python_answers {
        assert_stopped(&answer.document, python.clone()).await;
    }
    let change = ChangeDocument::new(go, "package changed\n".into(), RootRevision::INITIAL);
    assert_eq!(
        other
            .document
            .session()
            .change(change)
            .await?
            .version()
            .get(),
        2
    );
    lsp.shutdown(Language::Go).await?;
    lsp.shutdown(LANGUAGE).await?;
    Ok(())
}

fn repository() -> anyhow::Result<tempfile::TempDir> {
    let repo = tempfile::tempdir()?;
    let path = repo.path();
    Repository::run_fixture_command(path, &["init", "-q"]);
    std::fs::write(path.join("main.py"), PYTHON_TEXT)?;
    std::fs::write(path.join("main.go"), GO_TEXT)?;
    Repository::run_fixture_command(path, &["add", "--all"]);
    for subject in ["first", "second", "third"] {
        Repository::run_fixture_command(path, &["commit", "--allow-empty", "-qm", subject]);
    }
    Ok(repo)
}

async fn assert_stopped(document: &PreparedDocument, file: FileId) {
    let change = ChangeDocument::new(file.clone(), "x = 2\n".into(), RootRevision::INITIAL);
    let result = document.session().change(change).await;
    assert!(
        matches!(result, Err(LspError::DocumentNotOpen(_))),
        "Историческая сессия сохранила открытый документ: {result:?}"
    );
    let open = OpenDocument::new(file, PYTHON_TEXT.into(), RootRevision::INITIAL);
    let result = document.session().open(open).await;
    assert!(
        matches!(result, Err(LspError::Transport(_))),
        "Остановленная сессия всё ещё может отправить didOpen: {result:?}"
    );
}
