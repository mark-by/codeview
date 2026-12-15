use std::sync::Arc;

use codeview_model::FileId;
use gpui_kit::{component::ActiveTheme, *};

use crate::{
    CanvasView, DiffMode, DiffRow, DiffRows,
    card_source::{EDIT_ROW, edit_row_center},
    navigation::Highlight,
    palette::code_paper,
};

mod cell;
mod frame;

use cell::{CellPainter, Pane};
use frame::Frame;

const NUMBER_COLUMNS: f32 = 5.0;
const SIGN_COLUMNS: f32 = 2.0;

pub(crate) const fn gutter_columns(mode: DiffMode) -> f32 {
    let numbers = match mode {
        DiffMode::Unified => 2.0,
        DiffMode::Changes | DiffMode::Split => 1.0,
    };
    numbers * NUMBER_COLUMNS + SIGN_COLUMNS
}

pub(crate) struct DiffPaint {
    pub(crate) file: FileId,
    pub(crate) rows: Arc<DiffRows>,
    pub(crate) mode: DiffMode,
    pub(crate) zoom: f32,
    pub(crate) strips: bool,
    pub(crate) highlight: bool,
    pub(crate) owner: WeakEntity<CanvasView>,
    pub(crate) navigation: Option<Highlight>,
}

pub(crate) fn render(input: DiffPaint, cx: &App) -> impl IntoElement + 'static {
    let font = font(cx.theme().mono_font_family.clone());
    let font_size = cx.theme().mono_font_size * input.zoom;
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
        let row_height = px(EDIT_ROW as f32 * self.zoom);
        // Начало body уже сдвинуто внутрь рамки карточки, как в card_source.
        let top = bounds.top() + px(edit_row_center(0) * self.zoom - self.zoom.min(1.0))
            - row_height / 2.0;
        let mut frame = Frame::new(clip, row_height);
        if clip.size.width <= px(0.) || clip.size.height <= px(0.) || row_height <= px(0.) {
            return frame;
        }

        let rows = self.rows.rows();
        let first = ((clip.top() - top) / row_height).floor() as usize;
        let last = (((clip.bottom() - top) / row_height).ceil() as usize).min(rows.len());
        let stride = if self.strips {
            ((1.0 / window.scale_factor()) / f32::from(row_height)).ceil() as usize
        } else {
            1
        };
        let line_base = self.navigation.and_then(|hit| {
            self.owner
                .upgrade()?
                .read(cx)
                .scene
                .as_ref()?
                .source(&self.file)?
                .line_offset(hit.row)
        });
        let system = window.text_system();
        let column = system
            .advance(system.resolve_font(font), font_size, '0')
            .map_or(font_size * 0.6, |advance| advance.width);
        for (index, entry) in rows
            .iter()
            .enumerate()
            .take(last)
            .skip(first)
            .step_by(stride.max(1))
        {
            let row = Bounds::new(
                point(bounds.left(), top + row_height * index as f32),
                size(bounds.size.width, row_height),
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
            format!("Show line {}", start + 1)
        } else {
            format!("Show {count} unchanged lines")
        };
        div()
            .id(SharedString::from(format!(
                "diff-gap:{}:{}:{start}",
                file.root().as_uuid(),
                file.path().as_str()
            )))
            .test_support()
            .role(Role::Button)
            .aria_label(label.clone())
            .size_full()
            .flex()
            .items_center()
            .px(px(crate::card_source::BODY_INSETS as f32 * self.zoom / 2.0))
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
                        view.expand_diff_gap((file.clone(), start), cx)
                    });
                }
            })
            .child(format!("↕   {label}"))
            .into_any_element()
    }
}
