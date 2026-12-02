use std::collections::BTreeMap;

use codeview_graph::{NodeId, Projection};
use codeview_model::DependencyKind;

use crate::geometry::Dimensions;
use crate::groups::{GroupId, Groups, group_nodes, sibling_pair};
use crate::{DirtyLayout, Extent, LayoutError, LayoutSnapshot, Rect};

mod placement;
mod ranks;

use self::{placement::place, ranks::Links};

/// Измерения карточек и расстояния между элементами в координатах холста.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeMeasurements {
    fallback: Extent,
    sizes: BTreeMap<NodeId, Extent>,
    gap: u32,
    folder_header: u32,
}

impl Default for CodeMeasurements {
    fn default() -> Self {
        Self::new(Extent::new(160, 80), 24)
    }
}

impl CodeMeasurements {
    /// Задаёт размер неизмеренной карточки и промежуток между карточками.
    pub const fn new(fallback: Extent, gap: u32) -> Self {
        Self {
            fallback,
            sizes: BTreeMap::new(),
            gap,
            folder_header: 0,
        }
    }

    /// Резервирует верхнюю полосу подписи над содержимым раскрытой папки.
    pub const fn with_folder_header(mut self, height: u32) -> Self {
        self.folder_header = height;
        self
    }

    /// Задаёт минимальный размер узла, измеренный вызывающей стороной.
    pub fn set_size(&mut self, node: NodeId, size: Extent) {
        self.sizes.insert(node, size);
    }
}

/// Иерархическая раскладка по направленным зависимостям с кэшем групп.
#[derive(Debug, Default)]
pub struct CodeLayout {
    snapshot: LayoutSnapshot,
    groups: Groups<PlacedGroup>,
}

#[derive(Debug, PartialEq)]
struct RankInput {
    children: BTreeMap<NodeId, Dimensions>,
    links: Links,
    gap: u32,
    header: u32,
}

#[derive(Debug)]
struct PlacedGroup {
    input: RankInput,
    rects: BTreeMap<NodeId, Rect>,
    size: Dimensions,
}

impl CodeLayout {
    /// Текущий снимок геометрии.
    pub const fn snapshot(&self) -> &LayoutSnapshot {
        &self.snapshot
    }

    /// Обновляет локальные раскладки только для групп с изменившимися входами.
    ///
    /// # Errors
    ///
    /// Возвращает ошибку при исчерпании номеров ревизий.
    pub fn update(
        &mut self,
        projection: &Projection,
        measurements: &CodeMeasurements,
    ) -> Result<DirtyLayout, LayoutError> {
        let (dirty, mut groups) = self.plan(projection, measurements);
        let revision = self.snapshot.next_revision(&dirty)?;
        if !dirty.is_clean() {
            for (id, group) in std::mem::take(&mut self.groups) {
                if !dirty.groups().contains(&id) {
                    groups.insert(id, group);
                }
            }
            self.snapshot.rects = flatten(&groups);
            self.groups = groups;
        }
        self.snapshot.revision = revision;
        self.snapshot.graph_revision = projection.revision();
        Ok(dirty)
    }

    fn plan(
        &self,
        projection: &Projection,
        measurements: &CodeMeasurements,
    ) -> (DirtyLayout, Groups<PlacedGroup>) {
        let mut dirty = DirtyLayout::default();
        let groups = group_nodes(projection, |node| {
            measurements
                .sizes
                .get(node)
                .copied()
                .unwrap_or(measurements.fallback)
                .dimensions()
        });
        let mut links = Groups::<Links>::new();
        for edge in projection.edges() {
            if let Some((parent, pair)) = sibling_pair(edge.source(), edge.target()) {
                let direct_modules = matches!(pair, (NodeId::File(_), NodeId::File(_)))
                    && edge.has_kind(DependencyKind::Module);
                let link = links.entry(parent).or_default().entry(pair).or_default();
                link.weight += edge.source_edge_ids().len();
                link.module |= direct_modules;
            }
        }
        dirty.0.extend(
            self.groups
                .keys()
                .filter(|id| !groups.contains_key(*id))
                .cloned(),
        );
        let mut rebuilt: Groups<PlacedGroup> = Groups::new();
        // При обратном обходе потомки следуют раньше префиксов их путей.
        for (id, mut children) in groups.into_iter().rev() {
            for (node, size) in &mut children {
                if let NodeId::Folder(folder) = node {
                    let child = Some(folder.clone());
                    let placed = rebuilt.get(&child).or_else(|| {
                        (!dirty.groups().contains(&child))
                            .then(|| self.groups.get(&child))
                            .flatten()
                    });
                    if let Some(placed) = placed {
                        let pad = f64::from(measurements.gap) * 2.0;
                        size.width = size.width.max(placed.size.width + pad);
                        size.height = size
                            .height
                            .max(placed.size.height + pad + f64::from(measurements.folder_header));
                    }
                }
            }
            let input = RankInput {
                children,
                links: links.remove(&id).unwrap_or_default(),
                gap: measurements.gap,
                header: if id.is_some() {
                    measurements.folder_header
                } else {
                    0
                },
            };
            if self
                .groups
                .get(&id)
                .is_some_and(|cached| cached.input == input)
            {
                continue;
            }
            dirty.0.insert(id.clone());
            let placed = place_group(input, id.is_none());
            rebuilt.insert(id, placed);
        }
        (dirty, rebuilt)
    }
}

fn place_group(input: RankInput, at_root: bool) -> PlacedGroup {
    let (rects, size) = place(&input, at_root);
    PlacedGroup { input, rects, size }
}

fn flatten(groups: &Groups<PlacedGroup>) -> BTreeMap<NodeId, Rect> {
    let mut rects = BTreeMap::new();
    for (group_id, placed) in groups {
        let origin = group_origin(group_id, &rects, &placed.input);
        for (node, rect) in &placed.rects {
            rects.insert(node.clone(), rect.translated(origin));
        }
    }
    rects
}

fn group_origin(id: &GroupId, rects: &BTreeMap<NodeId, Rect>, input: &RankInput) -> Rect {
    id.as_ref()
        .and_then(|folder| rects.get(&NodeId::Folder(folder.clone())))
        .map_or_else(Rect::default, |parent| {
            Rect::new(
                parent.x() + f64::from(input.gap),
                parent.y() + f64::from(input.gap) + f64::from(input.header),
                Dimensions::default(),
            )
        })
}
