use std::{iter::StepBy, ops::Range};

use gpui_kit::*;

pub(crate) const TAB_COLUMNS: usize = 4;
const INSET_REMS: f32 = 0.5;
const ROW_REMS: f32 = 1.125;
const MARKER_LANE_REMS: f32 = 0.75;
const NUMBER_GAP_REMS: f32 = 0.5;
const BASE_REM: f32 = 16.0;

pub(crate) const BODY_INSETS: u32 = (BASE_REM * INSET_REMS * 2.0) as u32;
const EDIT_SCALE: u32 = 9;
pub(crate) const EDIT_WIDTH: u32 = 111 * EDIT_SCALE;
pub(crate) const EDIT_ROW: f64 = 2.3 * EDIT_SCALE as f64;
const EXTRA_ROWS: f64 = 1.2;
pub(crate) const EDIT_TOP: f32 = (EXTRA_ROWS * EDIT_ROW) as f32;
pub(crate) const EDIT_DETAIL_ZOOM: f32 = 8.0 / EDIT_ROW as f32;

pub(crate) fn edit_row_center(index: usize) -> f32 {
    (EDIT_ROW as f32).mul_add(index as f32 + 0.5, EDIT_TOP - 1.0)
}

pub(crate) fn edit_size(lines: usize, width: u32) -> codeview_layout::Extent {
    codeview_layout::Extent::measured(f64::from(width), (lines as f64 + EXTRA_ROWS) * EDIT_ROW)
}

pub(crate) const fn column_advance(ch: char, column: usize) -> usize {
    if ch == '\t' {
        TAB_COLUMNS - column % TAB_COLUMNS
    } else {
        1
    }
}

fn digits(row_count: usize) -> u32 {
    row_count.max(1).ilog10() + 1
}

pub(super) enum SourceRows {
    Edit { count: usize, zoom: f32 },
    Dynamic(usize),
}

