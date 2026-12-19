use std::{collections::BTreeMap, sync::Arc};

use codeview_analysis::SymbolBlock;
use codeview_graph::{FileGraph, GraphDelta, GraphError, StaticGraph};
use codeview_layout::LayoutSnapshot;
use codeview_model::{FileId, GraphRevision, OperationId, RootId, RootRevision};
use codeview_persistence::WorkspaceRoot;
use codeview_source::SourceSnapshot;

use crate::{AnalysisSnapshot, OperationProgress, WorkspaceFailure};

mod aggregate;
mod revision;
mod tree;
pub use aggregate::combine_snapshots;
pub use revision::revision_snapshot;
pub(super) use tree::SnapshotTree;

/// Терминальное или промежуточное состояние видимого workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum WorkspaceStatus {
    /// Конвейер выполняется; последние согласованные данные остаются доступны.
    Loading(OperationProgress),
    /// Все изменённые файлы обработаны без ошибок.
    Ready {
        /// Identity завершённой операции.
        operation: OperationId,
    },
    /// Доступные результаты применены; часть файлов или cache operations failed.
    Partial {
        /// Identity завершённой операции.
        operation: OperationId,
    },
    /// Конвейер не смог завершить текущий этап; последний согласованный snapshot сохранён.
    Failed {
        /// Identity неудачной операции.
        operation: OperationId,
    },
    /// Отмена подтверждена writer; устаревший результат не применён.
    Cancelled {
        /// Identity отменённой операции.
        operation: OperationId,
    },
}

impl WorkspaceStatus {
    /// Возвращает identity операции, сформировавшей состояние.
    pub const fn operation_id(&self) -> OperationId {
        match self {
            Self::Loading(progress) => progress.operation_id(),
            Self::Ready { operation }
            | Self::Partial { operation }
            | Self::Failed { operation }
            | Self::Cancelled { operation } => *operation,
        }
    }

    /// Сообщает, можно ли ожидать дальнейшие этапы этой операции.
    pub const fn is_terminal(&self) -> bool {
        !matches!(self, Self::Loading(_))
    }
}

/// Счётчики фактического использования derived cache за последнюю операцию.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct CacheReport {
    loaded: usize,
    stored: usize,
}

impl CacheReport {
    pub(crate) const fn record_loaded(&mut self) {
        self.loaded = self.loaded.saturating_add(1);
    }

    pub(crate) const fn record_stored(&mut self) {
        self.stored = self.stored.saturating_add(1);
    }

    /// Число файлов, чьи зависимости восстановлены по content key.
    pub const fn loaded(&self) -> usize {
        self.loaded
    }

    /// Число файлов, записанных атомарными cache generations.
    pub const fn stored(&self) -> usize {
        self.stored
    }
}

/// Неизменяемый source graph без обратных индексов writer.
#[derive(Debug)]
pub struct GraphSnapshot {
    revision: GraphRevision,
    files: BTreeMap<codeview_model::FileId, Arc<FileGraph>>,
    prepared: Option<Arc<StaticGraph>>,
}

impl GraphSnapshot {
    pub(crate) const fn new(
        revision: GraphRevision,
        files: BTreeMap<codeview_model::FileId, Arc<FileGraph>>,
    ) -> Self {
        Self {
            revision,
            files,
            prepared: None,
        }
    }

    /// Переиспользует граф общей раскладки или строит индексы отдельного корня.
    ///
    /// # Errors
    /// Возвращает ошибку, если граф отклонил записи зависимостей.
    pub fn static_graph(&self) -> Result<Arc<StaticGraph>, GraphError> {
        if let Some(graph) = &self.prepared {
            return Ok(Arc::clone(graph));
        }
        let mut delta = GraphDelta::default();
        for (file, content) in &self.files {
            delta.set_file(file.clone(), content.as_ref().clone());
        }
        let mut graph = StaticGraph::default();
        graph.apply(graph.revision(), delta)?;
        Ok(Arc::new(graph))
    }

    /// Возвращает ревизию атомарного graph commit.
    pub const fn revision(&self) -> GraphRevision {
        self.revision
    }

    /// Возвращает полный набор файлов и dependency records.
    pub const fn files(&self) -> &BTreeMap<codeview_model::FileId, Arc<FileGraph>> {
        &self.files
    }
}

/// Цельная неизменяемая проекция workspace для readers и UI integration.
#[derive(Debug, Clone)]
pub struct RevisionSnapshot {
    root: WorkspaceRoot,
    root_revision: RootRevision,
    source: Arc<SourceSnapshot>,
    origin: Origin,
    inventory: Arc<BTreeMap<codeview_model::FileId, u64>>,
    graph: Arc<GraphSnapshot>,
    code_layout: Arc<LayoutSnapshot>,
    tree_map: Arc<SnapshotTree>,
    status: WorkspaceStatus,
    failures: Arc<[WorkspaceFailure]>,
    cache_report: CacheReport,
}

#[derive(Debug, Clone)]
enum Origin {
    Coordinator(AnalysisSnapshot),
    Combined {
        roots: Arc<[WorkspaceRoot]>,
        inputs: Arc<BTreeMap<RootId, Arc<RevisionSnapshot>>>,
    },
}

