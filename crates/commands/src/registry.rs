use std::collections::BTreeMap;

use thiserror::Error;

use crate::{Capability, CommandDescriptor, CommandId, CommandOrigin, DispatchContext};

/// Типизированная ошибка, возвращённая владельцем команды при её выполнении.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum CommandExecutionError {
    /// Владелец состояния сейчас недоступен.
    #[error("command owner is unavailable")]
    OwnerUnavailable,
    /// Контекст не удовлетворяет входному контракту владельца.
    #[error("command context is invalid for its owner")]
    InvalidContext,
    /// Владелец не смог завершить операцию.
    #[error("command owner failed to complete the operation")]
    Failed,
}

type CommandHandler = dyn Fn(&DispatchContext) -> Result<(), CommandExecutionError> + Send + Sync;

/// Независимые allowlists стабильных ID для человека и MCP.
#[derive(Debug, Clone, Default)]
pub struct CommandAllowlist {
    human: std::collections::BTreeSet<CommandId>,
    mcp: std::collections::BTreeSet<CommandId>,
}

impl CommandAllowlist {
    /// Разрешает команду всем человеческим origins, не выдавая права MCP.
    pub fn allow_human(&mut self, id: CommandId) {
        self.human.insert(id);
    }

    /// Разрешает MCP вызов команды, если её capability допустим для MCP.
    pub fn allow_mcp(&mut self, id: CommandId) {
        self.mcp.insert(id);
    }

    fn contains(&self, origin: CommandOrigin, id: &CommandId) -> bool {
        match origin {
            CommandOrigin::Human(_) => self.human.contains(id),
            CommandOrigin::Mcp => self.mcp.contains(id),
        }
    }
}

#[derive(Clone)]
struct RegisteredCommand {
    descriptor: CommandDescriptor,
    handler: std::sync::Arc<CommandHandler>,
}

/// Ошибка регистрации команды в общем реестре.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum RegistrationError {
    /// Два владельца попытались занять один стабильный ID.
    #[error("command is already registered: {0}")]
    DuplicateCommand(CommandId),
}

/// Типизированная ошибка поиска, авторизации или выполнения команды.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum DispatchError {
    /// Команда с указанным стабильным ID не зарегистрирована.
    #[error("unknown command: {id}")]
    UnknownCommand {
        /// Отсутствующий идентификатор.
        id: CommandId,
    },
    /// Источник не входит в собственный allowlist команды.
    #[error("origin {origin:?} is not allowed to dispatch {id}")]
    OriginDenied {
        /// Запрещённая команда.
        id: CommandId,
        /// Источник вызова.
        origin: CommandOrigin,
    },
    /// Capability команды запрещена для источника независимо от allowlist.
    #[error("capability {capability:?} is forbidden for origin {origin:?}: {id}")]
    CapabilityDenied {
        /// Запрещённая команда.
        id: CommandId,
        /// Источник вызова.
        origin: CommandOrigin,
        /// Запрещённый класс полномочий.
        capability: Capability,
    },
    /// Enabled-policy запретила выполнение в текущем контексте.
    #[error("command is disabled: {id}")]
    Disabled {
        /// Недоступная команда.
        id: CommandId,
    },
    /// Владелец состояния вернул ошибку выполнения.
    #[error("command owner failed to execute {id}")]
    Execution {
        /// Команда, которую не удалось выполнить.
        id: CommandId,
        /// Исходная ошибка владельца.
        #[source]
        source: CommandExecutionError,
    },
}

/// Общий реестр descriptors и маршрутизатор вызовов к владельцам состояния.
#[derive(Clone, Default)]
pub struct CommandRegistry {
    commands: BTreeMap<CommandId, RegisteredCommand>,
    allowlist: CommandAllowlist,
}

impl std::fmt::Debug for CommandRegistry {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("CommandRegistry")
            .field("commands", &self.commands.keys())
            .field("allowlist", &self.allowlist)
            .finish()
    }
}

impl CommandRegistry {
    /// Возвращает независимые allowlists для настройки origins на границе приложения.
    pub const fn allowlist_mut(&mut self) -> &mut CommandAllowlist {
        &mut self.allowlist
    }

    /// Регистрирует descriptor и единственный owner handler без копирования бизнес-логики.
    ///
    /// # Errors
    ///
    /// Возвращает [`RegistrationError::DuplicateCommand`] при повторном стабильном ID.
    pub fn register<F>(
        &mut self,
        descriptor: CommandDescriptor,
        handler: F,
    ) -> Result<(), RegistrationError>
    where
        F: Fn(&DispatchContext) -> Result<(), CommandExecutionError> + Send + Sync + 'static,
    {
        let id = descriptor.id().clone();
        if self.commands.contains_key(&id) {
            return Err(RegistrationError::DuplicateCommand(id));
        }
        let command = RegisteredCommand {
            descriptor,
            handler: std::sync::Arc::new(handler),
        };
        self.commands.insert(id, command);
        Ok(())
    }

    /// Выполняет стабильный lookup независимо от позиции регистрации.
    pub fn descriptor(&self, id: &CommandId) -> Option<&CommandDescriptor> {
        self.commands.get(id).map(|command| &command.descriptor)
    }

    /// Перечисляет только descriptors, разрешённые указанному origin.
    pub fn descriptors_for(
        &self,
        origin: CommandOrigin,
    ) -> impl Iterator<Item = &CommandDescriptor> {
        self.commands.values().filter_map(move |command| {
            self.authorize(&command.descriptor, origin)
                .is_ok()
                .then_some(&command.descriptor)
        })
    }

    /// Проверяет enabled-policy зарегистрированной команды.
    ///
    /// # Errors
    ///
    /// Возвращает [`DispatchError::UnknownCommand`], если команда не зарегистрирована.
    pub fn is_enabled(
        &self,
        id: &CommandId,
        context: &DispatchContext,
    ) -> Result<bool, DispatchError> {
        let command = self
            .commands
            .get(id)
            .ok_or_else(|| DispatchError::UnknownCommand { id: id.clone() })?;
        Ok(command.descriptor.enabled_policy().is_enabled(context))
    }

    /// Авторизует вызов, проверяет enabled-policy и передаёт контекст владельцу.
    ///
    /// # Errors
    ///
    /// Возвращает конкретный [`DispatchError`]; до успешных проверок owner не вызывается.
    pub fn dispatch(&self, id: &CommandId, context: &DispatchContext) -> Result<(), DispatchError> {
        let command = self
            .commands
            .get(id)
            .ok_or_else(|| DispatchError::UnknownCommand { id: id.clone() })?;
        self.authorize(&command.descriptor, context.origin())?;
        if !command.descriptor.enabled_policy().is_enabled(context) {
            return Err(DispatchError::Disabled { id: id.clone() });
        }
        (command.handler)(context).map_err(|source| DispatchError::Execution {
            id: id.clone(),
            source,
        })
    }

    fn authorize(
        &self,
        descriptor: &CommandDescriptor,
        origin: CommandOrigin,
    ) -> Result<(), DispatchError> {
        if !self.allowlist.contains(origin, descriptor.id()) {
            return Err(DispatchError::OriginDenied {
                id: descriptor.id().clone(),
                origin,
            });
        }
        if matches!(origin, CommandOrigin::Mcp)
            && matches!(descriptor.capability(), Capability::MutateFilesystem)
        {
            return Err(DispatchError::CapabilityDenied {
                id: descriptor.id().clone(),
                origin,
                capability: descriptor.capability(),
            });
        }
        Ok(())
    }
}
