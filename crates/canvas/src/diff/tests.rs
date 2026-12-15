use std::sync::Arc;

use codeview_model::{FileId, RelativePath, RootId};

use super::{DiffCell, DiffHunk, DiffKind, DiffMode, DiffOptions, DiffRow};
use crate::SourceExcerpt;

fn file(path: &str) -> FileId {
    let root = RootId::new();
    FileId::new(root, RelativePath::new(path).expect("относительный путь"))
}

fn options(mode: DiffMode) -> DiffOptions {
    DiffOptions {
        mode,
        ..DiffOptions::default()
    }
}

#[test]
fn unified_maps_working_bytes_after_deletions_and_tab_wrap() {
    // Arrange: табуляция заполняет строку до сотого столбца.
    let prefix = format!("{}\t", "я".repeat(97));
    let text = format!("{prefix}猫\r\nend\n");
    let source = SourceExcerpt::new(&text).with_diff(
        Some(Arc::from("before\r\nend\n")),
        vec![DiffHunk {
            old: 0..1,
            new: 0..1,
        }],
    );

    // Act: замена в Unified занимает три экранные строки.
    let diff = source
        .project_diff(&file("a"), &options(DiffMode::Unified))
        .expect("Unified");

    // Assert: удаление не получает координаты рабочей версии.
    let lines: Vec<_> = diff
        .rows()
        .iter()
        .map(|row| {
            let DiffRow::Code {
                left: None,
                right: Some(cell),
            } = row
            else {
                panic!("ожидалась одна колонка");
            };
            (cell.old, cell.new, cell.kind, cell.text.as_ref())
        })
        .collect();
    assert_eq!(
        lines,
        [
            (Some(0), None, DiffKind::Removed, "before"),
            (None, Some(0), DiffKind::Added, prefix.as_str()),
            (None, Some(0), DiffKind::Added, "猫"),
            (Some(1), Some(1), DiffKind::Equal, "end"),
        ]
    );
    assert_eq!(diff.logical_row(0), None);
    assert_eq!(diff.display_row(0), Some(1));
    assert_eq!(diff.row_for_byte(0, 0), Some(1));
    assert_eq!(diff.row_for_byte(0, prefix.len()), Some(2));
    assert_eq!(diff.row_for_byte(0, 1), None);
    assert_eq!(diff.logical_row(2), Some(0));
    assert_eq!(diff.display_row(1), Some(3));
    assert_eq!(diff.display_row(2), None);
}

#[test]
fn split_resumes_alignment_after_wrapped_replacement_and_insertion() {
    // Arrange: прежняя строка длиннее новой на один перенос.
    let base = format!("{}я\nend", "x".repeat(100));
    let source = SourceExcerpt::new("new\nextra\nend").with_diff(
        Some(Arc::from(base)),
        vec![DiffHunk {
            old: 0..1,
            new: 0..2,
        }],
    );

    // Act: вторая строка блока не должна занять место переноса слева.
    let diff = source
        .project_diff(&file("a"), &options(DiffMode::Split))
        .expect("Split");

    // Assert: после вставки номера версий различаются на единицу.
    assert!(matches!(
        diff.rows(),
        [
            DiffRow::Heading,
            DiffRow::Code {
                left: Some(_),
                right: Some(_)
            },
            DiffRow::Code {
                left: Some(DiffCell {
                    offset: 100,
                    continued: true,
                    ..
                }),
                right: None,
            },
            DiffRow::Code {
                left: None,
                right: Some(DiffCell { new: Some(1), .. })
            },
            DiffRow::Code {
                left: Some(DiffCell { old: Some(1), .. }),
                right: Some(DiffCell { new: Some(2), .. }),
            },
        ]
    ));
    assert_eq!(diff.logical_row(0), None);
    assert_eq!(diff.display_row(0), Some(1));
    assert_eq!(diff.display_row(2), Some(4));
    assert_eq!(diff.logical_row(4), Some(2));
}

#[test]
fn changes_expands_only_the_requested_gap_of_one_file() {
    // Arrange: оставляем по одной строке контекста с обеих сторон.
    let target = file("a");
    let source = SourceExcerpt::new("0\n1\n2\nnew\n4\n5\n6").with_diff(
        Some(Arc::from("0\n1\n2\nold\n4\n5\n6")),
        vec![DiffHunk {
            old: 3..4,
            new: 3..4,
        }],
    );
    let options = DiffOptions {
        collapse: true,
        context: 1,
        expanded: [(target.clone(), 0), (file("b"), 5)].into(),
        ..DiffOptions::default()
    };

    // Act: раскрываем начало файла, но не конец.
    let diff = source.project_diff(&target, &options).expect("Changes");

    // Assert: переход к последней строке находит начало скрытого промежутка.
    assert_eq!(diff.display_row(1), Some(1));
    assert!(matches!(
        diff.rows().get(3),
        Some(DiffRow::Code {
            left: None,
            right: Some(DiffCell {
                kind: DiffKind::Modified,
                ..
            }),
        })
    ));
    assert_eq!(diff.display_row(6), Some(5));
    assert_eq!(diff.logical_row(5), Some(5));
    assert_eq!(diff.expanded_gap(6), Some(5));
    assert_eq!(diff.expanded_gap(1), None);
}

