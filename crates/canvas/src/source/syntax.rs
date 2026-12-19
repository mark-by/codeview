use crate::SourceLine;
use std::sync::Arc;

mod lexer;

use super::SyntaxClass;

pub(super) fn highlight(source: Arc<str>, path: Option<&str>) -> Vec<SourceLine> {
    let mut classes = vec![SyntaxClass::PLAIN; source.len()];
    lexer::lex(&source, path, &mut classes);
    lines(source, &classes)
}

fn lines(source: Arc<str>, classes: &[SyntaxClass]) -> Vec<SourceLine> {
    let mut table = super::lines::Table::default();
    let mut result = Vec::new();
    let mut offset = 0_usize;
    for chunk in source.split_inclusive('\n') {
        let text = chunk.strip_suffix('\n').unwrap_or(chunk);
        let text = text.strip_suffix('\r').unwrap_or(text);
        let first = table.begin(offset);
        let mut start = 0;
        while start < text.len() {
            let Some(class) = classes.get(offset.saturating_add(start)).copied() else {
                break;
            };
            let mut end = start.saturating_add(char_len(text, start));
            while end < text.len() && classes.get(offset.saturating_add(end)) == Some(&class) {
                end = end.saturating_add(char_len(text, end));
            }
            table.push(offset.saturating_add(end), class);
            start = end;
        }
        result.push(first..table.len());
        offset = offset.saturating_add(chunk.len());
    }
    table.lines(source, result)
}

fn char_len(text: &str, index: usize) -> usize {
    text.get(index..)
        .and_then(|tail| tail.chars().next())
        .map_or(1, char::len_utf8)
}
