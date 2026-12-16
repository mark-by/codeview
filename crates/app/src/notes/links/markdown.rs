use super::{FileId, Link, Target, encoding};

const SCHEME: &str = "codeview://";

pub(in crate::app) fn markdown_link(label: &str, file: &FileId, fragment: Option<&str>) -> String {
    let mut result = String::from("[");
    for ch in label.chars() {
        if matches!(ch, '[' | ']' | '\\') {
            result.push('\\');
        }
        result.push(ch);
    }
    result.push_str("](");
    result.push_str(SCHEME);
    result.push_str(&file.root().as_uuid().to_string());
    result.push('/');
    result.push_str(&encoding::encode(file.path().as_str()));
    if let Some(part) = fragment {
        result.push('#');
        if let Some(symbol) = part.strip_prefix("symbol=") {
            result.push_str("symbol=");
            result.push_str(&encoding::encode(symbol));
        } else {
            result.push_str(&encoding::encode(part));
        }
    }
    result.push(')');
    result
}

pub(super) fn links(body: &str, resolve: impl Fn(&str) -> Option<Target>) -> Vec<Link> {
    let mut result = Vec::new();
    let mut start = None;
    let mut chars = body.char_indices();
    while let Some((index, ch)) = chars.next() {
        match ch {
            '\\' if chars.as_str().starts_with(['[', ']', '\\']) => {
                chars.next();
            }
            '[' => start = Some(index),
            '\n' | '\r' => start = None,
            ']' => {
                let Some(open) = start.take() else { continue };
                let Some((address, end)) = destination(body, index) else {
                    continue;
                };
                let Some(label) = body.get(open.saturating_add(1)..index) else {
                    continue;
                };
                if label.trim().is_empty() {
                    continue;
                }
                result.push(Link {
                    label: unescape(label),
                    span: open..end,
                    target: resolve(address),
                });
            }
            _ => {}
        }
    }
    result
}

fn destination(body: &str, index: usize) -> Option<(&str, usize)> {
    let rest = body
        .get(index..)?
        .strip_prefix("](")?
        .strip_prefix(SCHEME)?;
    let stop = rest.find([')', '[', '\n', '\r'])?;
    let suffix = rest.get(stop..)?.strip_prefix(')')?;
    Some((rest.get(..stop)?, body.len().checked_sub(suffix.len())?))
}

fn unescape(label: &str) -> String {
    let mut chars = label.chars();
    let mut text = String::with_capacity(label.len());
    while let Some(ch) = chars.next() {
        let literal = if ch == '\\' && chars.as_str().starts_with(['[', ']', '\\']) {
            chars.next().unwrap_or(ch)
        } else {
            ch
        };
        text.push(literal);
    }
    text
}
