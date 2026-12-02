//! Общая обвязка для тестов с локальными LSP-серверами.

use std::{
    collections::BTreeMap,
    env,
    error::Error,
    fs, io,
    path::{Path, PathBuf},
    time::Duration,
};

use codeview_lsp::{
    Capability, Language, LaunchProfile, LspClient, OpenDocument, QueryKind, QueryStatus,
    QueryTarget, ServerSession, ServerState, SymbolQuery,
};
use codeview_model::{
    ByteOffset, FileId, QueryId, RelativePath, RootId, RootRevision, SourceLocation,
};
use tempfile::TempDir;
use tokio::time::{sleep, timeout};
use tokio_util::sync::CancellationToken;

/// Результат проверки с диагностикой для запуска через Cargo.
pub type TestResult<T = ()> = Result<T, Box<dyn Error + Send + Sync>>;

/// Временный workspace и клиент одного языка.
#[derive(Debug)]
pub struct Fixture {
    client: LspClient,
    root_id: RootId,
    language: Language,
    root: PathBuf,
    _temp: TempDir,
}

/// Уникальное вхождение символа в исходном файле фикстуры.
#[derive(Debug)]
#[non_exhaustive]
pub struct Site {
    /// Путь от корня workspace.
    pub path: &'static str,
    /// Текст символа.
    pub symbol: &'static str,
}

/// Вызов и ожидаемые позиции навигации.
#[derive(Debug)]
#[non_exhaustive]
pub struct NavigationCase {
    /// Позиция запроса в месте вызова.
    pub call: Site,
    /// Объявление вызываемого символа.
    pub definition: Site,
    /// Объявление вызывающего символа.
    pub caller: Site,
}

impl Fixture {
    /// Создаёт файлы и проверяет доступность сервера без запуска.
    ///
    /// # Errors
    ///
    /// Возвращает ошибку, если сервер недоступен или создание фикстуры не удалось.
    pub async fn new(
        language: Language,
        executable_env: &str,
        files: &[(&str, &str)],
    ) -> TestResult<Self> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?.join("workspace");
        fs::create_dir(&root)?;
        let mut client = LspClient::new();
        let standard = LaunchProfile::standard(language);
        if let Some(executable) = env::var_os(executable_env) {
            let executable = PathBuf::from(executable);
            if !executable.is_absolute() {
                return Err(format!("{executable_env} must be an absolute path").into());
            }
            client = client.with_profile(LaunchProfile::new(
                language,
                executable,
                standard.arguments().to_vec(),
            )?);
        }
        let root_id = RootId::new();
        client.register_root(root_id, root.clone()).await?;
        if client.state(root_id, language).await? == ServerState::NotInstalled {
            return Err(format!(
                "UNAVAILABLE: {} not found; put it on PATH or set {executable_env} to its executable",
                standard.program().display()
            )
            .into());
        }
        for (path, text) in files {
            let path = root.join(path);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(path, text)?;
        }
        Ok(Self {
            client,
            root_id,
            language,
            root,
            _temp: temp,
        })
    }

    /// Проверяет навигацию и сравнивает дерево после остановки сервера.
    ///
    /// # Errors
    ///
    /// Возвращает ошибку при сбое навигации, остановки или чтения дерева.
    ///
    /// # Panics
    ///
    /// Завершает тест, если дерево изменилось.
    pub async fn check_navigation(&self, case: &NavigationCase) -> TestResult {
        let before = snapshot(&self.root)?;
        let result = self.navigate(case).await;
        let shutdown = self.client.shutdown(self.root_id, self.language).await;
        assert_eq!(
            snapshot(&self.root)?,
            before,
            "LSP changed the fixture tree"
        );
        result?;
        shutdown?;
        Ok(())
    }

    async fn navigate(&self, case: &NavigationCase) -> TestResult {
        let session = self.client.connect(self.root_id, self.language).await?;
        let revision = RootRevision::new(1);
        let (file, offset) = self.resolve(&case.call)?;
        let target = self.resolve(&case.definition)?;
        session
            .open(OpenDocument::new(
                file.clone(),
                fs::read_to_string(self.root.join(case.call.path))?,
                revision,
            ))
            .await?;
        let navigation = Navigation {
            session,
            file,
            offset,
        };
        // initialize не гарантирует, что сервер уже загрузил проект.
        timeout(
            Duration::from_secs(60),
            navigation.wait_for_definition(&target),
        )
        .await
        .map_err(|_| {
            format!(
                "timed out waiting for definition at {}",
                case.definition.path
            )
        })??;
        navigation
            .check_callers(&self.resolve(&case.caller)?)
            .await?;
        navigation.session.close(&navigation.file).await?;
        Ok(())
    }

    fn resolve(&self, site: &Site) -> TestResult<(FileId, ByteOffset)> {
        let text = fs::read_to_string(self.root.join(site.path))?;
        let mut matches = text.match_indices(site.symbol);
        let (offset, _) = matches.next().ok_or("fixture symbol not found")?;
        assert!(
            matches.next().is_none(),
            "ambiguous fixture anchor: {}",
            site.symbol
        );
        Ok((
            FileId::new(self.root_id, RelativePath::new(site.path)?),
            ByteOffset::new(u32::try_from(offset)?),
        ))
    }
}

