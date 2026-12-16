use std::sync::Arc;

use codeview_graph::NodeId;

use crate::canvas::{CanvasPoint, CanvasRect, SourceExcerpt, edge_geometry::EdgePathGeometry};

/// Уровень детализации видимого узла для текущего масштаба.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum NodeDetail {
    /// Только цветная и выделяемая область.
    Block,
    /// Область и доменное имя.
    Label,
    /// Имя и переданный фрагмент исходника.
    Code,
}

/// Видимый файл или папка без каких-либо типов GPUI.
#[derive(Debug, Clone)]
pub struct RenderNode {
    pub(crate) id: NodeId,
    pub(crate) bounds: CanvasRect,
    pub(crate) label: Arc<str>,
    pub(crate) detail: NodeDetail,
    pub(crate) graph_zoom: Option<f32>,
    pub(crate) depth: usize,
    pub(crate) selected: bool,
    pub(crate) collapsed: bool,
    pub(crate) dirty_folder: bool,
    pub(crate) source: Option<Arc<SourceExcerpt>>,
    pub(crate) dependency_rows: Option<Arc<[usize]>>,
}

impl RenderNode {
    /// Стабильный доменный идентификатор.
    pub const fn id(&self) -> &NodeId {
        &self.id
    }

    /// Геометрия после преобразования камеры.
    pub const fn bounds(&self) -> CanvasRect {
        self.bounds
    }

    /// Имя файла, папки или объединённой цепочки папок.
    pub fn label(&self) -> &str {
        &self.label
    }

    /// Выбранный LOD.
    pub const fn detail(&self) -> NodeDetail {
        self.detail
    }

    /// Глубина для рисования родителей перед потомками.
    pub const fn depth(&self) -> usize {
        self.depth
    }

    /// Входит ли узел в retained selection.
    pub const fn is_selected(&self) -> bool {
        self.selected
    }

    /// Принимает ли папка связи скрытых потомков.
    pub const fn is_collapsed(&self) -> bool {
        self.collapsed
    }

    /// Есть ли Git-изменения в поддереве папки.
    pub const fn is_dirty_folder(&self) -> bool {
        self.dirty_folder
    }

    /// Лениво предоставленный источник, если он есть.
    pub fn source(&self) -> Option<&SourceExcerpt> {
        self.source.as_deref()
    }

    /// Уникальные индексы строк с видимыми входящими и исходящими связями, с нуля.
    pub fn dependency_rows(&self) -> &[usize] {
        self.dependency_rows.as_deref().unwrap_or_default()
    }
}

/// Агрегированная направленная связь между видимыми endpoints.
#[derive(Debug, Clone, PartialEq)]
pub struct RenderEdge {
    pub(crate) route: usize,
    pub(crate) source: NodeId,
    pub(crate) target: NodeId,
    pub(crate) world_endpoints: [CanvasPoint; 2],
    pub(super) geometry: EdgePathGeometry,
    pub(crate) count: usize,
    pub(crate) source_row: Option<usize>,
    pub(crate) target_row: Option<usize>,
}

impl RenderEdge {
    /// Видимый источник.
    pub const fn source(&self) -> &NodeId {
        &self.source
    }

    /// Видимая цель.
    pub const fn target(&self) -> &NodeId {
        &self.target
    }

    /// Правая граница источника на уровне строки или середины свёрнутого узла.
    pub const fn start(&self) -> CanvasPoint {
        self.geometry.endpoints()[0]
    }

    /// Левая граница цели на уровне строки или середины свёрнутого узла.
    pub const fn end(&self) -> CanvasPoint {
        self.geometry.endpoints()[1]
    }

    /// Число исходных зависимостей после display filters.
    pub const fn count(&self) -> usize {
        self.count
    }

    /// Индекс строки импортёра с нуля, если она представлена на карточке.
    pub const fn source_row(&self) -> Option<usize> {
        self.source_row
    }

    /// Индекс строки целевого объявления с нуля, если она представлена на карточке.
    pub const fn target_row(&self) -> Option<usize> {
        self.target_row
    }
}
