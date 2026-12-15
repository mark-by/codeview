use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use codeview_graph::{FolderId, NodeId, Projection};
use codeview_layout::LayoutSnapshot;
use codeview_model::{FileId, LayoutRevision};
use rstar::RTree;

use crate::{
    Camera, CanvasMode, CanvasPoint, CanvasRect, DisplayFilters, Selection, SourceExcerpt,
    Viewport,
    card_source::EDIT_DETAIL_ZOOM,
    edge_geometry::EdgeFrame,
    folder_frames::FolderFrames,
    index::{IndexedEdges, IndexedNode, Routes, envelope},
    primitives::{NodeDetail, RenderEdge, RenderNode},
};

pub(crate) struct Prepare<'a> {
    pub folder_frames: &'a FolderFrames,
    pub layout: &'a LayoutSnapshot,
    pub spatial: &'a RTree<IndexedNode>,
    pub edges: &'a Arc<IndexedEdges>,
    pub sources: &'a BTreeMap<FileId, Arc<SourceExcerpt>>,
    pub hidden_code: &'a BTreeSet<codeview_model::RootId>,
    pub root_names: &'a BTreeMap<codeview_model::RootId, Arc<str>>,
    pub dirty_folders: &'a BTreeSet<FolderId>,
    pub selection: &'a Selection,
    pub hovered_file: Option<&'a FileId>,
    pub camera: &'a Camera,
    pub viewport: Viewport,
    pub display: &'a DisplayFilters,
    pub mode: CanvasMode,
}

/// Подготовленный и отсечённый кадр; может строиться и тестироваться без GPUI.
#[derive(Debug)]
pub struct RenderSnapshot {
    revision: LayoutRevision,
    nodes: Box<[RenderNode]>,
    edges: Box<[RenderEdge]>,
    pub(super) edge_index: Arc<IndexedEdges>,
    pub(super) pending_band: Option<crate::index::PendingBand>,
    pub(super) edge_camera: Camera,
    pub(super) edge_viewport: CanvasRect,
    pub(super) edge_limit: usize,
    pub(super) edge_immediate: bool,
    content: CanvasRect,
    index: RTree<IndexedNode>,
}

impl RenderSnapshot {
    pub(crate) fn prepare(input: Prepare<'_>) -> Self {
        let visible_world = input.viewport.bounds().to_world(input.camera);
        let mut nodes = Vec::new();
        let mut hit_regions = Vec::new();
        for entry in input
            .spatial
            .locate_in_envelope_intersecting(&envelope(visible_world))
        {
            let bounds = entry.bounds.to_screen(input.camera);
            // Составная рамка объединяет только отрисовку, не цели взаимодействия.
            hit_regions.push(IndexedNode {
                id: entry.id.clone(),
                bounds,
            });
            if input.folder_frames.draws_frame(&entry.id) {
                nodes.push(make_node(entry.id.clone(), bounds, &input));
            }
        }
        nodes.sort_by(|a, b| a.depth.cmp(&b.depth).then_with(|| a.id.cmp(&b.id)));
        let routes = input.edges.routes(input.selection, input.display);
        let frame = EdgeFrame::new(
            input.camera,
            input.viewport.bounds(),
            input.display.ordinary_edge_limit(),
        )
        .with_hovered_file(input.hovered_file);
        let (edges, pending_band) = input.edges.render_routes(&frame, &routes);
        if input.mode == CanvasMode::Graph && input.camera.zoom() >= EDIT_DETAIL_ZOOM {
            match &routes {
                Routes::Hidden => {}
                Routes::Focused { positions, .. } => {
                    assign_dependency_rows(
                        &mut nodes,
                        input.edges.selected_dependency_rows(positions),
                    );
                }
                Routes::Overview(_) => {
                    let visible = edges.iter().flat_map(|edge| {
                        [
                            (edge.source(), edge.source_row()),
                            (edge.target(), edge.target_row()),
                        ]
                    });
                    assign_dependency_rows(&mut nodes, visible);
                }
            }
        }
        let content = input
            .layout
            .rects()
            .values()
            .copied()
            .map(CanvasRect::from_world)
            .reduce(CanvasRect::union)
            .unwrap_or_default();
        let index = RTree::bulk_load(hit_regions);
        Self {
            revision: input.layout.revision(),
            nodes: nodes.into_boxed_slice(),
            edges: edges.into_boxed_slice(),
            edge_index: Arc::clone(input.edges),
            pending_band,
            edge_camera: *input.camera,
            edge_viewport: input.viewport.bounds(),
            edge_limit: input.display.ordinary_edge_limit(),
            edge_immediate: matches!(routes, Routes::Hidden) || input.selection.has_selection(),
            content,
            index,
        }
    }

    /// Ревизия геометрии, не зависящая от camera и selection.
    pub const fn revision(&self) -> LayoutRevision {
        self.revision
    }

    /// Видимые узлы в порядке рисования.
    pub fn nodes(&self) -> &[RenderNode] {
        &self.nodes
    }

