use std::collections::BTreeMap;

use codeview_graph::{ByteSize, NodeId, Projection};
use codeview_model::{FileId, GraphRevision, LayoutRevision};

use crate::{DirtyLayout, Extent, Groups, LayoutError, LayoutSnapshot, Rect, group_nodes};

mod squarify;

use self::squarify::{arrange, empty_at};

/// Вложенная карта размеров на диске, независимая от статических зависимостей.
#[derive(Debug, Default)]
pub struct TreeMap {
    snapshot: LayoutSnapshot,
    groups: Groups<Partition>,
    extent: Extent,
}

#[derive(Debug)]
struct Partition {
    weights: BTreeMap<NodeId, ByteSize>,
    positive_weights: Vec<f64>,
}

impl TreeMap {
    /// Строит полностью раскрытую карту без индекса рёбер и кэша изменяемых групп.
    /// Каждый файл должен встретиться один раз.
    pub fn from_sizes<'a>(
        files: impl Iterator<Item = (&'a FileId, ByteSize)>,
        extent: Extent,
        (graph_revision, revision): (GraphRevision, LayoutRevision),
    ) -> LayoutSnapshot {
        let mut groups = Groups::<BTreeMap<NodeId, ByteSize>>::new();
        for (file, bytes) in files {
            let mut node = NodeId::File(file.clone());
            loop {
                let parent = node.parent();
                let group = groups.entry(parent.clone()).or_default();
                let size = group.entry(node).or_default();
                *size = ByteSize::new(size.get().saturating_add(bytes.get()));
                let Some(folder) = parent else { break };
                node = NodeId::Folder(folder);
            }
        }
        let partitions = groups
            .into_iter()
            .map(|(id, weights)| (id, Partition::new(weights)))
            .collect();
        LayoutSnapshot {
            graph_revision,
            revision,
            rects: place_partitions(&partitions, extent),
        }
    }

    /// Текущий снимок геометрии.
    pub const fn snapshot(&self) -> &LayoutSnapshot {
        &self.snapshot
    }

    /// Обновляет кэш весов только для групп с изменившимся составом или размером.
    /// Изменение общей области инвалидирует верхний уровень.
    ///
    /// # Errors
    ///
    /// Возвращает ошибку при исчерпании номеров ревизий.
    pub fn update(
        &mut self,
        projection: &Projection,
        extent: Extent,
    ) -> Result<DirtyLayout, LayoutError> {
        let weights = group_nodes(projection, |node| {
            projection.nodes().get(node).copied().unwrap_or_default()
        });
        let mut dirty = DirtyLayout::default();
        dirty.0.extend(
            self.groups
                .keys()
                .filter(|id| !weights.contains_key(*id))
                .cloned(),
        );
        for (id, weights) in &weights {
            if self
                .groups
                .get(id)
                .is_none_or(|cached| cached.weights != *weights)
            {
                dirty.0.insert(id.clone());
            }
        }
        if extent != self.extent {
            dirty.0.insert(None);
        }
        let revision = self.snapshot.next_revision(&dirty)?;
        if !dirty.is_clean() {
            self.groups.retain(|id, _| weights.contains_key(id));
            for (id, weights) in weights {
                if dirty.groups().contains(&id) {
                    self.groups.insert(id, Partition::new(weights));
                }
            }
            self.extent = extent;
            self.snapshot.rects = place_partitions(&self.groups, extent);
        }
        self.snapshot.revision = revision;
        self.snapshot.graph_revision = projection.revision();
        Ok(dirty)
    }
}

impl Partition {
    fn new(weights: BTreeMap<NodeId, ByteSize>) -> Self {
        let positive_weights = weights
            .values()
            .filter(|bytes| bytes.get() > 0)
            .map(|bytes| weight(*bytes))
            .collect();
        Self {
            weights,
            positive_weights,
        }
    }

    fn place(&self, parent: Rect, output: &mut BTreeMap<NodeId, Rect>) {
        let mut rects = arrange(&self.positive_weights, parent).into_iter();
        output.extend(self.weights.iter().map(|(node, bytes)| {
            let rect = if bytes.get() == 0 {
                empty_at(parent)
            } else {
                rects.next().unwrap_or_else(|| empty_at(parent))
            };
            (node.clone(), rect)
        }));
    }
}

fn place_partitions(groups: &Groups<Partition>, extent: Extent) -> BTreeMap<NodeId, Rect> {
    let mut rects = BTreeMap::new();
    let bounds = Rect::new(0.0, 0.0, extent.dimensions());
    for (id, partition) in groups {
        let parent = id
            .as_ref()
            .and_then(|folder| rects.get(&NodeId::Folder(folder.clone())))
            .copied()
            .unwrap_or(bounds);
        partition.place(parent, &mut rects);
    }
    rects
}

fn weight(bytes: ByteSize) -> f64 {
    bytes
        .get()
        .to_be_bytes()
        .into_iter()
        .fold(0.0_f64, |weight, byte| {
            weight.mul_add(256.0, f64::from(byte))
        })
}
