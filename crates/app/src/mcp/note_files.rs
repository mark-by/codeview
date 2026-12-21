use std::{
    collections::{BTreeMap, btree_map::Entry},
    ops::RangeInclusive,
};

use codeview_model::{FileId, RelativePath, RootId, TextRange};
use codeview_persistence::NoteFragments;
use codeview_workspace::RevisionSnapshot;
use serde::Deserialize;
use serde_json::Value;

use crate::app::notes::projection::{Error, Files, version};

use super::protocol::ToolError;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NoteFile {
    root: RootId,
    path: RelativePath,
    version: Option<String>,
    fragments: Option<Vec<Fragment>>,
}

#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum Fragment {
    Symbol { symbol: String },
    Lines { start: usize, end: usize },
}

pub(super) fn note_files(
    snapshot: &RevisionSnapshot,
    args: &mut Value,
) -> Result<Option<Files>, ToolError> {
    let Some(value) = args.get_mut("files") else {
        return Ok(None);
    };
    let input: Vec<NoteFile> =
        serde_json::from_value(value.take()).map_err(|_| "Invalid note files")?;
    let mut files = BTreeMap::new();
    for entry in input {
        if snapshot.root_revision_for(entry.root).is_none() {
            return Err(ToolError::UnknownRoot);
        }
        let file = FileId::new(entry.root, entry.path);
        let selection = (entry.version.as_deref(), entry.fragments.as_deref());
        let fragments = resolve(snapshot, &file, selection)?;
        if !snapshot.inventory().contains_key(&file) {
            return Err("File not in workspace".into());
        }
        insert_file(&mut files, file, fragments)?;
    }
    let mut paths = Vec::with_capacity(files.len());
    let mut fragments = Vec::new();
    for (file, selection) in files {
        paths.push(file);
        fragments.extend(selection);
    }
    Ok(Some((paths, fragments)))
}

fn insert_file(
    files: &mut BTreeMap<FileId, Option<NoteFragments>>,
    file: FileId,
    fragments: Option<NoteFragments>,
) -> Result<(), Error> {
    match files.entry(file) {
        Entry::Vacant(slot) => {
            slot.insert(fragments);
        }
        Entry::Occupied(slot) if slot.get().is_some() || fragments.is_some() => {
            return Err(Error::DuplicateFile);
        }
        Entry::Occupied(_) => {}
    }
    Ok(())
}

fn resolve(
    snapshot: &RevisionSnapshot,
    file: &FileId,
    (token, fragments): (Option<&str>, Option<&[Fragment]>),
) -> Result<Option<NoteFragments>, Error> {
    let Some(token) = token else {
        return if fragments.is_some() {
            Err(Error::MissingVersion)
        } else {
            Ok(None)
        };
    };
    let source = snapshot.source().get_file(file).ok_or(Error::Stale)?;
    let revision = source.revision();
    let text = source.text().map_err(|_| Error::Stale)?;
    if token != version(revision) {
        return Err(Error::Stale);
    }
    let Some(fragments) = fragments else {
        return Ok(None);
    };
    let ranges = resolve_ranges(snapshot, file, (text, fragments))?;
    NoteFragments::new(file.clone(), revision, ranges)
        .map(Some)
        .map_err(|_| Error::InvalidRange)
}

fn resolve_ranges(
    snapshot: &RevisionSnapshot,
    file: &FileId,
    (text, fragments): (&str, &[Fragment]),
) -> Result<Vec<RangeInclusive<usize>>, Error> {
    let ends: Vec<_> = text
        .match_indices('\n')
        .map(|(index, _)| index.saturating_add(1))
        .take_while(|&offset| offset < text.len())
        .collect();
    let line_count = ends.len().saturating_add(usize::from(!text.is_empty()));
    fragments
        .iter()
        .map(|fragment| match fragment {
            Fragment::Symbol { symbol } => {
                let range = function_range(snapshot, file, (text, symbol))?;
                let start =
                    usize::try_from(range.start().get()).map_err(|_| Error::InvalidRange)?;
                let end = usize::try_from(range.end().get()).map_err(|_| Error::InvalidRange)?;
                let line = |byte| {
                    ends.partition_point(|offset| *offset <= byte)
                        .saturating_add(1)
                };
                Ok(line(start)..=line(end.saturating_sub(1)))
            }
            &Fragment::Lines { start, end } if end <= line_count => Ok(start..=end),
            Fragment::Lines { .. } => Err(Error::InvalidRange),
        })
        .collect()
}

fn function_range(
    snapshot: &RevisionSnapshot,
    file: &FileId,
    (text, name): (&str, &str),
) -> Result<TextRange, Error> {
    let mut matches = snapshot.symbol_blocks(file).iter().filter(|block| {
        let range = block.name_range();
        let offsets = usize::try_from(range.start().get())
            .ok()
            .zip(usize::try_from(range.end().get()).ok());
        block.kind().is_callable()
            && offsets.and_then(|(start, end)| text.get(start..end)) == Some(name)
    });
    let block = matches.next().ok_or(Error::UnknownSymbol)?;
    if matches.next().is_some() {
        return Err(Error::AmbiguousSymbol);
    }
    Ok(block.range())
}
