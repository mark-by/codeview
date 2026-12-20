use num_traits::AsPrimitive;
use std::sync::Arc;

use codeview_model::FileId;
use gpui_kit::{
    AnyElement, App, Bounds, Font, InteractiveElement, IntoElement, ParentElement, Pixels, Role,
    SharedString, StatefulInteractiveElement, Styled, TestSupportExt, WeakEntity, Window, canvas,
    component::ActiveTheme, div, font, point, px, size,
};

use crate::canvas::{
    CanvasView, CodeSide, DiffMode, DiffRow, DiffRows, SourceExcerpt,
    card_source::{CodeTargets, EDIT_ROW, edit_row_center},
    navigation::Highlight,
    palette::code_paper,
};

mod cell;
mod frame;

use cell::{CellPainter, Pane};
use frame::Frame;

const NUMBER_COLUMNS: f32 = 5.0;
const SIGN_COLUMNS: f32 = 2.0;

pub(super) const fn gutter_columns(mode: DiffMode) -> f32 {
    let numbers = match mode {
        DiffMode::Unified => NUMBER_COLUMNS + NUMBER_COLUMNS,
        DiffMode::Changes | DiffMode::Split => NUMBER_COLUMNS,
    };
    numbers + SIGN_COLUMNS
}

pub(super) struct DiffPaint {
    pub(crate) file: FileId,
    pub(crate) rows: Arc<DiffRows>,
    pub(crate) source: Arc<SourceExcerpt>,
    pub(crate) targets: Option<CodeTargets>,
    pub(crate) mode: DiffMode,
    pub(crate) zoom: f32,
    pub(crate) strips: bool,
    pub(crate) highlight: bool,
    pub(crate) explanation: bool,
    pub(crate) owner: WeakEntity<CanvasView>,
    pub(crate) navigation: Option<(CodeSide, Highlight)>,
}

pub(super) fn render(input: DiffPaint, cx: &App) -> impl IntoElement + 'static {
    let font = font(cx.theme().mono_font_family.clone());
    let font_size = px(f32::from(cx.theme().mono_font_size) * input.zoom);
    div()
        .flex_1()
        .min_h_0()
        .overflow_hidden()
        .bg(code_paper())
        .child(
            canvas(
                move |bounds, window, cx| input.prepaint((bounds, &font, font_size), (window, cx)),
                |_, frame, window, cx| frame.paint(window, cx),
            )
            .size_full(),
        )
}

impl DiffPaint {
    fn prepaint(
        &self,
        (bounds, font, font_size): (Bounds<Pixels>, &Font, Pixels),
        (window, cx): (&mut Window, &mut App),
    ) -> Frame {
        let clip = window.content_mask().bounds.intersect(&bounds);
        let row_height = AsPrimitive::<f32>::as_(EDIT_ROW) * self.zoom;
        // Начало body уже сдвинуто внутрь рамки карточки, как в card_source.
        let center = edit_row_center(0).mul_add(self.zoom, -self.zoom.min(1.0));
        let top = row_height.mul_add(-0.5, f32::from(bounds.top()) + center);
        let mut frame = Frame::new(clip, px(row_height));
        if clip.size.width <= px(0.) || clip.size.height <= px(0.) || row_height <= 0. {
            return frame;
        }

        let rows = self.rows.rows();
        let first = AsPrimitive::<usize>::as_(((f32::from(clip.top()) - top) / row_height).floor());
        let last =
            AsPrimitive::<usize>::as_(((f32::from(clip.bottom()) - top) / row_height).ceil())
                .min(rows.len());
        let stride = if self.strips {
            AsPrimitive::<usize>::as_(((1.0 / window.scale_factor()) / row_height).ceil())
        } else {
            1
        };
        let line_base = self.navigation.and_then(|(side, hit)| {
            let source = match side {
                CodeSide::Current => &self.source,
                CodeSide::Base => self.rows.base().unwrap_or(&self.source),
            };
            source.line_offset(hit.row)
        });
        let system = window.text_system();
        let column = crate::canvas::card_source::glyph_width(system, (font, font_size), '0');
        for (index, entry) in rows
            .iter()
            .enumerate()
            .take(last)
            .skip(first)
            .step_by(stride.max(1))
        {
            let row = Bounds::new(
                point(
                    bounds.left(),
                    px(row_height.mul_add(AsPrimitive::<f32>::as_(index), top)),
                ),
                size(bounds.size.width, px(row_height)),
            );
            let mut painter = CellPainter::new(
                (self, line_base),
                (&mut frame, window, cx),
                (font, font_size, column),
            );
            match entry {
                DiffRow::Gap { start, count } => {
                    if self.strips {
                        frame.mark(row, cx.theme().secondary);
                    } else {
                        let control = self.gap((*start, *count), (font_size, cx));
                        frame.control((row, control), (window, cx));
                    }
                }
                DiffRow::Heading => painter.heading(row),
                DiffRow::Code { left, right } => {
                    if matches!(self.mode, DiffMode::Split) {
                        let (old, new) = cell::split(row);
                        painter.cell(old, (left.as_ref(), Pane::Old));
                        painter.cell(new, (right.as_ref(), Pane::New));
                        painter.divider(new);
                    } else {
                        painter.cell(row, (right.as_ref(), Pane::Single));
                    }
                }
            }
        }
        frame
    }

    fn gap(&self, (start, count): (usize, usize), (font_size, cx): (Pixels, &App)) -> AnyElement {
        let owner = self.owner.clone();
        let file = self.file.clone();
        let label = if count == 1 {
            format!("Show line {}", start.saturating_add(1))
        } else if self.explanation {
            format!("Show {count} hidden lines")
        } else {
            format!("Show {count} unchanged lines")
        };
        let kind = if self.explanation { "note" } else { "diff" };
        div()
            .id(SharedString::from(format!(
                "{kind}-gap:{}:{}:{start}",
                file.root().as_uuid(),
                file.path().as_str()
            )))
            .test_support()
            .role(Role::Button)
            .aria_label(label.clone())
            .size_full()
            .flex()
            .items_center()
            .px(px(AsPrimitive::<f32>::as_(
                crate::canvas::card_source::BODY_INSETS,
            ) * self.zoom
                / 2.0))
            .whitespace_nowrap()
            .bg(cx.theme().secondary)
            .hover(|style| style.bg(cx.theme().accent))
            .text_color(cx.theme().secondary_foreground)
            .text_size(font_size)
            .cursor_pointer()
            .block_mouse_except_scroll()
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                if let Some(view) = owner.upgrade() {
                    view.update(cx, |view, cx| {
                        view.expand_gap((file.clone(), start), cx);
                    });
                }
            })
            .child(format!("↕   {label}"))
            .into_any_element()
    }
}
