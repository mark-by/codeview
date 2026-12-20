use std::{
    collections::{BTreeMap, BTreeSet},
    error::Error,
    fmt,
    sync::Arc,
};

use codeview_graph::{FolderId, NodeId, Projection, ProjectionOptions, StaticGraph};
use codeview_layout::{CodeLayout, CodeMeasurements, Extent, LayoutError, TreeMap};
use codeview_model::{FileId, RelativePath, RootRevision};
use rstar::RTree;

mod comparison;
use comparison::{Comparison, PreviousComparison};

use crate::canvas::{
    CanvasPoint, CanvasRect, CanvasState, ExpansionState, LayoutFilters, Prepare, RenderSnapshot,
    SourceExcerpt, Viewport,
    diff::explanation::Explanation,
    edge_geometry::EdgeGeometry,
    folder_frames::FolderFrames,
    index::{IndexedEdges, IndexedNode},
    snapshot::{hit_node, spatial_nodes},
};

/// Активное представление одного и того же исходного graph.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum CanvasMode {
    /// Карточки кода и directed dependencies.
    #[default]
    Graph,
    /// Вложенные блоки с площадью по `ByteSize`.
    TreeMap,
}

/// Ошибка подготовки геометрии, отображаемая вместо устаревшего snapshot.
#[derive(Debug)]
pub struct CanvasSceneError(LayoutError);

impl fmt::Display for CanvasSceneError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "Couldn’t prepare canvas layout: {}", self.0)
    }
}

impl Error for CanvasSceneError {}

/// Данные сцены, подготовленные для одной ревизии workspace.
#[derive(Debug, Clone)]
pub struct CanvasContent {
    pub(crate) folds: Option<ExpandedBodies>,
    pub(super) explanation: Option<Arc<Explanation>>,
    previous_rows: Option<PreviousComparison>,
    comparison: Option<crate::DiffOptions>,
    removed: Arc<BTreeMap<FileId, Arc<SourceExcerpt>>>,
    revision: Option<RootRevision>,
    graph: Arc<StaticGraph>,
    inventory: Arc<BTreeMap<FileId, u64>>,
    sources: Arc<BTreeMap<FileId, Arc<SourceExcerpt>>>,
    dirty_folders: Arc<BTreeSet<FolderId>>,
    visibility: CanvasVisibility,
}

pub(super) type ExpandedBodies = BTreeMap<FileId, BTreeSet<usize>>;

/// Исключения левой панели для одного корня, независимо от раскрытия папок на холсте.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CanvasVisibility {
    names: BTreeMap<codeview_model::RootId, Arc<str>>,
    hidden_code: BTreeSet<codeview_model::RootId>,
    hidden_dependencies: BTreeSet<codeview_model::RootId>,
    workspace: Option<Arc<crate::WorkspaceVisibility>>,
    hidden_by_path: Arc<BTreeMap<String, bool>>,
    changed_files: Option<Arc<BTreeSet<FileId>>>,
    note_files: Option<Arc<BTreeSet<FileId>>>,
    root_hidden: bool,
}

impl CanvasVisibility {
    /// Различает одноимённые файлы разных проектов на холсте.
    pub fn set_root_name(&mut self, root: codeview_model::RootId, name: &str) {
        self.names.insert(root, Arc::from(name));
    }

    /// Исключает целые ветки, не меняя исходный граф и инвентарь.
    pub fn new(paths: &BTreeSet<RelativePath>, root_hidden: bool) -> Self {
        Self::from_rules(paths, &BTreeSet::new(), root_hidden)
    }

    /// Задаёт исключения для скрытых и показанных веток одного корня.
    pub fn from_rules(
        hidden: &BTreeSet<RelativePath>,
        shown: &BTreeSet<RelativePath>,
        root_hidden: bool,
    ) -> Self {
        let rules = hidden
            .iter()
            .map(|path| (path.as_str().to_owned(), true))
            .chain(shown.iter().map(|path| (path.as_str().to_owned(), false)))
            .collect();
        Self {
            hidden_by_path: Arc::new(rules),
            root_hidden,
            ..Self::default()
        }
    }

    /// Возвращает путь и признак скрытия. Правило родителя идёт перед потомками.
    pub fn path_rules(&self) -> impl Iterator<Item = (&str, bool)> {
        self.hidden_by_path
            .iter()
            .map(|(path, hidden)| (path.as_str(), *hidden))
    }

