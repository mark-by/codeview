use std::{collections::BTreeMap, sync::Arc};

use codeview_analysis::SymbolBlock;
use codeview_graph::FileGraph;
use codeview_layout::LayoutSnapshot;
use codeview_model::{FileId, GraphRevision, OperationId, RootRevision};
use codeview_persistence::WorkspaceRoot;
use codeview_source::SourceSnapshot;

use crate::{AnalysisSnapshot, OperationProgress, WorkspaceFailure};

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
}

impl GraphSnapshot {
    pub(crate) const fn new(
        revision: GraphRevision,
        files: BTreeMap<codeview_model::FileId, Arc<FileGraph>>,
    ) -> Self {
        Self { revision, files }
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
    deltas: AnalysisSnapshot,
    inventory: Arc<BTreeMap<codeview_model::FileId, u64>>,
    graph: Arc<GraphSnapshot>,
    code_layout: Arc<LayoutSnapshot>,
    tree_map: Arc<LayoutSnapshot>,
    status: WorkspaceStatus,
    failures: Arc<[WorkspaceFailure]>,
    cache_report: CacheReport,
}

pub(crate) struct SnapshotParts {
    pub(crate) root: WorkspaceRoot,
    pub(crate) root_revision: RootRevision,
    pub(crate) source: Arc<SourceSnapshot>,
    pub(crate) deltas: AnalysisSnapshot,
    pub(crate) inventory: Arc<BTreeMap<codeview_model::FileId, u64>>,
    pub(crate) graph: Arc<GraphSnapshot>,
    pub(crate) code_layout: Arc<LayoutSnapshot>,
    pub(crate) tree_map: Arc<LayoutSnapshot>,
}

pub(crate) struct SnapshotState<'a> {
    pub(crate) status: WorkspaceStatus,
    pub(crate) failures: &'a [WorkspaceFailure],
    pub(crate) cache_report: CacheReport,
}

impl RevisionSnapshot {
    pub(crate) fn new(parts: SnapshotParts, state: SnapshotState<'_>) -> Self {
        Self {
            root: parts.root,
            root_revision: parts.root_revision,
            source: parts.source,
            deltas: parts.deltas,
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

    /// Возвращает durable identity и абсолютный путь единственного корня.
    pub const fn root(&self) -> &WorkspaceRoot {
        &self.root
    }

    /// Возвращает монотонную ревизию состава и содержимого корня.
    pub const fn root_revision(&self) -> RootRevision {
        self.root_revision
    }

    /// Возвращает согласованный filesystem snapshot.
    pub fn source(&self) -> &SourceSnapshot {
        &self.source
    }

    /// Возвращает блоки только для текущей ревизии файла. До завершения анализа список пуст.
    pub fn symbol_blocks(&self, file: &FileId) -> &[SymbolBlock] {
        let Some(source) = self.source.get(file.path()) else {
            return &[];
        };
        self.deltas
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

    /// Возвращает metadata-first size-based tree map.
    pub fn tree_map(&self) -> &LayoutSnapshot {
        &self.tree_map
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
