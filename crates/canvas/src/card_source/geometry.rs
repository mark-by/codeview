use num_traits::AsPrimitive;
use std::{iter::StepBy, ops::Range};

use gpui_kit::{Bounds, Pixels, Point, point, px, size};

const TAB_COLUMNS: usize = 4;
const INSET_REMS: f32 = 0.5;
const ROW_REMS: f32 = 1.125;
const MARKER_LANE_REMS: f32 = 0.75;
const NUMBER_GAP_REMS: f32 = 0.5;

pub(in crate::canvas) const BODY_INSETS: u32 = 16;
const EDIT_SCALE: u32 = 9;
pub(in crate::canvas) const EDIT_WIDTH: u32 = 111 * EDIT_SCALE;
pub(in crate::canvas) const EDIT_ROW: f64 = 2.3 * EDIT_SCALE as f64;
const EXTRA_ROWS: f64 = 1.2;

fn edit_top() -> f32 {
    AsPrimitive::<f32>::as_(EXTRA_ROWS * EDIT_ROW)
}

pub(in crate::canvas) fn edit_detail_zoom() -> f32 {
    8.0 / AsPrimitive::<f32>::as_(EDIT_ROW)
}

pub(in crate::canvas) fn edit_row_center(index: usize) -> f32 {
    AsPrimitive::<f32>::as_(EDIT_ROW)
        .mul_add(AsPrimitive::<f32>::as_(index) + 0.5, edit_top() - 1.0)
}

pub(in crate::canvas) fn edit_size(lines: usize, width: u32) -> codeview_layout::Extent {
    codeview_layout::Extent::measured(
        f64::from(width),
        (AsPrimitive::<f64>::as_(lines) + EXTRA_ROWS) * EDIT_ROW,
    )
}

pub(in crate::canvas) const fn column_advance(ch: char, column: usize) -> usize {
    if ch == '\t' {
        TAB_COLUMNS.saturating_sub(column % TAB_COLUMNS)
    } else {
        1
    }
}

fn digits(row_count: usize) -> u32 {
    row_count.max(1).ilog10().saturating_add(1)
}

#[derive(Clone, Copy)]
pub(super) enum SourceRows {
    Edit {
        count: usize,
        logical_count: usize,
        zoom: f32,
    },
    Dynamic(usize),
}

pub(super) struct SourceGeometry {
    content: Bounds<f32>,
    clip: Bounds<f32>,
    card_left: f32,
    card_right: f32,
    row: f32,
    first_row: usize,
    row_limit: usize,
    marker_lane: f32,
    number_right: f32,
    code_x: f32,
}

impl SourceGeometry {
    pub(super) fn new(
        (bounds, clip): (Bounds<Pixels>, Bounds<Pixels>),
        (rem, column): (Pixels, Pixels),
        rows: SourceRows,
    ) -> Self {
        let bounds = bounds.map(f32::from);
        let rem = f32::from(rem);
        let mut content = bounds.inset(rem * INSET_REMS);
        let marker_lane = rem * MARKER_LANE_REMS;
        let (row, row_limit, count) = match rows {
            SourceRows::Edit {
                count,
                logical_count,
                zoom,
            } => {
                // Layout уже выделил место каждой строке. Округление экрана
                // может обрезать край последней строки, но не убрать её целиком.
                content.origin.y = bounds.top() + (edit_top() - 1.0).mul_add(zoom, -zoom.min(1.0));
                content.size.height = (bounds.bottom() - content.top()).max(0.0);
                (
                    AsPrimitive::<f32>::as_(EDIT_ROW) * zoom,
                    count,
                    logical_count,
                )
            }
            SourceRows::Dynamic(count) => {
                let row = rem * ROW_REMS;
                // Один пиксель компенсирует округление границ flex-области в GPUI.
                let capacity =
                    AsPrimitive::<usize>::as_(((content.size.height + 1.0) / row).floor());
                (row, count.min(capacity), count)
            }
        };
        let number_right = f32::from(column).mul_add(
            AsPrimitive::<f32>::as_(digits(count)),
            content.left() + marker_lane,
        );
        Self {
            content,
            clip: clip.map(f32::from),
            card_left: bounds.left(),
            card_right: bounds.right(),
            row,
            first_row: 0,
            row_limit,
            marker_lane,
            number_right,
            code_x: rem.mul_add(NUMBER_GAP_REMS, number_right),
        }
    }

