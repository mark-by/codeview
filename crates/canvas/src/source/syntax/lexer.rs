use super::SyntaxClass;

#[derive(Clone, Copy)]
struct Profile {
    hash_comment: bool,
    triple_strings: bool,
    backtick_strings: bool,
}

impl Profile {
    const GENERIC: Self = Self {
        hash_comment: false,
        triple_strings: true,
        backtick_strings: true,
    };

    fn for_path(path: Option<&str>) -> Self {
        let extension = path
            .and_then(|path| path.rsplit_once('.'))
            .map_or("", |(_, extension)| extension);
        if extension.eq_ignore_ascii_case("py") {
            Self {
                hash_comment: true,
                triple_strings: true,
                backtick_strings: false,
            }
        } else {
            Self::GENERIC
        }
    }
}

pub(super) fn lex(source: &str, path: Option<&str>, classes: &mut [SyntaxClass]) {
    let profile = Profile::for_path(path);
    let bytes = source.as_bytes();
    let mut index = 0_usize;
    while let Some(&byte) = bytes.get(index) {
        let start = index;
        let class = if matches!(byte, b'\n' | b'\r') {
            index = index.saturating_add(1);
            SyntaxClass::PLAIN
        } else if let Some((end, class)) = comment_end(bytes, index, profile) {
            index = end;
            class
        } else if let Some(delimiter) = string_delimiter(bytes, index, profile) {
            index = string_end(bytes, index, delimiter);
            SyntaxClass::STRING
        } else if byte.is_ascii_digit() {
            index = number_end(bytes, index);
            SyntaxClass::NUMBER
        } else if is_identifier_start(source, index) {
            index = identifier_end(source, index);
            identifier_class(source.get(start..index).unwrap_or_default(), source, index)
        } else {
            index = index.saturating_add(
                source
                    .get(index..)
                    .and_then(|tail| tail.chars().next())
                    .map_or(1, char::len_utf8),
            );
            SyntaxClass::PLAIN
        };
        if let Some(range) = classes.get_mut(start..index) {
            range.fill(class);
        }
    }
}

fn comment_end(bytes: &[u8], index: usize, profile: Profile) -> Option<(usize, SyntaxClass)> {
    let byte = *bytes.get(index)?;
    if byte == b'#' && profile.hash_comment {
        Some((line_end(bytes, index), SyntaxClass::COMMENT))
    } else if byte == b'#'
        && (index == 0
            || index
                .checked_sub(1)
                .and_then(|previous| bytes.get(previous))
                == Some(&b'\n'))
        && !profile.hash_comment
    {
        // Ветка desktop 0x1007ab034 окрашивает директиву до LF в класс 8.
        Some((line_end(bytes, index), SyntaxClass::MACRO))
    } else if starts_with(bytes, index, b"//") {
        Some((line_end(bytes, index), SyntaxClass::COMMENT))
    } else if starts_with(bytes, index, b"/*") {
        Some((block_comment_end(bytes, index), SyntaxClass::COMMENT))
    } else {
        None
    }
}

