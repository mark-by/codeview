use std::borrow::Cow;

#[derive(Clone, Copy)]
pub(super) enum Value<'a> {
    String(&'a str),
    Inline(&'a str),
    True,
    Other,
}

impl<'a> Value<'a> {
    pub(super) fn read(raw: &'a str) -> Self {
        let raw = raw.trim();
        if raw == "true" {
            Self::True
        } else if let Some(table) = delimited(raw, '{', '}') {
            Self::Inline(table)
        } else if raw.starts_with(['"', '\'']) {
            Self::String(raw)
        } else {
            Self::Other
        }
    }

    pub(super) fn string(self) -> Option<String> {
        match self {
            Self::String(raw) => string(raw).map(Cow::into_owned),
            Self::Inline(_) | Self::True | Self::Other => None,
        }
    }
}

pub(super) fn fields(raw: &str) -> Option<Vec<String>> {
    split(raw, '.').map(key).collect()
}

pub(super) fn entries(table: &str) -> impl Iterator<Item = (String, Value<'_>)> {
    split(table, ',').filter_map(|entry| {
        let (name, value) = assignment(entry)?;
        Some((key(name)?, Value::read(value)))
    })
}

pub(super) fn assignment(raw: &str) -> Option<(&str, &str)> {
    let end = boundary(raw, '=')?;
    let (key, value) = raw.split_at(end);
    Some((key, value.strip_prefix('=')?))
}

fn key(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if !raw.is_empty()
        && raw
            .bytes()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, b'_' | b'-'))
    {
        Some(raw.to_owned())
    } else {
        string(raw).map(Cow::into_owned)
    }
}

fn delimited(raw: &str, start: char, end: char) -> Option<&str> {
    raw.strip_prefix(start)?.strip_suffix(end)
}

fn string(raw: &str) -> Option<Cow<'_, str>> {
    if let Some(text) = delimited(raw, '\'', '\'') {
        return (!text.contains('\'')).then_some(Cow::Borrowed(text));
    }
    let text = delimited(raw, '"', '"')?;
    if !text.contains('\\') {
        return (!text.contains('"')).then_some(Cow::Borrowed(text));
    }
    decode_string(text).map(Cow::Owned)
}

fn decode_string(text: &str) -> Option<String> {
    let mut decoded = String::new();
    let mut chars = text.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => return None,
            '\\' => decoded.push(escape(&mut chars)?),
            ch => decoded.push(ch),
        }
    }
    Some(decoded)
}

fn escape(chars: &mut std::str::Chars<'_>) -> Option<char> {
    let tag = chars.next()?;
    if let Some((_, decoded)) = [
        ('b', '\u{8}'),
        ('t', '\t'),
        ('n', '\n'),
        ('f', '\u{c}'),
        ('r', '\r'),
        ('"', '"'),
        ('\\', '\\'),
    ]
    .into_iter()
    .find(|(escape, _)| *escape == tag)
    {
        return Some(decoded);
    }
    let digits = match tag {
        'u' => 4,
        'U' => 8,
        _ => return None,
    };
    unicode_escape(chars, digits)
}

fn unicode_escape(chars: &mut std::str::Chars<'_>, digits: usize) -> Option<char> {
    let code = (0..digits).try_fold(0_u32, |code, _| {
        code.checked_mul(16)?
            .checked_add(chars.next()?.to_digit(16)?)
    })?;
    char::from_u32(code)
}

pub(super) fn records(raw: &str) -> impl Iterator<Item = &str> {
    split(raw, '\n')
        .map(|record| {
            boundary(record, '#')
                .and_then(|end| record.get(..end))
                .unwrap_or(record)
                .trim()
        })
        .filter(|record| !record.is_empty())
}

fn split(mut raw: &str, delimiter: char) -> impl Iterator<Item = &str> {
    std::iter::from_fn(move || {
        if raw.is_empty() {
            return None;
        }
        if let Some(index) = boundary(raw, delimiter) {
            let (part, rest) = raw.split_at(index);
            raw = rest.strip_prefix(delimiter)?;
            Some(part)
        } else {
            Some(std::mem::take(&mut raw))
        }
    })
}

// Разделители значимы только вне строк, комментариев и вложенных значений.
fn boundary(raw: &str, delimiter: char) -> Option<usize> {
    let mut depth = 0_usize;
    let mut chars = raw.char_indices();
    while let Some((index, ch)) = chars.next() {
        if ch == delimiter && depth == 0 {
            return Some(index);
        }
        match ch {
            '"' | '\'' => skip_string(&mut chars, ch),
            '#' => {
                let newline = chars.find(|(_, ch)| *ch == '\n');
                if delimiter == '\n' && depth == 0 {
                    return newline.map(|(at, _)| at);
                }
            }
            _ => depth = nesting_after(ch, depth),
        }
    }
    None
}

const fn nesting_after(ch: char, depth: usize) -> usize {
    match ch {
        '[' | '{' => depth.saturating_add(1),
        ']' | '}' => depth.saturating_sub(1),
        _ => depth,
    }
}

fn skip_string(chars: &mut std::str::CharIndices<'_>, quote: char) {
    let pair = if quote == '"' { "\"\"" } else { "''" };
    let multiline = chars.as_str().starts_with(pair);
    if multiline {
        chars.nth(1);
    }
    while let Some((_, ch)) = chars.next() {
        if ch == quote && close_string(chars, multiline.then_some(pair)) {
            return;
        }
        if ch == '\\' && quote == '"' {
            chars.next();
        }
    }
}

fn close_string(chars: &mut std::str::CharIndices<'_>, pair: Option<&str>) -> bool {
    if let Some(pair) = pair {
        if !chars.as_str().starts_with(pair) {
            return false;
        }
        chars.nth(1);
    }
    true
}
