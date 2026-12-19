use codeview_graph::NodeId;
use gpui_kit::{Action, Context, SharedString};

use crate::{CanvasPoint, CanvasRect, CanvasTool, CanvasView};

/// Команды холста, доступные через клавиатуру и панель инструментов.
#[derive(Action, Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
#[action(namespace = codeview_canvas, no_json)]
#[non_exhaustive]
pub enum CanvasCommand {
    /// Включить выделение.
    Select,
    /// Включить перемещение.
    Move,
    /// Вместить проект.
    Fit,
    /// Снять выделение.
    Clear,
    /// Увеличить масштаб.
    ZoomIn,
    /// Уменьшить масштаб.
    ZoomOut,
    /// Приблизить точку под указателем.
    MaximumZoom,
}

impl CanvasCommand {
    /// Команды самостоятельного холста со стандартными привязками.
    pub const ALL: [Self; 7] = [
        Self::Select,
        Self::Move,
        Self::Fit,
        Self::Clear,
        Self::ZoomIn,
        Self::ZoomOut,
        Self::MaximumZoom,
    ];

    /// Стабильный идентификатор команды в реестре приложения.
    pub const fn id(self) -> &'static str {
        match self {
            Self::MaximumZoom => "canvas.zoom_maximum",
            Self::ZoomIn => "canvas.zoom_in",
            Self::ZoomOut => "canvas.zoom_out",
            Self::Fit => "canvas.fit",
            Self::Select => "canvas.tool_select",
            Self::Move => "canvas.tool_move",
            Self::Clear => "canvas.clear_selection",
        }
    }

    /// Название команды в палитре.
    pub const fn title(self) -> &'static str {
        match self {
            Self::MaximumZoom => "Zoom to maximum",
            Self::ZoomIn => "Zoom in",
            Self::ZoomOut => "Zoom out",
            Self::Select => "Select tool",
            Self::Move => "Move tool",
            Self::Clear => "Clear canvas selection",
            Self::Fit => "Fit project",
        }
    }

    /// Стандартная привязка для самостоятельного холста и приложения.
    pub const fn default_key(self) -> &'static str {
        match self {
            Self::Select => "v",
            Self::Move => "m",
            Self::Fit => "shift-f",
            Self::Clear => "escape",
            Self::ZoomIn => "cmd-=",
            Self::ZoomOut => "cmd--",
            Self::MaximumZoom => "f",
        }
    }
}

impl CanvasView {
    /// Заменяет подписи сочетаний на панели холста.
    pub fn set_shortcut_labels(
        &mut self,
        labels: impl IntoIterator<Item = (CanvasCommand, SharedString)>,
        cx: &mut Context<'_, Self>,
    ) {
        self.shortcut_labels = labels.into_iter().collect();
        cx.notify();
    }

    /// Выполняет команду холста без зависимости от текущего владельца фокуса.
    pub fn run_command(&mut self, command: CanvasCommand, cx: &mut Context<'_, Self>) {
        match command {
            CanvasCommand::Select => self.set_tool(CanvasTool::Select, cx),
            CanvasCommand::Move => self.set_tool(CanvasTool::Move, cx),
            CanvasCommand::Fit => self.fit_all(cx),
            CanvasCommand::Clear => {
                self.navigation = None;
                self.update_selection(crate::Selection::clear, cx);
            }
            CanvasCommand::ZoomIn => self.zoom(1.25, cx),
            CanvasCommand::ZoomOut => self.zoom(0.8, cx),
            CanvasCommand::MaximumZoom => {
                let viewport = self.viewport.bounds();
                let anchor = self
                    .pointer
                    .filter(|&p| viewport.contains(p))
                    .unwrap_or_else(|| viewport.center());
                self.zoom_to_maximum_at(anchor, cx);
            }
        }
    }

    /// Палитра приближает центр, даже если указатель остался над графом.
    pub fn zoom_to_center(&mut self, cx: &mut Context<'_, Self>) {
        self.zoom_to_maximum_at(self.viewport_center(), cx);
    }

    fn zoom_to_maximum_at(&mut self, anchor: CanvasPoint, cx: &mut Context<'_, Self>) {
        if self.state.camera_mut().zoom_to_maximum(anchor) {
            self.refresh(cx);
        }
    }

    /// Вмещает все выделенные узлы, сохраняя выделение.
    pub fn focus_selection(&mut self, cx: &mut Context<'_, Self>) {
        let Some(scene) = &self.scene else { return };
        let selection = self.state.selection();
        let files = selection.selected_files().cloned().map(NodeId::File);
        let folders = selection.selected_folders().cloned().map(NodeId::Folder);
        let mut nodes = files.chain(folders).peekable();
        let Some(first) = nodes.next() else { return };
        if nodes.peek().is_none() {
            drop(nodes);
            self.fit_node(&first, cx);
            return;
        }
        let bounds = std::iter::once(first)
            .chain(nodes)
            .filter_map(|id| scene.node(&id))
            .map(CanvasRect::from_world)
            .reduce(CanvasRect::union);
        if let Some(bounds) = bounds {
            self.state.camera_mut().fit_to(bounds, self.viewport);
            self.refresh(cx);
        }
    }
}
