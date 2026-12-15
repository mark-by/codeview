use std::{sync::Arc, time::Duration};

use codeview_lsp::{LspError, QueryKind, QueryOutcome, QueryStatus, ServerSession};
use codeview_model::{ByteOffset, DocumentRevision, FileId, RootRevision, SymbolId};
use codeview_persistence::AppDirectories;
use codeview_symbols::{QueryRevisions, SelectedSymbol, SelectionMode};
use codeview_workspace::{RevisionSnapshot, WorkspaceCoordinator, combine_snapshots};

use super::lsp_workflow::fake_client;
use crate::{
    lsp_workspace::LspWorkspace,
    symbols::{SymbolClass, SymbolController},
};

async fn two_projects() -> (tempfile::TempDir, [Arc<RevisionSnapshot>; 2]) {
    let temp = tempfile::tempdir().unwrap();
    let directories =
        AppDirectories::from_roots(&temp.path().join("support"), &temp.path().join("cache"));
    let project = async |name: &str, text: &str| {
        let path = temp.path().join(name);
        std::fs::create_dir(&path).unwrap();
        std::fs::write(path.join("lib.rs"), text).unwrap();
        let coordinator = WorkspaceCoordinator::open(&path, &directories)
            .await
            .unwrap();
        let snapshot = coordinator.wait_for_idle().await.unwrap();
        coordinator.shutdown().await.unwrap();
        snapshot
    };
    let first = project("first", "fn one() {}").await;
    let second = project("second", "fn two() {}").await;
    (temp, [first, second])
}

async fn server(snapshot: &RevisionSnapshot, storage: &tempfile::TempDir) -> LspWorkspace {
    let root = snapshot.root();
    let external = storage.path().join("external.rs");
    std::fs::write(&external, "fn external() {}").unwrap();
    LspWorkspace::with_client(
        root.id(),
        root.path().to_owned(),
        fake_client("full", &external),
    )
    .await
    .unwrap()
}

#[tokio::test]
async fn synchronization_rejects_a_snapshot_from_another_root() {
    // Arrange: два проекта содержат разные версии одного файла.
    let (temp, [first, foreign]) = two_projects().await;
    let lsp = server(&first, &temp).await;
    let file = FileId::new(first.root().id(), "lib.rs".parse().unwrap());
    lsp.prepare_document(file, Arc::from("fn one() {}"), RootRevision::new(1))
        .await
        .unwrap();

    // Act: передаём снимок без корня этой сессии.
    let result = lsp.synchronize(&foreign).await;

    // Assert: сессия не должна принять содержимое одноимённого чужого файла.
    assert!(result.is_err());
}

#[tokio::test]
async fn combined_snapshot_uses_the_second_roots_document_and_revision() {
    // Arrange: ревизия общего снимка отличается от ревизий проектов.
    let (temp, projects) = two_projects().await;
    let second = &projects[1];
    let lsp = server(second, &temp).await;
    let combined = combine_snapshots(&projects, RootRevision::new(42)).unwrap();
    let graph = combined.graph().static_graph().unwrap();
    let file = FileId::new(second.root().id(), "lib.rs".parse().unwrap());
    let text = "fn two() {}";
    let selected = SelectedSymbol::new(
        SymbolId::new(file.clone(), vec!["two".to_owned()]).unwrap(),
        ByteOffset::new(3),
    );
    let mut controller = SymbolController::default();
    controller.select(
        selected.clone(),
        SymbolClass::Function,
        SelectionMode::Replace,
    );

    // Act: после синхронизации одноимённый документ второго проекта остаётся открыт.
    let (prepared, revision) = lsp
        .prepare_selection((&file, Arc::from(text)), (&combined, &graph))
        .await
        .unwrap();
    lsp.synchronize(&combined).await.unwrap();
    let answer = run_query(
        &mut controller,
        prepared.session(),
        &selected,
        revision,
        text,
    )
    .await;

    // Assert: сервер ответил для локальной ревизии и текста второго проекта.
    assert_eq!(answer.context().root_revision(), second.root_revision());
    assert_eq!(
        answer.context().document_revision(),
        Some(DocumentRevision::from_content(text.as_bytes()))
    );
    assert!(matches!(answer.status(), QueryStatus::Success(_)));
}

