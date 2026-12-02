use codeview_graph::NodeId;

use super::{Column, Placement};
use crate::{Rect, geometry::Dimensions};

use super::masonry::{compactness, pack_columns};

impl Placement<'_> {
    pub(super) fn place_root_folders(&mut self, independent: &mut Column<'_>) {
        let folders = independent
            .iter()
            .copied()
            .filter(|(node, _)| matches!(node, NodeId::Folder(_)));
        let Some((main, size)) = folders
            .clone()
            .max_by(|(_, a), (_, b)| (a.width * a.height).total_cmp(&(b.width * b.height)))
        else {
            return;
        };
        let support = folders.filter(|(node, _)| *node != main);
        if support.clone().next().is_none() {
            return;
        }

        let gap = self.spacing;
        let packed = pack_columns(&support.clone().map(|(_, size)| size), gap, |other| {
            compactness(Dimensions::new(
                other.width + gap.width + size.width,
                other.height.max(size.height),
            ))
        });
        let dy = (size.height - packed.size.height) * 0.5;
        for ((node, size), (x, y)) in support.zip(packed.positions) {
            self.insert(node, Rect::new(x, y + dy.max(0.0), size));
        }
        self.insert(
            main,
            Rect::new(packed.size.width + gap.width, (-dy).max(0.0), size),
        );
        independent.retain(|(node, _)| matches!(node, NodeId::File(_)));
    }
}