    /// Скрывает содержимое, сохраняя исходные размеры карточек.
    pub fn hide_code(&mut self, root: codeview_model::RootId) {
        self.hidden_code.insert(root);
    }

    /// Исключает линии проекта до построения индекса пучков.
    pub fn hide_dependencies(&mut self, root: codeview_model::RootId) {
        self.hidden_dependencies.insert(root);
    }

    /// Оставляет в графе только указанные файлы, не меняя `TreeMap` и остальные фильтры.
    pub fn only_changed(&mut self, files: Arc<BTreeSet<FileId>>) {
        self.changed_files = Some(files);
    }

    /// Применяет ближайшее правило пути, иначе использует видимость корня.
    pub fn hides(&self, mut path: &str) -> bool {
        if self.hidden_by_path.is_empty() {
            return self.root_hidden;
        }
        loop {
            if let Some(hidden) = self.hidden_by_path.get(path) {
                return *hidden;
            }
            let Some((parent, _)) = path.rsplit_once('/') else {
                return self.root_hidden;
            };
            path = parent;
        }
    }
}

impl From<crate::WorkspaceVisibility> for CanvasVisibility {
    fn from(visibility: crate::WorkspaceVisibility) -> Self {
        Self {
            workspace: Some(Arc::new(visibility)),
            ..Self::default()
        }
    }
}

impl CanvasContent {
    /// Объединяет граф, содержимое исходников и статус папок.
    pub fn new(
        graph: Arc<StaticGraph>,
        sources: BTreeMap<FileId, Arc<SourceExcerpt>>,
        dirty_folders: BTreeSet<FolderId>,
    ) -> Self {
        Self {
            comparison: None,
            folds: None,
            explanation: None,
            previous_rows: None,
            removed: Arc::default(),
            revision: None,
            graph,
            inventory: Arc::default(),
            sources: Arc::new(sources),
            dirty_folders: Arc::new(dirty_folders),
            visibility: CanvasVisibility::default(),
        }
    }

    /// Связывает промежуточный и полный снимки одного набора исходников.
    #[must_use]
    pub const fn with_revision(mut self, revision: RootRevision) -> Self {
        self.revision = Some(revision);
        self
    }

    /// Передаёт удалённые файлы только для просмотра старых строк в сравнении.
    #[must_use]
    pub fn with_removed(mut self, removed: BTreeMap<FileId, Arc<SourceExcerpt>>) -> Self {
        self.removed = Arc::new(removed);
        self
    }

    pub(crate) fn with_comparison(mut self, options: Option<crate::DiffOptions>) -> Self {
        self.comparison = options;
        self
    }

    /// Метаданные дополняют только tree map, не список карточек.
    #[must_use]
    pub fn with_inventory(mut self, paths: Arc<BTreeMap<FileId, u64>>) -> Self {
        self.inventory = paths;
        self
    }

    /// Применяет сохранённые исключения до расчёта первого кадра.
    #[must_use]
    pub fn with_visibility(mut self, visibility: CanvasVisibility) -> Self {
        self.visibility = visibility;
        self
    }

    pub(crate) fn with_note_files(mut self, files: Option<Arc<BTreeSet<FileId>>>) -> Self {
        self.visibility.note_files = files;
        self
    }
}

/// Владелец graph/layout caches и последнего GPUI-независимого кадра.
#[derive(Debug)]
pub struct CanvasScene {
    comparison: Arc<Comparison>,
    removed: Arc<BTreeMap<FileId, Arc<SourceExcerpt>>>,
    pub(crate) revision: Option<RootRevision>,
    graph: Arc<StaticGraph>,
    inventory: Arc<BTreeMap<FileId, u64>>,
    projection: Projection,
    projection_options: ProjectionOptions,
    layout_key: Option<(CanvasMode, ExpansionState, LayoutFilters)>,
    sources: Arc<BTreeMap<FileId, Arc<SourceExcerpt>>>,
    dirty_folders: Arc<BTreeSet<FolderId>>,
    visibility: CanvasVisibility,
    code_measurements: CodeMeasurements,
    code: CodeLayout,
    tree: TreeMap,
    mode: CanvasMode,
    snapshot: Arc<RenderSnapshot>,
    spatial: RTree<IndexedNode>,
    folder_frames: FolderFrames,
    edges: Arc<IndexedEdges>,
}

