use std::ops::Range;

use codeview_graph::NodeId;
use codeview_model::{FileId, Location};
use gpui_kit::{Context, Entity, EventEmitter, Subscription, component::ActiveTheme, font, px};

use crate::canvas::{
    CanvasDelta, CanvasMode, CanvasRect, CanvasScene, CanvasView, CodeCard, CodeSide, DiffMode,
    SourceExcerpt, camera::FitArea, card_source, scene::folders,
};

#[cfg(test)]
mod diff_tests;

pub(super) struct Navigation {
    location: Location,
    highlight: Option<Highlight>,
    framing: Framing,
}

struct BaseNavigationUnavailable(Location);

impl EventEmitter<BaseNavigationUnavailable> for CanvasView {}

#[derive(Clone, Copy)]
enum Framing {
    Search,
    Answer,
    BaseAnswer,
    Lines { fit: bool },
    Symbol { fit: bool },
}

#[derive(Clone, Copy)]
pub(super) struct Highlight {
    pub(crate) row: usize,
    pub(crate) page: usize,
    start: usize,
    end: usize,
}

impl Highlight {
    fn resolve(source: &SourceExcerpt, location: &Location) -> Option<(Self, usize)> {
        let range = location.range();
        let row = source.reference_row(range)?;
        let start = range.start().get() as usize;
        let end = range.end().get() as usize;
        let page = source.page_for_byte(row, start)?;
        let last = codeview_model::TextRange::new(range.end(), range.end()).ok()?;
        let end_row = if let Some(end_row) = source.reference_row(last) {
            source.page_for_byte(end_row, end)?;
            end_row
        } else {
            // Проверенный диапазон может заканчиваться сразу за последним байтом.
            source.lines().len().checked_sub(1)?
        };
        let highlight = Self {
            row,
            page,
            start,
            end,
        };
        Some((highlight, end_row))
    }

    pub(crate) fn fragment(self, base: usize, len: usize) -> Option<Range<usize>> {
        let start = self.start.saturating_sub(base);
        let end = self.end.checked_sub(base)?.min(len);
        (start < end || (self.start == self.end && start == end)).then_some(start..end)
    }
}

impl CanvasView {
    fn defer_navigation(&mut self, location: &Location, framing: Framing) {
        self.navigation = Some(Navigation {
            location: location.clone(),
            highlight: None,
            framing,
        });
        let selection = self.state.selection_mut();
        if matches!(framing, Framing::Answer | Framing::BaseAnswer) {
            selection.replace_file_preserving_symbols(location.file().clone());
        } else {
            selection.replace_file(location.file().clone());
        }
    }

    /// Центрирует строку по вертикали. По горизонтали показывает весь файл, если он помещается.
    pub fn reveal_location(&mut self, location: &Location, cx: &mut Context<'_, Self>) {
        self.navigate((location, Framing::Search), cx);
    }

    /// Показывает место из ответа LSP и сохраняет выделение символов.
    pub fn reveal_answer_location(&mut self, location: &Location, cx: &mut Context<'_, Self>) {
        self.navigate((location, Framing::Answer), cx);
    }

    /// Показывает место из ответа для базовой версии или откладывает переход до готовности diff.
    /// Возвращает `false`, если цель недоступна уже при запросе.
    pub fn reveal_base_answer_location(
        &mut self,
        location: &Location,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        self.clear_navigation_highlight(cx);
        if self.mode() != CanvasMode::Graph {
            return false;
        }
        if !self.diff_visible() || self.diff_options().mode == DiffMode::Changes {
            let mut options = self.diff_options().clone();
            if options.mode == DiffMode::Changes {
                options.mode = DiffMode::Unified;
                self.set_diff_options(options, cx);
            }
            self.set_diff_visible(true, cx);
        }
        if !self.is_projecting() {
            return self.navigate_base(location, cx).is_some();
        }
        self.defer_navigation(location, Framing::BaseAnswer);
        cx.notify();
        true
    }

    /// Подписывает владельца на ошибки отложенного перехода к базовой версии.
    pub fn subscribe_base_navigation_failure<T: 'static>(
        canvas: &Entity<Self>,
        on_failure: impl Fn(&mut T, &Location, &mut Context<'_, T>) + 'static,
        cx: &mut Context<'_, T>,
    ) -> Subscription {
        cx.subscribe(
            canvas,
            move |owner, _, event: &BaseNavigationUnavailable, cx| {
                on_failure(owner, &event.0, cx);
            },
        )
    }

