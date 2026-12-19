use std::{
    collections::{HashMap, hash_map::Entry},
    sync::Arc,
};

use codeview_model::{DocumentRevision, ExternalLocation, FileId, Location, SourceLocation};
use lsp_types::{Range, Uri};
use url::Url;

use super::{LspError, position::range_to_offsets, session::Session};

pub(super) struct LocationMapper<'a> {
    session: &'a Session,
    cache: HashMap<Url, LocationDocument>,
}

enum LocationDocument {
    Workspace(FileId, Arc<str>),
    External(Arc<str>, DocumentRevision),
}

impl<'a> LocationMapper<'a> {
    pub(crate) fn new(session: &'a Session) -> Self {
        Self {
            session,
            cache: HashMap::new(),
        }
    }

    pub(crate) async fn convert(
        &mut self,
        uri: Uri,
        range: Range,
    ) -> Result<SourceLocation, LspError> {
        let url = Url::parse(uri.as_str()).map_err(|error| LspError::InvalidLocationUri {
            uri: uri.as_str().to_owned(),
            reason: error.to_string(),
        })?;
        let encoding = self.session.capabilities.encoding;
        let document = self.document(&url).await?;
        let text = match document {
            LocationDocument::Workspace(_, text) | LocationDocument::External(text, _) => text,
        };
        let range = range_to_offsets(text, range, encoding)?;
        Ok(match document {
            LocationDocument::Workspace(file, _) => {
                SourceLocation::Workspace(Location::new(file.clone(), range))
            }
            LocationDocument::External(_, revision) => {
                SourceLocation::External(ExternalLocation::new(url, range, *revision))
            }
        })
    }

    async fn document(&mut self, url: &Url) -> Result<&LocationDocument, LspError> {
        let entry = match self.cache.entry(url.clone()) {
            Entry::Occupied(entry) => return Ok(entry.into_mut()),
            Entry::Vacant(entry) => entry,
        };
        let document = if let Some(file) = self.session.root.workspace_file(url)? {
            let open = {
                let documents = self.session.documents.lock().await;
                documents
                    .get(&file)
                    .map(|document| Arc::clone(&document.text))
            };
            let text = match open {
                Some(text) => text,
                None => read_file(url).await?,
            };
            LocationDocument::Workspace(file, text)
        } else {
            let text = read_file(url).await?;
            let revision = DocumentRevision::from_content(text.as_bytes());
            LocationDocument::External(text, revision)
        };
        Ok(entry.insert(document))
    }
}

async fn read_file(url: &Url) -> Result<Arc<str>, LspError> {
    let path = url
        .to_file_path()
        .map_err(|()| LspError::InvalidLocationUri {
            uri: url.to_string(),
            reason: "only local file URIs can be converted to byte offsets".to_owned(),
        })?;
    let text = tokio::fs::read_to_string(path).await?;
    Ok(Arc::from(text))
}
