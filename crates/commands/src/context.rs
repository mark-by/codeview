use codeview_model::{RootId, RootRevision};

/// Человеческая поверхность, инициировавшая вызов общей команды.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum HumanOrigin {
    /// Кнопка или другое действие панели.
    Panel,
    /// Command palette.
    Palette,
    /// Зарегистрированный shortcut.
    Shortcut,
    /// Locator внутри Guide.
    Guide,
}

/// Источник вызова, определяющий независимую границу полномочий.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum CommandOrigin {
    /// Вызов человека через одну из UI-поверхностей.
    Human(HumanOrigin),
    /// Вызов через MCP-адаптер.
    Mcp,
}

/// Типизированный snapshot корня, к которому относится команда.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkspaceContext {
    root: RootId,
    revision: RootRevision,
}

impl WorkspaceContext {
    /// Связывает корень и его ревизию, не допуская revision без root.
    pub const fn new(root: RootId, revision: RootRevision) -> Self {
        Self { root, revision }
    }

    /// Возвращает целевой корень.
    pub const fn root(&self) -> RootId {
        self.root
    }

    /// Возвращает ревизию входа для stale-проверок владельца.
    pub const fn revision(&self) -> RootRevision {
        self.revision
    }
}

/// Вход dispatcher, общий для всех поверхностей вызова.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DispatchContext {
    origin: CommandOrigin,
    workspace: Option<WorkspaceContext>,
}

impl DispatchContext {
    /// Создаёт контекст вызова с обязательным источником.
    pub const fn new(origin: CommandOrigin) -> Self {
        Self {
            origin,
            workspace: None,
        }
    }

    /// Добавляет типизированный контекст корня и его ревизии.
    #[must_use]
    pub const fn with_workspace(mut self, workspace: WorkspaceContext) -> Self {
        self.workspace = Some(workspace);
        self
    }

    /// Возвращает источник для авторизации и диагностики.
    pub const fn origin(&self) -> CommandOrigin {
        self.origin
    }

    /// Возвращает целевой корень, если команда связана с workspace.
    pub const fn workspace(&self) -> Option<&WorkspaceContext> {
        self.workspace.as_ref()
    }
}
