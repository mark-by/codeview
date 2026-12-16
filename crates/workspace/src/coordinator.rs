use std::{fmt, path::Path, sync::Arc};

use codeview_analysis::AnalyzerRegistry;
use codeview_model::{OperationId, RelativePath, RootId};
use codeview_persistence::{
    AppDirectories, DerivedCache, WorkspaceRoot, WorkspaceSettings, WorkspaceStore,
};
use codeview_source::{IndexingRules, SourceError, SourceTracker};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;

use super::pipeline::Engine;
use super::{
    CacheReport, CurrentOperation, OperationControl, OperationProgress, OperationStage,
    PipelineKind, PipelineRequest, ProgressCount, RevisionSnapshot, SnapshotPublisher,
    SnapshotState, WorkspaceError, WorkspaceStatus,
};

const COMMAND_CAPACITY: usize = 8;

enum Command {
    Run(PipelineRequest),
    SetSyncChanges(bool),
    Shutdown,
}

#[derive(Clone)]
struct RequestFactory {
    snapshots: watch::Sender<Arc<RevisionSnapshot>>,
    current: CurrentOperation,
}

impl RequestFactory {
    fn request(&self, kind: PipelineKind) -> Option<PipelineRequest> {
        let operation = Arc::new(OperationControl::new(OperationId::new()));
        let publisher = SnapshotPublisher::new(
            self.snapshots.clone(),
            self.current.clone(),
            Arc::clone(&operation),
        );
        let status = WorkspaceStatus::Loading(OperationProgress::new(
            operation.id(),
            OperationStage::Scanning,
            ProgressCount::new(0, 0),
        ));
        if !publisher.begin(status, matches!(kind, PipelineKind::Watch)) {
            return None;
        }
        Some(PipelineRequest {
            kind,
            control: operation,
            publisher,
        })
    }
}

struct ActorContext {
    engine: Engine,
    commands: mpsc::Receiver<Command>,
    factory: RequestFactory,
}

/// Асинхронный handle единственного writer для одного локального корня.
pub struct WorkspaceCoordinator {
    root: WorkspaceRoot,
    commands: mpsc::Sender<Command>,
    snapshots: watch::Receiver<Arc<RevisionSnapshot>>,
    current: CurrentOperation,
    factory: RequestFactory,
    worker: JoinHandle<Result<(), WorkspaceError>>,
}

impl fmt::Debug for WorkspaceCoordinator {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("WorkspaceCoordinator")
            .field("root", &self.root)
            .finish_non_exhaustive()
    }
}

impl WorkspaceCoordinator {
    /// Открывает один корень, восстанавливает durable identity и запускает начальный scan.
    ///
    /// # Errors
    ///
    /// Возвращает filesystem, storage, grammar или worker initialization ошибку.
    pub async fn open(root: &Path, directories: &AppDirectories) -> Result<Self, WorkspaceError> {
        let root_path = root.to_path_buf();
        let directories = directories.clone();
        let engine =
            tokio::task::spawn_blocking(move || open_engine(&root_path, &directories)).await??;
        Ok(Self::start(engine))
    }

    /// Запускает координатор с переданным идентификатором и правилами `.gitignore`.
    /// Не читает и не записывает глобальные настройки рабочей области.
    ///
    /// # Errors
    /// Возвращает ошибку открытия каталога, анализатора, кэша или фоновой задачи.
    pub async fn open_root(
        root: &WorkspaceRoot,
        directories: &AppDirectories,
        skip_gitignore: bool,
    ) -> Result<Self, WorkspaceError> {
        Self::open_root_with_indexing(root, directories, (skip_gitignore, Vec::new())).await
    }

    /// Устанавливает флаг `.gitignore` и маски до первого обхода корня.
    ///
    /// # Errors
    /// Возвращает ошибку масок, каталога, анализатора, кэша или фоновой задачи.
    pub async fn open_root_with_indexing(
        root: &WorkspaceRoot,
        directories: &AppDirectories,
        (respect_gitignore, patterns): (bool, Vec<String>),
    ) -> Result<Self, WorkspaceError> {
        let root = root.clone();
        let directories = directories.clone();
        let engine = tokio::task::spawn_blocking(move || {
            let rules = IndexingRules::new(respect_gitignore, patterns)?;
            root_engine(root, &directories, rules)
        })
        .await??;
        Ok(Self::start(engine))
    }

