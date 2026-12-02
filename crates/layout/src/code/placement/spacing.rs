use std::collections::BTreeMap;

use codeview_graph::NodeId;

use crate::geometry::Dimensions;

pub(super) fn sibling_spacing(children: &BTreeMap<NodeId, Dimensions>, base: f64) -> Dimensions {
    if base == 0.0 {
        return Dimensions::default();
    }
    let (cards, folders) = children.iter().fold(
        (TwoLargest::default(), TwoLargest::default()),
        |(mut cards, mut folders), (node, size)| {
            match node {
                NodeId::File(_) => cards.include(*size),
                NodeId::Folder(_) => folders.include(*size),
            }
            (cards, folders)
        },
    );
    // Второй размер не даёт одной большой карточке или рамке растянуть соседей.
    Dimensions::new(
        base.max(cards.second.width.mul_add(0.30, -base))
            .max(folders.second.width * 0.16),
        base.max(cards.second.height * 0.10)
            .max(folders.second.height * 0.12),
    )
}

#[derive(Default)]
struct TwoLargest {
    first: Dimensions,
    second: Dimensions,
}

impl TwoLargest {
    const fn include(&mut self, size: Dimensions) {
        self.second.width = self.second.width.max(self.first.width.min(size.width));
        self.second.height = self.second.height.max(self.first.height.min(size.height));
        self.first.width = self.first.width.max(size.width);
        self.first.height = self.first.height.max(size.height);
    }
}