pub(super) struct SourceGeometry {
    content: Bounds<Pixels>,
    clip: Bounds<Pixels>,
    card_left: Pixels,
    card_right: Pixels,
    row: Pixels,
    first_row: usize,
    row_limit: usize,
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
        rows: SourceRows,
    ) -> Self {
        let inset = rem * INSET_REMS;
        let mut content = Bounds::from_corners(
            bounds.origin + point(inset, inset),
            bounds.bottom_right() - point(inset, inset),
        );
        let marker_lane = rem * MARKER_LANE_REMS;
        let (row, row_limit, count) = match rows {
            SourceRows::Edit { count, zoom } => {
                // Layout уже выделил место каждой строке. Округление экрана
                // может обрезать край последней строки, но не убрать её целиком.
                content.origin.y = bounds.top() + px((EDIT_TOP - 1.0) * zoom - zoom.min(1.0));
                content.size.height = (bounds.bottom() - content.top()).max(px(0.0));
                (px(EDIT_ROW as f32 * zoom), count, count)
            }
            SourceRows::Dynamic(count) => {
                let row = rem * ROW_REMS;
                // Один пиксель компенсирует округление границ flex-области в GPUI.
                let capacity = ((content.size.height + px(1.0)) / row).floor() as usize;
                (row, count.min(capacity), count)
            }
        };
        let number_right = content.left() + marker_lane + column * digits(count) as f32;
        Self {
            content,
            clip,
            card_left: bounds.left(),
            card_right: bounds.right(),
            row,
            first_row: 0,
            row_limit,
            marker_lane,
            number_right,
            code_x: number_right + rem * NUMBER_GAP_REMS,
        }
    }

    pub(super) fn in_column(mut self, range: Range<usize>) -> Self {
        self.first_row = range.start;
        self.row_limit = self.row_limit.min(range.len());
        self
    }

    pub(super) fn visible_rows(&self) -> Range<usize> {
        if self.row <= px(0.0) || !self.content.intersects(&self.clip) {
            return 0..0;
        }
        let bottom = self.clip.bottom().min(self.content.bottom());
        let first = ((self.clip.top() - self.content.top()) / self.row).floor() as usize;
        let end = ((bottom - self.content.top()) / self.row).ceil() as usize;
        self.first_row.saturating_add(first.min(self.row_limit))
            ..self.first_row.saturating_add(end.min(self.row_limit))
    }

    pub(super) fn strip_rows(&self, rows: Range<usize>, scale: f32) -> StepBy<Range<usize>> {
        // На один физический пиксель достаточно одной полосы. Привязка к
        // строкам файла, а не к краю экрана, сохраняет выбор строк при панорамировании.
        let step = (1.0 / (f32::from(self.row) * scale)).ceil() as usize;
        let step = step.max(1);
        let first = rows.start.next_multiple_of(step).min(rows.end);
        (first..rows.end).step_by(step)
    }

    pub(super) fn numbers_visible(&self) -> bool {
        self.clip.left() < self.number_right
            && self.clip.right() > self.content.left() + self.marker_lane
    }

    fn y(&self, index: usize) -> Pixels {
        self.content.top() + self.row * index.saturating_sub(self.first_row) as f32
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

    pub(super) fn dependency_marks<'a>(
        &'a self,
        dependencies: &'a [usize],
        rows: Range<usize>,
    ) -> impl Iterator<Item = Bounds<Pixels>> + 'a {
        let first = dependencies.partition_point(|&row| row < rows.start);
        let last = dependencies.partition_point(|&row| row < rows.end);
        dependencies
            .get(first..last)
            .into_iter()
            .flatten()
            .filter_map(|&row| self.dependency_mark(row))
    }

    fn dependency_mark(&self, index: usize) -> Option<Bounds<Pixels>> {
        let bounds = Bounds::from_corners(
            point(self.content.left().min(self.card_right), self.y(index)),
            point(
                self.card_right,
                (self.y(index) + self.row).min(self.content.bottom()),
            ),
        )
        .intersect(&self.clip);
        (bounds.size.width > px(0.0) && bounds.size.height > px(0.0)).then_some(bounds)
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

    pub(super) fn change_mark(&self, rows: Range<usize>) -> Bounds<Pixels> {
        Bounds::from_corners(
            point(self.card_left, self.y(rows.start)),
            point(self.card_right, self.y(rows.end).min(self.content.bottom())),
        )
        .intersect(&self.clip)
    }

    pub(super) fn change_marker_origin(&self, index: usize) -> Point<Pixels> {
        point(self.number_right, self.y(index))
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
    use super::{SourceGeometry, SourceRows};
    use gpui_kit::{Bounds, point, px, size};

    #[test]
    fn changes_background_and_gutter_glyph_share_the_logical_code_row() {
        let body = Bounds::new(point(px(10.), px(20.)), size(px(400.), px(150.)));
        let geometry = SourceGeometry::new(
            body,
            body,
            px(16.),
            px(8.),
            SourceRows::Edit {
                count: 6,
                zoom: 1.0,
            },
        );
        let row = 2;
        let glyph_width = px(6.);

        let code = geometry.code_row(row);
        let background = geometry.change_mark(row..row + 1);
        let number = geometry.number_origin(row, glyph_width);
        let glyph = geometry.change_marker_origin(row);

        assert_eq!(
            background,
            Bounds::from_corners(
                point(body.left(), code.top()),
                point(body.right(), code.bottom()),
            ),
        );
        assert_eq!(glyph.y, number.y);
        assert!(glyph.x >= number.x + glyph_width);
        assert!(glyph.x + glyph_width <= code.left());
    }

    #[test]
    fn dependency_marks_cover_line_numbers_and_clip_to_viewport() {
        let body = Bounds::new(point(px(100.), px(10.)), size(px(200.), px(150.)));
        let clip = Bounds::new(point(px(100.), px(65.)), size(px(160.), px(31.)));
        let geometry = SourceGeometry::new(
            body,
            clip,
            px(16.),
            px(8.),
            SourceRows::Edit {
                count: 6,
                zoom: 1.0,
            },
        );

        assert_eq!(
            geometry
                .dependency_marks(&[0, 1, 3, 5], geometry.visible_rows())
                .collect::<Vec<_>>(),
            [
                Bounds::from_corners(
                    point(px(108.), px(65.)),
                    point(px(260.), geometry.code_row(1).bottom()),
                ),
                Bounds::from_corners(
                    point(px(108.), geometry.code_row(3).top()),
                    point(px(260.), px(96.)),
                ),
            ],
        );
    }

    #[test]
    fn gutter_runs_touch_at_row_boundaries_and_keep_clean_rows_empty() {
        let bounds = Bounds::new(point(px(0.), px(0.)), size(px(400.), px(300.)));
        for rem in [7.25, 16., 21.5] {
            let g = SourceGeometry::new(bounds, bounds, px(rem), px(7.), SourceRows::Dynamic(9));
            let first = g.marker(1..3);
            assert!(first.size.width > px(0.) && first.right() < g.code_row(1).left());
            assert_eq!(first.top(), g.code_row(1).top());
            assert_eq!(first.bottom(), g.marker(3..5).top());
            assert!(first.bottom() < g.marker(4..7).top());
        }
    }

    #[test]
    fn panning_to_the_end_of_a_lockfile_visits_only_the_last_viewport_rows() {
        let rows = 14_677;
        let viewport = Bounds::new(point(px(0.), px(0.)), size(px(500.), px(90.)));
        let body = Bounds::new(
            point(px(0.), px(90. - 8. - 18. * rows as f32)),
            size(px(2_400.), px(16. + 18. * rows as f32)),
        );
        let g = SourceGeometry::new(body, viewport, px(16.), px(8.), SourceRows::Dynamic(rows));
        assert_eq!(g.visible_rows(), 14_672..14_677);
        assert_eq!(g.marker(14_676..14_677).bottom(), viewport.bottom());
    }

    #[test]
    fn rounded_edit_body_keeps_the_final_lockfile_row() {
        let rows = 14_677;
        let zoom = 14.141;
        let clip = Bounds::new(point(px(0.), px(0.)), size(px(500.), px(130.)));
        // Внутренние границы GPUI после проекции нативной высоты строки
        // и округления обоих краёв карточки у конца package-lock.json.
        let body = Bounds::from_corners(
            point(px(17.), px(-4_296_452.)),
            point(px(14_142.), px(129.)),
        );
        let g = SourceGeometry::new(
            body,
            clip,
            px(16.) * zoom,
            px(8.) * zoom,
            SourceRows::Edit { count: rows, zoom },
        );
        assert_eq!(g.visible_rows(), 14_676..14_677);
    }

    #[test]
    fn subpixel_strips_sample_at_the_physical_pixel_rate() {
        let bounds = Bounds::new(point(px(0.), px(0.)), size(px(500.), px(90.)));
        let g = SourceGeometry::new(
            bounds,
            bounds,
            px(0.125),
            px(0.0625),
            SourceRows::Dynamic(14_677),
        );
        let rows = g.visible_rows();
        let sample: Vec<_> = g.strip_rows(rows, 2.0).collect();
        assert_eq!(sample.first(), Some(&0));
        assert!(
            sample
                .iter()
                .zip(sample.iter().skip(1))
                .all(|(a, b)| b - a == 4)
        );
        assert_eq!(sample.len(), 160);
    }
}
