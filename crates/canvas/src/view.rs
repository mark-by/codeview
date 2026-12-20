use std::collections::BTreeMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use codeview_graph::NodeId;
use codeview_model::FileId;
use gpui_kit::component::{ActiveTheme, StyledExt as _, ThemeStyled as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, FocusHandle, InteractiveElement, IntoElement,
    KeyBinding, MouseButton, ParentElement, Render, SharedString, Styled, Task, Window, actions,
    div, px,
};

use crate::canvas::camera::FitArea;
use crate::canvas::card_source::{CodeTargetLayer, CodeTargets};
use crate::canvas::edge::EdgeView;
use crate::canvas::interaction::DragState;
use crate::canvas::node::{NodeLayers, render_node};
use crate::canvas::surface::CanvasSurface;
mod comparison;
mod note_anchor;
mod note_files;
use crate::canvas::{
    CanvasCommand, CanvasContent, CanvasMode, CanvasPoint, CanvasScene, CanvasState, CanvasTool,
    CodeRow, Selection, Viewport, graph_labels,
};

pub(super) const CANVAS_KEY_CONTEXT: &str = "CodeViewCanvas";

type SettingsControls = Box<dyn Fn(&CanvasView, &App) -> AnyElement>;

fn workspace_file_width(window: &Window) -> f32 {
    const PANEL_REMS: f32 = 18.0;
    // В узком окне оставляем холсту не меньше доли исходного окна (960 из 1536).
    const MAX_PANELS_SHARE: f32 = 3.0 / 8.0;
    let width = f32::from(window.viewport_size().width);
    let panels = 2.0 * PANEL_REMS * f32::from(window.rem_size());
    width - panels.min(width * MAX_PANELS_SHARE)
}

actions!(
    codeview_canvas,
    [
        /// Просит родительский view открыть quick settings.
        #[derive(Eq)]
        #[non_exhaustive]
        OpenQuickSettings
    ]
);

/// Состояние загрузки содержимого, не смешанное с retained-состоянием canvas.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum CanvasStatus {
    /// Workspace ещё не открыт.
    #[default]
    Empty,
    /// Источник читается, поэтому интерактивные команды временно недоступны.
    Loading,
    /// Подготовленный snapshot доступен для взаимодействия.
    Ready,
    /// Последняя подготовка scene завершилась ошибкой.
    Error,
}

/// GPUI-граница, владеющая независимым [`CanvasState`] и keyboard focus.
pub struct CanvasView {
    pub(crate) state: CanvasState,
    status: CanvasStatus,
    pub(crate) error: Option<SharedString>,
    pub(crate) scene: Option<CanvasScene>,
    pub(crate) viewport: Viewport,
    pub(crate) workspace_file_width: Option<f32>,
    pub(super) navigation: Option<crate::canvas::navigation::Navigation>,
    pub(super) drag: Option<DragState>,
    pub(crate) pointer: Option<CanvasPoint>,
    pub(super) focus_handle: FocusHandle,
    pub(super) shortcut_labels: BTreeMap<CanvasCommand, SharedString>,
    pub(super) code_targets: Option<CodeTargets>,
    pub(super) settings_controls: Option<SettingsControls>,
    lens: Option<crate::CanvasLens>,
    edge_view: Entity<EdgeView>,
    bundle_wait: Option<(crate::canvas::index::PendingBand, Task<()>)>,
    visibility_task: Option<Task<()>>,
    pending_visibility: Option<crate::CanvasVisibility>,
    note: Option<note_files::NoteProjection>,
    auto_fit: bool,
    diff_visible: bool,
    diff_options: crate::DiffOptions,
    folds: Option<crate::canvas::scene::ExpandedBodies>,
}

impl std::fmt::Debug for CanvasView {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("CanvasView")
            .field("state", &self.state)
            .field("status", &self.status)
            .finish_non_exhaustive()
    }
}

