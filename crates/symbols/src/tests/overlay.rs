use codeview_lsp::{Capability, LspError, QueryKind, QueryStatus, SymbolQuery};
use codeview_model::{
    ByteOffset, DocumentRevision, ExternalLocation, QueryId, RootRevision, SourceLocation,
    TextRange,
};

use crate::{
    AnswerOverlay, AnswerReceipt, AnswerState, LocationCategory, OutcomeContext, QueryRevisions,
    RejectReason, SymbolAnswer, SymbolsState,
};

use super::{context, current_document, file, request, symbol, workspace_location};

#[test]
fn answers_are_returned_newest_first() {
    let root = codeview_model::RootId::new();
    let first = symbol(root, "src/first.rs", "first");
    let second = symbol(root, "src/second.rs", "second");
    let mut overlay = AnswerOverlay::new();
    let older = overlay.begin_query(request(first, QueryKind::Definition));
    let newer = overlay.begin_query(request(second, QueryKind::References));
    apply_success(&mut overlay, &older, Vec::new());

    apply_success(&mut overlay, &newer, Vec::new());

    let ids: Vec<_> = overlay
        .answers()
        .iter()
        .map(SymbolAnswer::query_id)
        .collect();
    assert_eq!(ids, vec![newer.query_id(), older.query_id()]);
    assert_eq!(
        overlay.answers().first().unwrap().revisions(),
        QueryRevisions::new(RootRevision::new(7), current_document())
    );
}

#[test]
fn locations_are_categorized_and_connected_files_include_workspace_targets() {
    let root = codeview_model::RootId::new();
    let selected = symbol(root, "src/main.rs", "main");
    let destination = file(root, "src/destination.rs");
    let range = TextRange::new(ByteOffset::new(1), ByteOffset::new(3)).unwrap();
    let url = "file:///usr/local/lib/external.rs".parse().unwrap();
    let revision = DocumentRevision::from_content(b"fn external() {}");
    let external = SourceLocation::External(ExternalLocation::new(url, range, revision));
    let mut state = SymbolsState::new();
    state.select(selected.clone(), crate::SelectionMode::Replace);
    let query = state
        .begin_query(request(selected.clone(), QueryKind::Definition))
        .unwrap();

    apply_state_success(
        &mut state,
        &query,
        vec![workspace_location(destination.clone()), external],
    );

    let targets: Vec<_> = state.overlay().navigation_targets().collect();
    assert_eq!(targets.len(), 2);
    let first_target = targets.first().unwrap();
    assert_eq!(first_target.query_id(), query.query_id());
    assert_eq!(first_target.kind(), QueryKind::Definition);
    assert_eq!(
        first_target.location().category(),
        LocationCategory::Workspace
    );
    assert_eq!(
        targets.get(1).unwrap().location().category(),
        LocationCategory::External
    );
    assert!(
        targets
            .iter()
            .all(|target| target.symbol() == selected.id())
    );
    let files = state.connected_files();
    assert!(files.contains(selected.id().file()));
    assert!(files.contains(&destination));
    assert_eq!(files.len(), 2);
}

#[test]
fn navigation_keeps_each_destinations_own_call_sites() {
    let root = codeview_model::RootId::new();
    let mut overlay = AnswerOverlay::new();
    let selected = symbol(root, "src/main.rs", "main");
    let query = overlay.begin_query(request(selected, QueryKind::Callers));
    let caller = file(root, "src/caller.rs");
    let destination = workspace_location(caller.clone());
    let other = workspace_location(file(root, "src/other.rs"));
    let sites = [12, 21].map(|start| {
        let range = TextRange::new(ByteOffset::new(start), ByteOffset::new(start + 4)).unwrap();
        SourceLocation::Workspace(codeview_model::Location::new(caller.clone(), range))
    });
    let status = QueryStatus::Success(vec![other.clone(), destination.clone()]);

    overlay.apply_with_sites(context(&query), (&status, &[Vec::new(), sites.to_vec()]));

    let mut targets = overlay.navigation_targets();
    let first = targets.next().unwrap().location();
    assert_eq!(first.location(), &other);
    assert_eq!(first.call_sites(), []);
    let second = targets.next().unwrap().location();
    assert_eq!(second.location(), &destination);
    assert_eq!(second.call_sites(), sites);
    assert!(targets.next().is_none());
}

#[test]
fn unknown_query_is_rejected_without_disturbing_pending_query() {
    let root = codeview_model::RootId::new();
    let selected = symbol(root, "src/main.rs", "main");
    let mut overlay = AnswerOverlay::new();
    let pending = overlay.begin_query(request(selected, QueryKind::Definition));

    let receipt = apply_success(&mut overlay, &pending_with_id(QueryId::new()), Vec::new());

    assert_eq!(receipt, AnswerReceipt::Rejected(RejectReason::UnknownQuery));
    assert_eq!(
        apply_success(&mut overlay, &pending, Vec::new()),
        AnswerReceipt::Applied
    );
}

