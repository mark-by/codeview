use std::{collections::BTreeMap, fs, path::Path};

use bytes::Bytes;
use codeview_model::{FileId, RelativePath, RootId};
use ignore::{IncrementalIgnore, WalkBuilder};

use crate::{FileMetadata, ScanGeneration, SourceError, SourceFile};

pub(super) struct ScanContext<'a> {
    root_id: RootId,
    root: &'a Path,
    generation: &'a ScanGeneration,
}

impl<'a> ScanContext<'a> {
    pub(super) const fn new(
        root_id: RootId,
        root: &'a Path,
        generation: &'a ScanGeneration,
    ) -> Self {
        Self {
            root_id,
            root,
            generation,
        }
    }

    pub(super) const fn generation(&self) -> &ScanGeneration {
        self.generation
    }
}

pub(super) fn scan(
    context: &ScanContext<'_>,
    start: &Path,
) -> Result<BTreeMap<RelativePath, SourceFile>, SourceError> {
    let mut files = BTreeMap::new();
    for entry in walker(start).build() {
        check_cancelled(context.generation)?;
        let entry = entry?;
        if entry.depth() == 0 {
            continue;
        }
        if !entry.file_type().is_some_and(|kind| kind.is_file()) {
            continue;
        }
        let relative = relative_path(context.root, entry.path())?;
        let metadata = entry.metadata()?;
        let id = FileId::new(context.root_id, relative);
        let file = read_with_metadata(id, entry.path(), &metadata)?;
        files.insert(file.metadata().id().path().clone(), file);
    }
    Ok(files)
}

pub(super) fn read_file(
    context: &ScanContext<'_>,
    relative: &RelativePath,
) -> Result<Option<SourceFile>, SourceError> {
    let absolute = relative.resolve(context.root);
    let file_type = fs::symlink_metadata(&absolute)
        .map_err(|source| SourceError::Metadata {
            path: absolute.clone(),
            source,
        })?
        .file_type();
    if !file_type.is_file() {
        return Ok(None);
    }
    let canonical = fs::canonicalize(&absolute).map_err(|source| SourceError::Metadata {
        path: absolute.clone(),
        source,
    })?;
    if relative_path(context.root, &canonical)? != *relative {
        return Ok(None);
    }
    let metadata = fs::metadata(&absolute).map_err(|source| SourceError::Metadata {
        path: absolute.clone(),
        source,
    })?;
    let id = FileId::new(context.root_id, relative.clone());
    read_with_metadata(id, &absolute, &metadata).map(Some)
}

pub(super) fn ignore_matcher(root: &Path) -> IncrementalIgnore {
    let mut matchers = walker(root).build_matchers();
    #[expect(
        clippy::expect_used,
        reason = "WalkBuilder создаёт ровно один matcher для единственного корня"
    )]
    matchers
        .pop()
        .expect("один сканируемый корень должен давать один matcher")
}

pub(super) fn relative_path(root: &Path, absolute: &Path) -> Result<RelativePath, SourceError> {
    let relative = absolute
        .strip_prefix(root)
        .map_err(|_| SourceError::OutsideRoot(absolute.to_path_buf()))?;
    let text = relative
        .to_str()
        .ok_or_else(|| SourceError::NonUtf8Path(relative.to_path_buf()))?;
    RelativePath::new(text).map_err(SourceError::from)
}

pub(super) fn check_cancelled(generation: &ScanGeneration) -> Result<(), SourceError> {
    if generation.is_cancelled() {
        return Err(SourceError::Cancelled {
            generation: generation.id(),
        });
    }
    Ok(())
}

fn walker(path: &Path) -> WalkBuilder {
    let mut builder = WalkBuilder::new(path);
    builder.follow_links(false).require_git(false);
    builder
}

fn read_with_metadata(
    id: FileId,
    absolute: &Path,
    metadata: &fs::Metadata,
) -> Result<SourceFile, SourceError> {
    let content = fs::read(absolute).map_err(|source| SourceError::Read {
        path: absolute.to_path_buf(),
        source,
    })?;
    let modified = match metadata.modified() {
        Ok(value) => Some(value),
        Err(error) => {
            tracing::debug!(path = %absolute.display(), %error, "filesystem не предоставила mtime");
            None
        }
    };
    let metadata = FileMetadata::new(id, metadata.len(), modified);
    Ok(SourceFile::new(metadata, Bytes::from(content)))
}