impl CanvasScene {
    /// Создаёт scene; вызывающая сторона может передать уже прочитанные источники.
    ///
    /// # Errors
    /// Возвращает ошибку, если не удалось рассчитать расположение узлов.
    pub fn new(
        graph: Arc<StaticGraph>,
        sources: BTreeMap<FileId, Arc<SourceExcerpt>>,
        viewport: Viewport,
    ) -> Result<Self, CanvasSceneError> {
        Self::from_content(
            CanvasContent::new(graph, sources, BTreeSet::new()),
            viewport,
        )
    }

    /// Создаёт сцену с подготовленным набором папок, затронутых Git-изменениями.
    ///
    /// # Errors
    /// Возвращает ошибку, если не удалось рассчитать расположение узлов.
    pub fn from_content(
        content: CanvasContent,
        viewport: Viewport,
    ) -> Result<Self, CanvasSceneError> {
        Self::prepare(
            content,
            (CanvasMode::Graph, CanvasState::default()),
            viewport,
        )
    }

    pub(crate) fn content(&self) -> CanvasContent {
        CanvasContent {
            comparison: None,
            folds: None,
            explanation: None,
            previous_rows: Some(PreviousComparison::new(self)),
            removed: Arc::clone(&self.removed),
            revision: self.revision,
            graph: Arc::clone(&self.graph),
            inventory: Arc::clone(&self.inventory),
            sources: Arc::clone(&self.sources),
            dirty_folders: Arc::clone(&self.dirty_folders),
            visibility: self.visibility.clone(),
        }
    }

    pub(crate) const fn visibility(&self) -> &CanvasVisibility {
        &self.visibility
    }

    pub(crate) fn prepare(
        content: CanvasContent,
        (mode, state): (CanvasMode, CanvasState),
        viewport: Viewport,
    ) -> Result<Self, CanvasSceneError> {
        let CanvasContent {
            folds,
            explanation,
            previous_rows,
            comparison,
            removed,
            revision,
            graph,
            inventory,
            sources,
            dirty_folders,
            visibility,
        } = content;
        let projection_options = ProjectionOptions::default();
        let projection = StaticGraph::default().project(&projection_options);
        let comparison = Arc::new(explanation.map_or_else(
            || {
                Comparison::prepare(
                    comparison,
                    (&sources, &removed),
                    (folds, previous_rows.as_ref()),
                )
            },
            |explanation| Comparison::explain(explanation, &sources, previous_rows.as_ref()),
        ));
        let code_measurements = measure_code(&graph, &sources, &comparison);
        let mut scene = Self {
            comparison,
            removed,
            revision,
            graph,
            inventory,
            projection,
            projection_options,
            layout_key: None,
            sources,
            dirty_folders,
            visibility,
            code_measurements,
            code: CodeLayout::default(),
            tree: TreeMap::default(),
            mode,
            snapshot: empty_snapshot(viewport),
            spatial: RTree::new(),
            folder_frames: FolderFrames::default(),
            edges: Arc::default(),
        };
        scene.refresh(&state, viewport)?;
        Ok(scene)
    }

    /// Текущий режим отображения.
    pub const fn mode(&self) -> CanvasMode {
        self.mode
    }

    /// Переключает режим без изменения graph или expansion.
    pub const fn set_mode(&mut self, mode: CanvasMode) {
        self.mode = mode;
    }

    /// Последний подготовленный кадр.
    pub const fn snapshot(&self) -> &Arc<RenderSnapshot> {
        &self.snapshot
    }

    /// Обновляет projection и только затронутый cache активного layout.
    ///
    /// # Errors
    /// Возвращает ошибку, если не удалось рассчитать расположение узлов.
    pub fn refresh(
        &mut self,
        state: &CanvasState,
        viewport: Viewport,
    ) -> Result<(), CanvasSceneError> {
        let layout_changed = self.refresh_layout(state)?;
        let layout = match self.mode {
            CanvasMode::Graph => self.code.snapshot(),
            CanvasMode::TreeMap => self.tree.snapshot(),
        };
        if layout_changed {
            self.edges.cancel_bundles();
            self.spatial = spatial_nodes(&self.projection, layout);
            self.folder_frames = FolderFrames::new(&self.projection, self.mode);
            let sources = (self.mode == CanvasMode::Graph).then_some(self.sources.as_ref());
            let mut edges = if self.comparison.rows.is_empty() || sources.is_none() {
                EdgeGeometry::build(&self.projection, layout, sources)
            } else {
                EdgeGeometry::build_diff(&self.projection, layout, (sources, &self.comparison.rows))
            };
            if !self.visibility.hidden_dependencies.is_empty() {
                edges.retain(|edge| {
                    let [(source, _), _] = edge.row_endpoints();
                    !self.visibility.hidden_dependencies.contains(&source.root())
                });
            }
            self.edges = Arc::new(IndexedEdges::new(edges));
        }
        self.snapshot = Arc::new(RenderSnapshot::prepare(Prepare {
            folder_frames: &self.folder_frames,
            layout,
            spatial: &self.spatial,
            edges: &self.edges,
            sources: self
                .comparison
                .visible_sources
                .as_ref()
                .unwrap_or(&self.sources),
            hidden_code: &self.visibility.hidden_code,
            root_names: &self.visibility.names,
            dirty_folders: &self.dirty_folders,
            selection: state.selection(),
            hovered_file: state.hovered_file(),
            camera: state.camera(),
            viewport,
            display: state.filters().display(),
            mode: self.mode,
        }));
        Ok(())
    }

