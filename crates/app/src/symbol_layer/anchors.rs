use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap, HashSet},
    rc::Rc,
};

use codeview_canvas::{CanvasRect, CanvasView, CodeRow, CodeSide};
use codeview_lsp::QueryKind;
use codeview_model::{ByteOffset, FileId, SourceLocation, TextRange};
use codeview_symbols::{AnswerLocation, SelectedSymbol};
use gpui_kit::{
    AnyElement, Bounds, Hsla, IntoElement, PathBuilder, Pixels, Point, Styled, Window, canvas,
    fill, point, px, size,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Endpoint<'a> {
    pub(super) file: &'a FileId,
    pub(super) range: TextRange,
    pub(super) side: CodeSide,
}

impl<'a> Endpoint<'a> {
    pub(super) fn selected((symbol, side): (&'a SelectedSymbol, CodeSide)) -> Option<Self> {
        let start = symbol.offset();
        let len = u32::try_from(symbol.id().path().last()?.len()).ok()?;
        let end = ByteOffset::new(start.get().checked_add(len)?);
        Some(Self {
            file: symbol.id().file(),
            range: TextRange::new(start, end).ok()?,
            side,
        })
    }

    const fn workspace((location, side): (&'a SourceLocation, CodeSide)) -> Option<Self> {
        let SourceLocation::Workspace(local) = location else {
            return None;
        };
        Some(Self {
            file: local.file(),
            range: local.range(),
            side,
        })
    }
}

struct Anchor {
    range: TextRange,
    projected: Option<CanvasRect>,
    measured: Option<Bounds<Pixels>>,
    highlight: Option<Hsla>,
}

impl Anchor {
    fn bounds(&self, offset: Point<Pixels>) -> Option<Bounds<Pixels>> {
        self.measured.or_else(|| {
            self.projected.map(|area| {
                let origin = area.origin();
                Bounds::new(
                    point(
                        px(f32::from(offset.x) + origin.x()),
                        px(f32::from(offset.y) + origin.y()),
                    ),
                    size(px(area.width()), px(area.height())),
                )
            })
        })
    }
}

#[derive(Default)]
struct Frame {
    files: HashMap<FileId, [BTreeMap<usize, usize>; 2]>,
    anchors: Vec<Anchor>,
    links: Vec<Link>,
}

const fn pane(side: CodeSide) -> Option<usize> {
    match side {
        CodeSide::Current => Some(0),
        CodeSide::Base => Some(1),
        _ => None,
    }
}

// Слой регистрирует диапазоны в render, карточки уточняют их в prepaint.
// Координаты глифов принадлежат только этому кадру и не меняют состояние выбора.
#[derive(Default)]
pub(in crate::app) struct Anchors(RefCell<Option<Rc<RefCell<Frame>>>>);

impl Anchors {
    #[cfg(test)]
    pub(crate) fn link_offsets(&self) -> Vec<(u32, u32)> {
        let active = self.0.borrow();
        let Some(frame) = active.as_ref() else {
            return Vec::new();
        };
        let frame = frame.borrow();
        let start = |id| {
            let anchor: &Anchor = frame.anchors.get(id)?;
            anchor.bounds(Point::default())?;
            Some(anchor.range.start().get())
        };
        frame
            .links
            .iter()
            .filter_map(|link| Some((start(link.origin)?, start(link.target)?)))
            .collect()
    }

    pub(super) fn reset(&self) {
        self.0.borrow_mut().take();
    }

    pub(crate) fn measure(&self, file: &FileId, row: &CodeRow<'_>) {
        let active = self.0.borrow();
        let Some(frame) = active.as_ref() else { return };
        let mut frame = frame.borrow_mut();
        if let Some(line) = row.line_offset() {
            frame.measure((file, row.side()), (row, line));
        }
        if let Some(line) = row.base_line_offset() {
            frame.measure((file, CodeSide::Base), (row, line));
        }
    }
}

impl Frame {
    fn measure(&mut self, (file, side): (&FileId, CodeSide), (row, line): (&CodeRow<'_>, usize)) {
        let Some(start) = line.checked_add(row.fragment_offset()) else {
            return;
        };
        let text = row.source().text();
        let Some(end) = start.checked_add(text.len()) else {
            return;
        };
        let Self { files, anchors, .. } = self;
        let Some(offsets) = pane(side).and_then(|side| files.get(file)?.get(side)) else {
            return;
        };
        for (&byte, &id) in offsets.range(line..end) {
            let Some(anchor) = anchors.get_mut(id) else {
                continue;
            };
            if byte < start {
                if anchor.measured.is_some() {
                    continue;
                }
                // Используем видимое продолжение имени, если его начало вне кадра.
                anchor.projected = None;
            }
            let local = byte.saturating_sub(start)
                ..(anchor.range.end().get() as usize)
                    .saturating_sub(start)
                    .min(text.len());
            if !local.is_empty() && text.get(local.clone()).is_some() {
                anchor.measured = row.glyph_bounds(local);
            }
        }
    }
}

pub(super) struct Routes<'a> {
    view: &'a CanvasView,
    column: f32,
    seen: HashSet<(usize, usize)>,
    frame: Frame,
}

impl<'a> Routes<'a> {
    pub(super) fn new(view: &'a CanvasView, metrics: (f32, bool)) -> Self {
        Self {
            view,
            column: metrics.0,
            seen: HashSet::new(),
            frame: Frame::default(),
        }
    }

    pub(super) fn add(
        &mut self,
        (selected, entry): (Endpoint<'_>, &AnswerLocation),
        (kind, color): (QueryKind, Hsla),
    ) {
        let side = selected.side;
        let destination = Endpoint::workspace((entry.location(), side));
        if matches!(kind, QueryKind::Callers | QueryKind::Callees) && !entry.call_sites().is_empty()
        {
            for site in entry
                .call_sites()
                .iter()
                .filter_map(|location| Endpoint::workspace((location, side)))
            {
                if kind == QueryKind::Callers {
                    self.connect((selected, site), (kind, color));
                } else if let Some(callee) = destination {
                    self.connect((site, callee), (kind, color));
                }
            }
        } else if let Some(target) = destination {
            self.connect((selected, target), (kind, color));
        }
    }

    fn connect(
        &mut self,
        (from, to): (Endpoint<'_>, Endpoint<'_>),
        (kind, color): (QueryKind, Hsla),
    ) {
        if from == to {
            return;
        }
        let Some(origin) = self.anchor(from) else {
            return;
        };
        let Some(target) = self.anchor(to) else {
            return;
        };
        if origin == target || !self.seen.insert((origin.min(target), origin.max(target))) {
            return;
        }
        let Some(start) = self.frame.anchors.get(origin) else {
            return;
        };
        let Some(end) = self.frame.anchors.get(target) else {
            return;
        };
        if let (Some(a), Some(b)) = (start.projected, end.projected)
            && !a.union(b).intersects(self.view.visible_bounds())
        {
            return;
        }
        for id in [origin, target] {
            if let Some(anchor) = self.frame.anchors.get_mut(id) {
                anchor.highlight.get_or_insert(color);
            }
        }
        self.frame.links.push(Link {
            origin,
            target,
            color,
            side: if from.file != to.file {
                Side::Facing
            } else if kind == QueryKind::Callees {
                Side::Right
            } else {
                Side::Left
            },
        });
    }

    fn anchor(&mut self, endpoint: Endpoint<'_>) -> Option<usize> {
        let side = pane(endpoint.side)?;
        let byte = endpoint.range.start().get() as usize;
        if let Some(id) = self
            .frame
            .files
            .get(endpoint.file)
            .and_then(|panes| panes.get(side)?.get(&byte))
        {
            return Some(*id);
        }
        let (_, projected) = self.view.symbol_anchor(
            (endpoint.file, endpoint.side),
            (endpoint.range, self.column),
        )?;
        let id = self.frame.anchors.len();
        self.frame.anchors.push(Anchor {
            projected,
            range: endpoint.range,
            measured: None,
            highlight: None,
        });
        self.frame
            .files
            .entry(endpoint.file.clone())
            .or_default()
            .get_mut(side)?
            .insert(byte, id);
        Some(id)
    }

    pub(super) fn layer(self, anchors: &Anchors) -> Option<AnyElement> {
        if self.frame.links.is_empty() {
            return None;
        }
        let frame = Rc::new(RefCell::new(self.frame));
        anchors.0.replace(Some(Rc::clone(&frame)));
        Some(
            canvas(
                |_, _, _| (),
                move |bounds, (), window, _| frame.borrow().paint(bounds, window),
            )
            .absolute()
            .size_full()
            .into_any_element(),
        )
    }
}

impl Frame {
    fn paint(&self, bounds: Bounds<Pixels>, window: &mut Window) {
        for anchor in &self.anchors {
            if let Some(color) = anchor.highlight
                && let Some(area) = anchor.bounds(bounds.origin)
                && bounds.intersects(&area)
            {
                window.paint_quad(fill(area, color.opacity(0.19)));
            }
        }
        for link in &self.links {
            let anchor = |id: usize| self.anchors.get(id)?.bounds(bounds.origin);
            if let (Some(start), Some(end)) = (anchor(link.origin), anchor(link.target)) {
                link.paint((start, end), window);
            }
        }
    }
}

struct Link {
    origin: usize,
    target: usize,
    color: Hsla,
    side: Side,
}

#[derive(Clone, Copy)]
enum Side {
    Left,
    Right,
    Facing,
}

impl Side {
    fn curve(self, origin: Bounds<Pixels>, target: Bounds<Pixels>) -> [Point<Pixels>; 4] {
        let y1 = origin.center().y;
        let y2 = target.center().y;
        if y1 == y2 {
            let y = px(f32::from(y1) - f32::from(origin.size.height));
            return [
                point(origin.center().x, origin.top()),
                point(origin.center().x, y),
                point(target.center().x, y),
                point(target.center().x, target.top()),
            ];
        }
        let vertical_span = (f32::from(y1) - f32::from(y2)).abs();
        let bend = (vertical_span * 0.4).min(420. * 0.4) + 36.;
        let (start, end, control) = match self {
            Self::Right => (
                origin.right(),
                target.right(),
                px(f32::from(origin.right().max(target.right())) + bend),
            ),
            Self::Facing if origin.right() <= target.left() => (
                origin.right(),
                target.left(),
                px(f32::midpoint(origin.right().into(), target.left().into())),
            ),
            Self::Facing if target.right() <= origin.left() => (
                origin.left(),
                target.right(),
                px(f32::midpoint(origin.left().into(), target.right().into())),
            ),
            Self::Left | Self::Facing => (
                origin.left(),
                target.left(),
                px(f32::from(origin.left().min(target.left())) - bend),
            ),
        };
        [
            point(start, y1),
            point(control, y1),
            point(control, y2),
            point(end, y2),
        ]
    }
}

impl Link {
    fn paint(&self, (origin, target): (Bounds<Pixels>, Bounds<Pixels>), window: &mut Window) {
        let [from, first, last, to] = self.side.curve(origin, target);
        let mut path = PathBuilder::stroke(px(1.75));
        path.move_to(from);
        path.cubic_bezier_to(to, first, last);
        match path.build() {
            Ok(path) => window.paint_path(path, self.color.opacity(0.48)),
            Err(error) => tracing::warn!(%error, "не удалось нарисовать связь LSP"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Side;
    use gpui_kit::{Bounds, point, px, size};

    #[test]
    fn links_meet_the_facing_edges_of_names_in_different_files() {
        let left = Bounds::new(point(px(10.), px(20.)), size(px(64.), px(16.)));
        let right = Bounds::new(point(px(360.), px(220.)), size(px(40.), px(16.)));
        let [from, a, b, to] = Side::Facing.curve(left, right);
        assert_eq!(from, point(px(74.), px(28.)));
        assert_eq!(a, point(px(217.), from.y));
        assert_eq!(b, point(px(217.), to.y));
        assert_eq!(to, point(px(360.), px(228.)));
        let [back, _, _, end] = Side::Facing.curve(right, left);
        assert_eq!((back, end), (to, from));
    }

    #[test]
    fn outer_links_limit_the_bend_for_distant_rows() {
        let first = Bounds::new(point(px(100.), px(20.)), size(px(40.), px(16.)));
        let second = Bounds::new(point(px(120.), px(820.)), first.size);
        let [_, left, _, _] = Side::Left.curve(first, second);
        let [_, right, _, _] = Side::Right.curve(first, second);
        assert_eq!(left, point(px(-104.), px(28.)));
        assert_eq!(right, point(px(364.), px(28.)));
    }

    #[test]
    fn same_line_link_bends_above_the_text() {
        let first = Bounds::new(point(px(60.), px(20.)), size(px(30.), px(14.)));
        let second = Bounds::new(point(px(170.), px(20.)), first.size);
        let [from, a, b, to] = Side::Left.curve(first, second);
        assert_eq!(from, point(px(75.), first.top()));
        assert_eq!(to, point(px(185.), second.top()));
        assert!(a.y < first.top() && b.y < second.top());
    }
}
