use std::ops::Range;

use codeview_graph::NodeId;
use codeview_model::Location;
use gpui_kit::{Context, component::ActiveTheme, font};

use crate::{
    CanvasDelta, CanvasMode, CanvasRect, CanvasScene, CanvasView, CodeCard, SourceExcerpt,
    camera::FitArea, card_source, scene::folders,
};

#[cfg(test)]
mod diff_tests;

pub(crate) struct Navigation {
    location: Location,
    highlight: Option<Highlight>,
}

#[derive(Clone, Copy)]
pub(crate) struct Highlight {
    pub(crate) row: usize,
    pub(crate) page: usize,
    start: usize,
    end: usize,
}

impl Highlight {
    fn resolve(source: &SourceExcerpt, location: &Location) -> Option<Self> {
        let range = location.range();
        let row = source.reference_row(range)?;
        let start = range.start().get() as usize;
        let end = range.end().get() as usize;
        let page = source.page_for_byte(row, start)?;
        let last = codeview_model::TextRange::new(range.end(), range.end()).ok()?;
        if let Some(end_row) = source.reference_row(last) {
            source.page_for_byte(end_row, end)?;
        }
        Some(Self {
            row,
            page,
            start,
            end,
        })
    }

    pub(crate) fn fragment(self, base: usize, len: usize) -> Option<Range<usize>> {
        let start = self.start.saturating_sub(base);
        let end = self.end.checked_sub(base)?.min(len);
        (start < end || (self.start == self.end && start == end)).then_some(start..end)
    }
}

impl CanvasView {
    fn defer_navigation(&mut self, location: &Location) {
        self.navigation = Some(Navigation {
            location: location.clone(),
            highlight: None,
        });
        self.state
            .selection_mut()
            .replace_file(location.file().clone());
    }

    /// Центрирует строку по вертикали. По горизонтали показывает весь файл, если он помещается.
    pub fn reveal_location(&mut self, location: &Location, cx: &mut Context<'_, Self>) {
        self.clear_navigation_highlight(cx);
        let Some(scene) = self
            .scene
            .as_ref()
            .filter(|s| s.mode() == CanvasMode::Graph)
        else {
            return;
        };
        let file = location.file();
        let Some(source) = scene.source(file) else {
            if scene.revision.is_some() {
                self.defer_navigation(location);
                self.refresh(cx);
            }
            return;
        };
        let Some(highlight) = Highlight::resolve(source, location) else {
            return;
        };
        if let Some(start) = scene
            .diff_rows(file)
            .and_then(|rows| rows.expanded_gap(highlight.row))
        {
            self.defer_navigation(location);
            self.expand_diff_gap((file.clone(), start), cx);
            return;
        }
        let node = NodeId::File(file.clone());
        for folder in folders(file) {
            self.state.expansion_mut().expand(folder);
        }
        self.state.selection_mut().replace_node(node.clone());
        self.refresh(cx);
        let Some(scene) = &self.scene else { return };
        let (Some(rect), Some(source)) = (scene.node(&node), scene.source(file)) else {
            return;
        };
        let bounds = CanvasRect::from_world(rect);
        let diff = scene.diff_rows(file);
        let card = CodeCard::new(source, bounds, 1.).with_diff(diff, scene.diff_mode());
        let Some(row) = card.at(location.range().start()) else {
            return;
        };
        let camera = self.state.camera_mut();
        camera.fit_in(row, FitArea::new(self.viewport, self.workspace_file_width));
        let readable = crate::node::SOURCE_GLYPH_THRESHOLD / cx.theme().mono_font_size;
        if camera.zoom() < readable {
            camera.zoom_at(self.viewport.bounds().center(), readable / camera.zoom());
        }
        let screen = bounds.to_screen(camera);
        if screen.width() > self.viewport.width() {
            let zoom = camera.zoom();
            let span = if diff.is_some() {
                let system = cx.text_system();
                let font = font(cx.theme().mono_font_family.clone());
                let size = cx.theme().mono_font_size * zoom;
                let column = system
                    .advance(system.resolve_font(&font), size, '0')
                    .map_or(size * 0.6, |advance| advance.width);
                CodeCard::new(source, screen, zoom)
                    .with_diff(diff, scene.diff_mode())
                    .token(location.range(), f32::from(column))
                    .map(|token| token.origin().x()..token.right())
            } else {
                card_source::match_span((source, highlight), (screen, zoom), cx)
            };
            if let Some(span) = span
                && (span.start < 0. || span.end > self.viewport.width())
            {
                let center = span.start.midpoint(span.end);
                camera.pan_by(CanvasDelta::new(self.viewport.width() * 0.5 - center, 0.));
            }
        }
        self.navigation = Some(Navigation {
            location: location.clone(),
            highlight: Some(highlight),
        });
        self.refresh(cx);
    }

    /// Снимает подсветку и отменяет ожидающий переход без изменения камеры.
    pub fn clear_navigation_highlight(&mut self, cx: &mut Context<'_, Self>) {
        if self.navigation.take().is_some() {
            cx.notify();
        }
    }

    /// Указанный диапазон уже показан, поэтому камера принадлежит пользователю.
    pub fn has_navigation_highlight(&self) -> bool {
        self.navigation
            .as_ref()
            .is_some_and(|nav| nav.highlight.is_some())
    }

    pub(crate) fn highlight_for(&self, node: &NodeId) -> Option<Highlight> {
        let nav = self.navigation.as_ref()?;
        match node {
            NodeId::File(file) if nav.location.file() == file => nav.highlight,
            _ => None,
        }
    }

    pub(crate) fn replay_pending_navigation(&mut self, cx: &mut Context<'_, Self>) -> bool {
        let Some(nav) = self
            .navigation
            .as_ref()
            .filter(|nav| nav.highlight.is_none())
        else {
            return false;
        };
        let location = nav.location.clone();
        self.reveal_location(&location, cx);
        self.navigation.is_some()
    }

    pub(crate) fn publish_scene(&mut self, scene: CanvasScene, cx: &mut Context<'_, Self>) {
        let same_revision = scene.revision.is_some()
            && self.scene.as_ref().and_then(|s| s.revision) == scene.revision;
        self.scene = Some(scene);
        if same_revision {
            if self.has_navigation_highlight() {
                self.refresh(cx);
                return;
            }
            if self.replay_pending_navigation(cx) {
                return;
            }
        }
        self.fit_all(cx);
    }
}
