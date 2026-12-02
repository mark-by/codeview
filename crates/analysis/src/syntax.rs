use codeview_model::{ByteOffset, TextRange};
use tree_sitter::Node;

use crate::ExtractionError;

pub(crate) fn url_path(value: &str) -> Option<&str> {
    let path = value.split(['?', '#']).next()?;
    (!path.is_empty()
        && !path.starts_with("//")
        && !path.ends_with('/')
        && !path.contains([':', '\\', '\0', '%', '&']))
    .then_some(path)
}

pub(crate) fn text_range(start: usize, end: usize) -> Result<TextRange, ExtractionError> {
    let start =
        u32::try_from(start).map_err(|_| ExtractionError::OffsetOverflow { offset: start })?;
    let end = u32::try_from(end).map_err(|_| ExtractionError::OffsetOverflow { offset: end })?;
    Ok(TextRange::new(
        ByteOffset::new(start),
        ByteOffset::new(end),
    )?)
}

pub(crate) fn node_range(node: Node<'_>) -> Result<TextRange, ExtractionError> {
    text_range(node.start_byte(), node.end_byte())
}

pub(crate) fn node_text<'a>(node: Node<'_>, source: &'a str) -> Result<&'a str, ExtractionError> {
    Ok(node.utf8_text(source.as_bytes())?)
}

pub(crate) fn quoted_text(
    node: Node<'_>,
    source: &str,
) -> Result<(String, TextRange), ExtractionError> {
    let range = node_range(node)?;
    let text = node_text(node, source)?;
    let delimiter = text
        .chars()
        .next()
        .filter(|character| matches!(character, '\'' | '"' | '`'))
        .ok_or(ExtractionError::MalformedDependency { range })?;
    let inner = text
        .strip_prefix(delimiter)
        .and_then(|value| value.strip_suffix(delimiter))
        .ok_or(ExtractionError::MalformedDependency { range })?;
    let start =
        node.start_byte()
            .checked_add(1)
            .ok_or_else(|| ExtractionError::OffsetOverflow {
                offset: node.start_byte(),
            })?;
    let end = node
        .end_byte()
        .checked_sub(1)
        .ok_or(ExtractionError::MalformedDependency { range })?;
    Ok((inner.to_owned(), text_range(start, end)?))
}
