use std::{path::PathBuf, sync::Arc};

use codeview_lsp::{Language, LaunchProfile, LspClient, QueryKind, QueryOutcome, ServerSession};
use codeview_model::{ByteOffset, DocumentRevision, FileId, RootId, RootRevision, SymbolId};
use codeview_symbols::{AnswerReceipt, AnswerState, QueryRevisions, SelectedSymbol, SelectionMode};

use crate::app::{
    lsp_workspace::LspWorkspace,
    symbols::{QUERY_KINDS, SymbolClass, SymbolController},
};

struct FakeWorkspace {
    _temp: tempfile::TempDir,
    file: FileId,
    lsp: LspWorkspace,
}

impl FakeWorkspace {
    async fn new(mode: &str) -> Self {
        let temp = tempfile::tempdir().expect("temporary fake workspace");
        let root = temp.path().join("root");
        std::fs::create_dir(&root).expect("fake root");
        let external = temp.path().join("external.rs");
        std::fs::write(&external, "fn external() {}\n").expect("external source");
        let client = fake_client(mode, &external);
        let root_id = RootId::new();
        let lsp = LspWorkspace::with_client(root_id, root, client)
            .await
            .expect("register fake root");
        let file = FileId::new(root_id, "src/lib.rs".parse().expect("fixture path"));
        Self {
            _temp: temp,
            file,
            lsp,
        }
    }

    async fn prepare(&self, text: &str, revision: u64) -> codeview_lsp::ServerSession {
        self.lsp
            .prepare_document(
                (self.file.clone(), Arc::from(text)),
                RootRevision::new(revision),
            )
            .await
            .expect("prepare fake document")
            .session()
            .clone()
    }

    fn selected(&self) -> SelectedSymbol {
        selected(self.file.clone())
    }
}

#[tokio::test]
async fn all_query_kinds_produce_independent_newest_first_answers() {
    let fixture = FakeWorkspace::new("full").await;
    let session = fixture.prepare("fn one() {}\n", 1).await;
    let selected = fixture.selected();
    let mut controller = SymbolController::default();
    controller.select(
        (selected.clone(), SymbolClass::Function),
        SelectionMode::Replace,
    );

    for kind in QUERY_KINDS {
        run_query(
            &mut controller,
            &session,
            (&selected, kind, revisions("fn one() {}\n", 1)),
        )
        .await;
    }

    let answers = controller.state().overlay().answers();
    assert_eq!(answers.len(), QUERY_KINDS.len());
    let actual: Vec<_> = answers
        .iter()
        .map(codeview_symbols::SymbolAnswer::kind)
        .collect();
    let expected: Vec<_> = QUERY_KINDS.into_iter().rev().collect();
    assert_eq!(actual, expected);
    assert!(
        answers
            .iter()
            .all(|answer| answer.state() == &AnswerState::Success)
    );
    assert_eq!(controller.pending().count(), 0);
}

#[tokio::test]
async fn unsupported_cancelled_and_failed_answers_remain_independent() {
    let fixture = FakeWorkspace::new("limited").await;
    let session = fixture.prepare("fn one() {}\n", 1).await;
    let selected = fixture.selected();
    let mut controller = SymbolController::default();
    controller.select(
        (selected.clone(), SymbolClass::Function),
        SelectionMode::Replace,
    );
    run_query(
        &mut controller,
        &session,
        (
            &selected,
            QueryKind::References,
            revisions("fn one() {}\n", 1),
        ),
    )
    .await;

    let cancelled = controller
        .begin_query(
            (&selected, QueryKind::Definition),
            revisions("fn one() {}\n", 1),
        )
        .expect("cancelled query");
    cancelled.cancellation.cancel();
    let outcome = session
        .query(cancelled.query, cancelled.cancellation.as_ref())
        .await;
    assert_eq!(controller.complete(&outcome), AnswerReceipt::Applied);

    let missing = SelectedSymbol::new(
        SymbolId::new(
            FileId::new(fixture.file.root(), "src/missing.rs".parse().expect("path")),
            vec!["missing".to_owned()],
        )
        .expect("missing symbol"),
        ByteOffset::new(3),
    );
    controller.select(
        (missing.clone(), SymbolClass::Function),
        SelectionMode::Additive,
    );
    run_query(
        &mut controller,
        &session,
        (
            &missing,
            QueryKind::Definition,
            revisions("fn one() {}\n", 1),
        ),
    )
    .await;

    let answers = controller.state().overlay().answers();
    assert_eq!(answers.len(), 3);
    assert!(matches!(
        answers.first().map(codeview_symbols::SymbolAnswer::state),
        Some(AnswerState::Failed { .. })
    ));
    assert_eq!(
        answers.get(1).map(codeview_symbols::SymbolAnswer::state),
        Some(&AnswerState::Cancelled)
    );
    assert!(matches!(
        answers.get(2).map(codeview_symbols::SymbolAnswer::state),
        Some(AnswerState::Unsupported(_))
    ));
}

pub(super) async fn run_query(
    controller: &mut SymbolController,
    session: &ServerSession,
    (selected, kind, revisions): (&SelectedSymbol, QueryKind, QueryRevisions),
) -> QueryOutcome {
    let started = controller
        .begin_query((selected, kind), revisions)
        .expect("start query");
    let outcome = session
        .query(started.query, started.cancellation.as_ref())
        .await;
    assert_eq!(controller.complete(&outcome), AnswerReceipt::Applied);
    outcome
}

fn selected(file: FileId) -> SelectedSymbol {
    SelectedSymbol::new(
        SymbolId::new(file, vec!["one".to_owned()]).expect("selected symbol"),
        ByteOffset::new(3),
    )
}

fn revisions(text: &str, root: u64) -> QueryRevisions {
    QueryRevisions::new(
        RootRevision::new(root),
        DocumentRevision::from_content(text.as_bytes()),
    )
}

pub(super) fn fake_client(mode: &str, external: &std::path::Path) -> LspClient {
    let server = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../lsp/tests/fake_server.py");
    let profile = LaunchProfile::new(
        Language::Rust,
        PathBuf::from("python3"),
        vec![
            server.to_string_lossy().into_owned(),
            "--mode".to_owned(),
            mode.to_owned(),
            "--external-uri".to_owned(),
            format!("file://{}", external.display()),
        ],
    )
    .expect("fake launch profile");
    LspClient::new()
        .with_cache_dir(external.parent().expect("fixture cache parent").to_owned())
        .with_profile(profile)
}