    fn navigate_base(&mut self, location: &Location, cx: &mut Context<'_, Self>) -> Option<()> {
        let file = location.file();
        let scene = self.scene.as_ref()?;
        if scene.diff_mode() == DiffMode::Changes {
            return None;
        }
        let current = scene.diff_source(file)?;
        let rows = scene.diff_rows(file)?;
        let source = rows.base().unwrap_or(current);
        let (highlight, _) = Highlight::resolve(source, location)?;
        if let Some(start) = rows.base_gap(highlight.row) {
            self.defer_navigation(location, Framing::BaseAnswer);
            self.expand_diff_gap((file.clone(), start), cx);
            return Some(());
        }
        self.select_navigation_file((file, true), cx);
        self.frame_search((location, highlight, CodeSide::Base), cx)?;
        self.navigation = Some(Navigation {
            location: location.clone(),
            highlight: Some(highlight),
            framing: Framing::BaseAnswer,
        });
        self.refresh(cx);
        Some(())
    }

    /// Центрирует карточку файла из заметки или вписывает её в видимую область.
    pub fn reveal_note_file(&mut self, (file, fit): (&FileId, bool), cx: &mut Context<'_, Self>) {
        self.navigation = None;
        self.select_navigation_file((file, false), cx);
        if let Some(bounds) = self.note_file_anchor(file) {
            self.frame_note(bounds, fit);
            self.refresh(cx);
        }
    }

    /// Показывает весь диапазон строк, а не только первую строку.
    pub fn reveal_note_lines(
        &mut self,
        (location, fit): (&Location, bool),
        cx: &mut Context<'_, Self>,
    ) {
        self.navigate((location, Framing::Lines { fit }), cx);
    }

    /// Показывает имя в месте объявления символа.
    pub fn reveal_note_symbol(
        &mut self,
        (location, fit): (&Location, bool),
        cx: &mut Context<'_, Self>,
    ) {
        self.navigate((location, Framing::Symbol { fit }), cx);
    }

    fn select_navigation_file(
        &mut self,
        (file, keep_symbols): (&FileId, bool),
        cx: &mut Context<'_, Self>,
    ) {
        for folder in folders(file) {
            self.state.expansion_mut().expand(folder);
        }
        let selection = self.state.selection_mut();
        if keep_symbols {
            selection.replace_file_preserving_symbols(file.clone());
        } else {
            selection.replace_node(NodeId::File(file.clone()));
        }
        self.refresh(cx);
    }

    fn frame_note(&mut self, bounds: CanvasRect, fit: bool) {
        let camera = self.state.camera_mut();
        if fit {
            let area = FitArea::new(self.viewport, self.workspace_file_width);
            camera.fit_in(bounds.to_world(camera), area);
        } else {
            let center = self.viewport.bounds().center();
            let target = bounds.center();
            camera.pan_by(CanvasDelta::new(
                center.x() - target.x(),
                center.y() - target.y(),
            ));
        }
    }