#[tokio::test]
async fn workspace_revisions_drive_open_change_and_close() {
    let temp = tempfile::tempdir().expect("revision fixture");
    let root = temp.path().join("root");
    std::fs::create_dir_all(root.join("src")).expect("source directory");
    std::fs::write(root.join("src/lib.rs"), "fn one() {}\n").expect("initial source");
    let external = temp.path().join("external.rs");
    std::fs::write(&external, "fn external() {}\n").expect("external source");
    let directories =
        AppDirectories::from_roots(&temp.path().join("support"), &temp.path().join("cache"));
    let coordinator = Arc::new(
        WorkspaceCoordinator::open(&root, &directories)
            .await
            .expect("open coordinator"),
    );
    let initial = coordinator.wait_for_idle().await.expect("initial snapshot");
    let file = codeview_model::FileId::new(
        initial.root().id(),
        "src/lib.rs".parse().expect("source path"),
    );
    let lsp = LspWorkspace::with_client(
        initial.root().id(),
        root.clone(),
        fake_client("full", &external),
    )
    .await
    .expect("register LSP root");
    let prepared = lsp
        .prepare_document(
            file.clone(),
            Arc::from("fn one() {}\n"),
            initial.root_revision(),
        )
        .await
        .expect("didOpen");
    let session = prepared.session().clone();
    let selected = SelectedSymbol::new(
        SymbolId::new(file.clone(), vec!["one".to_owned()]).expect("symbol"),
        codeview_model::ByteOffset::new(3),
    );
    let mut controller = SymbolController::default();
    controller.select(
        selected.clone(),
        SymbolClass::Function,
        SelectionMode::Replace,
    );
    let opened = run_query(
        &mut controller,
        &session,
        &selected,
        initial.root_revision(),
        "fn one() {}\n",
    )
    .await;
    assert!(matches!(opened.status(), QueryStatus::Success(_)));

    std::fs::write(root.join("src/lib.rs"), "fn two() {}\n").expect("changed source");
    let changed = wait_for_next(&coordinator, initial.root_revision()).await;
    lsp.synchronize(&changed).await.expect("didChange");
    let changed_answer = run_query(
        &mut controller,
        &session,
        &selected,
        changed.root_revision(),
        "fn two() {}\n",
    )
    .await;
    assert_eq!(
        changed_answer.context().document_revision(),
        Some(DocumentRevision::from_content(b"fn two() {}\n"))
    );
    assert!(matches!(changed_answer.status(), QueryStatus::Success(_)));

    std::fs::remove_file(root.join("src/lib.rs")).expect("remove source");
    let removed = wait_for_next(&coordinator, changed.root_revision()).await;
    lsp.synchronize(&removed).await.expect("didClose");
    let closed = run_query(
        &mut controller,
        &session,
        &selected,
        removed.root_revision(),
        "fn two() {}\n",
    )
    .await;
    assert!(matches!(
        closed.status(),
        QueryStatus::Failed(LspError::DocumentNotOpen(actual)) if actual == &file
    ));

    drop((initial, changed, removed));
    Arc::try_unwrap(coordinator)
        .expect("test owns coordinator")
        .shutdown()
        .await
        .expect("shutdown coordinator");
}

async fn run_query(
    controller: &mut SymbolController,
    session: &ServerSession,
    selected: &SelectedSymbol,
    root: RootRevision,
    text: &str,
) -> QueryOutcome {
    let revisions = QueryRevisions::new(root, DocumentRevision::from_content(text.as_bytes()));
    let started = controller
        .begin_query(selected, QueryKind::Definition, revisions)
        .expect("start revision query");
    let outcome = session
        .query(started.query, started.cancellation.as_ref())
        .await;
    assert_eq!(
        controller.complete(&outcome),
        codeview_symbols::AnswerReceipt::Applied
    );
    outcome
}

async fn wait_for_next(
    coordinator: &WorkspaceCoordinator,
    previous: RootRevision,
) -> Arc<codeview_workspace::RevisionSnapshot> {
    let mut snapshots = coordinator.subscribe();
    coordinator.rescan().await.expect("start rescan");
    tokio::time::timeout(Duration::from_secs(10), async move {
        loop {
            let snapshot = snapshots.borrow_and_update().clone();
            if snapshot.root_revision() > previous && snapshot.status().is_terminal() {
                return snapshot;
            }
            snapshots.changed().await.expect("snapshot stream");
        }
    })
    .await
    .expect("next terminal revision timeout")
}