    fn start(engine: Engine) -> Self {
        let root = engine.live.root().clone();
        let operation = Arc::new(OperationControl::new(OperationId::new()));
        let initial_status = WorkspaceStatus::Loading(OperationProgress::new(
            operation.id(),
            OperationStage::Scanning,
            ProgressCount::new(0, 0),
        ));
        let initial = engine.live.snapshot(SnapshotState {
            status: initial_status,
            failures: &[],
            cache_report: CacheReport::default(),
        });
        let initial = Arc::new(initial);
        let current = CurrentOperation::new(Arc::clone(&operation), Arc::clone(&initial));
        let (snapshots, receiver) = watch::channel(initial);
        let factory = RequestFactory {
            snapshots: snapshots.clone(),
            current: current.clone(),
        };
        let publisher = SnapshotPublisher::new(snapshots, current.clone(), Arc::clone(&operation));
        let initial = PipelineRequest {
            kind: PipelineKind::Scan,
            control: operation,
            publisher,
        };
        let (commands, command_receiver) = mpsc::channel(COMMAND_CAPACITY);
        let actor = ActorContext {
            engine,
            commands: command_receiver,
            factory: factory.clone(),
        };
        let worker = tokio::spawn(run_actor(actor, initial));
        Self {
            root,
            commands,
            snapshots: receiver,
            current,
            factory,
            worker,
        }
    }

    /// Возвращает durable identity открытого корня.
    pub const fn root(&self) -> &WorkspaceRoot {
        &self.root
    }

    /// Возвращает новейший неизменяемый snapshot без ожидания writer.
    pub fn snapshot(&self) -> Arc<RevisionSnapshot> {
        self.snapshots.borrow().clone()
    }

    /// Подписывается на новейшие snapshots с latest-value semantics.
    pub fn subscribe(&self) -> watch::Receiver<Arc<RevisionSnapshot>> {
        self.snapshots.clone()
    }

    /// Ставит полный Rescan в bounded writer queue и отменяет предыдущую операцию.
    ///
    /// # Errors
    ///
    /// Возвращает [`WorkspaceError::Closed`], если writer уже завершён.
    pub async fn rescan(&self) -> Result<OperationId, WorkspaceError> {
        self.enqueue(PipelineKind::Scan).await
    }

    /// Включает или приостанавливает автоматические обновления этого корня.
    /// После включения координатор обработает накопленные события.
    /// Пауза не отменяет текущую операцию и не блокирует ручной `rescan`.
    ///
    /// # Errors
    /// Возвращает [`WorkspaceError::Busy`] при полной очереди или
    /// [`WorkspaceError::Closed`] после остановки координатора.
    pub fn set_sync_changes(&self, enabled: bool) -> Result<(), WorkspaceError> {
        self.reserve_command()?
            .send(Command::SetSyncChanges(enabled));
        Ok(())
    }

    /// Пересчитывает состав кода и зависимости с новыми правилами проекта.
    ///
    /// # Errors
    /// Возвращает ошибку, если writer уже закрыт.
    pub fn set_skip_gitignore(&self, enabled: bool) -> Result<OperationId, WorkspaceError> {
        self.submit(PipelineKind::SetSkipGitignore(enabled))
    }

    /// Проверяет маски и запускает одну сверку с обоими правилами.
    ///
    /// # Errors
    /// При ошибке масок или очереди оставляет текущую операцию без изменений.
    pub fn set_indexing(
        &self,
        respect_gitignore: bool,
        patterns: Vec<String>,
    ) -> Result<OperationId, WorkspaceError> {
        let rules = IndexingRules::new(respect_gitignore, patterns)?;
        self.submit(PipelineKind::SetIndexing(rules))
    }

    fn submit(&self, kind: PipelineKind) -> Result<OperationId, WorkspaceError> {
        let permit = self.reserve_command()?;
        let request = self.factory.request(kind).ok_or(WorkspaceError::Busy)?;
        let id = request.control.id();
        permit.send(Command::Run(request));
        Ok(id)
    }

    /// Сверяет указанные относительные пути через тот же pipeline, что watcher.
    ///
    /// # Errors
    ///
    /// Возвращает [`WorkspaceError::Closed`], если writer уже завершён.
    pub async fn reconcile_paths(
        &self,
        paths: &[RelativePath],
    ) -> Result<OperationId, WorkspaceError> {
        self.enqueue(PipelineKind::Reconcile(paths.to_vec())).await
    }

