use crate::{Dimensions, Rect};

use super::{Arrangement, RankInput};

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

#[derive(Clone, Copy)]
struct Packing {
    gap: f64,
    aspect: f64,
}

const OVERVIEW: f64 = 1.65;

pub(super) fn place(input: &RankInput, spacing: Spacing) -> (Arrangement, Vec<Arrangement>) {
    let mut graph = ranking::Siblings::new(input);
    let ranks = graph.columns();
    let gap = spacing.scaled(spacing.gap);
    let pack = |graph: &ranking::Siblings<'_>, aspect| {
        let columns = columns::split_tall(ranks.clone(), graph, Packing { gap, aspect });
        let (rects, footprint) = columns::place(&columns, graph, gap);
        let mut layout = Arrangement { rects, footprint };
        if input.in_folder && !input.snug {
            layout.inset(spacing);
        }
        layout
    };
    let mut main = pack(&graph, OVERVIEW);
    let mut alternatives = Vec::new();
    if !input.needs_variants(&ranks) {
        return (main, alternatives);
    }
    for aspect in [OVERVIEW * 0.5, OVERVIEW * 2.0] {
        input.select_shapes(&mut graph, aspect);
        let candidate = pack(&graph, aspect);
        if candidate.footprint != main.footprint
            && !alternatives
                .iter()
                .any(|other: &Arrangement| other.footprint == candidate.footprint)
        {
            alternatives.push(candidate);
        }
    }
    if !input.alternatives.is_empty() {
        main.prefer_fit(&mut alternatives);
    }
    (main, alternatives)
}

impl RankInput {
    fn needs_variants(&self, ranks: &[Vec<usize>]) -> bool {
        !self.alternatives.is_empty()
            || (self.in_folder
                && self.children.len() > 2
                && ranks.iter().any(|rank| rank.len() > 1))
    }

    fn select_shapes(&self, graph: &mut ranking::Siblings<'_>, aspect: f64) {
        for card in &mut graph.nodes {
            if let Some(shapes) = self.alternatives.get(card.id) {
                card.size = shapes.best(aspect);
            }
        }
    }
}

fn cost(size: Dimensions, aspect: f64) -> f64 {
    size.height.max(size.width / aspect)
}

#[derive(Debug, PartialEq)]
pub(super) struct Shapes(Vec<Dimensions>);

impl Shapes {
    pub(super) fn new(main: &Arrangement, others: &[Arrangement]) -> Self {
        Self(
            std::iter::once(main.footprint)
                .chain(others.iter().map(|shape| shape.footprint))
                .collect(),
        )
    }

    fn best(&self, aspect: f64) -> Dimensions {
        self.0
            .iter()
            .copied()
            .min_by(|a, b| cost(*a, aspect).total_cmp(&cost(*b, aspect)))
            .unwrap_or_default()
    }
}

impl Arrangement {
    fn prefer_fit(&mut self, alternatives: &mut [Self]) {
        for candidate in alternatives {
            if cost(candidate.footprint, OVERVIEW) < cost(self.footprint, OVERVIEW) {
                std::mem::swap(self, candidate);
            }
        }
    }

    fn inset(&mut self, spacing: Spacing) {
        let x = spacing.scaled(spacing.packing_x);
        let y = spacing.scaled(spacing.packing_y);
        let inset = Rect::new(x, y, Dimensions::default());
        self.rects
            .values_mut()
            .for_each(|rect| *rect = rect.translated(inset));
        self.footprint.width = x.mul_add(2.0, self.footprint.width);
        self.footprint.height = y.mul_add(2.0, self.footprint.height);
    }
}