struct Navigation {
    session: ServerSession,
    file: FileId,
    offset: ByteOffset,
}

impl Navigation {
    async fn query(&self, kind: QueryKind) -> codeview_lsp::QueryOutcome {
        let query = SymbolQuery::new(
            QueryId::new(),
            QueryTarget::new(self.file.clone(), self.offset, kind),
            RootRevision::new(1),
        );
        self.session.query(query, &CancellationToken::new()).await
    }

    async fn wait_for_definition(&self, target: &(FileId, ByteOffset)) -> TestResult {
        loop {
            match self.query(QueryKind::Definition).await.status() {
                QueryStatus::Success(locations) if locations.is_empty() => {
                    sleep(Duration::from_millis(200)).await;
                }
                QueryStatus::Success(locations) => return check_destination(locations, target),
                status => return Err(format!("expected definition, got {status:?}").into()),
            }
        }
    }

    async fn check_callers(&self, target: &(FileId, ByteOffset)) -> TestResult {
        let supported = self
            .session
            .capabilities()
            .supports(Capability::CallHierarchy);
        match (supported, self.query(QueryKind::Callers).await.status()) {
            (true, QueryStatus::Success(locations)) => check_destination(locations, target),
            (false, QueryStatus::Unsupported(Capability::CallHierarchy)) => Ok(()),
            (supported, status) => Err(format!(
                "unexpected callers outcome (advertised={supported}): {status:?}"
            )
            .into()),
        }
    }
}

fn check_destination(locations: &[SourceLocation], target: &(FileId, ByteOffset)) -> TestResult {
    if locations.iter().any(|location| {
        matches!(location, SourceLocation::Workspace(at)
            if at.file() == &target.0 && at.range().start() == target.1 && at.range().end() > target.1)
    }) {
        return Ok(());
    }
    Err(format!("expected workspace destination {target:?}, got {locations:?}").into())
}

#[derive(Debug, PartialEq, Eq)]
enum Entry {
    Directory,
    File(Vec<u8>),
    Symlink(PathBuf),
}

fn snapshot(root: &Path) -> io::Result<BTreeMap<PathBuf, Entry>> {
    let mut entries = BTreeMap::new();
    let mut dirs = vec![PathBuf::new()];
    while let Some(dir) = dirs.pop() {
        for child in fs::read_dir(root.join(&dir))? {
            let child = child?;
            let path = dir.join(child.file_name());
            let entry = snapshot_entry(&child)?;
            if entry == Entry::Directory {
                dirs.push(path.clone());
            }
            entries.insert(path, entry);
        }
    }
    Ok(entries)
}

fn snapshot_entry(child: &fs::DirEntry) -> io::Result<Entry> {
    let kind = child.file_type()?;
    if kind.is_dir() {
        Ok(Entry::Directory)
    } else if kind.is_file() {
        Ok(Entry::File(fs::read(child.path())?))
    } else if kind.is_symlink() {
        Ok(Entry::Symlink(fs::read_link(child.path())?))
    } else {
        Err(io::Error::other(format!(
            "unexpected fixture entry: {}",
            child.path().display()
        )))
    }
}
