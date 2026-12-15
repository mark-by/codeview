use std::collections::HashSet;

use codeview_canvas::{CanvasMode, CanvasPoint, CanvasRect, CanvasTool, CanvasView, CodeBlock};
use codeview_lsp::QueryKind;
use codeview_model::{FileId, Location, SourceLocation};
use codeview_symbols::SelectedSymbol;
use gpui_kit::{component::ActiveTheme, *};

use super::{shell::CodeView, symbol_overlay::answer_color};

impl CodeView {
    pub(super) fn render_symbol_layer(&self, window: &Window, cx: &App) -> Vec<AnyElement> {
        let view = self.canvas.read(cx);
        if view.mode() == CanvasMode::TreeMap {
            return self.render_map_answers(cx);
        }
        let selected = self.symbols.state().selection().symbols();
        if selected.is_empty() && view.state().hovered_file().is_none() {
            return Vec::new();
        }
        let metrics = view.block_metrics(window, cx);
        let hover = view
            .hovered_block(metrics)
            .filter(|_| view.state().tool() == CanvasTool::Select);
        let mut layer = SymbolLayer {
            view,
            cx,
            owner: self,
            window,
            labels: Vec::new(),
            metrics,
            elements: Vec::new(),
        };
        for symbol in selected {
            layer.selected(symbol);
        }
        if let Some((file, block)) = hover {
            let active = selected.iter().any(|symbol| {
                symbol.id().file() == file && symbol.offset() == block.name_range().start()
            });
            if !active {
                layer.block((file, block), false);
            }
        }
        if !selected.is_empty() {
            layer.connections();
        }
        layer.elements
    }
}

struct SymbolLayer<'a> {
    view: &'a CanvasView,
    owner: &'a CodeView,
    window: &'a Window,
    labels: Vec<CanvasRect>,
    cx: &'a App,
    metrics: (f32, bool),
    elements: Vec<AnyElement>,
}

