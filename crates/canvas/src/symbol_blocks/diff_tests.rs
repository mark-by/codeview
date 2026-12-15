use std::sync::Arc;

use codeview_model::{RelativePath, RootId};

use super::*;
use crate::{DiffHunk, DiffMode, DiffOptions};

#[test]
fn split_wrap_keeps_symbol_in_the_working_column() -> Result<(), Box<dyn std::error::Error>> {
    // Arrange: имя находится в продолжении первой строки после заголовка.
    let file = FileId::new(RootId::new(), RelativePath::new("main.rs")?);
    let prefix = "a".repeat(120);
    let text = format!("{prefix}needle");
    let end = ByteOffset::new(u32::try_from(text.len())?);
    let name = TextRange::new(ByteOffset::new(u32::try_from(prefix.len())?), end)?;
    let body = TextRange::new(ByteOffset::new(0), end)?;
    let source = SourceExcerpt::new(&text)
        .with_blocks([(body, name, true)])
        .with_diff(
            Some(Arc::from("old")),
            vec![DiffHunk {
                old: 0..1,
                new: 0..1,
            }],
        );
    let options = DiffOptions {
        mode: DiffMode::Split,
        ..Default::default()
    };
    let rows = source.project_diff(&file, &options).ok_or("нет строк")?;
    let bounds = CanvasRect::new(CanvasPoint::default(), 2106., 500.);
    let metrics = (8., false);

    // Act: берём координаты имени и проверяем выбор блока по этим координатам.
    let card = CodeCard::new(&source, bounds, 1.).with_diff(Some(&rows), options.mode);
    let row = card.at(name.start()).ok_or("нет строки")?;
    let token = card.token(name, metrics.0).ok_or("нет имени")?;
    let block = card.hit(token.center(), metrics).ok_or("нет блока")?;
    let outline = card.outline(block, metrics);

    // Assert: контур доходит до продолжения, но не захватывает базовую версию.
    assert_eq!(block.name_range(), name);
    assert_eq!(row.width(), bounds.width());
    assert!((row.center().y() - edit_row_center(2)).abs() < 0.001);
    assert_eq!(token.center().y(), row.center().y());
    // В правой колонке перед именем остаётся 20 символов из 120.
    let expected_x = 27.0_f32.mul_add(metrics.0, bounds.center().x() + 8.);
    assert!((token.origin().x() - expected_x).abs() < 0.001);
    assert_eq!(outline.bottom(), row.bottom());
    let old = CanvasPoint::new(
        bounds.width().mul_add(-0.5, token.center().x()),
        token.center().y(),
    );
    assert!(card.hit(old, metrics).is_none());
    Ok(())
}

#[test]
fn folded_declaration_anchors_to_gap_without_a_clickable_symbol()
-> Result<(), Box<dyn std::error::Error>> {
    // Arrange: неизменённое объявление скрыто вместе с первой строкой.
    let file = FileId::new(RootId::new(), RelativePath::new("context.rs")?);
    let name = TextRange::new(ByteOffset::new(2), ByteOffset::new(5))?;
    let body = TextRange::new(ByteOffset::new(0), name.end())?;
    let source = SourceExcerpt::new("a\nfoo").with_blocks([(body, name, true)]);
    let options = DiffOptions {
        collapse: true,
        ..Default::default()
    };
    let rows = source.project_diff(&file, &options).ok_or("нет строк")?;
    let bounds = CanvasRect::new(CanvasPoint::default(), 999., 100.);
    let card = CodeCard::new(&source, bounds, 1.).with_diff(Some(&rows), options.mode);

    // Act: запрашиваем положение скрытого имени.
    let row = card.at(name.start()).ok_or("нет разделителя")?;

    // Assert: координаты указывают на разделитель, а не на текст объявления.
    assert_eq!(row, card.line(0));
    assert!(card.token(name, 8.).is_none());
    assert!(card.hit(row.center(), (8., false)).is_none());
    Ok(())
}
