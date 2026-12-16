const DEFAULT_ORDINARY_EDGE_LIMIT: usize = 128;
const MAX_ORDINARY_EDGE_LIMIT: usize = 1024;

/// Фильтры отображения, которые не меняют projection и layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisplayFilters {
    dependencies_visible: bool,
    ordinary_edge_limit: usize,
    connections: Connections,
    show_file_names: bool,
    highlight_selected_connections: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Connections {
    incoming: bool,
    outgoing: bool,
    depth: std::num::NonZeroUsize,
    only_selected_paths: bool,
}

impl Default for Connections {
    fn default() -> Self {
        Self {
            incoming: true,
            outgoing: true,
            depth: std::num::NonZeroUsize::MIN,
            only_selected_paths: false,
        }
    }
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
    pub const fn set_dependencies_visible(&mut self, visible: bool) {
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

    /// Показывать входящие связи выбранных объектов.
    pub const fn incoming(&self) -> bool {
        self.connections.incoming
    }

    /// Включает или скрывает входящие связи.
    pub const fn set_incoming(&mut self, enabled: bool) {
        self.connections.incoming = enabled;
    }

    /// Показывать исходящие связи выбранных объектов.
    pub const fn outgoing(&self) -> bool {
        self.connections.outgoing
    }

    /// Включает или скрывает исходящие связи.
    pub const fn set_outgoing(&mut self, enabled: bool) {
        self.connections.outgoing = enabled;
    }

    /// Максимальное число переходов от выбранного узла.
    pub const fn depth(&self) -> usize {
        self.connections.depth.get()
    }

    /// Глубина один показывает только непосредственные связи.
    pub fn set_depth(&mut self, depth: usize) {
        self.connections.depth =
            std::num::NonZeroUsize::new(depth).unwrap_or(std::num::NonZeroUsize::MIN);
    }

    /// Оставлять только линии выбранных символов.
    pub const fn only_selected_paths(&self) -> bool {
        self.connections.only_selected_paths
    }

    /// Скрывает статические маршруты, не меняя ответы LSP.
    pub const fn set_only_selected_paths(&mut self, enabled: bool) {
        self.connections.only_selected_paths = enabled;
    }

    /// Сбрасывает направления, глубину и ограничение путей, но не настройки графа.
    pub fn reset_connections(&mut self) {
        self.connections = Connections::default();
    }

    /// Показывать подписи файлов.
    pub const fn show_file_names(&self) -> bool {
        self.show_file_names
    }

    /// Меняет видимость имён без изменения размеров файлов.
    pub const fn set_show_file_names(&mut self, enabled: bool) {
        self.show_file_names = enabled;
    }

    /// Выделять связи выбранных объектов цветом.
    pub const fn highlight_selected_connections(&self) -> bool {
        self.highlight_selected_connections
    }

    /// Меняет выделение без изменения состава линий.
    pub const fn set_highlight_selected_connections(&mut self, enabled: bool) {
        self.highlight_selected_connections = enabled;
    }
}

impl Default for DisplayFilters {
    fn default() -> Self {
        Self {
            dependencies_visible: true,
            ordinary_edge_limit: DEFAULT_ORDINARY_EDGE_LIMIT,
            connections: Connections::default(),
            show_file_names: true,
            highlight_selected_connections: true,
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
    pub const fn set_code_files_only(&mut self, enabled: bool) {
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
