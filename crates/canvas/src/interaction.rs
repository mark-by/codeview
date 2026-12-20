use codeview_graph::{FolderId, NodeId};
use codeview_model::FileId;
use gpui_kit::{
    App, Context, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, Point, ScrollEvent, Window, px,
};

use crate::{Camera, CanvasDelta, CanvasPoint, CanvasRect, CanvasStatus, CanvasTool, CanvasView};

#[derive(Debug, Clone, Copy)]
pub(super) enum DragState {
    Context {
        start: CanvasPoint,
        position: Point<Pixels>,
    },
    Pan {
        last: CanvasPoint,
        middle_button: bool,
    },
    Box {
        start: CanvasPoint,
        current: CanvasPoint,
    },
}

impl DragState {
    pub(super) const fn pans_with_middle_button(self) -> bool {
        matches!(
            self,
            Self::Pan {
                middle_button: true,
                ..
            }
        )
    }
}

pub(super) enum NodePress {
    Activate(NodeId),
    Toggle(NodeId),
    Select(NodeId),
}

impl NodePress {
    pub(crate) fn new(node: NodeId, event: &MouseDownEvent, cx: &App) -> Self {
        if event.click_count > 1 {
            Self::Activate(node)
        } else if event.modifiers.secondary(cx) {
            Self::Toggle(node)
        } else {
            Self::Select(node)
        }
    }
}

impl CanvasView {
    pub(crate) fn clear_pointer(&mut self) {
        self.drag = None;
        self.pointer = None;
        self.state.set_hovered_file(None);
    }

    pub(crate) fn update_hovered_file(&mut self) {
        let file = self
            .pointer
            .filter(|&point| self.viewport.bounds().contains(point))
            .and_then(|point| self.scene.as_ref()?.file_at(point, &self.state));
        self.state.set_hovered_file(file);
    }

    pub(crate) fn hover_pointer(
        &mut self,
        (point, window): (Option<CanvasPoint>, &mut Window),
        cx: &mut Context<'_, Self>,
    ) {
        let file = point
            .and_then(|point| self.scene.as_ref()?.snapshot().hit_test(point))
            .and_then(NodeId::file);
        let changed_file = self.state.set_hovered_file(file);
        if changed_file {
            self.prepare_frame(cx);
            // Строки импортов меняются вместе со snapshot, но hover не сохраняет вид.
            window.refresh();
        } else if self.state.hovered_file().is_some() && self.pointer != point {
            let metrics = self.block_metrics(window, cx);
            if self.hovered_block(metrics) != point.and_then(|p| self.block_at(p, metrics)) {
                window.refresh();
            }
        }
        self.pointer = point;
    }

    pub(crate) fn pointer_down(
        &mut self,
        (point, event, window): (CanvasPoint, &MouseDownEvent, &Window),
        cx: &mut Context<'_, Self>,
    ) {
        if self.status() != CanvasStatus::Ready {
            return;
        }
        if event.button == MouseButton::Right {
            self.drag = Some(DragState::Context {
                start: point,
                position: event.position,
            });
            return;
        }
        let middle_button = event.button == MouseButton::Middle;
        if middle_button || self.state.tool() == CanvasTool::Move {
            self.drag = Some(DragState::Pan {
                last: point,
                middle_button,
            });
            return;
        }
        if event.button == MouseButton::Left {
            self.select_at((point, event, window), cx);
        }
    }

    fn select_at(
        &mut self,
        (point, event, window): (CanvasPoint, &MouseDownEvent, &Window),
        cx: &mut Context<'_, Self>,
    ) {
        if event.click_count == 1
            && !event.modifiers.secondary(cx)
            && let Some((file, block)) = self.block_at(point, self.block_metrics(window, cx))
        {
            cx.emit(crate::BlockPressed::new(file, block, event.modifiers.shift));
            return;
        }
        if event.modifiers.shift {
            self.drag = Some(DragState::Box {
                start: point,
                current: point,
            });
            if let Some(NodeId::File(target)) = self
                .scene
                .as_ref()
                .and_then(|scene| scene.snapshot().hit_test(point))
                .cloned()
            {
                self.select_file_range(target);
            }
            self.refresh(cx);
            return;
        }
        let Some(node) = self
            .scene
            .as_ref()
            .and_then(|scene| scene.snapshot().hit_test(point))
            .cloned()
        else {
            self.state.selection_mut().clear();
            self.refresh(cx);
            return;
        };
        self.press_node(NodePress::new(node, event, cx), cx);
    }

    pub(super) fn press_node(&mut self, press: NodePress, cx: &mut Context<'_, Self>) {
        match press {
            NodePress::Activate(node) => return self.activate(node, cx),
            NodePress::Toggle(node) => self.state.selection_mut().toggle_node(node),
            NodePress::Select(node) => self.state.selection_mut().replace_node(node),
        }
        self.refresh(cx);
    }