#[test]
fn unchanged_file_folds_as_one_gap_even_with_context() {
    // Arrange: у неизменённого файла нет данных Git.
    let source = SourceExcerpt::new("one\ntwo\n");
    let options = DiffOptions {
        collapse: true,
        ..DiffOptions::default()
    };

    // Act: сворачиваем весь файл.
    let diff = source.project_diff(&file("a"), &options).expect("Changes");

    // Assert: обе строки ведут к одному разделителю.
    assert_eq!(diff.rows(), &[DiffRow::Gap { start: 0, count: 2 }]);
    assert_eq!(diff.row_for_byte(1, 2), Some(0));
    assert_eq!(diff.expanded_gap(1), Some(0));
}

#[test]
fn insertion_does_not_shift_the_text_of_a_later_deletion() {
    // Arrange: между вставкой и удалением осталась общая строка.
    let source = SourceExcerpt::new("one\nadded\ntwo\nend").with_diff(
        Some(Arc::from("one\ntwo\nremoved\nend")),
        vec![
            DiffHunk {
                old: 1..1,
                new: 1..2,
            },
            DiffHunk {
                old: 2..3,
                new: 3..3,
            },
        ],
    );

    // Act: сравниваем две версии в одной колонке.
    let diff = source
        .project_diff(&file("a"), &options(DiffMode::Unified))
        .expect("Unified");

    // Assert: текст и номер удаления должны принадлежать одной строке HEAD.
    let removed = diff.rows().get(3);
    assert_eq!(
        removed,
        Some(&DiffRow::Code {
            left: None,
            right: Some(DiffCell {
                old: Some(2),
                new: None,
                kind: DiffKind::Removed,
                text: Arc::from("removed"),
                offset: 0,
                continued: false,
            })
        })
    );
    assert_eq!(diff.display_row(3), Some(4));
}

#[test]
fn split_leaves_the_missing_version_empty() {
    // Arrange: один файл появился, а другой удалён.
    let added = SourceExcerpt::new("added").with_diff(
        None,
        vec![DiffHunk {
            old: 0..0,
            new: 0..1,
        }],
    );
    let deleted = SourceExcerpt::new("").with_diff(
        Some(Arc::from("deleted")),
        vec![DiffHunk {
            old: 0..1,
            new: 0..0,
        }],
    );

    for (source, old, new) in [
        (added, None, Some("added")),
        (deleted, Some("deleted"), None),
    ] {
        // Act: сравниваем с отсутствующей версией.
        let diff = source
            .project_diff(&file("a"), &options(DiffMode::Split))
            .expect("Split");

        // Assert: пустая колонка не содержит ни номера, ни текста.
        let [DiffRow::Heading, DiffRow::Code { left, right }] = diff.rows() else {
            panic!("ожидалась одна строка под заголовком");
        };
        assert_eq!(left.as_ref().map(|cell| cell.text.as_ref()), old);
        assert_eq!(right.as_ref().map(|cell| cell.text.as_ref()), new);
    }
}

#[test]
fn default_changes_uses_original_source_rows() {
    // Arrange: обычная карточка уже содержит строки и метки.
    let source = SourceExcerpt::new("new").with_change_counts((1, 0), true);

    // Act: запрашиваем проекцию без сворачивания.
    let diff = source.project_diff(&file("a"), &DiffOptions::default());

    // Assert: не создаём вторую копию строк.
    assert_eq!(diff, None);
}

#[test]
fn deleted_file_has_no_working_row_even_with_context() {
    // Arrange: в HEAD есть перевод строки в конце, рабочей версии нет.
    let source = SourceExcerpt::new("").with_diff(
        Some(Arc::from("old\n")),
        vec![DiffHunk {
            old: 0..1,
            new: 0..0,
        }],
    );
    for (mode, expected) in [
        (DiffMode::Changes, 0),
        (DiffMode::Unified, 1),
        (DiffMode::Split, 2),
    ] {
        let options = DiffOptions {
            mode,
            collapse: true,
            ..DiffOptions::default()
        };

        // Act: строим карточку для удаления.
        let diff = source.project_diff(&file("a"), &options).expect("удаление");

        // Assert: в Changes нет строк, в Split есть заголовок и удаление, в Unified только удаление.
        assert_eq!(diff.rows().len(), expected);
        assert_eq!(diff.display_row(0), None);
        assert_eq!(diff.row_for_byte(0, 0), None);
        assert!((0..expected).all(|row| diff.logical_row(row).is_none()));
    }
}
