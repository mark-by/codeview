use crate::{Camera, CanvasFilters, ExpansionState, Selection};

/// Активный инструмент непосредственного взаимодействия с canvas.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CanvasTool {
    /// Click и drag работают с выделением, а не перемещают камеру.
    #[default]
    Select,
    /// Обычный drag перемещает камеру.
    Move,
}

/// Независимое от GPUI retained-состояние canvas.
#[derive(Debug, Default)]
pub struct CanvasState {
    camera: Camera,
    selection: Selection,
    expansion: ExpansionState,
    filters: CanvasFilters,
    tool: CanvasTool,
}

impl CanvasState {
    /// Возвращает камеру без доступа к graph или layout.
    pub const fn camera(&self) -> &Camera {
        &self.camera
    }

    /// Возвращает камеру для pan, zoom и fit.
    pub const fn camera_mut(&mut self) -> &mut Camera {
        &mut self.camera
    }

    /// Возвращает текущее файловое и символьное выделение.
    pub const fn selection(&self) -> &Selection {
        &self.selection
    }

    /// Возвращает выделение для доменных команд.
    pub const fn selection_mut(&mut self) -> &mut Selection {
        &mut self.selection
    }

    /// Возвращает состояние раскрытия папок.
    pub const fn expansion(&self) -> &ExpansionState {
        &self.expansion
    }

    /// Возвращает состояние раскрытия для команд папок.
    pub const fn expansion_mut(&mut self) -> &mut ExpansionState {
        &mut self.expansion
    }

    /// Возвращает раздельные display и layout фильтры.
    pub const fn filters(&self) -> &CanvasFilters {
        &self.filters
    }

    /// Возвращает фильтры для controlled UI controls.
    pub const fn filters_mut(&mut self) -> &mut CanvasFilters {
        &mut self.filters
    }

    /// Возвращает активный инструмент взаимодействия.
    pub const fn tool(&self) -> CanvasTool {
        self.tool
    }

    /// Устанавливает активный инструмент взаимодействия.
    pub fn set_tool(&mut self, tool: CanvasTool) {
        self.tool = tool;
    }

    /// Вмещает содержимое и очищает выделение одной командой Fit all.
    pub fn fit_all(&mut self) {
        self.camera.fit();
        self.selection.clear();
    }
}
