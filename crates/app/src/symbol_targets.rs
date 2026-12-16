use codeview_canvas::{CodeBlock, SourceExcerpt, SourceLine, SyntaxRole};
use codeview_model::{ByteOffset, FileId, SymbolId};

use crate::app::symbols::SymbolClass;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SymbolTarget {
    id: SymbolId,
    offset: ByteOffset,
    class: SymbolClass,
}

impl SymbolTarget {
    pub(crate) fn declaration(
        (file, document): (&FileId, &str),
        source: &SourceExcerpt,
        block: &CodeBlock,
    ) -> Option<Self> {
        let mut path = source
            .ancestors(block)
            .map(|outer| {
                let name = outer.name_range();
                document
                    .get(name.start().get() as usize..name.end().get() as usize)
                    .map(str::to_owned)
            })
            .collect::<Option<Vec<_>>>()?;
        path.reverse();
        let class = if block.is_callable() {
            SymbolClass::Function
        } else {
            SymbolClass::Type
        };
        Some(Self {
            id: SymbolId::new(file.clone(), path).ok()?,
            offset: block.name_range().start(),
            class,
        })
    }

    pub(crate) const fn id(&self) -> &SymbolId {
        &self.id
    }

    pub(crate) const fn offset(&self) -> ByteOffset {
        self.offset
    }

    pub(crate) const fn class(&self) -> SymbolClass {
        self.class
    }

    pub(crate) fn name(&self) -> &str {
        self.id.path().last().map_or("", String::as_str)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct LineToken {
    pub(crate) text: String,
    pub(crate) target: Option<SymbolTarget>,
}

pub(super) fn line_tokens(
    file: &FileId,
    line: &SourceLine,
    (line_text, line_offset): (&str, usize),
) -> Vec<LineToken> {
    let mut tokens = Vec::new();
    let mut span_offset = line_offset;
    for span in line.spans() {
        for (start, text) in split_identifiers(span.text()) {
            let offset = span_offset.checked_add(start);
            let target = if span.role() == SyntaxRole::Plain {
                offset
                    .and_then(|offset| make_target(file, (text, offset), (line_text, line_offset)))
            } else {
                None
            };
            tokens.push(LineToken {
                text: text.to_owned(),
                target,
            });
        }
        span_offset = span_offset.saturating_add(span.text().len());
    }
    tokens
}

pub(super) fn line_start_offsets(source: &str) -> Vec<usize> {
    std::iter::once(0)
        .chain(
            source
                .match_indices('\n')
                .map(|(index, _)| index.saturating_add(1)),
        )
        .collect()
}

fn split_identifiers(text: &str) -> Vec<(usize, &str)> {
    let mut result = Vec::new();
    let mut start = None;
    for (index, character) in text.char_indices() {
        if is_continue(character) {
            start.get_or_insert(index);
        } else if let Some(start) = start.take() {
            result.push((start, &text[start..index]));
        }
    }
    if let Some(start) = start {
        result.push((start, &text[start..]));
    }
    let mut segments = Vec::new();
    let mut cursor = 0;
    for (start, identifier) in result {
        if cursor < start {
            segments.push((cursor, &text[cursor..start]));
        }
        segments.push((start, identifier));
        cursor = start.saturating_add(identifier.len());
    }
    if cursor < text.len() {
        segments.push((cursor, &text[cursor..]));
    }
    segments
}

fn make_target(
    file: &FileId,
    (name, offset): (&str, usize),
    (line, line_offset): (&str, usize),
) -> Option<SymbolTarget> {
    let mut chars = name.chars();
    let first = chars.next()?;
    if !(first.is_alphabetic() || first == '_') {
        return None;
    }
    let local = offset.checked_sub(line_offset)?;
    let class = classify(name, line, local);
    let id = SymbolId::new(file.clone(), vec![name.to_owned()]).ok()?;
    Some(SymbolTarget {
        id,
        offset: ByteOffset::new(u32::try_from(offset).ok()?),
        class,
    })
}

fn classify(name: &str, line: &str, offset: usize) -> SymbolClass {
    let before = line.get(..offset).unwrap_or_default().trim_end();
    let previous = before
        .rsplit(|character: char| !(character.is_alphanumeric() || character == '_'))
        .next()
        .unwrap_or_default();
    if matches!(
        previous,
        "fn" | "func"
            | "function"
            | "def"
            | "class"
            | "struct"
            | "enum"
            | "trait"
            | "interface"
            | "type"
            | "namespace"
    ) {
        return if matches!(previous, "fn" | "func" | "function" | "def") {
            SymbolClass::Function
        } else {
            SymbolClass::Type
        };
    }
    let after = line
        .get(offset..)
        .and_then(|tail| tail.get(name.len()..))
        .unwrap_or_default()
        .trim_start();
    if after.starts_with('(') {
        SymbolClass::Function
    } else if name.chars().next().is_some_and(char::is_uppercase) {
        SymbolClass::Type
    } else {
        SymbolClass::Variable
    }
}

fn is_continue(character: char) -> bool {
    character.is_alphanumeric() || character == '_'
}
