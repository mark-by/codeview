use std::collections::BTreeMap;

use codeview_model::{DependencyKind, DependencyTarget, FileId, GraphRevision, TextRange};

use crate::identity::ancestors;
use crate::{ByteSize, DisplayFilter, EdgeId, FileGraph, NodeId, ProjectionOptions, StaticGraph};

/// Снимок видимых узлов и направленных связей в ревизии исходного графа.
#[derive(Debug, PartialEq, Eq)]
pub struct Projection {
    revision: GraphRevision,
    nodes: BTreeMap<NodeId, ByteSize>,
    endpoints: BTreeMap<FileId, NodeId>,
    edges: Vec<ProjectedEdge>,
}

impl Projection {
    /// Ревизия исходных данных, с которыми построена проекция.
    pub const fn revision(&self) -> GraphRevision {
        self.revision
    }

    /// Узлы и их размеры; размер папки включает её свёрнутых потомков.
    pub const fn nodes(&self) -> &BTreeMap<NodeId, ByteSize> {
        &self.nodes
    }

    /// Находит видимый узел файла либо его самую внешнюю свёрнутую папку.
    pub fn endpoint(&self, file: &FileId) -> Option<&NodeId> {
        self.endpoints.get(file)
    }

    /// Возвращает направленные связи, участвующие в раскладке.
    pub fn edges(&self) -> impl Iterator<Item = &ProjectedEdge> {
        self.edges.iter()
    }

    /// Возвращает видимые связи и только те исходные ключи, которые рисуются.
    pub fn display_edges<'a>(
        &'a self,
        filter: &'a DisplayFilter,
    ) -> impl Iterator<Item = (&'a ProjectedEdge, Vec<&'a EdgeId>)> {
        self.edges.iter().filter_map(move |edge| {
            let visible: Vec<_> = edge
                .members
                .iter()
                .filter_map(|member| filter.shows(&member.id, member.kind).then_some(&member.id))
                .collect();
            (!visible.is_empty()).then_some((edge, visible))
        })
    }
}

/// Направленная связь с полным происхождением после сворачивания папок.
#[derive(Debug, PartialEq, Eq)]
pub struct ProjectedEdge {
    source: NodeId,
    target: NodeId,
    members: Vec<Member>,
}

#[derive(Debug, PartialEq, Eq)]
struct Member {
    id: EdgeId,
    kind: DependencyKind,
    range: TextRange,
    target_range: Option<TextRange>,
}

impl ProjectedEdge {
    /// Видимый источник.
    pub const fn source(&self) -> &NodeId {
        &self.source
    }

    /// Видимая цель.
    pub const fn target(&self) -> &NodeId {
        &self.target
    }

    /// Идентификаторы исходных записей в стабильном порядке.
    pub fn source_edge_ids(&self) -> impl ExactSizeIterator<Item = &EdgeId> {
        self.members.iter().map(|member| &member.id)
    }

    /// Диапазоны ссылок в исходных файлах в том же порядке, что и `source_edge_ids`.
    pub fn source_ranges(&self) -> impl ExactSizeIterator<Item = TextRange> + '_ {
        self.members.iter().map(|member| member.range)
    }

    /// Диапазоны объявлений в целевых файлах в порядке `source_edge_ids`.
    pub fn target_ranges(&self) -> impl ExactSizeIterator<Item = Option<TextRange>> + '_ {
        self.members.iter().map(|member| member.target_range)
    }

    /// Проверяет тип хотя бы одной записи, включённой в пару проекции.
    pub fn has_kind(&self, kind: DependencyKind) -> bool {
        self.members.iter().any(|member| member.kind == kind)
    }
}

impl StaticGraph {
    /// Строит проекцию; внутренние связи свёрнутой папки не рисуются.
    pub fn project(&self, options: &ProjectionOptions) -> Projection {
        self.project_with_inventory(options, &BTreeMap::new())
    }

    /// Расширяет только проекцию дерева дисковыми путями без исходников или связей.
    pub fn project_with_inventory(
        &self,
        options: &ProjectionOptions,
        inventory: &BTreeMap<FileId, u64>,
    ) -> Projection {
        let mut projection = Projection {
            revision: self.revision(),
            nodes: BTreeMap::new(),
            endpoints: BTreeMap::new(),
            edges: Vec::new(),
        };
        let files = self
            .files()
            .iter()
            .map(|(id, content)| (id, content.size()))
            .chain(
                inventory
                    .iter()
                    .filter(|(id, _)| !self.files().contains_key(*id))
                    .map(|(id, size)| (id, ByteSize::new(*size))),
            );
        for (file, bytes) in files.filter(|(file, _)| options.includes_file(file)) {
            let mut endpoint = None;
            for folder in ancestors(file.root(), file.path()) {
                let collapsed = options.is_collapsed(&folder);
                let folder = NodeId::Folder(folder);
                let size = projection.nodes.entry(folder.clone()).or_default();
                *size = size.saturating_add(bytes);
                if collapsed {
                    endpoint = Some(folder);
                    break;
                }
            }
            let endpoint = endpoint.unwrap_or_else(|| {
                let node = NodeId::File(file.clone());
                projection.nodes.insert(node.clone(), bytes);
                node
            });
            projection.endpoints.insert(file.clone(), endpoint);
        }
        projection.edges = self.project_edges(options, &projection);
        projection
    }

    fn project_edges(
        &self,
        options: &ProjectionOptions,
        projection: &Projection,
    ) -> Vec<ProjectedEdge> {
        let mut groups: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for (file, source) in &projection.endpoints {
            for (local, record) in self
                .files()
                .get(file)
                .into_iter()
                .flat_map(FileGraph::edges)
            {
                if !options.includes_kind(record.kind()) {
                    continue;
                }
                if let DependencyTarget::Resolved(target) = record.target() {
                    if let Some(target) = projection
                        .endpoint(target)
                        .filter(|target| *target != source)
                    {
                        groups.entry((source, target)).or_default().push(Member {
                            id: EdgeId::new(file.clone(), *local),
                            kind: record.kind(),
                            range: record.range(),
                            target_range: record.target_range(),
                        });
                    }
                }
            }
        }
        groups
            .into_iter()
            .map(|((source, target), members)| ProjectedEdge {
                source: source.clone(),
                target: target.clone(),
                members,
            })
            .collect()
    }
}
