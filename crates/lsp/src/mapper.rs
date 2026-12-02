use std::{collections::HashMap, sync::Arc};

use codeview_model::{ExternalLocation, FileId, Location, SourceLocation};
use lsp_types::{Range, Uri};
use url::Url;

use crate::{LspError, position::range_to_offsets, session::Session};

pub(crate) struct LocationMapper<'a> {
    session: &'a Session,
    cache: HashMap<Url, Arc<str>>,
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
        let file = self.session.root.workspace_file(&url)?;
        let text = self.text(&url, file.as_ref()).await?;
        let range = range_to_offsets(&text, range, self.session.capabilities.encoding)?;
        match file {
            Some(file) => Ok(SourceLocation::Workspace(Location::new(file, range))),
            None => Ok(SourceLocation::External(ExternalLocation::new(url, range))),
        }
    }

    async fn text(&mut self, url: &Url, file: Option<&FileId>) -> Result<Arc<str>, LspError> {
        if let Some(text) = self.cache.get(url) {
            return Ok(Arc::clone(text));
        }
        let text = if let Some(file) = file {
            let open = {
                let documents = self.session.documents.lock().await;
                documents
                    .get(file)
                    .map(|document| Arc::clone(&document.text))
            };
            match open {
                Some(text) => text,
                None => read_file(url).await?,
            }
        } else {
            read_file(url).await?
        };
        self.cache.insert(url.clone(), Arc::clone(&text));
        Ok(text)
    }
}

async fn read_file(url: &Url) -> Result<Arc<str>, LspError> {
    let path = url
        .to_file_path()
        .map_err(|_| LspError::InvalidLocationUri {
            uri: url.to_string(),
            reason: "only local file URIs can be converted to byte offsets".to_owned(),
        })?;
    let text = tokio::fs::read_to_string(path).await?;
    Ok(Arc::from(text))
}