pub(super) struct SnapshotParts {
    pub(crate) root: WorkspaceRoot,
    pub(crate) root_revision: RootRevision,
    pub(crate) source: Arc<SourceSnapshot>,
    pub(crate) deltas: AnalysisSnapshot,
    pub(crate) inventory: Arc<BTreeMap<codeview_model::FileId, u64>>,
    pub(crate) graph: Arc<GraphSnapshot>,
    pub(crate) code_layout: Arc<LayoutSnapshot>,
    pub(crate) tree_map: Arc<SnapshotTree>,
}

pub(super) struct SnapshotState<'a> {
    pub(crate) status: WorkspaceStatus,
    pub(crate) failures: &'a [WorkspaceFailure],
    pub(crate) cache_report: CacheReport,
}

impl RevisionSnapshot {
    pub(super) fn new(parts: SnapshotParts, state: SnapshotState<'_>) -> Self {
        Self {
            root: parts.root,
            root_revision: parts.root_revision,
            source: parts.source,
            origin: Origin::Coordinator(parts.deltas),
            inventory: parts.inventory,
            graph: parts.graph,
            code_layout: parts.code_layout,
            tree_map: parts.tree_map,
            status: state.status,
            failures: Arc::from(state.failures),
            cache_report: state.cache_report,
        }
    }

    pub(crate) fn with_status(&self, status: WorkspaceStatus) -> Self {
        let mut next = self.clone();
        next.status = status;
        next
    }

    pub(crate) fn with_failure(&self, failed: &Self) -> Self {
        let mut next = self.with_status(failed.status.clone());
        next.failures = Arc::clone(&failed.failures);
        next
    }

    /// Возвращает основной корень.
    pub const fn root(&self) -> &WorkspaceRoot {
        &self.root
    }

    /// Возвращает корни в порядке открытия.
    pub fn roots(&self) -> &[WorkspaceRoot] {
        match &self.origin {
            Origin::Coordinator(_) => std::slice::from_ref(&self.root),
            Origin::Combined { roots, .. } => roots,
        }
    }

    fn snapshot_for(&self, id: RootId) -> Option<&Self> {
        match &self.origin {
            Origin::Coordinator(_) => (id == self.root().id()).then_some(self),
            Origin::Combined { inputs, .. } => inputs.get(&id).map(AsRef::as_ref),
        }
    }

    /// Возвращает локальную ревизию координатора, например для LSP.
    pub fn root_revision_for(&self, id: RootId) -> Option<RootRevision> {
        self.snapshot_for(id).map(Self::root_revision)
    }

    /// Возвращает состояние операции конкретного корня.
    pub fn status_for(&self, id: RootId) -> Option<&WorkspaceStatus> {
        self.snapshot_for(id).map(Self::status)
    }

    /// Возвращает ревизию координатора или назначенную вызывающим кодом общую ревизию.
    pub const fn root_revision(&self) -> RootRevision {
        self.root_revision
    }

    /// Возвращает согласованный filesystem snapshot.
    pub fn source(&self) -> &SourceSnapshot {
        &self.source
    }

    /// Возвращает блоки только для текущей ревизии файла. До завершения анализа список пуст.
    pub fn symbol_blocks(&self, file: &FileId) -> &[SymbolBlock] {
        let deltas = match &self.origin {
            Origin::Coordinator(deltas) => deltas,
            Origin::Combined { inputs, .. } => {
                return inputs
                    .get(&file.root())
                    .map_or(&[], |root| root.symbol_blocks(file));
            }
        };
        let Some(source) = self.source.get_file(file) else {
            return &[];
        };
        deltas
            .get(file)
            .filter(|delta| delta.revision() == source.revision())
            .map_or(&[], |delta| delta.symbol_blocks())
    }

    /// Последний полностью сверенный инвентарь файлов карты и их дисковых размеров.
    pub const fn inventory(&self) -> &Arc<BTreeMap<codeview_model::FileId, u64>> {
        &self.inventory
    }

    /// Возвращает неизменяемый dependency graph.
    pub fn graph(&self) -> &GraphSnapshot {
        &self.graph
    }

    /// Возвращает dependency-driven code layout.
    pub fn code_layout(&self) -> &LayoutSnapshot {
        &self.code_layout
    }

    /// Первый вызов строит карту размеров. Вызывайте вне потока отрисовки.
    /// Снимки одного инвентаря используют общий результат.
    pub fn tree_map(&self) -> &LayoutSnapshot {
        self.tree_map.layout(&self.inventory)
    }

    /// Возвращает loading, terminal или error state.
    pub const fn status(&self) -> &WorkspaceStatus {
        &self.status
    }

    /// Возвращает ошибки, не отменившие доступные результаты.
    pub fn failures(&self) -> &[WorkspaceFailure] {
        &self.failures
    }

    /// Возвращает фактические cache hits и writes последней операции.
    pub const fn cache_report(&self) -> CacheReport {
        self.cache_report
    }
}