fn number_end(bytes: &[u8], start: usize) -> usize {
    let mut end = start.saturating_add(1);
    while bytes
        .get(end)
        .is_some_and(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_'))
    {
        end = end.saturating_add(1);
    }
    end
}

fn starts_with(bytes: &[u8], index: usize, delimiter: &[u8]) -> bool {
    bytes
        .get(index..)
        .is_some_and(|tail| tail.starts_with(delimiter))
}

#[derive(Clone, Copy)]
enum StringDelimiter {
    Single(u8),
    Triple(u8),
}

fn string_delimiter(bytes: &[u8], index: usize, profile: Profile) -> Option<StringDelimiter> {
    let byte = *bytes.get(index)?;
    if profile.triple_strings
        && matches!(byte, b'\'' | b'"')
        && starts_with(bytes, index, &[byte, byte, byte])
    {
        Some(StringDelimiter::Triple(byte))
    } else if matches!(byte, b'\'' | b'"') || (byte == b'`' && profile.backtick_strings) {
        Some(StringDelimiter::Single(byte))
    } else {
        None
    }
}

fn string_end(bytes: &[u8], start: usize, delimiter: StringDelimiter) -> usize {
    match delimiter {
        StringDelimiter::Triple(quote) => triple_string_end(bytes, start, quote),
        StringDelimiter::Single(quote) => single_string_end(bytes, start, quote),
    }
}

fn triple_string_end(bytes: &[u8], start: usize, quote: u8) -> usize {
    let mut index = start.saturating_add(3);
    while bytes.get(index).is_some() {
        if starts_with(bytes, index, &[quote, quote, quote]) {
            return index.saturating_add(3);
        }
        index = index.saturating_add(1);
    }
    bytes.len()
}

fn single_string_end(bytes: &[u8], start: usize, quote: u8) -> usize {
    let multiline = quote == b'`';
    let mut index = start.saturating_add(1);
    while let Some(&byte) = bytes.get(index) {
        match byte {
            b'\n' if !multiline => return index,
            b'\\' if !multiline => index = index.saturating_add(2).min(bytes.len()),
            byte if byte == quote => return index.saturating_add(1),
            _ => index = index.saturating_add(1),
        }
    }
    bytes.len()
}

fn block_comment_end(bytes: &[u8], start: usize) -> usize {
    let mut index = start.saturating_add(2);
    while bytes.get(index).is_some() {
        if starts_with(bytes, index, b"*/") {
            return index.saturating_add(2);
        }
        index = index.saturating_add(1);
    }
    bytes.len()
}

fn line_end(bytes: &[u8], start: usize) -> usize {
    bytes
        .get(start..)
        .unwrap_or_default()
        .iter()
        .position(|byte| *byte == b'\n')
        .map_or(bytes.len(), |offset| start.saturating_add(offset))
}

fn is_identifier_start(source: &str, index: usize) -> bool {
    source
        .get(index..)
        .and_then(|tail| tail.chars().next())
        .is_some_and(|character| character == '_' || character == '$' || character.is_alphabetic())
}

fn identifier_end(source: &str, start: usize) -> usize {
    let mut end = start;
    let Some(tail) = source.get(start..) else {
        return end;
    };
    for (offset, character) in tail.char_indices() {
        if !(character == '_' || character == '$' || character.is_alphanumeric()) {
            break;
        }
        end = start.saturating_add(offset.saturating_add(character.len_utf8()));
    }
    end
}

fn identifier_class(identifier: &str, source: &str, end: usize) -> SyntaxClass {
    if KEYWORDS.contains(&identifier) {
        return SyntaxClass::KEYWORD;
    }
    if DECLARATIONS.contains(&identifier) {
        return SyntaxClass::DECLARATION;
    }
    let rest = source.as_bytes().get(end..).unwrap_or_default();
    let next = rest.iter().enumerate().find(|(_, byte)| **byte != b' ');
    match next {
        Some((_, b'(')) => SyntaxClass::FUNCTION,
        Some((offset, b'!')) if rest.get(offset.saturating_add(1)) != Some(&b'=') => {
            SyntaxClass::MACRO
        }
        _ => SyntaxClass::PLAIN,
    }
}

const DECLARATIONS: &[&str] = &["enum", "struct", "trait", "type"];
const KEYWORDS: &[&str] = &[
    "as",
    "async",
    "await",
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "def",
    "else",
    "export",
    "extends",
    "false",
    "fn",
    "for",
    "from",
    "func",
    "function",
    "go",
    "if",
    "impl",
    "import",
    "in",
    "interface",
    "let",
    "match",
    "mod",
    "namespace",
    "new",
    "None",
    "null",
    "package",
    "pub",
    "return",
    "self",
    "static",
    "super",
    "true",
    "try",
    "use",
    "using",
    "var",
    "where",
    "while",
];
