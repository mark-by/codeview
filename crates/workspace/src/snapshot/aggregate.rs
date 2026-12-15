use std::{collections::BTreeMap, sync::Arc};

use codeview_graph::{FileGraph, ProjectionOptions};
use codeview_layout::{CodeLayout, CodeMeasurements, LayoutSnapshot, TreeMap};
use codeview_model::{FileId, GraphRevision, RootRevision};
use codeview_source::SourceSnapshot;

use super::{CacheReport, GraphSnapshot, Origin, RevisionSnapshot, WorkspaceStatus};
use crate::{TREE_EXTENT, WorkspaceError};

/// Строит в фоне общий снимок независимых координаторов. Первый корень основной.
///
/// Владелец рабочей области назначает возрастающую ревизию перед запуском задачи.
/// Пока хотя бы один корень загружается, виден его прогресс. Смешанный результат
/// с ошибкой или отменой имеет статус `Partial`.
///
/// # Errors
/// Отклоняет пустой список, повторный корень и вложенный общий снимок.
/// Возвращает ошибку графа или раскладки, если общую проекцию построить нельзя.
pub fn combine_snapshots(
    roots: &[Arc<RevisionSnapshot>],
    revision: RootRevision,
) -> Result<RevisionSnapshot, WorkspaceError> {
    let first = roots.first().ok_or(WorkspaceError::EmptyRoots)?;
    let mut inputs = BTreeMap::new();
    for root in roots {
        if matches!(root.origin, Origin::Combined { .. }) {
            return Err(WorkspaceError::NestedSnapshot);
        }
        let id = root.root().id();
        if inputs.insert(id, Arc::clone(root)).is_some() {
            return Err(WorkspaceError::DuplicateRoot(id));
        }
    }

    let mut snapshot = first.as_ref().clone();
    snapshot.origin = Origin::Combined {
        roots: roots.iter().map(|root| root.root().clone()).collect(),
        inputs: Arc::new(inputs),
    };
    snapshot.root_revision = revision;
    if roots.len() == 1 {
        return Ok(snapshot);
    }

    let source = SourceSnapshot::combine(roots.iter().map(|root| root.source()))
        .map_err(WorkspaceError::DuplicateRoot)?;
    snapshot.source = Arc::new(source);
    snapshot.inventory = Arc::new(
        roots
            .iter()
            .flat_map(|root| root.inventory.iter().map(|(id, size)| (id.clone(), *size)))
            .collect(),
    );
    snapshot.failures = roots
        .iter()
        .flat_map(|root| root.failures.iter().cloned())
        .collect();
    snapshot.cache_report = roots
        .iter()
        .fold(CacheReport::default(), |total, root| CacheReport {
            loaded: total.loaded.saturating_add(root.cache_report.loaded),
            stored: total.stored.saturating_add(root.cache_report.stored),
        });
    snapshot.status = combined_status(first.status(), roots);
    let files = roots
        .iter()
        .flat_map(|root| {
            root.graph
                .files()
                .iter()
                .map(|(id, file)| (id.clone(), Arc::clone(file)))
        })
        .collect();
    let prepared = PreparedGraph::build(files, &snapshot.inventory)?;
    snapshot.graph = prepared.graph;
    snapshot.code_layout = prepared.code_layout;
    snapshot.tree_map = prepared.tree_map;
    Ok(snapshot)
}

fn combined_status(first: &WorkspaceStatus, roots: &[Arc<RevisionSnapshot>]) -> WorkspaceStatus {
    let mut issue = None;
    for root in roots {
        match root.status() {
            loading @ WorkspaceStatus::Loading(_) => return loading.clone(),
            WorkspaceStatus::Ready { .. } => {}
            status @ (WorkspaceStatus::Partial { .. }
            | WorkspaceStatus::Failed { .. }
            | WorkspaceStatus::Cancelled { .. }) => {
                issue.get_or_insert_with(|| status.operation_id());
            }
        }
    }
    if roots
        .iter()
        .all(|root| std::mem::discriminant(root.status()) == std::mem::discriminant(first))
    {
        return first.clone();
    }
    issue.map_or_else(
        || first.clone(),
        |operation| WorkspaceStatus::Partial { operation },
    )
}

pub(super) struct PreparedGraph {
    pub(super) graph: Arc<GraphSnapshot>,
    pub(super) code_layout: Arc<LayoutSnapshot>,
    pub(super) tree_map: Arc<LayoutSnapshot>,
}

impl PreparedGraph {
    pub(super) fn build(
        files: BTreeMap<FileId, Arc<FileGraph>>,
        inventory: &BTreeMap<FileId, u64>,
    ) -> Result<Self, WorkspaceError> {
        let mut graph = GraphSnapshot::new(GraphRevision::INITIAL, files);
        let indexed = graph.static_graph()?;
        let options = ProjectionOptions::default();
        let mut code = CodeLayout::default();
        code.update(&indexed.project(&options), &CodeMeasurements::default())?;
        let mut tree = TreeMap::default();
        tree.update(
            &indexed.project_with_inventory(&options, inventory),
            TREE_EXTENT,
        )?;
        graph.revision = indexed.revision();
        graph.prepared = Some(indexed);
        Ok(Self {
            graph: Arc::new(graph),
            code_layout: Arc::new(code.snapshot().clone()),
            tree_map: Arc::new(tree.snapshot().clone()),
        })
    }
}
