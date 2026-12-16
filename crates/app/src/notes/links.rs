use std::ops::Range;

use codeview_analysis::SymbolBlock;
use codeview_canvas::SourceExcerpt;
use codeview_model::{ByteOffset, FileId, Location, RelativePath, RootId, TextRange};
use gpui_kit::App;

use crate::app::{CodeView, symbol_targets::SymbolTarget};

mod encoding;
mod markdown;
#[cfg(test)]
mod tests;

pub(in crate::app) use markdown::markdown_link;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::app) struct Link {
    pub label: String,
    pub span: Range<usize>,
    pub target: Option<Target>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::app) enum Target {
    File(FileId),
    Line(Location),
    Symbol(Location),
}

impl Target {
    #[cfg(test)]
    pub(crate) const fn file(&self) -> &FileId {
        match self {
            Self::File(file) => file,
            Self::Line(location) | Self::Symbol(location) => location.file(),
        }
    }

    pub(crate) const fn location(&self) -> Option<&Location> {
        match self {
            Self::File(_) => None,
            Self::Line(location) | Self::Symbol(location) => Some(location),
        }
    }
}

struct Document<'a> {
    text: &'a str,
    source: &'a SourceExcerpt,
    blocks: &'a [SymbolBlock],
}

impl CodeView {
    pub(in crate::app) fn resolve_note_links(&self, body: &str, cx: &App) -> Vec<Link> {
        let canvas = self.canvas.read(cx);
        resolve(body, |file| {
            Some(Document {
                text: self.documents.get(file)?,
                source: canvas.source_excerpt(file)?,
                blocks: self.snapshot.as_ref()?.symbol_blocks(file),
            })
        })
    }
}

fn resolve<'a>(body: &str, lookup: impl Fn(&FileId) -> Option<Document<'a>>) -> Vec<Link> {
    markdown::links(body, |address| {
        let (root, rest) = address.split_once('/')?;
        if root.len() != 36 {
            return None;
        }
        let root = RootId::from_uuid(root.parse().ok()?);
        let (path, fragment) = rest
            .split_once('#')
            .map_or((rest, None), |(path, part)| (path, Some(part)));
        let decoded = encoding::decode(path)?;
        let relative = RelativePath::new(&decoded).ok()?;
        if relative.as_str() != decoded {
            return None;
        }
        let file = FileId::new(root, relative);
        let document = lookup(&file)?;
        match fragment {
            None => Some(Target::File(file)),
            Some(part) => document.anchor(file, part),
        }
    })
}

impl Document<'_> {
    fn anchor(&self, file: FileId, fragment: &str) -> Option<Target> {
        if let Some(name) = fragment.strip_prefix("symbol=") {
            let name = encoding::decode(name)?;
            let range = self.declaration(&file, &name)?;
            Some(Target::Symbol(Location::new(file, range)))
        } else {
            let range = self.lines(fragment)?;
            Some(Target::Line(Location::new(file, range)))
        }
    }

    fn lines(&self, fragment: &str) -> Option<TextRange> {
        let (first, last) = fragment.split_once('-').unwrap_or((fragment, fragment));
        let first = row(first)?;
        let last = row(last)?;
        if first > last {
            return None;
        }
        let start = self.source.line_offset(first)?;
        let end = self.line_end(last)?;
        let start = ByteOffset::new(u32::try_from(start).ok()?);
        let end = ByteOffset::new(u32::try_from(end).ok()?);
        TextRange::new(start, end).ok()
    }

    fn line_end(&self, row: usize) -> Option<usize> {
        let start = self.source.line_offset(row)?;
        let past = self
            .source
            .line_offset(row.checked_add(1)?)
            .unwrap_or(self.text.len());
        let line = self.text.get(start..past)?;
        start.checked_add(line.lines().next()?.len())
    }

    fn declaration(&self, file: &FileId, name: &str) -> Option<TextRange> {
        let leaf = name.rsplit('.').next()?;
        let mut matches = self.blocks.iter().filter_map(|block| {
            let range = block.name_range();
            let start = usize::try_from(range.start().get()).ok()?;
            let end = usize::try_from(range.end().get()).ok()?;
            if self.text.get(start..end)? != leaf {
                return None;
            }
            let block = self.source.declaration(range.start())?;
            let target = SymbolTarget::declaration((file, self.text), self.source, block)?;
            let path = target.id().path().iter().map(String::as_str);
            (block.name_range() == range && path.eq(name.split('.'))).then_some(range)
        });
        let range = matches.next()?;
        matches.next().is_none().then_some(range)
    }
}

fn row(value: &str) -> Option<usize> {
    let digits = value.strip_prefix('L')?;
    if !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    digits.parse::<usize>().ok()?.checked_sub(1)
}
