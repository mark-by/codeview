use std::sync::Arc;

use codeview_graph::NodeId;
use codeview_model::FileId;
use gpui_kit::Context;

use crate::canvas::{CanvasView, DiffMode, DiffOptions, RenderNode, diff_paint::DiffPaint};

impl CanvasView {
    /// Возвращает исходный текст базовой стороны сравнения.
    pub fn base_document(&self, file: &FileId) -> Option<&str> {
        self.scene.as_ref()?.diff_source(file)?.base_document()
    }

    /// Возвращает исходные строки базовой стороны активной карточки.
    pub fn base_source_excerpt(&self, file: &FileId) -> Option<&crate::SourceExcerpt> {
        let scene = self.scene.as_ref()?;
        if scene.diff_mode() == DiffMode::Changes {
            return None;
        }
        let rows = scene.diff_rows(file)?;
        rows.base().or_else(|| scene.source(file))
    }

    /// Показывает удаление, которому не соответствует строка рабочей версии.
    pub fn reveal_deletion(
        &mut self,
        (file, old): (&FileId, usize),
        cx: &mut Context<'_, Self>,
    ) -> bool {
        let Some(rows) = self.scene.as_ref().and_then(|scene| scene.diff_rows(file)) else {
            return false;
        };
        let Some(display) = rows.rows().iter().position(|row| match row {
            crate::DiffRow::Code { left, right } => left
                .as_ref()
                .or(right.as_ref())
                .is_some_and(|cell| cell.old == Some(old)),
            _ => false,
        }) else {
            return false;
        };
        let node = NodeId::File(file.clone());
        for folder in crate::canvas::scene::folders(file) {
            self.state.expansion_mut().expand(folder);
        }
        self.navigation = None;
        self.state.selection_mut().replace_node(node.clone());
        self.refresh(cx);
        let Some(rect) = self.scene.as_ref().and_then(|scene| scene.node(&node)) else {
            return false;
        };
        let camera = self.state.camera_mut();
        let bounds = crate::CanvasRect::from_layout(rect, camera);
        let y = crate::canvas::card_source::edit_row_center(display)
            .mul_add(camera.zoom(), bounds.origin().y());
        let width = if self.diff_options.mode == DiffMode::Split {
            bounds.width() * 0.5
        } else {
            bounds.width()
        };
        let dx = (self.viewport.width() - width).mul_add(0.5, -bounds.origin().x());
        let dy = self.viewport.height().mul_add(0.5, -y);
        camera.pan_by(crate::CanvasDelta::new(dx, dy));
        self.refresh(cx);
        true
    }

    /// Переключает разметку всех карточек. Обычный Changes не меняет размеры.
    pub fn set_diff_visible(&mut self, enabled: bool, cx: &mut Context<'_, Self>) {
        if self.diff_visible == enabled {
            return;
        }
        self.diff_visible = enabled;
        if self.diff_options.mode != DiffMode::Changes || self.diff_options.collapse {
            self.refresh_comparison(cx);
        }
        cx.notify();
    }

    /// Настройки общие для всех файлов, включая временно скрытые.
    pub const fn diff_options(&self) -> &DiffOptions {
        &self.diff_options
    }

    /// Отменяет предыдущую подготовку строк при быстром переключении режимов.
    pub fn set_diff_options(&mut self, options: DiffOptions, cx: &mut Context<'_, Self>) {
        if options != self.diff_options {
            let previous = self.comparison_options();
            self.diff_options = options;
            if previous != self.comparison_options() {
                self.refresh_comparison(cx);
            }
            cx.notify();
        }
    }

    pub(crate) fn expand_diff_gap(&mut self, gap: (FileId, usize), cx: &Context<'_, Self>) {
        if self.diff_visible && self.diff_options.collapse && self.diff_options.expanded.insert(gap)
        {
            self.refresh_comparison(cx);
        }
    }

    pub(super) fn comparison_options(&self) -> Option<DiffOptions> {
        let options = &self.diff_options;
        (self.diff_visible && (options.collapse || options.mode != DiffMode::Changes))
            .then(|| options.clone())
    }

    pub(super) fn refresh_comparison(&mut self, cx: &Context<'_, Self>) {
        if let Some(scene) = &self.scene {
            let visibility = self
                .pending_visibility
                .as_ref()
                .unwrap_or_else(|| scene.visibility())
                .clone();
            self.auto_fit = false;
            self.prepare_visibility(visibility, cx);
        }
    }

    pub(super) fn comparison_paint(
        &self,
        node: &RenderNode,
        cx: &Context<'_, Self>,
    ) -> Option<DiffPaint> {
        let NodeId::File(file) = node.id() else {
            return None;
        };
        let scene = self.scene.as_ref()?;
        let rows = scene.diff_layer(file)?;
        Some(DiffPaint {
            file: file.clone(),
            rows: Arc::clone(rows),
            source: Arc::clone(scene.diff_source(file)?),
            targets: self.code_targets.clone(),
            mode: scene.diff_mode(),
            zoom: node.graph_zoom?,
            strips: false,
            highlight: self.diff_options.highlight,
            explanation: scene.explanation().is_some(),
            owner: cx.weak_entity(),
            navigation: self.diff_highlight_for(node.id()),
        })
    }
}