    /// Видимые связи после culling и display-only filters.
    pub fn edges(&self) -> &[RenderEdge] {
        &self.edges
    }

    /// Готовность точного индекса для этого предварительного кадра.
    /// После `true` повторная подготовка сцены использует готовые пучки;
    /// `false` означает, что запрос отменён.
    pub fn pending_bundles(&self) -> Option<impl Future<Output = bool> + Send + 'static + use<>> {
        self.pending_band
            .clone()
            .map(|pending| async move { pending.await.is_ok() })
    }

    /// Общие границы содержимого для Fit all.
    pub const fn content(&self) -> CanvasRect {
        self.content
    }

    /// Возвращает самый глубокий узел под точкой viewport.
    pub fn hit_test(&self, point: CanvasPoint) -> Option<&NodeId> {
        hit_node(&self.index, point)
    }

    /// Возвращает узлы, чьи области взаимодействия пересекают box selection.
    pub fn nodes_in(&self, area: CanvasRect) -> Vec<NodeId> {
        self.index
            .locate_in_envelope_intersecting(&envelope(area))
            .map(|entry| entry.id.clone())
            .collect()
    }
}

pub(super) fn hit_node(index: &RTree<IndexedNode>, point: CanvasPoint) -> Option<&NodeId> {
    index
        .locate_all_at_point(&[point.x, point.y])
        .max_by_key(|entry| node_depth(&entry.id))
        .map(|entry| &entry.id)
}

pub(crate) fn spatial_nodes(
    projection: &Projection,
    layout: &LayoutSnapshot,
) -> RTree<IndexedNode> {
    RTree::bulk_load(
        projection
            .nodes()
            .keys()
            .filter_map(|id| {
                Some(IndexedNode {
                    id: id.clone(),
                    bounds: CanvasRect::from_world(layout.rect(id)?),
                })
            })
            .collect(),
    )
}

fn make_node(id: NodeId, bounds: CanvasRect, input: &Prepare<'_>) -> RenderNode {
    let label = input.folder_frames.graph_label(&id).unwrap_or_else(|| {
        if let NodeId::File(file) = &id
            && let Some(root) = input.root_names.get(&file.root())
        {
            let name = file.path().as_str().rsplit('/').next().unwrap_or_default();
            return Arc::from(format!("{root}/{name}"));
        }
        Arc::from(
            match &id {
                NodeId::File(file) => file.path().as_str(),
                NodeId::Folder(folder) => folder.path().as_str(),
            }
            .rsplit('/')
            .next()
            .unwrap_or_default(),
        )
    });
    let selected = input.selection.is_node_selected(&id);
    let detail = node_detail(&id, bounds);
    let graph_zoom = match input.mode {
        CanvasMode::Graph => Some(input.camera.zoom()),
        CanvasMode::TreeMap => None,
    };
    let source = match &id {
        NodeId::File(file)
            if !input.hidden_code.contains(&file.root())
                && (graph_zoom.is_some() || detail == NodeDetail::Code) =>
        {
            input.sources.get(file).cloned()
        }
        _ => None,
    };
    let collapsed = input.folder_frames.is_collapsed(&id);
    // У составной рамки внешний ID уже охватывает поддеревья всей цепочки.
    let dirty_folder =
        matches!(&id, NodeId::Folder(folder) if input.dirty_folders.contains(folder));
    RenderNode {
        depth: node_depth(&id),
        id,
        bounds,
        label,
        detail,
        graph_zoom,
        selected,
        collapsed,
        dirty_folder,
        source,
        dependency_rows: None,
    }
}

fn assign_dependency_rows<'a>(
    nodes: &mut [RenderNode],
    endpoints: impl Iterator<Item = (&'a NodeId, Option<usize>)>,
) {
    let mut by_file = BTreeMap::<_, smallvec::SmallVec<[usize; 4]>>::new();
    for (id, row) in endpoints {
        let Some(row) = row else {
            continue;
        };
        let depth = node_depth(id);
        if let Ok(index) = nodes.binary_search_by(|node| (node.depth, &node.id).cmp(&(depth, id)))
            && nodes.get(index).is_some_and(|node| node.source.is_some())
        {
            by_file.entry(index).or_default().push(row);
        }
    }
    for (index, mut rows) in by_file {
        rows.sort_unstable();
        rows.dedup();
        if let Some(node) = nodes.get_mut(index) {
            node.dependency_rows = Some(Arc::from(rows.as_slice()));
        }
    }
}

fn node_detail(id: &NodeId, bounds: CanvasRect) -> NodeDetail {
    if bounds.height < 12.0 || bounds.width < 12.0 {
        NodeDetail::Block
    } else if matches!(id, NodeId::File(_)) && bounds.height >= 96.0 && bounds.width >= 120.0 {
        NodeDetail::Code
    } else {
        NodeDetail::Label
    }
}

fn node_depth(id: &NodeId) -> usize {
    match id {
        NodeId::File(file) => file.path().as_str().matches('/').count(),
        NodeId::Folder(folder) => folder.path().as_str().matches('/').count(),
    }
}
