use super::*;
use crate::canvas::card_source::EDIT_WIDTH;

#[test]
fn column_break_keeps_the_symbol_clickable_on_both_sides() -> Result<(), Box<dyn std::error::Error>>
{
    // Arrange: объявление занимает последнюю строку слева и первую справа.
    let name = TextRange::new(ByteOffset::new(198), ByteOffset::new(199))?;
    let body = TextRange::new(name.start(), ByteOffset::new(201))?;
    let text = "x\n".repeat(200);
    let source = SourceExcerpt::new(text.trim_end()).with_blocks([(body, name, true)]);
    let width = f32::from(u16::try_from(EDIT_WIDTH)?);
    let bounds = CanvasRect::new(CanvasPoint::new(30., 50.), width, 1100.);
    let card = CodeCard::new(&source, bounds, 0.5);
    let metrics = (4., false);

    // Act: проецируем имя и продолжение тела при половинном масштабе.
    let tail = TextRange::new(ByteOffset::new(200), body.end())?;
    let row = card.at(tail.start()).ok_or("нет строки")?;
    let first = card.token(name, metrics.0).ok_or("нет имени")?;
    let last = card.token(tail, metrics.0).ok_or("нет продолжения")?;
    let block = source.declaration(name.start()).ok_or("нет объявления")?;

    // Assert: обе части выбирают один блок, соседние строки его не выбирают.
    assert_eq!(row.origin().x(), bounds.center().x());
    assert_eq!(row.width(), bounds.width() * 0.5);
    assert_eq!(row.origin().y(), card.line(0).origin().y());
    assert_eq!(last.origin().x(), first.origin().x() + row.width());
    let mut parts = card.outlines(block, metrics);
    let left = parts.next().ok_or("нет левого контура")?;
    let right = parts.next().ok_or("нет правого контура")?;
    assert!(parts.next().is_none());
    assert!(left.contains(first.center()));
    assert!(right.contains(last.center()));
    assert!(left.right() < right.origin().x());
    assert_eq!(left.origin().y(), first.origin().y());
    assert_eq!(right.bottom(), last.bottom());
    assert_eq!(card.outline(block, metrics), left.union(right));
    assert_eq!(card.hit(first.center(), metrics), Some(block));
    assert_eq!(card.hit(last.center(), metrics), Some(block));
    assert_eq!(card.hit(card.line(0).center(), metrics), None);
    assert_eq!(card.hit(card.line(101).center(), metrics), None);
    Ok(())
}
