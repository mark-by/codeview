const DEFAULT_ORDINARY_EDGE_LIMIT: usize = 128;
const MAX_ORDINARY_EDGE_LIMIT: usize = 1024;

/// Фильтры отображения, которые не меняют projection и layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisplayFilters {
    dependencies_visible: bool,
    ordinary_edge_limit: usize,
}

impl DisplayFilters {
    /// Предустановки лимита для интерфейса.
    pub const ORDINARY_EDGE_LIMIT_PRESETS: [usize; 6] = [
        32,
        64,
        DEFAULT_ORDINARY_EDGE_LIMIT,
        256,
        512,
        MAX_ORDINARY_EDGE_LIMIT,
    ];

    /// Возвращает `true`, если связи следует рисовать.
    pub const fn dependencies_visible(&self) -> bool {
        self.dependencies_visible
    }

    /// Меняет только видимость связей без инвалидации layout.
    pub fn set_dependencies_visible(&mut self, visible: bool) {
        self.dependencies_visible = visible;
    }

    /// Максимальное число обычных связей в кадре, без связей с выбранными файлами.
    pub const fn ordinary_edge_limit(&self) -> usize {
        self.ordinary_edge_limit
    }

    /// Задаёт лимит отображения, ограничивая его сверху максимальной предустановкой.
    pub fn set_ordinary_edge_limit(&mut self, limit: usize) {
        self.ordinary_edge_limit = limit.min(MAX_ORDINARY_EDGE_LIMIT);
    }
}

impl Default for DisplayFilters {
    fn default() -> Self {
        Self {
            dependencies_visible: true,
            ordinary_edge_limit: DEFAULT_ORDINARY_EDGE_LIMIT,
        }
    }
}

/// Фильтры, которые участвуют в visible projection и инвалидируют layout.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LayoutFilters {
    code_files_only: bool,
}

impl LayoutFilters {
    /// Возвращает `true`, если projection ограничен файлами кода.
    pub const fn code_files_only(&self) -> bool {
        self.code_files_only
    }

    /// Задаёт ограничение projection на файлы кода.
    pub fn set_code_files_only(&mut self, enabled: bool) {
        self.code_files_only = enabled;
    }
}

/// Независимые display-only и layout-affecting фильтры canvas.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CanvasFilters {
    display: DisplayFilters,
    layout: LayoutFilters,
}

impl CanvasFilters {
    /// Возвращает фильтры, не влияющие на layout.
    pub const fn display(&self) -> &DisplayFilters {
        &self.display
    }

    /// Возвращает изменяемые display-only фильтры.
    pub const fn display_mut(&mut self) -> &mut DisplayFilters {
        &mut self.display
    }

    /// Возвращает фильтры visible projection.
    pub const fn layout(&self) -> &LayoutFilters {
        &self.layout
    }

    /// Возвращает изменяемые layout-affecting фильтры.
    pub const fn layout_mut(&mut self) -> &mut LayoutFilters {
        &mut self.layout
    }
}
