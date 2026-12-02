use std::ops::Range;

use gpui_kit::*;

pub(crate) const TAB_COLUMNS: usize = 4;
const INSET_REMS: f32 = 0.5;
const ROW_REMS: f32 = 1.125;
const MARKER_LANE_REMS: f32 = 0.75;
const NUMBER_GAP_REMS: f32 = 0.5;
const BASE_REM: f32 = 16.0;
const MONO_COLUMN: u32 = 8;

pub(crate) const BODY_INSETS: u32 = (BASE_REM * INSET_REMS * 2.0) as u32;
pub(crate) const ROW: u32 = (BASE_REM * ROW_REMS) as u32;

pub(crate) const fn column_advance(ch: char, column: usize) -> usize {
    if ch == '\t' {
        TAB_COLUMNS - column % TAB_COLUMNS
    } else {
        1
    }
}

pub(crate) fn estimated_gutter(row_count: usize) -> u32 {
    ((MARKER_LANE_REMS + NUMBER_GAP_REMS) * BASE_REM) as u32 + digits(row_count) * MONO_COLUMN
}

fn digits(row_count: usize) -> u32 {
    row_count.max(1).ilog10() + 1
}

pub(super) struct SourceGeometry {
    content: Bounds<Pixels>,
    clip: Bounds<Pixels>,
    row: Pixels,
    marker_lane: Pixels,
    number_right: Pixels,
    code_x: Pixels,
}

impl SourceGeometry {
    pub(super) fn new(
        bounds: Bounds<Pixels>,
        clip: Bounds<Pixels>,
        rem: Pixels,
        column: Pixels,
        row_count: usize,
    ) -> Self {
        let inset = rem * INSET_REMS;
        let content = Bounds::from_corners(
            bounds.origin + point(inset, inset),
            bounds.bottom_right() - point(inset, inset),
        );
        let marker_lane = rem * MARKER_LANE_REMS;
        let number_right = content.left() + marker_lane + column * digits(row_count) as f32;
        Self {
            content,
            clip,
            row: rem * ROW_REMS,
            marker_lane,
            number_right,
            code_x: number_right + rem * NUMBER_GAP_REMS,
        }
    }

    pub(super) fn visible_rows(&self, count: usize) -> Range<usize> {
        if self.row <= px(0.0) || !self.content.intersects(&self.clip) {
            return 0..0;
        }
        // GPUI может округлить границы flex-области до ближайшего пикселя.
        // Сохраняем последнюю строку при таком округлении; маска обрежет край.
        let capacity = ((self.content.size.height + px(1.0)) / self.row).floor() as usize;
        let count = count.min(capacity);
        let first = ((self.clip.top() - self.content.top()) / self.row).floor() as usize;
        let end = ((self.clip.bottom() - self.content.top()) / self.row).ceil() as usize;
        first.min(count)..end.min(count)
    }

    fn y(&self, index: usize) -> Pixels {
        self.content.top() + self.row * index as f32
    }

    pub(super) fn code_row(&self, index: usize) -> Bounds<Pixels> {
        Bounds::new(
            point(self.code_x, self.y(index)),
            size((self.content.right() - self.code_x).max(px(0.0)), self.row),
        )
    }

    pub(super) fn code_clip(&self) -> Bounds<Pixels> {
        Bounds::from_corners(
            point(self.code_x.min(self.content.right()), self.content.top()),
            self.content.bottom_right(),
        )
        .intersect(&self.clip)
    }

    pub(super) fn marker(&self, rows: Range<usize>) -> Bounds<Pixels> {
        Bounds::from_corners(
            point(self.content.left(), self.y(rows.start)),
            point(
                self.content.left() + self.marker_lane / 3.0,
                self.y(rows.end),
            ),
        )
        .intersect(&self.clip)
    }

    pub(super) fn number_origin(&self, index: usize, width: Pixels) -> Point<Pixels> {
        point(self.number_right - width, self.y(index))
    }

    pub(super) fn row_height(&self) -> Pixels {
        self.row
    }
}

#[cfg(test)]
mod tests {
    use super::SourceGeometry;
    use gpui_kit::{Bounds, point, px, size};

    #[test]
    fn gutter_runs_touch_at_row_boundaries_and_keep_clean_rows_empty() {
        let bounds = Bounds::new(point(px(0.), px(0.)), size(px(400.), px(300.)));
        for rem in [7.25, 16., 21.5] {
            let g = SourceGeometry::new(bounds, bounds, px(rem), px(7.), 9);
            let first = g.marker(1..3);
            assert!(first.size.width > px(0.) && first.right() < g.code_row(1).left());
            assert_eq!(first.top(), g.code_row(1).top());
            assert_eq!(first.bottom(), g.marker(3..5).top());
            assert!(first.bottom() < g.marker(4..7).top());
        }
    }
}