    fn refresh_layout(&mut self, state: &CanvasState) -> Result<bool, CanvasSceneError> {
        let changed = self
            .layout_key
            .as_ref()
            .is_none_or(|(mode, expansion, filters)| {
                *mode != self.mode
                    || expansion != state.expansion()
                    || filters != state.filters().layout()
            });
        if !changed {
            return Ok(false);
        }
        let options = match self.mode {
            CanvasMode::Graph => projection_options(
                self.graph
                    .files()
                    .keys()
                    .chain(self.comparison.removed.keys()),
                state,
                (&self.visibility, self.visibility.changed_files.as_deref()),
            ),
            CanvasMode::TreeMap => projection_options(
                self.graph.files().keys().chain(self.inventory.keys()),
                state,
                (&self.visibility, None),
            ),
        };
        if options != self.projection_options
            || self
                .layout_key
                .as_ref()
                .is_none_or(|(mode, _, _)| *mode != self.mode)
        {
            self.projection = match self.mode {
                CanvasMode::Graph => self
                    .graph
                    .project_with_inventory(&options, &self.comparison.removed),
                CanvasMode::TreeMap => self.graph.project_with_inventory(&options, &self.inventory),
            };
            self.projection_options = options;
        }
        match self.mode {
            CanvasMode::Graph => {
                self.code
                    .update(&self.projection, &self.code_measurements)?;
            }
            CanvasMode::TreeMap => {
                self.tree.update(&self.projection, Extent::new(1200, 800))?;
            }
        }
        self.layout_key = Some((
            self.mode,
            state.expansion().clone(),
            *state.filters().layout(),
        ));
        Ok(true)
    }

    pub(crate) fn node(&self, id: &NodeId) -> Option<codeview_layout::Rect> {
        match self.mode {
            CanvasMode::Graph => self.code.snapshot().rect(id),
            CanvasMode::TreeMap => self.tree.snapshot().rect(id),
        }
    }

    pub(crate) fn source(&self, file: &FileId) -> Option<&SourceExcerpt> {
        if self.visibility.hidden_code.contains(&file.root()) {
            return None;
        }
        self.source_excerpt(file)
    }

    pub(crate) fn source_excerpt(&self, file: &FileId) -> Option<&SourceExcerpt> {
        self.sources.get(file).map(AsRef::as_ref)
    }

    pub(crate) fn file_at(&self, point: CanvasPoint, state: &CanvasState) -> Option<&FileId> {
        let (mode, expansion, filters) = self.layout_key.as_ref()?;
        if *mode != self.mode
            || expansion != state.expansion()
            || filters != state.filters().layout()
        {
            return None;
        }
        let world = CanvasRect::new(point, 0.0, 0.0)
            .to_world(state.camera())
            .origin();
        hit_node(&self.spatial, world)?.file()
    }

    pub(crate) fn label_target(&self, outer: &FolderId, from_end: usize) -> NodeId {
        NodeId::Folder(self.folder_frames.label_target(outer, from_end))
    }
}

use crate::canvas::card_source::{BODY_INSETS, RowBudget, edit_size};

// Метрики CodeView при масштабе 1: rem = 16, заголовок 1.5 rem.
const HEADER: u32 = 24;
const CARD_BORDERS: u32 = 2;
const MIN_WIDTH: u32 = 160;