    fn navigate(&mut self, (location, framing): (&Location, Framing), cx: &mut Context<'_, Self>) {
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
                self.defer_navigation(location, framing);
                self.refresh(cx);
            }
            return;
        };
        let Some((highlight, end_row)) = Highlight::resolve(source, location) else {
            return;
        };
        if self.folded()
            && let Some(header) = scene
                .diff_rows(file)
                .and_then(|rows| rows.hiding_body(highlight.row, highlight.start))
        {
            self.defer_navigation(location, framing);
            self.toggle_body((file.clone(), header), cx);
            return;
        }
        if let Some(start) = scene.diff_rows(file).and_then(|rows| {
            rows.expanded_gap(highlight.row).or_else(|| match framing {
                Framing::Lines { .. } => rows.expanded_gap(end_row),
                _ => None,
            })
        }) {
            self.defer_navigation(location, framing);
            self.expand_diff_gap((file.clone(), start), cx);
            return;
        }
        self.select_navigation_file((file, matches!(framing, Framing::Answer)), cx);
        match framing {
            Framing::Search | Framing::Answer => {
                if self
                    .frame_search((location, highlight, CodeSide::Current), cx)
                    .is_none()
                {
                    return;
                }
            }
            Framing::BaseAnswer => return,
            Framing::Lines { fit } => {
                let Some(card) = self.code_card(file) else {
                    return;
                };
                self.frame_note(card.line(highlight.row).union(card.line(end_row)), fit);
            }
            Framing::Symbol { fit } => {
                let Some(bounds) = self.note_symbol_anchor(location, cx) else {
                    return;
                };
                self.frame_note(bounds, fit);
            }
        }
        self.navigation = Some(Navigation {
            location: location.clone(),
            highlight: Some(highlight),
            framing,
        });
        self.refresh(cx);
    }

    fn frame_search(
        &mut self,
        (location, highlight, side): (&Location, Highlight, CodeSide),
        cx: &Context<'_, Self>,
    ) -> Option<()> {
        let file = location.file();
        let node = NodeId::File(file.clone());
        let scene = self.scene.as_ref()?;
        let bounds = CanvasRect::from_world(scene.node(&node)?);
        let source = match side {
            CodeSide::Current => scene.source(file)?,
            CodeSide::Base => scene.diff_source(file)?.as_ref(),
        };
        let diff = scene.diff_rows(file);
        let card = CodeCard::new(source, bounds, 1.).with_diff(diff, scene.diff_mode());
        let row = match side {
            CodeSide::Current => card.at(location.range().start())?,
            CodeSide::Base => card.base_token(location.range(), 1.)?.0,
        };
        let camera = self.state.camera_mut();
        camera.fit_in(row, FitArea::new(self.viewport, self.workspace_file_width));
        let readable = f32::from(crate::canvas::node::SOURCE_GLYPH_THRESHOLD)
            / f32::from(cx.theme().mono_font_size);
        if camera.zoom() < readable {
            camera.zoom_at(self.viewport.bounds().center(), readable / camera.zoom());
        }
        let screen = bounds.to_screen(camera);
        if screen.width() > self.viewport.width() {
            let zoom = camera.zoom();
            let span = if diff.is_some() {
                let system = cx.text_system();
                let font = font(cx.theme().mono_font_family.clone());
                let font_size = px(f32::from(cx.theme().mono_font_size) * zoom);
                let column = card_source::glyph_width(system, (&font, font_size), '0');
                let screen_card =
                    CodeCard::new(source, screen, zoom).with_diff(diff, scene.diff_mode());
                let column = f32::from(column);
                let range = location.range();
                let token = match side {
                    CodeSide::Current => screen_card.token(range, column),
                    CodeSide::Base => screen_card
                        .base_token(range, column)
                        .and_then(|(_, token)| token),
                };
                token.map(|token| token.origin().x()..token.right())
            } else {
                card_source::match_span((source, highlight), (row.to_screen(camera), zoom), cx)
            };
            if let Some(delta) = span.and_then(|span| search_pan(span, self.viewport.width())) {
                camera.pan_by(delta);
            }
        }
        Some(())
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

    pub(super) fn highlight_for(&self, node: &NodeId) -> Option<Highlight> {
        self.diff_highlight_for(node)
            .and_then(|(side, highlight)| (side == CodeSide::Current).then_some(highlight))
    }

    pub(super) fn diff_highlight_for(&self, node: &NodeId) -> Option<(CodeSide, Highlight)> {
        let nav = self.navigation.as_ref()?;
        match node {
            NodeId::File(file) if nav.location.file() == file => {
                let side = if matches!(nav.framing, Framing::BaseAnswer) {
                    CodeSide::Base
                } else {
                    CodeSide::Current
                };
                Some((side, nav.highlight?))
            }
            _ => None,
        }
    }

    pub(super) fn has_pending_base_navigation(&self) -> bool {
        self.navigation.as_ref().is_some_and(|nav| {
            nav.highlight.is_none() && matches!(nav.framing, Framing::BaseAnswer)
        })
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
        let framing = nav.framing;
        if matches!(framing, Framing::BaseAnswer) {
            self.navigation = None;
            if self.navigate_base(&location, cx).is_some() {
                return true;
            }
            cx.emit(BaseNavigationUnavailable(location));
            return false;
        }
        self.navigate((&location, framing), cx);
        self.navigation.is_some()
    }

    pub(crate) fn publish_scene(&mut self, scene: CanvasScene, cx: &mut Context<'_, Self>) {
        let same_revision = scene.revision.is_some()
            && self.scene.as_ref().and_then(|s| s.revision) == scene.revision;
        if self
            .navigation
            .as_ref()
            .is_some_and(|nav| matches!(nav.framing, Framing::BaseAnswer))
        {
            // Снимок рабочего дерева не задаёт ревизию базовой стороны Git.
            self.navigation = None;
        }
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

fn search_pan(span: Range<f32>, width: f32) -> Option<CanvasDelta> {
    (span.start < 0. || span.end > width)
        .then(|| CanvasDelta::new(width.mul_add(0.5, -span.start.midpoint(span.end)), 0.))
}
