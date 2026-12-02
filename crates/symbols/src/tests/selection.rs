use codeview_lsp::{QueryKind, QueryStatus};

use crate::{AnswerReceipt, RejectReason, SelectionChange, SelectionMode, SymbolsState};

use super::{context, request, symbol};

#[test]
fn replacement_clears_previous_selection_and_answers() {
    let root = codeview_model::RootId::new();
    let first = symbol(root, "src/first.rs", "first");
    let second = symbol(root, "src/second.rs", "second");
    let mut state = SymbolsState::new();
    state.select(first.clone(), SelectionMode::Replace);
    let query = state
        .begin_query(request(first, QueryKind::Definition))
        .unwrap();
    let receipt = state.apply_parts(context(&query), &QueryStatus::Success(Vec::new()));
    assert_eq!(receipt, AnswerReceipt::Applied);

    let change = state.select(second.clone(), SelectionMode::Replace);

    assert_eq!(change, SelectionChange::Replaced);
    assert_eq!(state.selection().symbols(), &[second]);
    assert_eq!(state.overlay().answers(), &[]);
}

#[test]
fn replacement_rejects_pending_answer_from_previous_selection() {
    let root = codeview_model::RootId::new();
    let first = symbol(root, "src/first.rs", "first");
    let second = symbol(root, "src/second.rs", "second");
    let mut state = SymbolsState::new();
    state.select(first.clone(), SelectionMode::Replace);
    let query = state
        .begin_query(request(first, QueryKind::Definition))
        .unwrap();

    state.select(second, SelectionMode::Replace);

    assert_eq!(
        state.apply_parts(context(&query), &QueryStatus::Success(Vec::new())),
        AnswerReceipt::Rejected(RejectReason::UnknownQuery)
    );
    assert_eq!(state.overlay().answers(), &[]);
}

#[test]
fn additive_selection_preserves_existing_symbols_and_answers() {
    let root = codeview_model::RootId::new();
    let first = symbol(root, "src/first.rs", "first");
    let second = symbol(root, "src/second.rs", "second");
    let mut state = SymbolsState::new();
    state.select(first.clone(), SelectionMode::Replace);
    let query = state
        .begin_query(request(first.clone(), QueryKind::References))
        .unwrap();
    state.apply_parts(context(&query), &QueryStatus::Success(Vec::new()));

    let change = state.select(second.clone(), SelectionMode::Additive);

    assert_eq!(change, SelectionChange::Added);
    assert_eq!(state.selection().symbols(), &[first, second]);
    assert_eq!(state.overlay().answers().len(), 1);
}

#[test]
fn additive_duplicate_leaves_selection_unchanged() {
    let root = codeview_model::RootId::new();
    let selected = symbol(root, "src/main.rs", "main");
    let mut state = SymbolsState::new();
    state.select(selected.clone(), SelectionMode::Replace);

    let change = state.select(selected.clone(), SelectionMode::Additive);

    assert_eq!(change, SelectionChange::AlreadySelected);
    assert_eq!(state.selection().symbols(), &[selected]);
}

#[test]
fn removing_symbol_rejects_its_pending_query() {
    let root = codeview_model::RootId::new();
    let selected = symbol(root, "src/main.rs", "main");
    let mut state = SymbolsState::new();
    state.select(selected.clone(), SelectionMode::Replace);
    let query = state
        .begin_query(request(selected.clone(), QueryKind::Callees))
        .unwrap();

    assert!(state.remove(selected.id()));

    assert_eq!(state.selection().symbols(), &[]);
    assert_eq!(
        state.apply_parts(context(&query), &QueryStatus::Success(Vec::new())),
        AnswerReceipt::Rejected(RejectReason::UnknownQuery)
    );
}

#[test]
fn removing_symbol_removes_its_completed_answers() {
    let root = codeview_model::RootId::new();
    let selected = symbol(root, "src/main.rs", "main");
    let mut state = SymbolsState::new();
    state.select(selected.clone(), SelectionMode::Replace);
    let query = state
        .begin_query(request(selected.clone(), QueryKind::Callees))
        .unwrap();
    state.apply_parts(context(&query), &QueryStatus::Success(Vec::new()));

    assert!(state.remove(selected.id()));

    assert_eq!(state.overlay().answers(), &[]);
}

#[test]
fn clear_removes_selection_answers_and_pending_queries() {
    let root = codeview_model::RootId::new();
    let selected = symbol(root, "src/main.rs", "main");
    let mut state = SymbolsState::new();
    state.select(selected.clone(), SelectionMode::Replace);
    let completed = state
        .begin_query(request(selected.clone(), QueryKind::Definition))
        .unwrap();
    let pending = state
        .begin_query(request(selected, QueryKind::References))
        .unwrap();
    state.apply_parts(context(&completed), &QueryStatus::Success(Vec::new()));

    state.clear();

    assert_eq!(state.selection().symbols(), &[]);
    assert_eq!(state.overlay().answers(), &[]);
    assert_eq!(
        state.apply_parts(context(&pending), &QueryStatus::Success(Vec::new())),
        AnswerReceipt::Rejected(RejectReason::UnknownQuery)
    );
}
