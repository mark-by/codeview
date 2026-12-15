use std::sync::Arc;

use codeview_model::{FileId, OperationId, RelativePath};
use codeview_source::IndexingRules;
use parking_lot::Mutex;
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

use crate::{RevisionSnapshot, WorkspaceStatus};

/// Этап фонового конвейера workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum OperationStage {
    /// Filesystem scan и metadata tree map.
    Scanning,
    /// Tree-sitter analysis изменённых файлов.
    Analyzing,
    /// Разрешение зависимостей и graph commit.
    Resolving,
    /// Запись derived cache.
    Persisting,
    /// Перечисление путей карты без чтения содержимого.
    Inventory,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct ProgressCount {
    completed: usize,
    total: usize,
}

impl ProgressCount {
    pub(crate) const fn new(completed: usize, total: usize) -> Self {
        Self { completed, total }
    }
}

/// Прогресс одной операции; счётчики относятся к текущему этапу.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OperationProgress {
    operation: OperationId,
    stage: OperationStage,
    completed: usize,
    total: usize,
}

impl OperationProgress {
    pub(crate) const fn new(
        operation: OperationId,
        stage: OperationStage,
        count: ProgressCount,
    ) -> Self {
        Self {
            operation,
            stage,
            completed: count.completed,
            total: count.total,
        }
    }

    /// Возвращает identity операции.
    pub const fn operation_id(&self) -> OperationId {
        self.operation
    }

    /// Возвращает текущий этап.
    pub const fn stage(&self) -> OperationStage {
        self.stage
    }

    /// Возвращает число завершённых элементов.
    pub const fn completed(&self) -> usize {
        self.completed
    }

    /// Возвращает общее число элементов этапа.
    pub const fn total(&self) -> usize {
        self.total
    }
}

/// Природа ошибки, сохранённой в partial или failed snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum WorkspaceFailureKind {
    /// Фатальная ошибка текущей операции без файловой identity.
    Operation,
    /// Кодировка, parser или extraction.
    Analysis,
    /// Graph commit или layout.
    Projection,
    /// Durable store или derived cache.
    Persistence,
}

/// Отображаемая ошибка с опциональной файловой identity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceFailure {
    file: Option<FileId>,
    kind: WorkspaceFailureKind,
    message: String,
}

impl WorkspaceFailure {
    pub(crate) const fn new(
        file: Option<FileId>,
        kind: WorkspaceFailureKind,
        message: String,
    ) -> Self {
        Self {
            file,
            kind,
            message,
        }
    }

    /// Возвращает файл, если ошибка относится к одному документу.
    pub const fn file(&self) -> Option<&FileId> {
        self.file.as_ref()
    }

    /// Возвращает типизированную область ошибки.
    pub const fn kind(&self) -> WorkspaceFailureKind {
        self.kind
    }

    /// Возвращает диагностическое сообщение для панели прогресса.
    pub fn message(&self) -> &str {
        &self.message
    }
}

#[derive(Debug)]
pub(crate) struct OperationControl {
    id: OperationId,
    user_cancel: CancellationToken,
    work: CancellationToken,
}

impl OperationControl {
    pub(crate) fn new(id: OperationId) -> Self {
        let user_cancel = CancellationToken::new();
        Self {
            id,
            work: user_cancel.child_token(),
            user_cancel,
        }
    }

    pub(crate) const fn id(&self) -> OperationId {
        self.id
    }

    pub(crate) fn scan_token(&self) -> CancellationToken {
        self.work.child_token()
    }

    pub(crate) fn is_cancelled(&self) -> bool {
        self.work.is_cancelled()
    }

    pub(crate) fn user_cancelled(&self) -> bool {
        self.user_cancel.is_cancelled()
    }
}

#[derive(Debug)]
struct Publication {
    active: Option<Arc<OperationControl>>,
    committed: Arc<RevisionSnapshot>,
}

#[derive(Debug, Clone)]
pub(crate) struct CurrentOperation(Arc<Mutex<Publication>>);

impl CurrentOperation {
    pub(crate) fn new(active: Arc<OperationControl>, committed: Arc<RevisionSnapshot>) -> Self {
        Self(Arc::new(Mutex::new(Publication {
            active: Some(active),
            committed,
        })))
    }

    pub(crate) fn cancel(&self) -> Option<OperationId> {
        self.0.lock().active.as_ref().map(|active| {
            active.user_cancel.cancel();
            active.id()
        })
    }
}

#[derive(Clone, Debug)]
pub(crate) struct SnapshotPublisher {
    snapshots: watch::Sender<Arc<RevisionSnapshot>>,
    current: CurrentOperation,
    operation: Arc<OperationControl>,
}

impl SnapshotPublisher {
    pub(crate) const fn new(
        snapshots: watch::Sender<Arc<RevisionSnapshot>>,
        current: CurrentOperation,
        operation: Arc<OperationControl>,
    ) -> Self {
        Self {
            snapshots,
            current,
            operation,
        }
    }

    pub(crate) fn begin(&self, status: WorkspaceStatus, watcher: bool) -> bool {
        let mut state = self.current.0.lock();
        if watcher && state.active.is_some() {
            return false;
        }
        if let Some(previous) = state.active.replace(Arc::clone(&self.operation)) {
            previous.work.cancel();
        }
        let snapshot = state.committed.with_status(status);
        self.snapshots.send_replace(Arc::new(snapshot));
        drop(state);
        true
    }

    // Проверка владельца, отмена и публикация имеют одну точку синхронизации.
    pub(crate) fn publish(&self, snapshot: RevisionSnapshot) -> bool {
        let mut state = self.current.0.lock();
        let operation = self.operation.id();
        if state
            .active
            .as_ref()
            .is_none_or(|active| active.id() != operation)
        {
            return false;
        }
        if !snapshot.status().is_terminal() {
            if !self.operation.is_cancelled() {
                let progress = if state.committed.status().operation_id() == operation {
                    snapshot
                } else {
                    state.committed.with_status(snapshot.status().clone())
                };
                self.snapshots.send_replace(Arc::new(progress));
            }
            return false;
        }
        state.active = None;
        let next = if self.operation.is_cancelled() {
            state
                .committed
                .with_status(WorkspaceStatus::Cancelled { operation })
        } else if matches!(snapshot.status(), WorkspaceStatus::Failed { .. }) {
            state.committed.with_failure(&snapshot)
        } else {
            state.committed = Arc::new(snapshot);
            self.snapshots.send_replace(Arc::clone(&state.committed));
            return true;
        };
        self.snapshots.send_replace(Arc::new(next));
        drop(state);
        false
    }
}

#[derive(Debug)]
pub(crate) enum PipelineKind {
    Scan,
    SetSkipGitignore(bool),
    SetIndexing(IndexingRules),
    Reconcile(Vec<RelativePath>),
    Watch,
}

#[derive(Debug)]
pub(crate) struct PipelineRequest {
    pub(crate) kind: PipelineKind,
    pub(crate) control: Arc<OperationControl>,
    pub(crate) publisher: SnapshotPublisher,
}