fn measure_code(
    graph: &StaticGraph,
    sources: &BTreeMap<FileId, Arc<SourceExcerpt>>,
    comparison: &Comparison,
) -> CodeMeasurements {
    let header_height = HEADER + CARD_BORDERS;
    let fallback = Extent::new(MIN_WIDTH, header_height);
    let width = comparison.width();
    let budget = RowBudget::for_project(sources.values().map(|source| source.lines().len()));
    let mut measurements = CodeMeasurements::reference(fallback, width);
    for file in graph.files().keys().chain(comparison.removed.keys()) {
        let name_width = label_width(file.path().as_str(), BODY_INSETS);
        let size = comparison.rows.get(file).map_or_else(
            || {
                sources.get(file).map_or_else(
                    || Extent::new(name_width.max(MIN_WIDTH), header_height),
                    |source| budget.extent(source.lines().len()),
                )
            },
            |rows| edit_size(rows.display_len(), width),
        );
        measurements.set_size(NodeId::File(file.clone()), size);
    }
    let unique_folders = graph
        .files()
        .keys()
        .chain(comparison.removed.keys())
        .flat_map(folders)
        .collect::<BTreeSet<_>>();
    for folder in unique_folders {
        let width = label_width(folder.path().as_str(), BODY_INSETS + 12 + 4);
        measurements.set_size(
            NodeId::Folder(folder),
            Extent::new(width.max(MIN_WIDTH), header_height),
        );
    }
    measurements
}

fn label_width(path: &str, insets: u32) -> u32 {
    let label = path.rsplit('/').next().unwrap_or_default();
    let chars = u32::try_from(label.chars().count()).unwrap_or(u32::MAX);
    // Консервативная оценка для пропорционального заголовка размером 0.875 rem.
    chars
        .saturating_mul(14)
        .saturating_add(insets.saturating_add(CARD_BORDERS))
}

impl From<LayoutError> for CanvasSceneError {
    fn from(error: LayoutError) -> Self {
        Self(error)
    }
}

fn projection_options<'a>(
    files: impl Iterator<Item = &'a FileId>,
    state: &CanvasState,
    (visibility, changed): (&CanvasVisibility, Option<&BTreeSet<FileId>>),
) -> ProjectionOptions {
    let mut options = ProjectionOptions::default();
    if let Some(included) = &visibility.note_files {
        for file in files {
            if !included.contains(file) {
                options.set_file_in_layout(file.clone(), false);
            }
        }
        return options;
    }
    for file in files {
        if changed.is_some_and(|files| !files.contains(file))
            || visibility.workspace.as_ref().map_or_else(
                || visibility.hides(file.path().as_str()),
                |workspace| workspace.hides(file.root(), file.path().as_str()),
            )
            || (state.filters().layout().code_files_only() && !is_code(file))
        {
            options.set_file_in_layout(file.clone(), false);
            continue;
        }
        for folder in folders(file) {
            options.set_collapsed(folder.clone(), !state.expansion().is_expanded(&folder));
        }
    }
    options
}

pub(super) fn folders(file: &FileId) -> Vec<FolderId> {
    file.path()
        .as_str()
        .match_indices('/')
        .filter_map(|(end, _)| RelativePath::new(file.path().as_str().get(..end)?).ok())
        .map(|path| FolderId::new(file.root(), path))
        .collect()
}

fn is_code(file: &FileId) -> bool {
    let path = file.path().as_str();
    ["cs", "rs", "go", "py", "ts", "tsx", "js", "jsx"]
        .iter()
        .any(|extension| path.ends_with(&format!(".{extension}")))
}

fn empty_snapshot(viewport: Viewport) -> Arc<RenderSnapshot> {
    let graph = StaticGraph::default();
    let projection = graph.project(&ProjectionOptions::default());
    let layout = codeview_layout::LayoutSnapshot::default();
    let state = CanvasState::default();
    let sources = BTreeMap::new();
    let spatial = spatial_nodes(&projection, &layout);
    Arc::new(RenderSnapshot::prepare(Prepare {
        folder_frames: &FolderFrames::default(),
        layout: &layout,
        spatial: &spatial,
        edges: &Arc::default(),
        sources: &sources,
        hidden_code: &BTreeSet::new(),
        root_names: &BTreeMap::new(),
        dirty_folders: &BTreeSet::new(),
        selection: state.selection(),
        hovered_file: None,
        camera: state.camera(),
        viewport,
        display: state.filters().display(),
        mode: CanvasMode::Graph,
    }))
}