    /// Кооперативно отменяет активные scan и analysis без ожидания blocking I/O.
    pub fn cancel_current(&self) -> Option<OperationId> {
        self.current.cancel()
    }

    /// Ожидает терминальный snapshot текущей операции без polling.
    ///
    /// # Errors
    ///
    /// Возвращает [`WorkspaceError::Closed`], если writer исчез до terminal state.
    pub async fn wait_for_idle(&self) -> Result<Arc<RevisionSnapshot>, WorkspaceError> {
        let mut snapshots = self.snapshots.clone();
        loop {
            let snapshot = snapshots.borrow_and_update().clone();
            if snapshot.status().is_terminal() {
                return Ok(snapshot);
            }
            snapshots
                .changed()
                .await
                .map_err(|_| WorkspaceError::Closed)?;
        }
    }

    /// Отменяет работу, закрывает writer queue и ожидает завершение actor.
    ///
    /// # Errors
    ///
    /// Возвращает ошибку закрытия канала, worker join или actor failure.
    pub async fn shutdown(self) -> Result<(), WorkspaceError> {
        self.cancel_current();
        self.commands
            .send(Command::Shutdown)
            .await
            .map_err(|_| WorkspaceError::Closed)?;
        self.worker.await?
    }

    fn reserve_command(&self) -> Result<mpsc::Permit<'_, Command>, WorkspaceError> {
        self.commands.try_reserve().map_err(|error| match error {
            mpsc::error::TrySendError::Full(()) => WorkspaceError::Busy,
            mpsc::error::TrySendError::Closed(()) => WorkspaceError::Closed,
        })
    }

    async fn enqueue(&self, kind: PipelineKind) -> Result<OperationId, WorkspaceError> {
        let permit = self
            .commands
            .reserve()
            .await
            .map_err(|_| WorkspaceError::Closed)?;
        let request = self.factory.request(kind).ok_or(WorkspaceError::Busy)?;
        let id = request.control.id();
        permit.send(Command::Run(request));
        Ok(id)
    }
}

async fn run_actor(
    mut context: ActorContext,
    initial: PipelineRequest,
) -> Result<(), WorkspaceError> {
    let mut pending = Some(initial);
    let mut sync_changes = true;
    loop {
        if let Some(request) = pending.take() {
            let engine = context.engine;
            context.engine = tokio::task::spawn_blocking(move || engine.execute(request)).await?;
        }
        tokio::select! {
            biased;
            command = context.commands.recv() => {
                match command {
                    Some(Command::Run(request)) => pending = Some(request),
                    Some(Command::SetSyncChanges(enabled)) => sync_changes = enabled,
                    Some(Command::Shutdown) | None => return Ok(()),
                }
            }
            () = context.engine.live.tracker.wait_for_changes(), if sync_changes => {
                pending = context.factory.request(PipelineKind::Watch);
            }
        }
    }
}

fn open_engine(root: &Path, directories: &AppDirectories) -> Result<Engine, WorkspaceError> {
    let store = WorkspaceStore::open(directories)?;
    let canonical = std::fs::canonicalize(root).map_err(|source| SourceError::Root {
        path: root.to_path_buf(),
        source,
    })?;
    let settings = restore_settings(&store, &canonical)?;
    let rules = IndexingRules::new(
        settings.skip_gitignore(),
        settings.excluded_patterns(settings.root().id()),
    )?;
    let engine = root_engine(settings.root().clone(), directories, rules)?;
    store.save(&settings)?;
    Ok(engine)
}

fn root_engine(
    root: WorkspaceRoot,
    directories: &AppDirectories,
    rules: IndexingRules,
) -> Result<Engine, WorkspaceError> {
    let mut tracker = SourceTracker::new(root.id(), root.path())?;
    tracker.set_indexing(rules);
    let analyzer = AnalyzerRegistry::new()?;
    let cache = DerivedCache::open(directories)?;
    Ok(Engine::new(
        crate::LiveWorkspace::new(root, tracker, analyzer),
        cache,
    ))
}

fn restore_settings(
    store: &WorkspaceStore,
    canonical: &Path,
) -> Result<WorkspaceSettings, WorkspaceError> {
    let saved = store.load()?;
    match saved.filter(|settings| settings.root().path() == canonical) {
        Some(settings) => Ok(settings),
        None => Ok(WorkspaceSettings::new(WorkspaceRoot::new(
            RootId::new(),
            canonical.to_path_buf(),
        )?)),
    }
}
