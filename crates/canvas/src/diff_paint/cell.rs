use std::ops::Range;

use gpui_kit::{component::ActiveTheme, *};

use super::{DiffPaint, Frame, NUMBER_COLUMNS, gutter_columns};
use crate::{
    DiffCell, DiffKind, DiffMode,
    card_source::{BODY_INSETS, column_advance},
};

const CHANGE_OPACITY: f32 = 0.24;
const MATCH_OPACITY: f32 = 0.5;

#[derive(Clone, Copy)]
pub(super) enum Pane {
    Single,
    Old,
    New,
}

pub(super) fn split(row: Bounds<Pixels>) -> (Bounds<Pixels>, Bounds<Pixels>) {
    let half = size(row.size.width / 2.0, row.size.height);
    (
        Bounds::new(row.origin, half),
        Bounds::new(row.origin + point(half.width, px(0.)), half),
    )
}

pub(super) struct CellPainter<'a> {
    input: &'a DiffPaint,
    frame: &'a mut Frame,
    system: &'a WindowTextSystem,
    cx: &'a App,
    font: &'a Font,
    font_size: Pixels,
    column: Pixels,
    line_base: Option<usize>,
}

impl<'a> CellPainter<'a> {
    pub(super) fn new(
        (input, line_base): (&'a DiffPaint, Option<usize>),
        (frame, window, cx): (&'a mut Frame, &'a Window, &'a App),
        (font, font_size, column): (&'a Font, Pixels, Pixels),
    ) -> Self {
        Self {
            input,
            frame,
            system: window.text_system(),
            cx,
            font,
            font_size,
            column,
            line_base,
        }
    }

    pub(super) fn heading(&mut self, bounds: Bounds<Pixels>) {
        if !matches!(self.input.mode, DiffMode::Split) {
            return;
        }
        let (old, new) = split(bounds);
        for (pane, label) in [(old, "HEAD"), (new, "Working tree")] {
            self.frame.mark(pane, self.cx.theme().secondary);
            if !self.input.strips {
                self.label(
                    (pane, self.inset()),
                    (label.into(), self.cx.theme().muted_foreground),
                );
            }
        }
        self.divider(new);
    }

    pub(super) fn divider(&mut self, pane: Bounds<Pixels>) {
        let width = px(self.input.zoom.min(1.0));
        let bounds = Bounds::new(pane.origin, size(width, pane.size.height));
        self.frame.mark(bounds, self.cx.theme().border);
    }

    pub(super) fn cell(&mut self, pane: Bounds<Pixels>, (cell, side): (Option<&DiffCell>, Pane)) {
        if self.frame.clip(pane).is_none() {
            return;
        }
        let theme = self.cx.theme();
        let Some(cell) = cell else {
            self.frame.mark(pane, theme.muted.opacity(CHANGE_OPACITY));
            return;
        };
        let (sign, ink) = match (cell.kind, side) {
            (DiffKind::Equal, _) => ("", theme.foreground),
            (DiffKind::Added, _) | (DiffKind::Modified, Pane::New) => ("+", theme.success),
            (DiffKind::Removed, _) | (DiffKind::Modified, Pane::Old) => ("−", theme.danger),
            (DiffKind::Modified, Pane::Single) => ("~", theme.info),
        };
        if self.input.highlight && cell.kind != DiffKind::Equal {
            self.frame.mark(pane, ink.opacity(CHANGE_OPACITY));
        }
        self.gutter(pane, (cell, side, sign, ink));
        let code_start = self.inset() + self.column * gutter_columns(self.input.mode);
        let code = Bounds::from_corners(
            pane.origin + point(code_start, px(0.)),
            pane.bottom_right() - point(self.inset(), px(0.)),
        );
        if self.frame.clip(code).is_none() {
            return;
        }
        let selected = match side {
            Pane::Single | Pane::New => self
                .input
                .navigation
                .filter(|hit| cell.new == Some(hit.row)),
            Pane::Old => None,
        };
        let fragment =
            selected.and_then(|hit| hit.fragment(self.line_base? + cell.offset, cell.text.len()));
        if selected.is_some() && self.line_base.is_none() || self.input.strips && fragment.is_some()
        {
            self.frame.mark(code, theme.warning.opacity(MATCH_OPACITY));
        }
        if self.input.strips {
            self.strip(code, (&cell.text, ink));
        } else {
            self.code(code, (cell, fragment, ink));
        }
    }

    fn gutter(
        &mut self,
        pane: Bounds<Pixels>,
        (cell, side, sign, ink): (&DiffCell, Pane, &'static str, Hsla),
    ) {
        let numbers = match (side, self.input.mode) {
            (Pane::Old, _) => [Some(cell.old), None],
            (Pane::Single, DiffMode::Unified) => [Some(cell.old), Some(cell.new)],
            (Pane::Single | Pane::New, _) => [Some(cell.new), None],
        };
        let pitch = self.column * NUMBER_COLUMNS;
        let mut x = self.inset();
        for number in numbers.into_iter().flatten() {
            if let Some(number) = number.filter(|_| !self.input.strips && !cell.continued) {
                let shaped = self.shape(
                    (number + 1).to_string().into(),
                    self.cx.theme().muted_foreground,
                );
                if let Some(clip) = self.frame.clip(pane) {
                    let origin =
                        pane.origin + point(x + pitch - self.column - shaped.width, px(0.));
                    self.frame.text((clip, origin), shaped);
                }
            }
            x += pitch;
        }
        if !self.input.strips && !cell.continued && !sign.is_empty() {
            self.label((pane, x), (sign.into(), ink));
        }
    }

    fn strip(&mut self, code: Bounds<Pixels>, (text, ink): (&str, Hsla)) {
        let mut column = 0;
        for token in text.split_inclusive(char::is_whitespace) {
            let visible = token.trim_end_matches(char::is_whitespace).chars().count();
            let width = self.column * visible as f32;
            let left = self.column * column as f32;
            if left >= code.size.width {
                break;
            }
            if visible > 0 {
                let height = code.size.height / 3.0;
                let bounds = Bounds::new(
                    code.origin + point(left, height),
                    size(width.min(code.size.width - left), height),
                );
                self.frame.mark(bounds, ink);
            }
            for ch in token.chars() {
                column += column_advance(ch, column);
            }
        }
    }

    fn code(
        &mut self,
        code: Bounds<Pixels>,
        (cell, fragment, ink): (&DiffCell, Option<Range<usize>>, Hsla),
    ) {
        let mut text = String::with_capacity(cell.text.len());
        let mut column = 0;
        let mut range = 0..0;
        for (byte, ch) in cell.text.char_indices() {
            let advance = column_advance(ch, column);
            if ch == '\t' {
                text.extend(std::iter::repeat_n(' ', advance));
            } else {
                text.push(ch);
            }
            if let Some(hit) = &fragment {
                if byte < hit.start {
                    range.start = text.len();
                }
                if byte < hit.end {
                    range.end = text.len();
                }
            }
            column += advance;
        }
        let shaped = self.shape(text.into(), ink);
        if fragment.is_some() {
            let a = shaped.x_for_index(range.start);
            let b = shaped.x_for_index(range.end);
            let x = a.min(b);
            let width = (b - a).abs().max(px(1.0));
            let mark = Bounds::new(
                code.origin + point(x, px(0.)),
                size(width, code.size.height),
            )
            .intersect(&code);
            self.frame
                .mark(mark, self.cx.theme().warning.opacity(MATCH_OPACITY));
        }
        if let Some(clip) = self.frame.clip(code) {
            self.frame.text((clip, code.origin), shaped);
        }
    }

    fn label(&mut self, (bounds, x): (Bounds<Pixels>, Pixels), (text, ink): (SharedString, Hsla)) {
        if let Some(clip) = self.frame.clip(bounds) {
            let origin = bounds.origin + point(x, px(0.));
            let shaped = self.shape(text, ink);
            self.frame.text((clip, origin), shaped);
        }
    }

    fn inset(&self) -> Pixels {
        px(BODY_INSETS as f32 * self.input.zoom / 2.0)
    }

    fn shape(&self, text: SharedString, ink: Hsla) -> ShapedLine {
        let run = TextRun {
            len: text.len(),
            font: self.font.clone(),
            color: ink,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        self.system.shape_line(text, self.font_size, &[run], None)
    }
}
