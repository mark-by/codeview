use crate::{SourceLine, SourceSpan};

mod lexer;

use super::SyntaxClass;

pub(super) fn highlight(source: &str, path: Option<&str>) -> Vec<SourceLine> {
    let mut classes = vec![SyntaxClass::PLAIN; source.len()];
    lexer::lex(source, path, &mut classes);
    lines(source, &classes)
}

fn lines(source: &str, classes: &[SyntaxClass]) -> Vec<SourceLine> {
    let mut result = Vec::new();
    let mut offset = 0_usize;
    for chunk in source.split_inclusive('\n') {
        let text = chunk.strip_suffix('\n').unwrap_or(chunk);
        let text = text.strip_suffix('\r').unwrap_or(text);
        let mut spans = Vec::new();
        let mut start = 0;
        while start < text.len() {
            let Some(class) = classes.get(offset.saturating_add(start)).copied() else {
                break;
            };
            let mut end = start.saturating_add(char_len(text, start));
            while end < text.len() && classes.get(offset.saturating_add(end)) == Some(&class) {
                end = end.saturating_add(char_len(text, end));
            }
            let Some(span) = source.get(offset.saturating_add(start)..offset.saturating_add(end))
            else {
                break;
            };
            spans.push(SourceSpan::from_class(span, class));
            start = end;
        }
        result.push(SourceLine::new(spans));
        offset = offset.saturating_add(chunk.len());
    }
    result
}

fn char_len(text: &str, index: usize) -> usize {
    text.get(index..)
        .and_then(|tail| tail.chars().next())
        .map_or(1, char::len_utf8)
}
