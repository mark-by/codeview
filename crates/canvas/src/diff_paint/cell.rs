use num_traits::AsPrimitive;
use std::ops::Range;

use gpui_kit::{
    App, Bounds, Font, Hsla, Pixels, ShapedLine, SharedString, TextRun, Window,
    component::ActiveTheme, point, px, size,
};

use super::{DiffPaint, Frame, NUMBER_COLUMNS, gutter_columns};
use crate::canvas::{
    CodeRow, CodeSide, DiffCell, DiffKind, DiffMode,
    card_source::{BODY_INSETS, expand_tabs, run_rects, shape},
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
    let half = size(px(f32::from(row.size.width) * 0.5), row.size.height);
    (
        Bounds::new(row.origin, half),
        Bounds::new(row.top_center(), half),
    )
}

pub(super) struct CellPainter<'a> {
    input: &'a DiffPaint,
    frame: &'a mut Frame,
    window: &'a mut Window,
    cx: &'a mut App,
    font: &'a Font,
    font_size: Pixels,
    column: f32,
    line_base: Option<usize>,
}

impl<'a> CellPainter<'a> {
    pub(super) fn new(
        (input, line_base): (&'a DiffPaint, Option<usize>),
        (frame, window, cx): (&'a mut Frame, &'a mut Window, &'a mut App),
        (font, font_size, column): (&'a Font, Pixels, Pixels),
    ) -> Self {
        Self {
            input,
            frame,
            window,
            cx,
            font,
            font_size,
            column: column.into(),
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
        let warning = theme.warning.opacity(MATCH_OPACITY);
        if self.input.highlight && cell.kind != DiffKind::Equal {
            self.frame.mark(pane, ink.opacity(CHANGE_OPACITY));
        }
        self.gutter(pane, (cell, side, sign, ink));
        let inset = self.inset();
        let code_start = self.column.mul_add(gutter_columns(self.input.mode), inset);
        let code = Bounds::from_corners(
            point(px(f32::from(pane.left()) + code_start), pane.top()),
            point(px(f32::from(pane.right()) - inset), pane.bottom()),
        );
        if self.frame.clip(code).is_none() {
            return;
        }
        let selected = self.input.navigation.and_then(|(version, hit)| {
            let index = match (version, side) {
                (CodeSide::Current, Pane::Single | Pane::New) => cell.new,
                (CodeSide::Base, Pane::Single | Pane::Old) => cell.old,
                (CodeSide::Current, Pane::Old) | (CodeSide::Base, Pane::New) => None,
            };
            (index == Some(hit.row)).then_some(hit)
        });
        let fragment = selected.and_then(|hit| {
            hit.fragment(self.line_base?.checked_add(cell.offset)?, cell.text().len())
        });
        if selected.is_some() && self.line_base.is_none() || self.input.strips && fragment.is_some()
        {
            self.frame.mark(code, warning);
        }
        if self.input.strips {
            for (bounds, class) in run_rects(&cell.line, code, self.column) {
                self.frame.mark(bounds, class.ink());
            }
        } else {
            self.code(code, (cell, fragment));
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
                    number.saturating_add(1).to_string().into(),
                    self.cx.theme().muted_foreground,
                );
                if let Some(clip) = self.frame.clip(pane) {
                    let left = x + pitch - self.column - f32::from(shaped.width);
                    let origin = point(px(f32::from(pane.left()) + left), pane.top());
                    self.frame.text((clip, origin), shaped);
                }
            }
            x += pitch;
        }
        if !self.input.strips && !cell.continued && !sign.is_empty() {
            self.label((pane, x), (sign.into(), ink));
        }
    }

    fn code(&mut self, code: Bounds<Pixels>, (cell, fragment): (&DiffCell, Option<Range<usize>>)) {
        let font = (
            self.window.text_system().as_ref(),
            self.font,
            self.font_size,
        );
        let (shaped, tabs) = shape(font, &cell.line, None);
        if let Some(range) = fragment {
            let a = f32::from(shaped.x_for_index(expand_tabs(&tabs, range.start)));
            let b = f32::from(shaped.x_for_index(expand_tabs(&tabs, range.end)));
            let x = a.min(b);
            let width = (b - a).abs().max(1.0);
            let mark = Bounds::new(
                point(px(f32::from(code.left()) + x), code.top()),
                size(px(width), code.size.height),
            )
            .intersect(&code);
            self.frame
                .mark(mark, self.cx.theme().warning.opacity(MATCH_OPACITY));
        }
        if let Some(clip) = self.frame.clip(code) {
            if let Some(targets) = &self.input.targets {
                let source = if let Some(row) = cell.new {
                    Some((CodeSide::Current, row, self.input.source.as_ref()))
                } else {
                    cell.old.map(|row| {
                        let source = self.input.rows.base().unwrap_or(&self.input.source);
                        (CodeSide::Base, row, source)
                    })
                };
                if let Some(source) = source {
                    let common_line = self.input.mode == DiffMode::Unified && cell.new.is_some();
                    let base_offset = if common_line {
                        cell.old.and_then(|old| {
                            let base = self.input.rows.base().unwrap_or(&self.input.source);
                            base.line_offset(old)
                        })
                    } else {
                        None
                    };
                    let row =
                        CodeRow::new(source, (cell.offset, &cell.line), (&shaped, code, &tabs))
                            .with_base_line_offset(base_offset);
                    for target in targets.elements((&self.input.file, row), (clip, self.cx)) {
                        self.frame.control(target, (self.window, self.cx));
                    }
                }
            }
            self.frame.text((clip, code.origin), shaped);
        }
    }

    fn label(&mut self, (bounds, x): (Bounds<Pixels>, f32), (text, ink): (SharedString, Hsla)) {
        if let Some(clip) = self.frame.clip(bounds) {
            let origin = point(px(f32::from(bounds.left()) + x), bounds.top());
            let shaped = self.shape(text, ink);
            self.frame.text((clip, origin), shaped);
        }
    }

    fn inset(&self) -> f32 {
        AsPrimitive::<f32>::as_(BODY_INSETS) * self.input.zoom / 2.0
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
        self.window
            .text_system()
            .shape_line(text, self.font_size, &[run], None)
    }
}
