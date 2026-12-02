use codeview_lsp::{QueryKind, QueryStatus, SymbolQuery};
use codeview_model::QueryId;

use crate::{AnswerOverlay, AnswerReceipt, SelectionMode, SymbolsState};

use super::{context, request, symbol};

#[test]
fn disabled_kind_hides_answers_and_navigation_without_deleting_them() {
    let (mut state, _) = state_with_answer(QueryKind::Callers);

    state.set_kind_enabled(QueryKind::Callers, false);

    assert_eq!(state.overlay().visible_answers().count(), 0);
    assert_eq!(state.overlay().navigation_targets().count(), 0);
    assert_eq!(state.overlay().answers().len(), 1);
}

#[test]
fn disabled_kind_can_be_enabled_again() {
    let (mut state, _) = state_with_answer(QueryKind::Callers);
    state.set_kind_enabled(QueryKind::Callers, false);

    state.set_kind_enabled(QueryKind::Callers, true);

    assert_eq!(state.overlay().visible_answers().count(), 1);
}

#[test]
fn answer_filter_disables_one_answer_within_an_enabled_kind() {
    let root = codeview_model::RootId::new();
    let first = symbol(root, "src/first.rs", "first");
    let second = symbol(root, "src/second.rs", "second");
    let mut overlay = AnswerOverlay::new();
    let first_query = overlay.begin_query(request(first, QueryKind::References));
    let second_query = overlay.begin_query(request(second, QueryKind::References));
    apply_success(&mut overlay, &first_query);
    apply_success(&mut overlay, &second_query);

    assert!(overlay.set_answer_enabled(second_query.query_id(), false));

    let visible: Vec<_> = overlay.visible_answers().collect();
    assert_eq!(visible.len(), 1);
    assert_eq!(visible.first().unwrap().query_id(), first_query.query_id());
    assert!(!overlay.answers().first().unwrap().enabled());
}

#[test]
fn disabled_answer_can_be_enabled_again() {
    let (mut state, query) = state_with_answer(QueryKind::References);
    state.set_answer_enabled(query.query_id(), false);

    assert!(state.set_answer_enabled(query.query_id(), true));

    assert_eq!(state.overlay().visible_answers().count(), 1);
}

#[test]
fn changing_unknown_answer_filter_returns_false() {
    let (mut state, _) = state_with_answer(QueryKind::References);

    assert!(!state.set_answer_enabled(QueryId::new(), false));
}

fn state_with_answer(kind: QueryKind) -> (SymbolsState, SymbolQuery) {
    let root = codeview_model::RootId::new();
    let selected = symbol(root, "src/main.rs", "main");
    let mut state = SymbolsState::new();
    state.select(selected.clone(), SelectionMode::Replace);
    let query = state.begin_query(request(selected, kind)).unwrap();
    assert_eq!(
        state.apply_parts(context(&query), &QueryStatus::Success(Vec::new())),
        AnswerReceipt::Applied
    );
    (state, query)
}

fn apply_success(overlay: &mut AnswerOverlay, query: &SymbolQuery) {
    assert_eq!(
        overlay.apply_parts(context(query), &QueryStatus::Success(Vec::new())),
        AnswerReceipt::Applied
    );
}
