use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

use codeview_model::{FileId, RelativePath, RootId, RootRevision};
use lsp_types::Uri;
use url::Url;

use crate::LspError;

#[derive(Debug)]
pub(crate) struct RootEntry {
    id: RootId,
    path: PathBuf,
    uri: Uri,
    revision: AtomicU64,
}

impl RootEntry {
    pub(crate) async fn new(id: RootId, path: PathBuf) -> Result<Self, LspError> {
        if !path.is_absolute() {
            return Err(LspError::InvalidRoot);
        }
        let metadata = tokio::fs::metadata(&path).await?;
        if !metadata.is_dir() {
            return Err(LspError::InvalidRoot);
        }
        let path = tokio::fs::canonicalize(path).await?;
        let url = Url::from_directory_path(&path).map_err(|_| LspError::InvalidRoot)?;
        let uri = parse_uri(&url)?;
        Ok(Self {
            id,
            path,
            uri,
            revision: AtomicU64::new(RootRevision::INITIAL.get()),
        })
    }

    pub(crate) const fn id(&self) -> RootId {
        self.id
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    pub(crate) fn uri(&self) -> &Uri {
        &self.uri
    }

    pub(crate) fn revision(&self) -> RootRevision {
        RootRevision::new(self.revision.load(Ordering::Acquire))
    }

    pub(crate) fn update_revision(&self, revision: RootRevision) -> Result<(), LspError> {
        let previous = self.revision.fetch_max(revision.get(), Ordering::AcqRel);
        if revision.get() < previous {
            return Err(LspError::RevisionRegression);
        }
        Ok(())
    }

    pub(crate) fn file_uri(&self, file: &FileId) -> Result<Uri, LspError> {
        if file.root() != self.id {
            return Err(LspError::WrongRoot(file.clone()));
        }
        let path = file.path().resolve(&self.path);
        let url = Url::from_file_path(&path)
            .map_err(|_| LspError::InvalidWorkspacePath(path.display().to_string()))?;
        parse_uri(&url)
    }

    pub(crate) fn workspace_file(&self, url: &Url) -> Result<Option<FileId>, LspError> {
        if url.scheme() != "file" {
            return Ok(None);
        }
        let path = url
            .to_file_path()
            .map_err(|_| invalid_uri(url, "file URL cannot be converted to a path"))?;
        let relative = match path.strip_prefix(&self.path) {
            Ok(relative) => relative,
            Err(_) => return Ok(None),
        };
        let relative = relative
            .to_str()
            .ok_or_else(|| LspError::InvalidWorkspacePath(path.display().to_string()))?;
        let relative = RelativePath::new(relative)
            .map_err(|error| LspError::InvalidWorkspacePath(error.to_string()))?;
        Ok(Some(FileId::new(self.id, relative)))
    }
}

pub(crate) fn parse_uri(url: &Url) -> Result<Uri, LspError> {
    url.as_str()
        .parse::<Uri>()
        .map_err(|error| invalid_uri(url, &error.to_string()))
}

fn invalid_uri(url: &Url, reason: &str) -> LspError {
    LspError::InvalidLocationUri {
        uri: url.to_string(),
        reason: reason.to_owned(),
    }
}
