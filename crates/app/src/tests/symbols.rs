use codeview_lsp::QueryKind;
use codeview_model::{ByteOffset, DocumentRevision, RootRevision, SymbolId};
use codeview_symbols::{QueryRevisions, SelectedSymbol, SelectionChange, SelectionMode};

use crate::app::symbols::{SymbolClass, SymbolController, query_kinds};

#[test]
fn loading_tracks_only_current_preparations_and_unanswered_queries() {
    let mut controller = SymbolController::default();
    let first = selected("first");
    let second = selected("second");
    controller.select(
        (first.clone(), SymbolClass::Function),
        SelectionMode::Replace,
    );
    let old = controller.generation();
    controller.set_preparing(old, true);
    controller.select((second.clone(), SymbolClass::Type), SelectionMode::Additive);
    let current = controller.generation();
    controller.set_preparing(current, true);

    controller.remove(first.id());
    assert!(!controller.set_preparing(old, false));
    assert!(controller.is_loading());
    controller.set_preparing(current, false);
    let mut queries = controller.begin_queries(&second, revisions());
    let last = queries.pop().expect("ожидается запрос");
    for request in queries {
        assert!(controller.abandon_query(request.query.query_id()));
    }
    assert!(controller.is_loading());
    assert!(controller.abandon_query(last.query.query_id()));
    assert!(!controller.is_loading());
}

#[test]
fn clearing_during_preparation_hides_progress_even_if_the_worker_finishes_later() {
    let mut controller = SymbolController::default();
    controller.select(
        (selected("edit"), SymbolClass::Function),
        SelectionMode::Replace,
    );
    let generation = controller.generation();
    controller.set_preparing(generation, true);
    assert!(controller.is_loading());

    controller.clear();
    assert!(!controller.is_loading());
    assert!(!controller.set_preparing(generation, false));
}

#[test]
fn replacement_cancels_pending_and_additive_preserves_it() {
    let mut controller = SymbolController::default();
    let first = selected("first");
    controller.select(
        (first.clone(), SymbolClass::Function),
        SelectionMode::Replace,
    );
    let started = controller
        .begin_query((&first, QueryKind::Definition), revisions())
        .expect("query starts");

    controller.select(
        (selected("second"), SymbolClass::Type),
        SelectionMode::Additive,
    );
    assert!(!started.cancellation.is_cancelled());
    controller.select(
        (selected("third"), SymbolClass::Variable),
        SelectionMode::Replace,
    );

    assert!(started.cancellation.is_cancelled());
    assert_eq!(controller.pending().count(), 0);
    assert_eq!(controller.state().selection().symbols().len(), 1);
}

#[test]
fn additive_duplicate_does_not_start_another_query_generation() {
    let mut controller = SymbolController::default();
    let selected = selected("run");
    controller.select(
        (selected.clone(), SymbolClass::Function),
        SelectionMode::Replace,
    );
    let generation = controller.generation();

    let change = controller.select((selected, SymbolClass::Function), SelectionMode::Additive);

    assert_eq!(change, SelectionChange::AlreadySelected);
    assert_eq!(controller.generation(), generation);
}

#[test]
fn removing_one_symbol_cancels_only_its_queries() {
    let mut controller = SymbolController::default();
    let first = selected("first");
    let second = selected("second");
    controller.select(
        (first.clone(), SymbolClass::Function),
        SelectionMode::Replace,
    );
    controller.select(
        (second.clone(), SymbolClass::Function),
        SelectionMode::Additive,
    );
    let first_query = controller
        .begin_query((&first, QueryKind::Definition), revisions())
        .expect("first query");
    let second_query = controller
        .begin_query((&second, QueryKind::Definition), revisions())
        .expect("second query");

    assert!(controller.remove(first.id()));

    assert!(first_query.cancellation.is_cancelled());
    assert!(!second_query.cancellation.is_cancelled());
    assert_eq!(controller.pending().count(), 1);
}

#[test]
fn removing_first_symbol_preserves_second_preparation() {
    // Arrange: оба документа ещё готовятся.
    let mut controller = SymbolController::default();
    let first = selected("first");
    let second = selected("second");
    controller.select(
        (first.clone(), SymbolClass::Function),
        SelectionMode::Replace,
    );
    let first_generation = controller.generation();
    controller.select((second.clone(), SymbolClass::Type), SelectionMode::Additive);
    let second_generation = controller.generation();
    assert!(controller.is_current(first.id(), first_generation));

    // Act: пользователь снимает выбор с первого символа.
    assert!(controller.remove(first.id()));

    // Assert: только второй результат подготовки может запустить запросы.
    assert!(!controller.is_current(first.id(), first_generation));
    assert!(controller.is_current(second.id(), second_generation));
}

#[test]
fn reselecting_removed_symbol_rejects_its_old_preparation() {
    // Arrange: документ ещё готовится, когда пользователь удаляет символ.
    let mut controller = SymbolController::default();
    let symbol = selected("run");
    controller.select(
        (symbol.clone(), SymbolClass::Function),
        SelectionMode::Replace,
    );
    let old = controller.generation();
    assert!(controller.remove(symbol.id()));

    // Act: пользователь снова добавляет тот же символ.
    controller.select(
        (symbol.clone(), SymbolClass::Function),
        SelectionMode::Additive,
    );

    // Assert: старый результат не относится к новому выбору.
    assert!(!controller.is_current(symbol.id(), old));
    assert!(controller.is_current(symbol.id(), controller.generation()));
}

#[test]
fn replacing_same_symbol_rejects_its_old_preparation() {
    // Arrange: первый запрос подготовки ещё не завершён.
    let mut controller = SymbolController::default();
    let symbol = selected("run");
    controller.select(
        (symbol.clone(), SymbolClass::Function),
        SelectionMode::Replace,
    );
    let old = controller.generation();

    // Act: пользователь повторяет обычный клик.
    controller.select(
        (symbol.clone(), SymbolClass::Function),
        SelectionMode::Replace,
    );

    // Assert: запросы запускает только последняя подготовка.
    assert!(!controller.is_current(symbol.id(), old));
    assert!(controller.is_current(symbol.id(), controller.generation()));
}

#[test]
fn symbol_classes_route_guide_query_families() {
    assert_eq!(
        query_kinds(SymbolClass::Function),
        [
            QueryKind::Definition,
            QueryKind::References,
            QueryKind::Callers,
            QueryKind::Callees,
        ]
    );
}

#[test]
fn type_queries_include_references_and_hierarchy() {
    assert_eq!(
        query_kinds(SymbolClass::Type),
        [
            QueryKind::Definition,
            QueryKind::References,
            QueryKind::Implementation,
            QueryKind::Ancestors,
            QueryKind::Descendants,
        ]
    );
}

#[test]
fn variable_queries_include_definition_type_and_references() {
    assert_eq!(
        query_kinds(SymbolClass::Variable),
        [
            QueryKind::Definition,
            QueryKind::TypeDefinition,
            QueryKind::References,
        ]
    );
}

fn selected(name: &str) -> SelectedSymbol {
    let file = codeview_model::FileId::new(
        codeview_model::RootId::new(),
        "src/lib.rs".parse().expect("fixture path"),
    );
    SelectedSymbol::new(
        SymbolId::new(file, vec![name.to_owned()]).expect("symbol id"),
        ByteOffset::new(3),
    )
}

fn revisions() -> QueryRevisions {
    QueryRevisions::new(
        RootRevision::new(1),
        DocumentRevision::from_content(b"fn run() {}\n"),
    )
}
