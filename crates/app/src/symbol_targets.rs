use std::ops::Range;

use codeview_canvas::{CodeBlock, CodeSide, SourceExcerpt, SourceLine, SyntaxRole};
use codeview_model::{ByteOffset, FileId, SymbolId, SymbolSide};

use crate::app::symbols::SymbolClass;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SymbolTarget {
    id: SymbolId,
    offset: ByteOffset,
    class: SymbolClass,
}

pub(super) const fn code_side(id: &SymbolId) -> CodeSide {
    match id.side() {
        SymbolSide::Base => CodeSide::Base,
        _ => CodeSide::Current,
    }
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
        let id = SymbolId::new(file.clone(), path).ok()?;
        Some(Self::declaration_at(
            id,
            block.name_range().start(),
            block.is_callable(),
        ))
    }

    pub(super) const fn declaration_at(id: SymbolId, offset: ByteOffset, callable: bool) -> Self {
        let class = if callable {
            SymbolClass::Function
        } else {
            SymbolClass::Type
        };
        Self { id, offset, class }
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

    pub(crate) const fn side(&self) -> CodeSide {
        code_side(&self.id)
    }

    pub(crate) fn on_side(mut self, side: CodeSide) -> Option<Self> {
        let identity_side = match side {
            CodeSide::Current => SymbolSide::Current,
            CodeSide::Base => SymbolSide::Base,
            _ => return None,
        };
        self.id = self.id.with_side(identity_side);
        Some(self)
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

pub(super) fn fragment_targets(
    file: &FileId,
    (line, base): (&SourceLine, usize),
    visible: Range<usize>,
) -> Vec<(Range<usize>, SymbolTarget)> {
    let mut result = Vec::new();
    let mut span_start = 0_usize;
    for span in line.spans() {
        let text = span.text();
        let start = span_start;
        span_start = span_start.saturating_add(text.len());
        if start >= visible.end {
            break;
        }
        if span_start <= visible.start || span.role() != SyntaxRole::Plain {
            continue;
        }
        let inside =
            visible.start.saturating_sub(start)..visible.end.saturating_sub(start).min(text.len());
        let Some((offset, fragment)) = identifier_fragment(text, inside) else {
            continue;
        };
        for (index, name) in split_identifiers(fragment) {
            let at = start.saturating_add(offset).saturating_add(index);
            let absolute = base.saturating_add(at);
            let Some(target) = make_target(file, (name, absolute), (line.text(), base)) else {
                continue;
            };
            let left = at.max(visible.start);
            let right = at.saturating_add(name.len()).min(visible.end);
            if left < right {
                let start = left.saturating_sub(visible.start);
                let end = right.saturating_sub(visible.start);
                result.push((start..end, target));
            }
        }
    }
    result
}

fn identifier_fragment(text: &str, visible: Range<usize>) -> Option<(usize, &str)> {
    let start = text
        .get(..visible.start)?
        .chars()
        .rev()
        .take_while(|character| is_continue(*character))
        .fold(visible.start, |offset, character| {
            offset.saturating_sub(character.len_utf8())
        });
    let end = text
        .get(visible.end..)?
        .chars()
        .take_while(|character| is_continue(*character))
        .fold(visible.end, |offset, character| {
            offset.saturating_add(character.len_utf8())
        });
    Some((start, text.get(start..end)?))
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
