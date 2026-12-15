use codeview_lsp::QueryKind;
use codeview_model::{ByteOffset, DocumentRevision, FileId, RootId, RootRevision, SymbolId};
use codeview_symbols::{QueryRevisions, SelectedSymbol, SelectionMode};

use crate::symbols::{SymbolClass, SymbolController};

#[test]
fn only_successful_empty_answers_report_zero_locations() {
    use codeview_lsp::Capability;
    use codeview_symbols::AnswerState;

    // Arrange: ни один запрос не вернул адресов.
    let failed = AnswerState::Failed {
        reason: "Ошибка сервера".into(),
    };
    let unsupported = AnswerState::Unsupported(Capability::References);

    // Act: получаем одинаковые для карточки и списка подписи.
    let status = |state| super::answer_status(state, 0);

    // Assert: только успешный пустой ответ имеет числовой результат.
    assert_eq!(status(&AnswerState::Success), "0 locations");
    assert_eq!(status(&unsupported), "Unsupported · References");
    assert_eq!(status(&failed), "Failed");
    assert_eq!(status(&AnswerState::Cancelled), "Cancelled");
}

#[test]
fn old_position_cannot_start_a_query_for_the_same_name() {
    // Arrange: в файле два вызова с одним именем и разными смещениями.
    let file = FileId::new(RootId::new(), "src/lib.rs".parse().unwrap());
    let id = SymbolId::new(file, vec!["run".to_owned()]).unwrap();
    let first = SelectedSymbol::new(id.clone(), ByteOffset::new(0));
    let second = SelectedSymbol::new(id, ByteOffset::new(7));
    let revisions = QueryRevisions::new(
        RootRevision::new(1),
        DocumentRevision::from_content(b"run(); run();"),
    );
    let mut controller = SymbolController::default();
    controller.select(first.clone(), SymbolClass::Function, SelectionMode::Replace);
    controller.select(
        second.clone(),
        SymbolClass::Function,
        SelectionMode::Replace,
    );

    // Act: подготовка первого вызова завершилась после смены позиции.
    let old = controller.begin_query(&first, QueryKind::Definition, revisions);

    // Assert: индикатор и запрос относятся только к актуальной позиции.
    assert!(old.is_none());
    assert!(!controller.is_loading());
    assert!(
        controller
            .begin_query(&second, QueryKind::Definition, revisions)
            .is_some()
    );
}
