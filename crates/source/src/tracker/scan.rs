use std::{collections::BTreeMap, ffi::OsStr, fs, path::Path};

use bytes::Bytes;
use codeview_model::{FileId, RelativePath, RootId};
use ignore::{IncrementalIgnore, WalkBuilder};

use crate::{FileMetadata, ScanGeneration, SourceError, SourceFile};

pub(super) struct ScanContext<'a> {
    root_id: RootId,
    root: &'a Path,
    generation: &'a ScanGeneration,
    skip_gitignore: bool,
    rules: &'a crate::IndexingRules,
}

impl<'a> ScanContext<'a> {
    pub(super) fn new(
        tracker: &'a super::SourceTracker,
        generation: &'a ScanGeneration,
        skip_gitignore: bool,
    ) -> Self {
        Self {
            root_id: tracker.root_id,
            root: &tracker.root,
            generation,
            skip_gitignore,
            rules: &tracker.rules,
        }
    }

    pub(super) const fn generation(&self) -> &ScanGeneration {
        self.generation
    }
}

pub(super) fn scan(
    context: &ScanContext<'_>,
    start: &Path,
    previous: Option<&crate::SourceSnapshot>,
) -> Result<BTreeMap<RelativePath, SourceFile>, SourceError> {
    let mut files = BTreeMap::new();
    visit(context, start, |id, absolute, metadata| {
        let cached = previous
            .and_then(|snapshot| snapshot.get_file(&id))
            .filter(|file| {
                file.metadata().size() == metadata.len()
                    && file
                        .metadata()
                        .modified()
                        .is_some_and(|time| metadata.modified().is_ok_and(|new| time == new))
            });
        if let Some(file) = cached {
            files.insert(id.path().clone(), file.clone());
        } else if let Some(file) = read_with_metadata(id, absolute, metadata)? {
            files.insert(file.metadata().id().path().clone(), file);
        }
        Ok(())
    })?;
    Ok(files)
}

pub(super) fn visit(
    context: &ScanContext<'_>,
    start: &Path,
    mut file: impl FnMut(FileId, &Path, &fs::Metadata) -> Result<(), SourceError>,
) -> Result<(), SourceError> {
    let mut walk = walker(context.root, context.skip_gitignore);
    let scope = start.to_owned();
    let root = context.root.to_owned();
    let rules = context.rules.clone();
    walk.filter_entry(move |entry| {
        let path = entry.path();
        !is_git_metadata_name(entry.file_name())
            && (path.starts_with(&scope) || scope.starts_with(path))
            && path
                .strip_prefix(&root)
                .is_ok_and(|relative| !rules.excludes(relative))
    });
    for entry in walk.build() {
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
        file(id, entry.path(), &metadata)?;
    }
    Ok(())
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
    read_with_metadata(id, &absolute, &metadata)
}

pub(super) fn is_git_metadata(path: &RelativePath) -> bool {
    Path::new(path.as_str()).iter().any(is_git_metadata_name)
}

fn is_git_metadata_name(name: &OsStr) -> bool {
    name == ".git"
}

pub(super) fn ignore_matcher(root: &Path, skip_gitignore: bool) -> IncrementalIgnore {
    let mut matchers = walker(root, skip_gitignore).build_matchers();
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

fn walker(root: &Path, skip_gitignore: bool) -> WalkBuilder {
    let mut builder = WalkBuilder::new(root);
    builder
        .follow_links(false)
        .require_git(false)
        .hidden(false)
        .parents(false)
        .git_ignore(skip_gitignore)
        .git_exclude(false);
    builder
}

fn read_with_metadata(
    id: FileId,
    absolute: &Path,
    metadata: &fs::Metadata,
) -> Result<Option<SourceFile>, SourceError> {
    let content = fs::read(absolute).map_err(|source| SourceError::Read {
        path: absolute.to_path_buf(),
        source,
    })?;
    if !is_code_member(id.path(), &content) {
        return Ok(None);
    }
    let modified = match metadata.modified() {
        Ok(value) => Some(value),
        Err(error) => {
            tracing::debug!(path = %absolute.display(), %error, "filesystem не предоставила mtime");
            None
        }
    };
    let metadata = FileMetadata::new(id, metadata.len(), modified);
    Ok(Some(SourceFile::new(metadata, Bytes::from(content))))
}

fn is_code_member(path: &RelativePath, content: &[u8]) -> bool {
    match std::str::from_utf8(content) {
        Ok(_) => !content.contains(&0),
        // Сохраняем существующие узлы ресурсов и диагностику повреждённых
        // исходников; открытие dot-путей добавляет только текст.
        Err(_) => !path.as_str().split('/').any(|name| name.starts_with('.')),
    }
}
