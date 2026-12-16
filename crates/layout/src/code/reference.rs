use std::collections::BTreeMap;

use codeview_graph::NodeId;

use crate::{Rect, geometry::Dimensions};

use super::RankInput;

mod columns;
mod ranking;

const REFERENCE_CARD_WIDTH: f64 = 650.0;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Spacing {
    nominal_width: u32,
    gap: u32,
    packing_x: u32,
    packing_y: u32,
    frame: u32,
}

impl Spacing {
    pub(super) const fn new(nominal_width: u32) -> Self {
        Self {
            nominal_width,
            gap: 500,
            packing_x: 500,
            packing_y: 500,
            frame: 80,
        }
    }

    fn scaled(self, units: u32) -> f64 {
        f64::from(units) * f64::from(self.nominal_width) / REFERENCE_CARD_WIDTH
    }

    // f5322: у отмеченной папки с одним ребёнком тип ребёнка не проверяется.
    pub(super) fn frame(self, bounds: Rect, count: usize) -> Rect {
        if count == 1 {
            bounds
        } else {
            bounds.expanded(self.scaled(self.frame))
        }
    }
}

#[cfg(test)]
impl super::CodeMeasurements {
    pub(crate) fn with_reference_spacing(mut self, [gap, x, y, frame]: [u32; 4]) -> Self {
        let spacing = self.reference.as_mut().expect("эталонная раскладка");
        spacing.gap = gap;
        (spacing.packing_x, spacing.packing_y) = (x, y);
        spacing.frame = frame;
        self
    }
}

pub(super) fn place(input: &RankInput, spacing: Spacing) -> (BTreeMap<NodeId, Rect>, Dimensions) {
    let gap = spacing.scaled(spacing.gap);
    let graph = ranking::Siblings::new(input);
    let columns = graph.columns();
    let columns = columns::split_tall(columns, &graph, gap);
    let (mut rects, mut bounds) = columns::place(&columns, &graph, gap);
    if input.in_folder && !input.snug {
        let x = spacing.scaled(spacing.packing_x);
        let y = spacing.scaled(spacing.packing_y);
        let inset = Rect::new(x, y, Dimensions::default());
        rects
            .values_mut()
            .for_each(|rect| *rect = rect.translated(inset));
        bounds.width += 2.0 * x;
        bounds.height += 2.0 * y;
    }
    (rects, bounds)
}