#[test]
fn changed_document_revision_rejects_answer_and_retires_query() {
    let root = codeview_model::RootId::new();
    let selected = symbol(root, "src/main.rs", "main");
    let mut overlay = AnswerOverlay::new();
    let query = overlay.begin_query(request(selected, QueryKind::Definition));
    let changed = OutcomeContext::new(
        query.query_id(),
        RootRevision::new(7),
        Some(DocumentRevision::from_content(b"changed")),
    );

    let receipt = overlay.apply_parts(changed, &QueryStatus::Success(Vec::new()));

    assert_eq!(
        receipt,
        AnswerReceipt::Rejected(RejectReason::DocumentRevision)
    );
    assert_eq!(overlay.answers(), &[]);
    assert_eq!(
        apply_success(&mut overlay, &query, Vec::new()),
        AnswerReceipt::Rejected(RejectReason::UnknownQuery)
    );
}

#[test]
fn changed_root_revision_is_rejected() {
    let root = codeview_model::RootId::new();
    let selected = symbol(root, "src/main.rs", "main");
    let mut overlay = AnswerOverlay::new();
    let query = overlay.begin_query(request(selected, QueryKind::Definition));
    let changed = OutcomeContext::new(
        query.query_id(),
        RootRevision::new(8),
        Some(current_document()),
    );

    let receipt = overlay.apply_parts(changed, &QueryStatus::Success(Vec::new()));

    assert_eq!(receipt, AnswerReceipt::Rejected(RejectReason::RootRevision));
    assert_eq!(overlay.answers(), &[]);
}

#[test]
fn stale_status_is_rejected() {
    let root = codeview_model::RootId::new();
    let selected = symbol(root, "src/main.rs", "main");
    let mut overlay = AnswerOverlay::new();
    let query = overlay.begin_query(request(selected, QueryKind::Definition));

    let receipt = overlay.apply_parts(context(&query), &QueryStatus::Stale);

    assert_eq!(receipt, AnswerReceipt::Rejected(RejectReason::Stale));
    assert_eq!(overlay.answers(), &[]);
}

#[test]
fn unsupported_failed_and_cancelled_states_are_explicit() {
    let cases = vec![
        (
            QueryStatus::Unsupported(Capability::References),
            AnswerState::Unsupported(Capability::References),
        ),
        (
            QueryStatus::Failed(LspError::UnknownRoot),
            AnswerState::Failed {
                reason: LspError::UnknownRoot.to_string(),
            },
        ),
        (QueryStatus::Cancelled, AnswerState::Cancelled),
    ];
    for (status, expected) in cases {
        let root = codeview_model::RootId::new();
        let selected = symbol(root, "src/main.rs", "main");
        let mut overlay = AnswerOverlay::new();
        let query = overlay.begin_query(request(selected, QueryKind::References));

        let receipt = overlay.apply_parts(context(&query), &status);

        assert_eq!(receipt, AnswerReceipt::Applied);
        let answer = overlay.answers().first().unwrap();
        assert_eq!(answer.state(), &expected);
        assert_eq!(answer.locations(), &[]);
    }
}

#[test]
fn missing_document_revision_rejects_successful_answer() {
    let root = codeview_model::RootId::new();
    let selected = symbol(root, "src/main.rs", "main");
    let mut overlay = AnswerOverlay::new();
    let query = overlay.begin_query(request(selected, QueryKind::Definition));
    let without_snapshot = OutcomeContext::new(query.query_id(), RootRevision::new(7), None);

    let receipt = overlay.apply_parts(without_snapshot, &QueryStatus::Success(Vec::new()));

    assert_eq!(
        receipt,
        AnswerReceipt::Rejected(RejectReason::DocumentRevision)
    );
    assert_eq!(overlay.answers(), &[]);
}

#[test]
fn failure_before_document_snapshot_is_not_misclassified_as_stale() {
    let root = codeview_model::RootId::new();
    let selected = symbol(root, "src/main.rs", "main");
    let mut overlay = AnswerOverlay::new();
    let query = overlay.begin_query(request(selected, QueryKind::Definition));
    let without_snapshot = OutcomeContext::new(query.query_id(), RootRevision::new(7), None);

    let receipt = overlay.apply_parts(
        without_snapshot,
        &QueryStatus::Failed(LspError::UnknownRoot),
    );

    assert_eq!(receipt, AnswerReceipt::Applied);
    assert!(matches!(
        overlay.answers().first().unwrap().state(),
        AnswerState::Failed { .. }
    ));
}

fn pending_with_id(id: QueryId) -> SymbolQuery {
    let root = codeview_model::RootId::new();
    let target = codeview_lsp::QueryTarget::new(
        file(root, "src/unknown.rs"),
        ByteOffset::new(0),
        QueryKind::Definition,
    );
    SymbolQuery::new(id, target, RootRevision::new(7))
}

fn apply_success(
    overlay: &mut AnswerOverlay,
    query: &SymbolQuery,
    locations: Vec<SourceLocation>,
) -> AnswerReceipt {
    overlay.apply_parts(context(query), &QueryStatus::Success(locations))
}

fn apply_state_success(
    state: &mut SymbolsState,
    query: &SymbolQuery,
    locations: Vec<SourceLocation>,
) {
    assert_eq!(
        state.apply_parts(context(query), &QueryStatus::Success(locations)),
        AnswerReceipt::Applied
    );
}
