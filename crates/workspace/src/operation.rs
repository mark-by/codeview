use std::sync::Arc;

use codeview_model::{FileId, OperationId, RelativePath};
use codeview_source::ScanGeneration;
use parking_lot::Mutex;
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

use crate::RevisionSnapshot;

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
    token: CancellationToken,
    scan: Mutex<Option<ScanGeneration>>,
}

impl OperationControl {
    pub(crate) fn new(id: OperationId) -> Self {
        Self {
            id,
            token: CancellationToken::new(),
            scan: Mutex::new(None),
        }
    }

    pub(crate) const fn id(&self) -> OperationId {
        self.id
    }

    pub(crate) fn cancel(&self) {
        self.token.cancel();
        if let Some(scan) = self.scan.lock().as_ref() {
            scan.cancel();
        }
    }

    pub(crate) fn set_scan(&self, scan: ScanGeneration) {
        if self.token.is_cancelled() {
            scan.cancel();
        }
        *self.scan.lock() = Some(scan);
    }

    pub(crate) fn is_cancelled(&self) -> bool {
        self.token.is_cancelled()
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct CurrentOperation(Arc<Mutex<Option<Arc<OperationControl>>>>);

impl CurrentOperation {
    pub(crate) fn replace(&self, next: Arc<OperationControl>) {
        let previous = self.0.lock().replace(next);
        if let Some(previous) = previous {
            previous.cancel();
        }
    }

    pub(crate) fn current(&self) -> Option<Arc<OperationControl>> {
        self.0.lock().clone()
    }

    pub(crate) fn owns(&self, id: OperationId) -> bool {
        self.0
            .lock()
            .as_ref()
            .is_some_and(|current| current.id() == id)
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

    pub(crate) fn publish(&self, snapshot: RevisionSnapshot) {
        if self.current.owns(self.operation.id())
            && (!self.operation.is_cancelled() || snapshot.status().is_terminal())
        {
            self.snapshots.send_replace(Arc::new(snapshot));
        }
    }
}

#[derive(Debug)]
pub(crate) enum PipelineKind {
    Scan,
    SetSkipGitignore(bool),
    Reconcile(Vec<RelativePath>),
    Watch,
}

#[derive(Debug)]
pub(crate) struct PipelineRequest {
    pub(crate) kind: PipelineKind,
    pub(crate) control: Arc<OperationControl>,
    pub(crate) publisher: SnapshotPublisher,
}
