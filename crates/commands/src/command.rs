use std::{fmt, str::FromStr, sync::Arc};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::DispatchContext;

/// Стабильный машинный идентификатор команды, не зависящий от порядка регистрации.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct CommandId(String);

impl CommandId {
    /// Создаёт непустой идентификатор без пробелов по краям и управляющих символов.
    ///
    /// # Errors
    ///
    /// Возвращает [`InvalidCommandId`], если идентификатор нарушает эти ограничения.
    pub fn new(value: &str) -> Result<Self, InvalidCommandId> {
        if value.trim().is_empty() || value.trim() != value || value.chars().any(char::is_control) {
            return Err(InvalidCommandId);
        }
        Ok(Self(value.to_owned()))
    }

    /// Возвращает стабильную строку для palette, shortcuts и внешних адаптеров.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for CommandId {
    type Error = InvalidCommandId;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::new(&value)
    }
}

impl FromStr for CommandId {
    type Err = InvalidCommandId;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::new(value)
    }
}

impl From<CommandId> for String {
    fn from(value: CommandId) -> Self {
        value.0
    }
}

impl fmt::Display for CommandId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// Недопустимый стабильный идентификатор команды.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[non_exhaustive]
#[error("command id must be non-empty, trimmed and contain no control characters")]
pub struct InvalidCommandId;

/// Класс полномочий, необходимых для выполнения команды.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Capability {
    /// Чтение состояния workspace без его изменения.
    ReadWorkspace,
    /// Изменение отображения, навигации или selection.
    MutateView,
    /// Запуск или изменение операций workspace без записи исходных файлов.
    MutateWorkspace,
    /// Изменение исходных файлов; всегда запрещено для MCP.
    MutateFilesystem,
}

type EnabledPredicate = dyn Fn(&DispatchContext) -> bool + Send + Sync + 'static;

/// Динамическая enabled/disabled policy, вычисляемая владельцем состояния.
#[derive(Clone, Default)]
pub struct EnabledPolicy {
    predicate: Option<Arc<EnabledPredicate>>,
}

impl EnabledPolicy {
    /// Создаёт policy команды, доступной без дополнительных условий.
    pub const fn always() -> Self {
        Self { predicate: None }
    }

    /// Создаёт policy из проверки актуального контекста вызова.
    pub fn dynamic<F>(predicate: F) -> Self
    where
        F: Fn(&DispatchContext) -> bool + Send + Sync + 'static,
    {
        Self {
            predicate: Some(Arc::new(predicate)),
        }
    }

    /// Проверяет, доступна ли команда в указанном контексте.
    pub fn is_enabled(&self, context: &DispatchContext) -> bool {
        self.predicate
            .as_ref()
            .is_none_or(|predicate| predicate(context))
    }
}

impl fmt::Debug for EnabledPolicy {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("EnabledPolicy")
            .field("dynamic", &self.predicate.is_some())
            .finish()
    }
}

/// Общее описание команды для panels, palette, shortcuts, Guide и MCP.
#[derive(Debug, Clone)]
pub struct CommandDescriptor {
    id: CommandId,
    title: String,
    shortcut: Option<String>,
    capability: Capability,
    enabled_policy: EnabledPolicy,
}

impl CommandDescriptor {
    /// Создаёт описание команды; обработчик регистрируется отдельно её владельцем.
    pub fn new(id: CommandId, title: &str, capability: Capability) -> Self {
        Self {
            id,
            title: title.to_owned(),
            shortcut: None,
            capability,
            enabled_policy: EnabledPolicy::always(),
        }
    }

    /// Добавляет отображаемый shortcut без создания отдельной семантики команды.
    #[must_use]
    pub fn with_shortcut(mut self, shortcut: &str) -> Self {
        self.shortcut = Some(shortcut.to_owned());
        self
    }

    /// Заменяет enabled/disabled policy команды.
    #[must_use]
    pub fn with_enabled_policy(mut self, policy: EnabledPolicy) -> Self {
        self.enabled_policy = policy;
        self
    }

    /// Возвращает стабильный идентификатор.
    pub const fn id(&self) -> &CommandId {
        &self.id
    }

    /// Возвращает название для общих UI-поверхностей.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Возвращает shortcut, если он назначен.
    pub fn shortcut(&self) -> Option<&str> {
        self.shortcut.as_deref()
    }

    /// Возвращает минимально необходимый класс полномочий.
    pub const fn capability(&self) -> Capability {
        self.capability
    }

    /// Возвращает enabled/disabled policy.
    pub const fn enabled_policy(&self) -> &EnabledPolicy {
        &self.enabled_policy
    }
}