impl CanvasView {
    /// Создаёт view, регистрирует canvas как Tab stop и передаёт ему focus.
    pub fn new(window: &mut Window, cx: &mut Context<'_, Self>) -> Self {
        let focus_handle = cx.focus_handle().tab_stop(true);
        focus_handle.focus(window, cx);
        Self {
            state: CanvasState::default(),
            status: CanvasStatus::Empty,
            error: None,
            scene: None,
            viewport: Viewport::new(1024.0, 768.0),
            workspace_file_width: None,
            navigation: None,
            drag: None,
            pointer: None,
            focus_handle,
            shortcut_labels: BTreeMap::new(),
            code_targets: None,
            settings_controls: None,
            lens: None,
            edge_view: cx.new(|cx| EdgeView::new(cx)),
            bundle_wait: None,
            visibility_task: None,
            pending_visibility: None,
            note: None,
            auto_fit: true,
            diff_visible: false,
            diff_options: crate::DiffOptions::default(),
            folds: None,
        }
    }

    /// Меняет только окраску силуэтов, не пересчитывая сцену и камеру.
    pub fn set_lens(&mut self, lens: Option<crate::CanvasLens>, cx: &mut Context<'_, Self>) {
        if self.lens.is_some() || lens.is_some() {
            self.lens = lens;
            cx.notify();
        }
    }

    /// Возвращает готовую шкалу для легенды.
    pub const fn lens(&self) -> Option<&crate::CanvasLens> {
        self.lens.as_ref()
    }

    /// Проверяет, включены ли Git-метки на холсте.
    pub const fn diff_visible(&self) -> bool {
        self.diff_visible
    }

    /// Показывает объявления вместо тел функций в обычном режиме графа.
    pub const fn folded(&self) -> bool {
        self.folds.is_some()
    }

    /// Меняет представление файлов, не изменяя исходники и граф.
    pub fn set_folded(&mut self, folded: bool, cx: &mut Context<'_, Self>) {
        if self.folded() != folded {
            let fitted = self.is_fitted();
            self.folds = folded.then(BTreeMap::new);
            self.refresh_comparison(cx);
            self.auto_fit = fitted;
            cx.notify();
        }
    }

    pub(crate) fn toggle_body(&mut self, (file, logical): (FileId, usize), cx: &Context<'_, Self>) {
        if let Some(folds) = &mut self.folds {
            let expanded = folds.entry(file.clone()).or_default();
            if !expanded.insert(logical) {
                expanded.remove(&logical);
            }
            if let Some(scene) = &self.scene {
                let visibility = self
                    .pending_visibility
                    .as_ref()
                    .unwrap_or_else(|| scene.visibility())
                    .clone();
                self.auto_fit = false;
                self.prepare_anchored((visibility, Some((file, logical))), cx);
            }
        }
    }

    /// Сохраняет масштаб файла, который давали две прежние боковые панели.
    #[must_use]
    pub fn with_workspace_file_fit(mut self, window: &Window) -> Self {
        self.workspace_file_width = Some(workspace_file_width(window));
        self
    }

    /// Заменяет стандартные кнопки связей и настроек инструментами оболочки.
    #[must_use]
    pub fn with_settings_controls(
        mut self,
        controls: impl Fn(&Self, &App) -> AnyElement + 'static,
    ) -> Self {
        self.settings_controls = Some(Box::new(controls));
        self
    }

