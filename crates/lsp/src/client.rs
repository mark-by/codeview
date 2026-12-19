use std::{
    collections::HashMap,
    fmt,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard},
};

use codeview_model::{RootId, RootRevision};
use tokio::sync::Mutex as AsyncMutex;

use super::{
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
    state: Mutex<ServerState>,
    slot: AsyncMutex<ServerSlot>,
}

#[derive(Debug)]
struct ServerSlot {
    profile: LaunchProfile,
    session: Option<Arc<Session>>,
}

impl ServerSlot {
    fn ready(&self) -> ServerState {
        ServerState::Ready {
            executable: self.profile.program().to_path_buf(),
        }
    }
}

impl ServerEntry {
    fn new(root: Arc<RootEntry>, profile: LaunchProfile) -> Self {
        Self {
            root,
            state: Mutex::new(ServerState::NotInstalled),
            slot: AsyncMutex::new(ServerSlot {
                profile,
                session: None,
            }),
        }
    }

    fn state(&self) -> ServerState {
        lock(&self.state).clone()
    }

    fn set_state(&self, state: ServerState) {
        *lock(&self.state) = state;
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

    /// Указывает родительский каталог для временных файлов процесса Rust LSP.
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

    /// Языки, для которых настроены профили запуска.
    pub fn languages(&self) -> impl Iterator<Item = Language> + '_ {
        self.profiles.keys().copied()
    }

    /// Копирует выбранный профиль для отдельной сессии, не запуская сервер.
    ///
    /// # Errors
    ///
    /// Возвращает ошибку для неизвестного корня или языка без профиля.
    pub async fn launch_profile(
        &self,
        root: RootId,
        language: Language,
    ) -> Result<LaunchProfile, LspError> {
        let entry = self.entry(root, language)?;
        Ok(entry.slot.lock().await.profile.clone())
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
        drop(roots);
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
        if matches!(entry.state(), ServerState::NotInstalled) {
            let mut slot = entry.slot.lock().await;
            if matches!(entry.state(), ServerState::NotInstalled) {
                match slot.profile.resolve().await {
                    Ok(()) => entry.set_state(slot.ready()),
                    Err(LspError::NotInstalled(_)) => {}
                    Err(error) => return Err(error),
                }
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
        let mut slot = entry.slot.lock().await;
        if let Some(session) = &slot.session {
            return Ok(ServerSession::new(Arc::clone(session)));
        }
        if let Err(error) = slot.profile.resolve().await {
            entry.set_state(ServerState::NotInstalled);
            return Err(error);
        }
        entry.set_state(ServerState::Starting);
        let result = match Session::launch(
            Arc::clone(&entry.root),
            &slot.profile,
            self.cache_dir.as_deref(),
        )
        .await
        {
            Ok(session) => {
                let session = Arc::new(session);
                slot.session = Some(Arc::clone(&session));
                entry.set_state(ServerState::Running);
                Ok(ServerSession::new(session))
            }
            Err(error) => {
                entry.set_state(ServerState::Failed {
                    reason: error.to_string(),
                });
                Err(error)
            }
        };
        drop(slot);
        result
    }

    /// Меняет программу одного сервера. Для работающего сервера сначала
    /// завершает инициализацию нового процесса, не трогая старый.
    ///
    /// # Errors
    ///
    /// При ошибке проверки или запуска сохраняет прежний профиль и сессию.
    pub async fn replace(
        &self,
        (root, language): (RootId, Language),
        program: PathBuf,
    ) -> Result<(), LspError> {
        self.replace_profile(root, LaunchProfile::local(language, program)?)
            .await
    }

    /// Меняет программу вместе с её окружением.
    ///
    /// # Errors
    /// При неудачном запуске сохраняет текущую сессию.
    pub async fn replace_profile(
        &self,
        root: RootId,
        mut profile: LaunchProfile,
    ) -> Result<(), LspError> {
        let language = profile.language();
        let entry = self.entry(root, language)?;
        let mut slot = entry.slot.lock().await;
        profile.resolve().await?;
        if let Some(previous) = &slot.session {
            let candidate =
                Session::launch(Arc::clone(&entry.root), &profile, self.cache_dir.as_deref())
                    .await?;
            if let Err(error) = previous.shutdown().await {
                tracing::warn!(%error, "Не удалось штатно завершить прежний языковой сервер");
            }
            slot.session = Some(Arc::new(candidate));
        }
        slot.profile = profile;
        if slot.session.is_none() {
            entry.set_state(slot.ready());
        }
        drop(slot);
        Ok(())
    }

    /// Меняет профиль следующего запуска, не останавливая текущую сессию.
    ///
    /// # Errors
    /// Возвращает ошибку для неизвестного корня или языка.
    pub async fn set_next_profile(
        &self,
        root: RootId,
        mut profile: LaunchProfile,
    ) -> Result<(), LspError> {
        let entry = self.entry(root, profile.language())?;
        let mut slot = entry.slot.lock().await;
        let state = match profile.resolve().await {
            Ok(()) => ServerState::Ready {
                executable: profile.program().to_path_buf(),
            },
            Err(LspError::NotInstalled(_)) => ServerState::NotInstalled,
            Err(error) => return Err(error),
        };
        slot.profile = profile;
        if slot.session.is_none() {
            entry.set_state(state);
        }
        drop(slot);
        Ok(())
    }

    /// Меняет dotnet для следующего запуска C#.
    ///
    /// # Errors
    /// Возвращает ошибку для неизвестного корня.
    pub async fn set_next_dotnet(
        &self,
        root: RootId,
        dotnet: Option<PathBuf>,
    ) -> Result<(), LspError> {
        let entry = self.entry(root, Language::CSharp)?;
        let mut slot = entry.slot.lock().await;
        slot.profile = slot.profile.clone().with_dotnet(dotnet);
        drop(slot);
        Ok(())
    }

    /// Выполняет `shutdown`/`exit`; следующий `connect` запустит новый процесс.
    ///
    /// # Errors
    ///
    /// Возвращает ошибку handshake shutdown, записи `exit` или ожидания процесса.
    pub async fn shutdown(&self, root: RootId, language: Language) -> Result<(), LspError> {
        let entry = self.entry(root, language)?;
        let mut slot = entry.slot.lock().await;
        let Some(session) = slot.session.take() else {
            return Ok(());
        };
        let result = match session.shutdown().await {
            Ok(()) => {
                let state = if slot.profile.resolve().await.is_ok() {
                    slot.ready()
                } else {
                    ServerState::NotInstalled
                };
                entry.set_state(state);
                Ok(())
            }
            Err(error) => {
                entry.set_state(ServerState::Failed {
                    reason: error.to_string(),
                });
                Err(error)
            }
        };
        drop(slot);
        result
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
        drop(servers);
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
            .finish_non_exhaustive()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    match mutex.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}