    pub(super) fn in_column(mut self, range: Range<usize>) -> Self {
        self.first_row = range.start;
        self.row_limit = self.row_limit.min(range.len());
        self
    }

    pub(super) fn visible_rows(&self) -> Range<usize> {
        if self.row <= 0.0 || !self.content.intersects(&self.clip) {
            return 0..0;
        }
        let bottom = self.clip.bottom().min(self.content.bottom());
        let first =
            AsPrimitive::<usize>::as_(((self.clip.top() - self.content.top()) / self.row).floor());
        let end = AsPrimitive::<usize>::as_(((bottom - self.content.top()) / self.row).ceil());
        self.first_row.saturating_add(first.min(self.row_limit))
            ..self.first_row.saturating_add(end.min(self.row_limit))
    }

    pub(super) fn strip_rows(&self, rows: Range<usize>, scale: f32) -> StepBy<Range<usize>> {
        // На один физический пиксель достаточно одной полосы. Привязка к
        // строкам файла, а не к краю экрана, сохраняет выбор строк при панорамировании.
        let step = AsPrimitive::<usize>::as_((1.0 / (self.row * scale)).ceil());
        let step = step.max(1);
        let first = rows.start.next_multiple_of(step).min(rows.end);
        (first..rows.end).step_by(step)
    }

    pub(super) fn numbers_visible(&self) -> bool {
        self.clip.left() < self.number_right
            && self.clip.right() > self.content.left() + self.marker_lane
    }

    fn y(&self, index: usize) -> f32 {
        let local = AsPrimitive::<f32>::as_(index.saturating_sub(self.first_row));
        self.row.mul_add(local, self.content.top())
    }

    pub(super) fn code_row(&self, index: usize) -> Bounds<Pixels> {
        Bounds::new(
            point(self.code_x, self.y(index)),
            size((self.content.right() - self.code_x).max(0.0), self.row),
        )
        .map(px)
    }

    pub(super) fn fold_control(&self, index: usize) -> Bounds<Pixels> {
        Bounds::new(
            point(self.content.left(), self.y(index)),
            size(self.marker_lane, self.row),
        )
        .intersect(&self.clip)
        .map(px)
    }

    pub(super) fn gutter_clip(&self) -> Bounds<Pixels> {
        self.content.intersect(&self.clip).map(px)
    }

    pub(super) fn code_clip(&self) -> Bounds<Pixels> {
        Bounds::from_corners(
            point(self.code_x.min(self.content.right()), self.content.top()),
            self.content.bottom_right(),
        )
        .intersect(&self.clip)
        .map(px)
    }

    pub(super) fn dependency_marks<'a>(
        &'a self,
        (dependencies, rows): (&'a [usize], Range<usize>),
        folded: Option<&'a crate::DiffRows>,
    ) -> impl Iterator<Item = Bounds<Pixels>> + 'a {
        let logical_start = folded
            .and_then(|folded| folded.logical_row(rows.start))
            .unwrap_or(rows.start);
        let logical_end = folded.map_or(rows.end, |projection| {
            projection.logical_row(rows.end).unwrap_or(usize::MAX)
        });
        let first = dependencies.partition_point(|&row| row < logical_start);
        let last = dependencies.partition_point(|&row| row < logical_end);
        dependencies
            .get(first..last)
            .into_iter()
            .flatten()
            .filter_map(move |&logical| {
                let display = folded.map_or(Some(logical), |rows| rows.display_row(logical))?;
                rows.contains(&display)
                    .then(|| self.dependency_mark(display))
                    .flatten()
            })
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
        (bounds.size.width > 0.0 && bounds.size.height > 0.0).then(|| bounds.map(px))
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
        .map(px)
    }

    pub(super) fn change_mark(&self, rows: Range<usize>) -> Bounds<Pixels> {
        Bounds::from_corners(
            point(self.card_left, self.y(rows.start)),
            point(self.card_right, self.y(rows.end).min(self.content.bottom())),
        )
        .intersect(&self.clip)
        .map(px)
    }

    pub(super) fn change_marker_origin(&self, index: usize) -> Point<Pixels> {
        point(px(self.number_right), px(self.y(index)))
    }

    pub(super) fn number_origin(&self, index: usize, width: Pixels) -> Point<Pixels> {
        point(px(self.number_right - f32::from(width)), px(self.y(index)))
    }

    pub(super) const fn row_height(&self) -> Pixels {
        px(self.row)
    }
}

