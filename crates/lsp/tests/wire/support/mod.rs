use std::{
    io::{BufRead, BufReader},
    net::TcpListener,
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

use codeview_lsp::{Language, LaunchProfile, LspClient, QueryKind, QueryTarget, SymbolQuery};
use codeview_model::{ByteOffset, FileId, QueryId, RelativePath, RootId, RootRevision};
use tempfile::TempDir;
use url::Url;

pub(super) struct Fixture {
    pub(crate) client: LspClient,
    pub(crate) root_id: RootId,
    pub(crate) file: FileId,
    pub(crate) external_url: Url,
    pub(crate) event_listener: Option<TcpListener>,
    pub(crate) root: PathBuf,
    pub(crate) cache: PathBuf,
    _temp: TempDir,
}

impl Fixture {
    pub(crate) async fn new(mode: &str) -> Result<Self, Box<dyn std::error::Error>> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().join("root");
        tokio::fs::create_dir(&root).await?;
        let external = temp.path().join("external.rs");
        tokio::fs::write(&external, "fn external() {}\n").await?;
        let external_url =
            Url::from_file_path(&external).map_err(|()| "Некорректный путь к файлу")?;
        let event_listener = match mode {
            "stale" | "cancel" => Some(TcpListener::bind("127.0.0.1:0")?),
            _ => None,
        };
        let mut args = vec![
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fake_server.py")
                .to_string_lossy()
                .into_owned(),
            "--mode".into(),
            mode.into(),
            "--external-uri".into(),
            external_url.to_string(),
        ];
        if let Some(listener) = &event_listener {
            args.push("--event-port".into());
            args.push(listener.local_addr()?.port().to_string());
        }
        let profile = LaunchProfile::new(Language::Rust, PathBuf::from("python3"), args)?;
        let cache = temp.path().to_owned();
        let client = LspClient::new()
            .with_cache_dir(cache.clone())
            .with_profile(profile);
        let root_id = RootId::new();
        client.register_root(root_id, root.clone()).await?;
        let file = FileId::new(root_id, RelativePath::new("src/lib.rs")?);
        Ok(Self {
            client,
            root_id,
            file,
            external_url,
            event_listener,
            root,
            cache,
            _temp: temp,
        })
    }

    pub(crate) fn query(&self, kind: QueryKind, revision: u64) -> SymbolQuery {
        SymbolQuery::new(
            QueryId::new(),
            QueryTarget::new(self.file.clone(), ByteOffset::new(3), kind),
            RootRevision::new(revision),
        )
    }

    pub(crate) async fn wait_for_request(&mut self) -> Result<(), Box<dyn std::error::Error>> {
        let listener = self.event_listener.take().ok_or("Нет порта для событий")?;
        let read = tokio::task::spawn_blocking(move || -> std::io::Result<String> {
            let (stream, _) = listener.accept()?;
            let mut line = String::new();
            BufReader::new(stream).read_line(&mut line)?;
            Ok(line)
        });
        let line = tokio::time::timeout(Duration::from_secs(5), read).await???;
        assert_eq!(line, "request\n");
        Ok(())
    }
}

pub(super) fn success_locations(
    outcome: &codeview_lsp::QueryOutcome,
) -> Result<&[codeview_model::SourceLocation], &codeview_lsp::QueryStatus> {
    match outcome.status() {
        codeview_lsp::QueryStatus::Success(locations) => Ok(locations),
        other => Err(other),
    }
}

pub(super) async fn spawn_query(
    session: codeview_lsp::ServerSession,
    query: SymbolQuery,
    cancellation: Arc<tokio_util::sync::CancellationToken>,
) -> tokio::task::JoinHandle<codeview_lsp::QueryOutcome> {
    tokio::spawn(async move { session.query(query, &cancellation).await })
}
