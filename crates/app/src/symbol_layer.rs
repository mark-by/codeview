use codeview_canvas::{
    CanvasMode, CanvasPoint, CanvasRect, CanvasTool, CanvasView, CodeBlock, CodeSide,
};
use codeview_lsp::QueryKind;
use codeview_model::{FileId, SourceLocation};
use codeview_symbols::SelectedSymbol;
use gpui_kit::{
    AnyElement, App, Div, Hsla, IntoElement, ParentElement, Styled, Window, component::ActiveTheme,
    div, px, rems,
};
use num_traits::AsPrimitive as _;

use super::{shell::CodeView, symbol_overlay::answer_color};

mod anchors;
pub(super) use anchors::Anchors;
use anchors::{Endpoint, Routes};

impl CodeView {
    pub(super) fn render_symbol_layer(&self, window: &Window, cx: &App) -> Vec<AnyElement> {
        let view = self.canvas.read(cx);
        self.symbol_anchors.reset();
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
        for symbol in selected
            .iter()
            .filter(|symbol| symbol.id().side() != codeview_model::SymbolSide::Base)
        {
            layer.selected(symbol);
        }
        if let Some((file, block)) = hover {
            let active = selected.iter().any(|symbol| {
                symbol.id().side() != codeview_model::SymbolSide::Base
                    && symbol.id().file() == file
                    && symbol.offset() == block.name_range().start()
            });
            if !active {
                layer.block((file, block), false);
            }
        }
        if !selected.is_empty() && view.state().filters().display().dependencies_visible() {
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
        }
    }

    fn block(&mut self, (file, block): (&FileId, &CodeBlock), selected: bool) {
        let Some(card) = self.view.code_card(file) else {
            return;
        };
        let miniature = self.metrics.1;
        let theme = self.cx.theme();
        let ink = if selected {
            theme.foreground
        } else {
            theme.info
        };
        let name = block.name_range();
        let row = card.at(name.start());
        let mut label = None;
        for bounds in card.outlines(block, self.metrics) {
            if !bounds.intersects(self.view.visible_bounds()) {
                continue;
            }
            self.push_outline(bounds, (ink, selected));
            if row.is_some_and(|line| line.intersects(bounds)) {
                label = Some(bounds);
            }
        }
        let Some(bounds) = label else { return };
        if selected && let Some(row) = row {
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

    fn push_outline(&mut self, bounds: CanvasRect, (ink, selected): (Hsla, bool)) {
        let miniature = self.metrics.1;
        let alpha = if selected { 0.11 } else { 0.07 };
        let frame = rect(bounds)
            .bg(ink.opacity(alpha))
            .border(px(if miniature { 1.5 } else { 0.5 }))
            .border_color(ink.opacity(if selected || miniature { 0.78 } else { 0.38 }));
        self.elements.push(frame.into_any_element());
    }

    fn label(&mut self, (origin, text): (CanvasPoint, &str), ink: Hsla) {
        let theme = self.cx.theme();
        let height = f32::from(self.window.rem_size()) * 1.25;
        let columns: f32 = text.chars().count().as_();
        let width = columns * self.metrics.0 / self.view.state().camera().zoom() + height;
        let x = origin.x();
        let mut y = height.mul_add(-0.5, origin.y());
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
        let mut routes = Routes::new(self.view, self.metrics);
        let overlay = self.owner.symbols.state().overlay();
        // Определение и точные вызовы имеют приоритет над повторными References.
        let display = self.view.state().filters().display();
        let mut answers: Vec<_> = overlay
            .visible_answers()
            .filter(|answer| self.owner.current_answer(answer))
            .filter(|answer| match answer.kind() {
                QueryKind::Callers
                | QueryKind::References
                | QueryKind::Descendants
                | QueryKind::Implementation => display.incoming(),
                QueryKind::Callees
                | QueryKind::Definition
                | QueryKind::TypeDefinition
                | QueryKind::Ancestors => display.outgoing(),
                _ => false,
            })
            .collect();
        answers.sort_by_key(|answer| match answer.kind() {
            QueryKind::Definition => 0,
            QueryKind::References => 2,
            _ => 1,
        });
        for answer in answers {
            let side = super::symbol_targets::code_side(answer.symbol().id());
            let Some(selected) = Endpoint::selected((answer.symbol(), side)) else {
                continue;
            };
            let kind = answer.kind();
            let color = if display.highlight_selected_connections() {
                answer_color(kind, self.cx)
            } else {
                self.cx.theme().muted_foreground
            };
            for entry in answer.locations() {
                if kind == QueryKind::Definition && side == CodeSide::Current {
                    self.definition((selected, entry.location()), color);
                }
                routes.add((selected, entry), (kind, color));
            }
        }
        if let Some(paths) = routes.layer(&self.owner.symbol_anchors) {
            self.elements.push(paths);
        }
    }

    fn definition(&mut self, (selected, target): (Endpoint<'_>, &SourceLocation), color: Hsla) {
        let SourceLocation::Workspace(location) = target else {
            return;
        };
        let offset = location.range().start();
        if (location.file(), offset) == (selected.file, selected.range.start()) {
            return;
        }
        let Some(card) = self.view.code_card(location.file()) else {
            return;
        };
        let Some(block) = card.source().declaration(offset) else {
            return;
        };
        for bounds in card.outlines(block, self.metrics) {
            if !bounds.intersects(self.view.visible_bounds()) {
                continue;
            }
            self.elements.push(
                rect(bounds)
                    .border_1()
                    .border_color(color.opacity(0.7))
                    .bg(color.opacity(0.06))
                    .into_any_element(),
            );
        }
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