#[cfg(test)]
mod tests {
    use super::{SourceGeometry, SourceRows};
    use gpui_kit::{Bounds, point, px, size};

    #[test]
    fn zoomed_card_keeps_the_code_edge_aligned_with_the_body_inset() {
        use crate::{Camera, CanvasPoint, CanvasRect, Viewport};
        for factor in [0.123, 0.875, 1.0, 1.117, 3.91, 8.0] {
            let rect = CanvasRect::new(CanvasPoint::new(-101.37, 73.11), 999., 2200.7);
            let mut camera = Camera::default();
            assert!(camera.fit_to(rect, Viewport::new(1677., 905.)));
            assert!(camera.zoom_at(CanvasPoint::new(733.37, 313.79), factor));
            let screen = rect.to_screen(&camera);
            let zoom = camera.zoom();
            let bounds = Bounds::new(
                point(px(screen.origin.x), px(screen.origin.y)),
                size(px(screen.width), px(screen.height)),
            );
            for rows in [
                SourceRows::Edit {
                    count: 100,
                    logical_count: 100,
                    zoom,
                },
                SourceRows::Dynamic(100),
            ] {
                let geo =
                    SourceGeometry::new((bounds, bounds), (px(16. * zoom), px(7.7 * zoom)), rows);
                let row = geo.code_row(81);
                let expected_right = zoom.mul_add(-8., screen.right());
                assert_eq!(geo.visible_rows(), 0..100);
                assert!((f32::from(row.right()) - expected_right).abs() < 0.001);
            }
        }
    }

    #[test]
    fn changes_background_and_gutter_glyph_share_the_logical_code_row() {
        let body = Bounds::new(point(px(10.), px(20.)), size(px(400.), px(150.)));
        let geometry = SourceGeometry::new(
            (body, body),
            (px(16.), px(8.)),
            SourceRows::Edit {
                count: 6,
                logical_count: 6,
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
            (body, clip),
            (px(16.), px(8.)),
            SourceRows::Edit {
                count: 6,
                logical_count: 6,
                zoom: 1.0,
            },
        );

        assert_eq!(
            geometry
                .dependency_marks((&[0, 1, 3, 5], geometry.visible_rows()), None)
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
            let g =
                SourceGeometry::new((bounds, bounds), (px(rem), px(7.)), SourceRows::Dynamic(9));
            let first = g.marker(1..3);
            assert!(first.size.width > px(0.) && first.right() < g.code_row(1).left());
            assert_eq!(first.top(), g.code_row(1).top());
            assert_eq!(first.bottom(), g.marker(3..5).top());
            assert!(first.bottom() < g.marker(4..7).top());
        }
    }

    #[test]
    fn panning_to_the_end_of_a_lockfile_visits_only_the_last_viewport_rows() {
        let rows = 14_677_u16;
        let viewport = Bounds::new(point(px(0.), px(0.)), size(px(500.), px(90.)));
        let body = Bounds::new(
            point(px(0.), px(f32::from(rows).mul_add(-18., 82.))),
            size(px(2_400.), px(f32::from(rows).mul_add(18., 16.))),
        );
        let g = SourceGeometry::new(
            (body, viewport),
            (px(16.), px(8.)),
            SourceRows::Dynamic(usize::from(rows)),
        );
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
            (body, clip),
            (px(16.) * zoom, px(8.) * zoom),
            SourceRows::Edit {
                count: rows,
                logical_count: rows,
                zoom,
            },
        );
        assert_eq!(g.visible_rows(), 14_676..14_677);
    }

    #[test]
    fn subpixel_strips_sample_at_the_physical_pixel_rate() {
        let bounds = Bounds::new(point(px(0.), px(0.)), size(px(500.), px(90.)));
        let g = SourceGeometry::new(
            (bounds, bounds),
            (px(0.125), px(0.0625)),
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