impl SymbolLayer<'_> {
    fn selected(&mut self, symbol: &SelectedSymbol) {
        let file = symbol.id().file();
        let Some(card) = self.view.code_card(file) else {
            return;
        };
        if let Some(block) = card.source().declaration(symbol.offset()) {
            self.block((file, block), true);
        } else if let Some(row) = card.at(symbol.offset()) {
            self.mark(row, self.cx.theme().foreground);
        }
    }

    fn block(&mut self, (file, block): (&FileId, &CodeBlock), selected: bool) {
        let Some(card) = self.view.code_card(file) else {
            return;
        };
        let miniature = self.metrics.1;
        let bounds = card.outline(block, self.metrics);
        if !bounds.intersects(self.view.visible_bounds()) {
            return;
        }
        let theme = self.cx.theme();
        let ink = if selected {
            theme.foreground
        } else {
            theme.info
        };
        let alpha = if selected { 0.11 } else { 0.07 };
        let frame = rect(bounds)
            .bg(ink.opacity(alpha))
            .border(px(if miniature { 1.5 } else { 0.5 }))
            .border_color(ink.opacity(if selected || miniature { 0.78 } else { 0.38 }));
        self.elements.push(frame.into_any_element());
        let name = block.name_range();
        if selected && let Some(row) = card.at(name.start()) {
            let bar = CanvasRect::new(
                CanvasPoint::new(bounds.origin().x(), row.origin().y()),
                bounds.width(),
                row.height(),
            );
            self.mark(bar, ink);
        }
        if miniature
            && let Some(text) = self
                .owner
                .documents
                .get(file)
                .and_then(|doc| doc.get(name.start().get() as usize..name.end().get() as usize))
        {
            self.label((bounds.origin(), text), ink);
        }
    }

    fn label(&mut self, (origin, text): (CanvasPoint, &str), ink: Hsla) {
        let theme = self.cx.theme();
        let height = f32::from(self.window.rem_size()) * 1.25;
        let width = text.chars().count() as f32 * self.metrics.0
            / self.view.state().camera().zoom()
            + height;
        let x = origin.x();
        let mut y = origin.y() - height * 0.5;
        for other in &self.labels {
            if other.intersects(CanvasRect::new(CanvasPoint::new(x, y), width, height)) {
                y = other.bottom();
            }
        }
        self.labels
            .push(CanvasRect::new(CanvasPoint::new(x, y), width, height));
        let label = div()
            .absolute()
            .left(px(x))
            .top(px(y))
            .line_height(px(height))
            .whitespace_nowrap()
            .font_family(theme.mono_font_family.clone())
            .text_size(rems(0.875))
            .text_color(ink)
            .bg(theme.popover.opacity(0.94))
            .px_1()
            .rounded_sm()
            .child(text.to_owned());
        self.elements.push(label.into_any_element());
    }

    fn mark(&mut self, row: CanvasRect, ink: Hsla) {
        if row.intersects(self.view.visible_bounds()) {
            self.elements
                .push(rect(row).bg(ink.opacity(0.13)).into_any_element());
        }
    }

    fn connections(&mut self) {
        let mut links = Vec::new();
        let mut seen = HashSet::new();
        let overlay = self.owner.symbols.state().overlay();
        // References может включать само определение. Его цвет не должен зависеть от порядка ответов.
        let definitions = overlay
            .visible_answers()
            .filter(|a| a.kind() == QueryKind::Definition);
        let others = overlay
            .visible_answers()
            .filter(|a| a.kind() != QueryKind::Definition);
        for answer in definitions.chain(others) {
            let symbol = answer.symbol();
            let file = symbol.id().file();
            let Some(origin) = self
                .view
                .code_card(file)
                .and_then(|c| c.at(symbol.offset()))
            else {
                continue;
            };
            let color = answer_color(answer.kind(), self.cx);
            for entry in answer.locations() {
                let SourceLocation::Workspace(location) = entry.location() else {
                    continue;
                };
                let offset = location.range().start();
                if !seen.insert((symbol.id(), location.file(), offset)) {
                    continue;
                }
                if let Some(link) = self.connection((origin, location), (answer.kind(), color)) {
                    links.push(link);
                }
            }
        }
        if !links.is_empty() {
            let paths = canvas(
                |_, _, _| (),
                move |bounds, (), window, _| {
                    for link in links {
                        link.paint(bounds.origin, window);
                    }
                },
            )
            .absolute()
            .size_full();
            self.elements.push(paths.into_any_element());
        }
    }

    fn connection(
        &mut self,
        (origin, location): (CanvasRect, &Location),
        (kind, color): (QueryKind, Hsla),
    ) -> Option<Link> {
        let offset = location.range().start();
        let card = self.view.code_card(location.file())?;
        let target = card.at(offset)?;
        if origin == target || !origin.union(target).intersects(self.view.visible_bounds()) {
            return None;
        }
        self.mark(target, color);
        if kind == QueryKind::Definition
            && let Some(block) = card.source().declaration(offset)
        {
            let bounds = card.outline(block, self.metrics);
            if bounds.intersects(self.view.visible_bounds()) {
                self.elements.push(
                    rect(bounds)
                        .border_1()
                        .border_color(color.opacity(0.7))
                        .bg(color.opacity(0.06))
                        .into_any_element(),
                );
            }
        }
        Some(Link {
            origin,
            target,
            color,
        })
    }
}

fn rect(bounds: CanvasRect) -> Div {
    div()
        .absolute()
        .left(px(bounds.origin().x()))
        .top(px(bounds.origin().y()))
        .w(px(bounds.width()))
        .h(px(bounds.height().max(1.0)))
}

struct Link {
    origin: CanvasRect,
    target: CanvasRect,
    color: Hsla,
}

impl Link {
    fn paint(&self, offset: Point<Pixels>, window: &mut Window) {
        let (start, end, bend) = if self.origin.right() <= self.target.origin().x() {
            (self.origin.right(), self.target.origin().x(), 1.)
        } else if self.target.right() <= self.origin.origin().x() {
            (self.origin.origin().x(), self.target.right(), -1.)
        } else {
            (self.origin.origin().x(), self.target.origin().x(), -1.)
        };
        let distance = (end - start).abs();
        let dx = px(bend * (distance * 0.5).max(28.));
        let from = offset + point(px(start), px(self.origin.center().y()));
        let to = offset + point(px(end), px(self.target.center().y()));
        let first = from + point(dx, px(0.));
        let last = to + point(if distance < 1. { dx } else { -dx }, px(0.));
        let mut path = PathBuilder::stroke(px(1.75));
        path.move_to(from);
        path.cubic_bezier_to(to, first, last);
        match path.build() {
            Ok(path) => window.paint_path(path, self.color.opacity(0.9)),
            Err(error) => tracing::warn!(%error, "не удалось нарисовать связь LSP"),
        }
        for center in [from, to] {
            let dot = Bounds::new(center - point(px(3.), px(3.)), size(px(6.), px(6.)));
            window.paint_quad(fill(dot, self.color).corner_radii(px(3.)));
        }
    }
}