    /// Предоставляет интерактивные элементы для диапазонов видимых строк графа.
    /// Canvas позиционирует их по тем же глифам, которыми рисует исходник.
    #[must_use]
    pub fn with_code_targets(
        mut self,
        targets: impl Fn(&FileId, CodeRow<'_>, &App) -> Vec<(Range<usize>, AnyElement)> + 'static,
    ) -> Self {
        self.code_targets = Some(Rc::new(CodeTargetLayer::new(Box::new(targets))));
        self
    }

    /// Возвращает доменное состояние для inspector и команд.
    pub const fn state(&self) -> &CanvasState {
        &self.state
    }

    /// Возвращает доменное состояние; владелец вызывает `notify` или `refresh`.
    pub const fn state_mut(&mut self) -> &mut CanvasState {
        &mut self.state
    }

    /// Восстанавливает позу с действующим пределом зума и отключает автовписывание.
    /// Следующее обновление кадра применит позу.
    pub fn restore_camera(&mut self, camera: crate::Camera) {
        let anchor = self.viewport_center();
        let pose = (camera.offset(), camera.zoom());
        if self.state.camera_mut().restore_pose(pose, anchor) {
            self.auto_fit = false;
        }
    }

    /// Возвращает состояние холста без замены действующего предела зума.
    pub fn restore_checkpoint(&mut self, mut state: CanvasState) {
        state
            .camera_mut()
            .set_maximum_zoom(self.state.camera().maximum_zoom(), self.viewport_center());
        self.state = state;
    }

    /// Меняет выделение и сразу обновляет видимые узлы и связи.
    pub fn update_selection(
        &mut self,
        update: impl FnOnce(&mut Selection),
        cx: &mut Context<'_, Self>,
    ) {
        update(self.state.selection_mut());
        self.refresh(cx);
    }

    /// Возвращает состояние загрузки содержимого.
    pub const fn status(&self) -> CanvasStatus {
        self.status
    }

    /// Показывает, что холст ещё не опубликовал запрошенную проекцию.
    pub const fn is_projecting(&self) -> bool {
        self.pending_visibility.is_some()
    }

    /// Возвращает режим отображения текущей сцены.
    pub fn mode(&self) -> CanvasMode {
        self.scene
            .as_ref()
            .map_or_else(CanvasMode::default, CanvasScene::mode)
    }

    /// Меняет empty/loading/ready представление без пересоздания view.
    pub fn set_status(&mut self, status: CanvasStatus, cx: &mut Context<'_, Self>) {
        if status != CanvasStatus::Ready {
            self.navigation = None;
            self.clear_pointer();
            self.stop_waiting_for_bundles();
        }
        self.status = status;
        cx.notify();
    }

    /// Показывает ошибку вместо неактуального canvas.
    pub fn set_error(&mut self, message: impl Into<SharedString>, cx: &mut Context<'_, Self>) {
        self.navigation = None;
        self.clear_pointer();
        self.stop_waiting_for_bundles();
        self.error = Some(message.into());
        self.status = CanvasStatus::Error;
        cx.notify();
    }

    /// Устанавливает graph и уже загруженные source excerpts, затем вмещает содержимое.
    pub fn set_content(&mut self, content: CanvasContent, cx: &mut Context<'_, Self>) {
        self.visibility_task = None;
        self.pending_visibility = None;
        self.clear_pointer();
        let mut content = content.with_note_files(self.note_files());
        content.explanation = self.note_explanation();
        match CanvasScene::from_content(content, self.viewport) {
            Ok(mut scene) => {
                scene.set_mode(self.mode());
                self.status = CanvasStatus::Ready;
                self.error = None;
                self.publish_scene(scene, cx);
                if self.note_explanation().is_none()
                    && (self.comparison_options().is_some() || self.folded())
                {
                    self.refresh_comparison(cx);
                }
            }
            Err(error) => self.set_error(error.to_string(), cx),
        }
    }

    /// Меняет проекцию в фоне. Новое задание отменяет публикацию предыдущей раскладки.
    pub fn set_visibility(
        &mut self,
        visibility: crate::CanvasVisibility,
        cx: &mut Context<'_, Self>,
    ) {
        self.auto_fit = true;
        self.prepare_visibility(visibility, cx);
    }

    /// Применяет режим и видимость после восстановления состояния через `state_mut`.
    pub fn restore_view(
        &mut self,
        (visibility, mode): (crate::CanvasVisibility, CanvasMode),
        cx: &mut Context<'_, Self>,
    ) {
        self.navigation = None;
        self.clear_pointer();
        self.auto_fit = false;
        if let Some(scene) = &mut self.scene {
            scene.set_mode(mode);
        }
        self.prepare_visibility(visibility, cx);
    }

    /// Возвращает загруженный исходник для поиска символов, даже если код скрыт.
    pub fn source_excerpt(&self, file: &FileId) -> Option<&crate::SourceExcerpt> {
        self.scene.as_ref()?.source_excerpt(file)
    }

    fn prepare_visibility(&mut self, visibility: crate::CanvasVisibility, cx: &Context<'_, Self>) {
        self.prepare_anchored((visibility, None), cx);
    }

    fn prepare_anchored(
        &mut self,
        (visibility, anchor): (crate::CanvasVisibility, Option<(FileId, usize)>),
        cx: &Context<'_, Self>,
    ) {
        let Some(scene) = self.scene.as_ref() else {
            return;
        };
        self.pending_visibility = Some(visibility.clone());
        let mut content = scene
            .content()
            .with_visibility(visibility)
            .with_note_files(self.note_files())
            .with_comparison(self.comparison_options());
        content.folds.clone_from(&self.folds);
        content.explanation = self.note_explanation();
        let mode = scene.mode();
        let viewport = self.viewport;
        let mut state = CanvasState::default();
        *state.expansion_mut() = self.state.expansion().clone();
        *state.filters_mut() = *self.state.filters();
        self.visibility_task = Some(cx.spawn(async move |view, cx| {
            let result = cx
                .background_spawn(
                    async move { CanvasScene::prepare(content, (mode, state), viewport) },
                )
                .await;
            if let Err(error) = view.update(cx, |view, cx| {
                view.pending_visibility = None;
                match result {
                    Ok(mut prepared) => {
                        prepared.set_mode(view.mode());
                        view.clear_pointer();
                        let position = |view: &Self| {
                            let (file, row) = anchor.as_ref()?;
                            Some(view.code_card(file)?.line(*row).origin())
                        };
                        let before = position(view);
                        view.scene = Some(prepared);
                        if let (Some(a), Some(b)) = (before, position(view)) {
                            view.state
                                .camera_mut()
                                .pan_by(crate::CanvasDelta::new(a.x() - b.x(), a.y() - b.y()));
                        }
                        if view.has_pending_base_navigation() {
                            view.auto_fit = false;
                        }
                        if view.auto_fit {
                            view.fit_all(cx);
                        } else if !view.replay_pending_navigation(cx) {
                            view.refresh(cx);
                        }
                    }
                    Err(error) => view.set_error(error.to_string(), cx),
                }
            }) {
                tracing::debug!(%error, "Окно закрыто до обновления дерева");
            }
        }));
    }

    /// Переключает graph/tree map без изменения исходного graph.
    pub fn set_mode(&mut self, mode: CanvasMode, cx: &mut Context<'_, Self>) {
        if self.mode() != mode {
            self.clear_pointer();
        }
        if let Some(scene) = &mut self.scene {
            scene.set_mode(mode);
            self.fit_all(cx);
        }
    }

    /// Возвращает последний кадр для инспекции и downstream layout scheduling.
    pub fn snapshot(&self) -> Option<&Arc<crate::RenderSnapshot>> {
        self.scene.as_ref().map(CanvasScene::snapshot)
    }

    /// Показывает выбранный узел по мировой геометрии, даже за пределами viewport.
    pub fn reveal(&mut self, node: &NodeId, cx: &mut Context<'_, Self>) {
        self.navigation = None;
        self.state.selection_mut().replace_node(node.clone());
        self.refresh(cx);
        self.fit_node(node, cx);
    }

    pub(super) fn fit_node(&mut self, node: &NodeId, cx: &mut Context<'_, Self>) {
        if let Some(bounds) = self.scene.as_ref().and_then(|scene| scene.node(node)) {
            let width_limit = match self.mode() {
                CanvasMode::Graph => self
                    .workspace_file_width
                    .filter(|_| node.try_file().is_ok()),
                CanvasMode::TreeMap => None,
            };
            let content = crate::CanvasRect::from_world(bounds);
            let area = FitArea::new(self.viewport, width_limit);
            self.state.camera_mut().fit_in(content, area);
            self.refresh(cx);
        }
    }

    /// Следует ли сохранять общий план при изменении сцены или размера окна.
    pub fn is_fitted(&self) -> bool {
        if !self.auto_fit {
            return false;
        }
        let Some(snapshot) = self.snapshot() else {
            return false;
        };
        let mut fitted = *self.state.camera();
        fitted.fit_to(snapshot.content(), self.viewport) && &fitted == self.state.camera()
    }

    /// Возвращает якорь для центрированного зума в координатах холста.
    pub fn viewport_center(&self) -> CanvasPoint {
        self.viewport.bounds().center()
    }

    /// Ограничивает масштаб холста относительно исходного размера текста кода.
    pub fn set_maximum_code_zoom(&mut self, maximum: f32, cx: &mut Context<'_, Self>) {
        let anchor = self.viewport_center();
        let keep_fit = self.is_fitted();
        if self.state.camera_mut().set_maximum_zoom(maximum, anchor) {
            if keep_fit && let Some(scene) = &self.scene {
                self.state
                    .camera_mut()
                    .fit_to(scene.snapshot().content(), self.viewport);
            }
            self.refresh(cx);
        }
    }

    /// Применяет фильтры линий и подписей без изменения раскладки.
    pub fn set_display_filters(
        &mut self,
        filters: crate::DisplayFilters,
        cx: &mut Context<'_, Self>,
    ) {
        if self.state.filters().display() != &filters {
            *self.state.filters_mut().display_mut() = filters;
            self.refresh(cx);
        }
    }

    /// Пересчитывает состав узлов при переключении фильтра файлов с кодом.
    pub fn set_code_files_only(&mut self, enabled: bool, cx: &mut Context<'_, Self>) {
        let layout = self.state.filters_mut().layout_mut();
        if layout.code_files_only() != enabled {
            layout.set_code_files_only(enabled);
            if let Some(scene) = &self.scene {
                let visibility = self
                    .pending_visibility
                    .clone()
                    .unwrap_or_else(|| scene.visibility().clone());
                self.set_visibility(visibility, cx);
            }
            cx.notify();
        }
    }

    /// Меняет только видимость dependencies, сохраняя layout и projection.
    pub fn set_dependencies_visible(&mut self, visible: bool, cx: &mut Context<'_, Self>) {
        self.state
            .filters_mut()
            .display_mut()
            .set_dependencies_visible(visible);
        self.refresh(cx);
    }

    /// Обновляет лимит обычных связей без изменения layout или projection.
    pub fn set_ordinary_edge_limit(&mut self, limit: usize, cx: &mut Context<'_, Self>) {
        let display = self.state.filters_mut().display_mut();
        let previous = display.ordinary_edge_limit();
        display.set_ordinary_edge_limit(limit);
        if display.ordinary_edge_limit() != previous {
            self.refresh(cx);
        }
    }

    pub(super) fn set_tool(&mut self, tool: CanvasTool, cx: &mut Context<'_, Self>) {
        self.state.set_tool(tool);
        cx.notify();
    }

    pub(super) fn zoom(&mut self, factor: f32, cx: &mut Context<'_, Self>) {
        let anchor = self.viewport_center();
        if self.state.camera_mut().zoom_at(anchor, factor) {
            self.refresh(cx);
        }
    }

    pub(crate) fn resize_viewport(&mut self, viewport: Viewport, cx: &mut Context<'_, Self>) {
        if self.viewport != viewport {
            let keep_fit = self.is_fitted();
            self.viewport = viewport;
            if keep_fit && let Some(scene) = &self.scene {
                self.state
                    .camera_mut()
                    .fit_to(scene.snapshot().content(), viewport);
            }
            self.refresh(cx);
        }
    }

    pub(crate) fn prepare_frame(&mut self, cx: &mut Context<'_, Self>) {
        let Some(scene) = &mut self.scene else {
            return;
        };
        match scene.refresh(&self.state, self.viewport) {
            Ok(()) => {
                let snapshot = scene.snapshot();
                self.edge_view
                    .update(cx, |view, cx| view.set_snapshot(snapshot, cx));
                let pending = snapshot.pending_band.clone();
                self.await_bundles(pending, cx);
                self.status = CanvasStatus::Ready;
                self.error = None;
            }
            Err(error) => {
                self.clear_pointer();
                self.error = Some(error.to_string().into());
                self.status = CanvasStatus::Error;
            }
        }
    }

    fn await_bundles(
        &mut self,
        pending: Option<crate::canvas::index::PendingBand>,
        cx: &Context<'_, Self>,
    ) {
        let Some(pending) = pending else {
            self.bundle_wait = None;
            return;
        };
        if self
            .bundle_wait
            .as_ref()
            .is_some_and(|(current, _)| current.ptr_eq(&pending))
        {
            return;
        }
        let signal = pending.clone();
        let task = cx.spawn(async move |view, cx| {
            if signal.await.is_ok()
                && let Err(error) = view.update(cx, Self::refresh)
            {
                tracing::trace!(%error, "canvas закрыт до публикации связей");
            }
        });
        self.bundle_wait = Some((pending, task));
    }

    fn stop_waiting_for_bundles(&mut self) {
        self.bundle_wait = None;
        if let Some(snapshot) = self.snapshot() {
            snapshot.edge_index.cancel_bundles();
        }
    }

    pub(crate) fn refresh(&mut self, cx: &mut Context<'_, Self>) {
        self.update_hovered_file();
        self.prepare_frame(cx);
        cx.notify();
    }

    /// Вмещает всю сцену после изменения раскрытия папок.
    pub fn fit_all(&mut self, cx: &mut Context<'_, Self>) {
        self.auto_fit = true;
        self.navigation = None;
        self.state.selection_mut().clear();
        self.state.camera_mut().fit();
        self.refresh(cx);
        if let Some(scene) = &self.scene {
            self.state
                .camera_mut()
                .fit_to(scene.snapshot().content(), self.viewport);
        }
        self.refresh(cx);
    }

    fn render_scene(&self, window: &Window, cx: &Context<'_, Self>) -> Option<impl IntoElement> {
        if self.status != CanvasStatus::Ready {
            return None;
        }
        let scene = self.scene.as_ref()?;
        let snapshot = Arc::clone(scene.snapshot());
        let diff_visible = self.diff_visible && scene.explanation().is_none();
        if let Some(targets) = &self.code_targets {
            targets.begin_frame();
        }
        let is_backplate = |node: &crate::RenderNode| {
            node.graph_zoom.is_some()
                && matches!(node.id(), NodeId::Folder(_))
                && !node.is_collapsed()
        };
        let content = div()
            .size_full()
            .relative()
            .children(
                snapshot
                    .nodes()
                    .iter()
                    .filter(|node| is_backplate(node))
                    .map(|node| {
                        render_node(
                            node,
                            NodeLayers {
                                diff_visible,
                                highlight_changes: self.diff_options.highlight,
                                ..NodeLayers::default()
                            },
                            cx,
                        )
                    }),
            )
            .child(self.edge_view.clone())
            .children(
                snapshot
                    .nodes()
                    .iter()
                    .filter(|node| !is_backplate(node))
                    .map(|node| {
                        let layers = NodeLayers {
                            targets: self.code_targets.as_ref(),
                            highlight: self.highlight_for(node.id()),
                            diff_visible,
                            highlight_changes: self.diff_options.highlight,
                            comparison: self.comparison_paint(node, cx),
                            lens: self.lens.as_ref(),
                        };
                        render_node(node, layers, cx)
                    }),
            )
            .children(graph_labels::render(self, window, cx))
            .when_some(self.box_area(), |element, area| {
                element.child(
                    div()
                        .absolute()
                        .left(px(area.origin().x()))
                        .top(px(area.origin().y()))
                        .w(px(area.width()))
                        .h(px(area.height()))
                        .border_1()
                        .border_color(cx.theme().primary)
                        .bg(cx.theme().selection.opacity(0.25)),
                )
            });
        Some(CanvasSurface::new(content.into_any_element(), self, cx))
    }
}

impl Render for CanvasView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        if let Some(width) = &mut self.workspace_file_width {
            *width = workspace_file_width(window);
        }
        let focus_handle = self.focus_handle.clone();
        let is_focused = self.focus_handle.is_focused(window);
        div()
            .track_focus(&self.focus_handle)
            .key_context(CANVAS_KEY_CONTEXT)
            .on_action(cx.listener(|view, command: &CanvasCommand, _, cx| {
                view.run_command(*command, cx);
            }))
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                if !window.default_prevented() {
                    focus_handle.focus(window, cx);
                }
            })
            .relative()
            .v_flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .when(is_focused, |element| element.focus_ring_style(window, cx))
            .when(self.status != CanvasStatus::Ready, |element| {
                element.child(self.render_status(cx))
            })
            .when_some(self.render_scene(window, cx), |element, scene| {
                element.child(scene)
            })
            .child(self.render_controls(cx))
    }
}

/// Регистрирует keyboard commands canvas до создания окна.
pub fn bind_keys(cx: &mut App) {
    cx.bind_keys(
        CanvasCommand::ALL.map(|command| {
            KeyBinding::new(command.default_key(), command, Some(CANVAS_KEY_CONTEXT))
        }),
    );
}
