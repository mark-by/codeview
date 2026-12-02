use codeview_lsp::QueryKind;
use codeview_model::{ByteOffset, DocumentRevision, RootRevision, SymbolId};
use codeview_symbols::{QueryRevisions, SelectedSymbol, SelectionChange, SelectionMode};

use crate::symbols::{SymbolClass, SymbolController, query_kinds};

#[test]
fn replacement_cancels_pending_and_additive_preserves_it() {
    let mut controller = SymbolController::default();
    let first = selected("first");
    controller.select(first.clone(), SymbolClass::Function, SelectionMode::Replace);
    let started = controller
        .begin_query(&first, QueryKind::Definition, revisions())
        .expect("query starts");

    controller.select(
        selected("second"),
        SymbolClass::Type,
        SelectionMode::Additive,
    );
    assert!(!started.cancellation.is_cancelled());
    controller.select(
        selected("third"),
        SymbolClass::Variable,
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
        selected.clone(),
        SymbolClass::Function,
        SelectionMode::Replace,
    );
    let generation = controller.generation();

    let change = controller.select(selected, SymbolClass::Function, SelectionMode::Additive);

    assert_eq!(change, SelectionChange::AlreadySelected);
    assert_eq!(controller.generation(), generation);
}

#[test]
fn removing_one_symbol_cancels_only_its_queries() {
    let mut controller = SymbolController::default();
    let first = selected("first");
    let second = selected("second");
    controller.select(first.clone(), SymbolClass::Function, SelectionMode::Replace);
    controller.select(
        second.clone(),
        SymbolClass::Function,
        SelectionMode::Additive,
    );
    let first_query = controller
        .begin_query(&first, QueryKind::Definition, revisions())
        .expect("first query");
    let second_query = controller
        .begin_query(&second, QueryKind::Definition, revisions())
        .expect("second query");

    assert!(controller.remove(first.id()));

    assert!(first_query.cancellation.is_cancelled());
    assert!(!second_query.cancellation.is_cancelled());
    assert_eq!(controller.pending().count(), 1);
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
    assert_eq!(
        query_kinds(SymbolClass::Type),
        [
            QueryKind::Definition,
            QueryKind::Implementation,
            QueryKind::Ancestors,
            QueryKind::Descendants,
        ]
    );
    assert_eq!(
        query_kinds(SymbolClass::Variable),
        [QueryKind::TypeDefinition, QueryKind::References]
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
