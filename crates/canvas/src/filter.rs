/// Фильтры отображения, которые не меняют projection и layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisplayFilters {
    dependencies_visible: bool,
}

impl DisplayFilters {
    /// Возвращает `true`, если связи следует рисовать.
    pub const fn dependencies_visible(&self) -> bool {
        self.dependencies_visible
    }

    /// Меняет только видимость связей без инвалидации layout.
    pub fn set_dependencies_visible(&mut self, visible: bool) {
        self.dependencies_visible = visible;
    }
}

impl Default for DisplayFilters {
    fn default() -> Self {
        Self {
            dependencies_visible: true,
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
