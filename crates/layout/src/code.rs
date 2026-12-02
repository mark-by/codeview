use std::collections::BTreeMap;

use codeview_graph::{NodeId, Projection};

use crate::geometry::Dimensions;
use crate::groups::{GroupId, Groups, group_nodes};
use crate::{DirtyLayout, Extent, LayoutError, LayoutSnapshot, Rect};

mod dependency_groups;
mod path_order;
mod placement;
mod ranks;
mod reference;

use self::{dependency_groups::GroupLinks, placement::place};

/// Измерения карточек и расстояния между элементами в координатах холста.
#[derive(Debug, Clone, PartialEq)]
pub struct CodeMeasurements {
    fallback: Extent,
    sizes: BTreeMap<NodeId, Extent>,
    gap: u32,
    folder_header: u32,
    reference: Option<reference::Spacing>,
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
            reference: None,
        }
    }

    /// Использует раскладку редактирования Code Canvas; ширина номинальной карточки
    /// задаёт масштаб переноса интервалов в координаты CodeView.
    pub const fn reference(fallback: Extent, nominal_card_width: u32) -> Self {
        Self {
            fallback,
            sizes: BTreeMap::new(),
            gap: 0,
            folder_header: 0,
            reference: Some(reference::Spacing::new(nominal_card_width)),
        }
    }

    /// Резервирует полосу подписи в обычной раскладке. Эталонная её не использует.
    pub const fn with_folder_header(mut self, height: u32) -> Self {
        self.folder_header = height;
        self
    }

    /// Задаёт размер карточки. В эталонной раскладке раскрытую папку измеряют по детям.
    pub fn set_size(&mut self, node: NodeId, size: Extent) {
        self.sizes.insert(node, size);
    }

    fn expanded_size(&self, measured: Dimensions, footprint: Dimensions) -> Dimensions {
        if self.reference.is_some() {
            return footprint;
        }
        let pad = 2.0 * f64::from(self.gap);
        Dimensions::new(
            measured.width.max(footprint.width + pad),
            measured
                .height
                .max(footprint.height + pad + f64::from(self.folder_header)),
        )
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
    dependencies: GroupLinks,
    gap: u32,
    header: u32,
    reference: Option<reference::Spacing>,
    snug: bool,
    in_folder: bool,
}

#[derive(Debug)]
struct PlacedGroup {
    input: RankInput,
    rects: BTreeMap<NodeId, Rect>,
    footprint: Dimensions,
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
        let mut dependencies =
            dependency_groups::collect(projection, measurements.reference.is_some());
        dirty.0.extend(
            self.groups
                .keys()
                .filter(|id| !groups.contains_key(*id))
                .cloned(),
        );
        let mut rebuilt: Groups<PlacedGroup> = Groups::new();
        // При обратном обходе потомки следуют раньше префиксов их путей.
        for (id, mut children) in groups.into_iter().rev() {
            let mut singleton_folder = false;
            let count = children.len();
            for (node, size) in &mut children {
                if let NodeId::Folder(folder) = node {
                    let child = Some(folder.clone());
                    let placed = rebuilt.get(&child).or_else(|| {
                        (!dirty.groups().contains(&child))
                            .then(|| self.groups.get(&child))
                            .flatten()
                    });
                    if let Some(placed) = placed {
                        singleton_folder = count == 1;
                        *size = measurements.expanded_size(*size, placed.footprint);
                    }
                }
            }
            let snug = singleton_folder && id.is_some();
            let input = RankInput {
                children,
                dependencies: dependencies.remove(&id).unwrap_or_default(),
                gap: measurements.gap,
                header: if id.is_some() && measurements.reference.is_none() {
                    measurements.folder_header
                } else {
                    0
                },
                reference: measurements.reference,
                snug,
                in_folder: id.is_some(),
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
    let (rects, footprint) = match input.reference {
        Some(spacing) => reference::place(&input, spacing),
        None => place(&input, at_root),
    };
    PlacedGroup {
        input,
        rects,
        footprint,
    }
}

fn flatten(groups: &Groups<PlacedGroup>) -> BTreeMap<NodeId, Rect> {
    let mut rects = BTreeMap::new();
    for (group_id, placed) in groups {
        let origin = group_origin(group_id, &rects, &placed.input);
        for (node, rect) in &placed.rects {
            rects.insert(node.clone(), rect.translated(origin));
        }
    }
    // Сначала суммируем упаковочные origins. Только затем заменяем размеры
    // папок: родительская рамка охватывает уже видимые рамки детей.
    for (id, placed) in groups.iter().rev() {
        if let (Some(folder), Some(spacing)) = (id, placed.input.reference)
            && let Some(bounds) = placed
                .rects
                .keys()
                .filter_map(|id| rects.get(id).copied())
                .reduce(Rect::union)
        {
            rects.insert(
                NodeId::Folder(folder.clone()),
                spacing.frame(bounds, placed.rects.len()),
            );
        }
    }
    rects
}

fn group_origin(id: &GroupId, rects: &BTreeMap<NodeId, Rect>, input: &RankInput) -> Rect {
    id.as_ref()
        .and_then(|folder| rects.get(&NodeId::Folder(folder.clone())))
        .map_or_else(Rect::default, |parent| {
            if input.reference.is_some() {
                return *parent;
            }
            Rect::new(
                parent.x() + f64::from(input.gap),
                parent.y() + f64::from(input.gap) + f64::from(input.header),
                Dimensions::default(),
            )
        })
}
