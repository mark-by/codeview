use codeview_model::{ByteOffset, TextRange};

use super::*;
use crate::{CodeCard, SourceExcerpt};

fn range(text: &str, part: &str) -> TextRange {
    let start = text.find(part).expect("фрагмент в исходнике");
    let offset = |n| ByteOffset::new(u32::try_from(n).expect("длина примера"));
    TextRange::new(offset(start), offset(start + part.len())).expect("диапазон")
}

#[test]
fn nested_hit_returns_to_parent_after_method_at_both_scales() {
    // В префиксе есть многобайтный текст, а перед методом — табуляция.
    let method = "fn edit() {\r\n\t\tcall();\r\n\t}";
    let outer = format!("impl Editor {{\r\n\t{method}\r\n}}");
    let text = format!("// файл\r\n{outer}\r\n");
    let parent = range(&text, "Editor");
    let child = range(&text, "edit");
    let source = SourceExcerpt::new(&text).with_blocks([
        (range(&text, &outer), parent, false),
        (range(&text, method), child, true),
    ]);

    for zoom in [0.25, 1.5] {
        let bounds = CanvasRect::new(CanvasPoint::new(-83., 20.), 999. * zoom, 150. * zoom);
        let card = CodeCard::new(&source, bounds, zoom);
        let metrics = (8. * zoom, zoom < 1.);
        let hit = |row| {
            let mut point = card.line(row).center();
            point.x = bounds.origin().x() + 120. * zoom;
            card.hit(point, metrics).map(|b| b.name_range())
        };

        assert_eq!(hit(0), None);
        assert_eq!(hit(1), Some(parent));
        assert_eq!(hit(3), Some(child));
        assert_eq!(hit(4), Some(child));
        assert_eq!(hit(5), Some(parent));
        assert_eq!(card.at(child.start()), Some(card.line(2)));
        assert_eq!(card.at(range(&text, "call").start()), Some(card.line(3)));
        assert_eq!(card.at(ByteOffset::new(u32::MAX)), None);
        if metrics.1 {
            assert!(card.hit(card.line(3).center(), metrics).is_none());
        }
        let block = source.declaration(child.start()).expect("метод");
        assert_eq!(block.rows(), 2..5);
        assert!(source.declaration(child.end()).is_none());
        assert!(source.declaration(range(&text, "call").start()).is_none());
    }
}
