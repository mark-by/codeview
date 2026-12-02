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
    let mut offset = 0;
    for chunk in source.split_inclusive('\n') {
        let text = chunk.strip_suffix('\n').unwrap_or(chunk);
        let text = text.strip_suffix('\r').unwrap_or(text);
        let mut spans = Vec::new();
        let mut start = 0;
        while start < text.len() {
            let Some(class) = classes.get(offset + start).copied() else {
                break;
            };
            let mut end = start + char_len(text, start);
            while end < text.len() && classes.get(offset + end) == Some(&class) {
                end += char_len(text, end);
            }
            let Some(span) = source.get(offset + start..offset + end) else {
                break;
            };
            spans.push(SourceSpan::from_class(span, class));
            start = end;
        }
        result.push(SourceLine::new(spans));
        offset += chunk.len();
    }
    result
}

fn char_len(text: &str, index: usize) -> usize {
    text.get(index..)
        .and_then(|tail| tail.chars().next())
        .map_or(1, char::len_utf8)
}