    pub(crate) fn pointer_move(
        &mut self,
        (point, pressed): (CanvasPoint, Option<MouseButton>),
        cx: &mut Context<'_, Self>,
    ) -> bool {
        if pressed.is_none() {
            self.drag = None;
            return false;
        }
        let Some(drag) = self.drag else {
            return false;
        };
        match drag {
            DragState::Context { .. } => return true,
            DragState::Pan {
                last,
                middle_button,
            } => {
                if middle_button && pressed != Some(MouseButton::Middle) {
                    return false;
                }
                self.drag = Some(DragState::Pan {
                    last: point,
                    middle_button,
                });
                self.state
                    .camera_mut()
                    .pan_by(CanvasDelta::new(point.x() - last.x(), point.y() - last.y()));
            }
            DragState::Box { start, .. } => {
                self.drag = Some(DragState::Box {
                    start,
                    current: point,
                });
                if let Some(scene) = &self.scene {
                    let nodes = scene.snapshot().nodes_in(CanvasRect::between(start, point));
                    self.state.selection_mut().replace_nodes(nodes);
                }
            }
        }
        self.refresh(cx);
        true
    }

    pub(crate) fn pointer_up(
        &mut self,
        (event, window): (&MouseUpEvent, &Window),
        cx: &mut Context<'_, Self>,
    ) -> bool {
        let middle_button = event.button == MouseButton::Middle;
        if self.drag.is_some_and(DragState::pans_with_middle_button) != middle_button {
            return false;
        }
        let Some(drag) = self.drag.take() else {
            return false;
        };
        if let DragState::Context { start, position } = drag
            && event.button == MouseButton::Right
            && event.position == position
        {
            cx.emit(self.context_request((start, position), (window, cx)));
        }
        true
    }

    pub(crate) fn scroll(
        &mut self,
        (point, event, window): (CanvasPoint, &ScrollEvent, &Window),
        cx: &mut Context<'_, Self>,
    ) {
        if self.status() != CanvasStatus::Ready {
            return;
        }
        if apply_scroll(
            self.state.camera_mut(),
            (point, event),
            (window.rem_size(), event.modifiers.secondary(cx)),
        ) {
            self.refresh(cx);
        }
    }

    pub(crate) fn pinch(&mut self, (point, delta): (CanvasPoint, f32), cx: &mut Context<'_, Self>) {
        if apply_pinch(self.state.camera_mut(), point, delta) {
            self.refresh(cx);
        }
    }

    pub(crate) fn box_area(&self) -> Option<CanvasRect> {
        match self.drag {
            Some(DragState::Box { start, current }) => Some(CanvasRect::between(start, current)),
            _ => None,
        }
    }

    fn select_file_range(&mut self, target: FileId) {
        let ordered: Vec<FileId> = self
            .scene
            .as_ref()
            .into_iter()
            .flat_map(|scene| scene.snapshot().nodes())
            .filter_map(|node| node.id().file())
            .cloned()
            .collect();
        self.state
            .selection_mut()
            .select_file_range(target, &ordered);
    }

    fn activate(&mut self, node: NodeId, cx: &mut Context<'_, Self>) {
        match node.into_file() {
            Err(folder) => self.toggle_folder(folder, cx),
            Ok(file) => self.fit_node(&NodeId::File(file), cx),
        }
    }

    /// Раскрывает или сворачивает папку и обновляет холст.
    pub fn toggle_folder(&mut self, folder: FolderId, cx: &mut Context<'_, Self>) {
        let keep_fit = self.is_fitted();
        self.state.expansion_mut().toggle(folder);
        self.refresh(cx);
        if keep_fit && let Some(scene) = &self.scene {
            self.state
                .camera_mut()
                .fit_to(scene.snapshot().content(), self.viewport);
            self.refresh(cx);
        }
    }
}

pub(super) fn apply_scroll(
    camera: &mut Camera,
    (point, event): (CanvasPoint, &ScrollEvent),
    (line_height, zoom): (Pixels, bool),
) -> bool {
    let delta = event.delta.pixel_delta(line_height);
    if zoom {
        let factor = (-f32::from(delta.y) * 0.01).exp();
        camera.zoom_at(point, factor)
    } else if event.modifiers.shift {
        let horizontal = if delta.x == px(0.0) { delta.y } else { delta.x };
        camera.pan_by(CanvasDelta::new(f32::from(horizontal), 0.0))
    } else {
        camera.pan_by(CanvasDelta::new(f32::from(delta.x), f32::from(delta.y)))
    }
}

pub(super) fn apply_pinch(camera: &mut Camera, point: CanvasPoint, delta: f32) -> bool {
    camera.zoom_at(point, 1.0 + delta)
}
