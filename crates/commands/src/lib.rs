#![forbid(unsafe_code)]
//! Общий non-GPUI реестр команд `CodeView`, capability-авторизация и owner dispatch.

mod command;
mod context;
mod registry;

pub use command::{Capability, CommandDescriptor, CommandId, EnabledPolicy, InvalidCommandId};
pub use context::{CommandOrigin, CommandScope, DispatchContext, HumanOrigin, WorkspaceContext};
pub use registry::{
    CommandAllowlist, CommandExecutionError, CommandRegistry, DispatchError, RegistrationError,
};
