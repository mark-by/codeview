use std::{
    collections::HashMap,
    fmt,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard},
};

use codeview_model::{RootId, RootRevision};
use tokio::sync::{Mutex as AsyncMutex, watch};

use crate::{
    Language, LaunchProfile, LspError, ServerSession, ServerState, profile::standard_profiles,
    root::RootEntry, session::Session,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct ServerKey {
    root: RootId,
    language: Language,
}

#[derive(Debug)]
struct ServerEntry {
    root: Arc<RootEntry>,
    profile: LaunchProfile,
    state_tx: watch::Sender<ServerState>,
    state_rx: watch::Receiver<ServerState>,
    executable: Mutex<Option<PathBuf>>,
    session: AsyncMutex<Option<Arc<Session>>>,
}

impl ServerEntry {
    fn new(root: Arc<RootEntry>, profile: LaunchProfile) -> Self {
        let (state_tx, state_rx) = watch::channel(ServerState::NotInstalled);
        Self {
            root,
            profile,
            state_tx,
            state_rx,
            executable: Mutex::new(None),
            session: AsyncMutex::new(None),
        }
    }

    fn state(&self) -> ServerState {
        self.state_rx.borrow().clone()
    }

    fn set_state(&self, state: ServerState) {
        self.state_tx.send_modify(|current| *current = state);
    }

    async fn discover(&self) -> Result<(), LspError> {
        if lock(&self.executable).is_some() {
            return Ok(());
        }
        let discovered = self.profile.discover().await;
        let mut executable = lock(&self.executable);
        match discovered {
            Some(path) => {
                *executable = Some(path.clone());
                self.set_state(ServerState::Ready { executable: path });
                Ok(())
            }
            None => {
                self.set_state(ServerState::NotInstalled);
                Err(LspError::NotInstalled(self.profile.language()))
            }
        }
    }

    fn executable(&self) -> Option<PathBuf> {
        lock(&self.executable).clone()
    }
}

/// Ленивый реестр language servers, изолированных по корню и языку.
pub struct LspClient {
    roots: Mutex<HashMap<RootId, Arc<RootEntry>>>,
    profiles: HashMap<Language, LaunchProfile>,
    servers: Mutex<HashMap<ServerKey, Arc<ServerEntry>>>,
    cache_dir: Option<PathBuf>,
}

impl LspClient {
    /// Создаёт реестр со стандартными профилями шести языков MVP-0.
    pub fn new() -> Self {
        Self {
            roots: Mutex::new(HashMap::new()),
            profiles: standard_profiles(),
            servers: Mutex::new(HashMap::new()),
            cache_dir: None,
        }
    }

    /// Указывает существующий каталог кэша для защищённого запуска Rust LSP.
    ///
    /// Каталог должен быть абсолютным и находиться вне корней workspace.
    /// Без подходящего каталога Rust LSP не запускается.
    #[must_use]
    pub fn with_cache_dir(mut self, cache_dir: PathBuf) -> Self {
        self.cache_dir = Some(cache_dir);
        self
    }

    /// Заменяет профиль для его языка, не запуская процесс.
    #[must_use]
    pub fn with_profile(mut self, profile: LaunchProfile) -> Self {
        self.profiles.insert(profile.language(), profile);
        self
    }

    /// Канонизирует и регистрирует существующий локальный каталог.
    ///
    /// # Errors
    ///
    /// Возвращает ошибку для относительного пути, не-каталога, I/O или повторного `RootId`.
    pub async fn register_root(&self, root: RootId, path: PathBuf) -> Result<(), LspError> {
        let entry = Arc::new(RootEntry::new(root, path).await?);
        let mut roots = lock(&self.roots);
        if roots.contains_key(&root) {
            return Err(LspError::RootAlreadyRegistered);
        }
        roots.insert(root, entry);
        Ok(())
    }

    /// Обновляет live revision, используемую для stale rejection.
    ///
    /// # Errors
    ///
    /// Возвращает ошибку для неизвестного корня или уменьшения ревизии.
    pub fn update_root_revision(
        &self,
        root: RootId,
        revision: RootRevision,
    ) -> Result<(), LspError> {
        self.root(root)?.update_revision(revision)
    }

    /// Обнаруживает сервер и возвращает состояние без запуска процесса.
    ///
    /// # Errors
    ///
    /// Возвращает ошибку только для неизвестного корня.
    pub async fn state(&self, root: RootId, language: Language) -> Result<ServerState, LspError> {
        let entry = self.entry(root, language)?;
        if entry.executable().is_none()
            && matches!(
                entry.state(),
                ServerState::NotInstalled | ServerState::Ready { .. }
            )
        {
            match entry.discover().await {
                Ok(()) | Err(LspError::NotInstalled(_)) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(entry.state())
    }

    /// Лениво запускает сервер или возвращает существующую сессию.
    ///
    /// # Errors
    ///
    /// Возвращает `NotInstalled`, ошибку процесса или initialize handshake.
    pub async fn connect(
        &self,
        root: RootId,
        language: Language,
    ) -> Result<ServerSession, LspError> {
        let entry = self.entry(root, language)?;
        if entry.executable().is_none() {
            entry.discover().await?;
        }
        let mut slot = entry.session.lock().await;
        if let Some(session) = slot.as_ref() {
            return Ok(ServerSession::new(Arc::clone(session)));
        }
        let executable = entry.executable().ok_or(LspError::NotInstalled(language))?;
        let launch = LaunchProfile::new(language, executable, entry.profile.arguments().to_vec())?;
        entry.set_state(ServerState::Starting);
        match Session::launch(Arc::clone(&entry.root), &launch, self.cache_dir.as_deref()).await {
            Ok(session) => {
                let session = Arc::new(session);
                *slot = Some(Arc::clone(&session));
                entry.set_state(ServerState::Running);
                Ok(ServerSession::new(session))
            }
            Err(error) => {
                entry.set_state(ServerState::Failed {
                    reason: error.to_string(),
                });
                Err(error)
            }
        }
    }

    /// Выполняет `shutdown`/`exit`; следующий `connect` запустит новый процесс.
    ///
    /// # Errors
    ///
    /// Возвращает ошибку handshake shutdown, записи `exit` или ожидания процесса.
    pub async fn shutdown(&self, root: RootId, language: Language) -> Result<(), LspError> {
        let entry = self.entry(root, language)?;
        let mut slot = entry.session.lock().await;
        let Some(session) = slot.take() else {
            return Ok(());
        };
        match session.shutdown().await {
            Ok(()) => {
                if let Some(executable) = entry.executable() {
                    entry.set_state(ServerState::Ready { executable });
                }
                Ok(())
            }
            Err(error) => {
                entry.set_state(ServerState::Failed {
                    reason: error.to_string(),
                });
                Err(error)
            }
        }
    }

    fn root(&self, root: RootId) -> Result<Arc<RootEntry>, LspError> {
        lock(&self.roots)
            .get(&root)
            .cloned()
            .ok_or(LspError::UnknownRoot)
    }

    fn entry(&self, root: RootId, language: Language) -> Result<Arc<ServerEntry>, LspError> {
        let root_entry = self.root(root)?;
        let key = ServerKey { root, language };
        let mut servers = lock(&self.servers);
        if let Some(entry) = servers.get(&key) {
            return Ok(Arc::clone(entry));
        }
        let profile = self
            .profiles
            .get(&language)
            .cloned()
            .ok_or(LspError::NotInstalled(language))?;
        let entry = Arc::new(ServerEntry::new(root_entry, profile));
        servers.insert(key, Arc::clone(&entry));
        Ok(entry)
    }
}

impl Default for LspClient {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for LspClient {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("LspClient")
            .field("roots", &lock(&self.roots).len())
            .field("servers", &lock(&self.servers).len())
            .finish()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    match mutex.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}
