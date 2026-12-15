use std::{collections::BTreeMap, path::Path};

use codeview_commands::{Capability, CommandDescriptor, CommandId, CommandRegistry, EnabledPolicy};
use gpui_kit::{Context, Task};
use serde_json::json;

use crate::CodeView;
use protocol::Session;
use transport::{Event, Server};

mod protocol;
mod tools;
mod transport;

/// Соединяет стандартные потоки процесса с локальным экземпляром CodeView.
///
/// # Errors
/// Возвращает ошибку, если сокет недоступен или соединение прервано.
pub fn run_stdio(socket: &Path) -> anyhow::Result<()> {
    transport::stdio(socket)
}

pub(crate) fn register(registry: &mut CommandRegistry) -> anyhow::Result<()> {
    for &tool in protocol::TOOLS {
        let id = CommandId::new(&format!("mcp.{tool}"))?;
        let capability = match tool {
            "focus_file" => Capability::MutateView,
            "read_graph" | "read_selection" | "read_file" | "search_files" => {
                Capability::ReadWorkspace
            }
            _ => anyhow::bail!("Не задано разрешение инструмента {tool}"),
        };
        let descriptor = CommandDescriptor::new(id.clone(), tool, capability).with_enabled_policy(
            EnabledPolicy::dynamic(|context| context.workspace().is_some()),
        );
        registry.register(descriptor, |_| Ok(()))?;
        registry.allowlist_mut().allow_mcp(id);
    }
    Ok(())
}

#[derive(Default)]
pub(crate) struct Mcp {
    server: Option<Server>,
    task: Option<Task<()>>,
    sessions: BTreeMap<u64, Session>,
    error: Option<String>,
    config: Option<String>,
}

impl Mcp {
    pub(crate) fn enabled(&self) -> bool {
        self.server.is_some()
    }

    pub(crate) fn starting(&self) -> bool {
        self.task.is_some() && self.server.is_none() && self.error.is_none()
    }

    pub(crate) fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub(crate) fn clients(&self) -> Vec<(u64, String)> {
        self.sessions
            .iter()
            .map(|(&id, session)| (id, session.name().unwrap_or("Connecting…").to_owned()))
            .collect()
    }

    pub(crate) fn config(&self) -> Option<String> {
        self.config.clone()
    }

    pub(crate) fn instructions(&self) -> Option<String> {
        let config = self.config()?;
        Some(format!(
            "Подключите CodeView через stdio. Вызовите read_graph для получения root и относительных путей. Используйте read_file и read_selection для чтения, focus_file для перехода. Запись файлов запрещена.\n{config}"
        ))
    }
}

impl CodeView {
    pub(crate) fn set_mcp_enabled(&mut self, enabled: bool, cx: &mut Context<'_, Self>) {
        if enabled && (self.mcp.enabled() || self.mcp.starting()) {
            return;
        }
        self.mcp = Mcp::default();
        cx.notify();
        if !enabled {
            return;
        }
        let (events, mut receiver) = tokio::sync::mpsc::channel(32);
        let start = self.runtime.spawn(async move {
            let command = std::env::current_exe()?;
            let server = Server::start(events)?;
            let args = json!(["--mcp-stdio", server.socket()]);
            let config = json!({"mcpServers":{"codeview":{"command":command,"args":args}}});
            Ok::<_, anyhow::Error>((server, config.to_string()))
        });
        let start = match start {
            Ok(task) => task,
            Err(error) => {
                self.mcp.error = Some(error);
                return;
            }
        };
        self.mcp.task = Some(cx.spawn(async move |owner, cx| {
            let result = start
                .await
                .map_err(anyhow::Error::from)
                .and_then(|result| result);
            if owner
                .update(cx, |view, cx| {
                    match result {
                        Ok((server, config)) => {
                            view.mcp.server = Some(server);
                            view.mcp.config = Some(config);
                        }
                        Err(error) => view.mcp.error = Some(error.to_string()),
                    }
                    cx.notify();
                })
                .is_err()
            {
                return;
            }
            while let Some(event) = receiver.recv().await {
                if owner
                    .update(cx, |view, cx| view.mcp_event(event, cx))
                    .is_err()
                {
                    break;
                }
            }
        }));
    }

    pub(crate) fn disconnect_mcp(&mut self, id: u64, cx: &mut Context<'_, Self>) {
        if let Some(server) = &self.mcp.server {
            server.disconnect(id);
        }
        self.mcp.sessions.remove(&id);
        cx.notify();
    }

    fn mcp_event(&mut self, event: Event, cx: &mut Context<'_, Self>) {
        match event {
            Event::Connected(id) => {
                self.mcp.sessions.insert(id, Session::default());
            }
            Event::Disconnected(id) => {
                self.mcp.sessions.remove(&id);
            }
            Event::Line { id, bytes, reply } => {
                let Some(mut session) = self.mcp.sessions.remove(&id) else {
                    return;
                };
                let connecting = session.name().is_none();
                let response = session.handle(&bytes, |tool, args| self.mcp_call((tool, args), cx));
                self.mcp.sessions.insert(id, session);
                if reply.send(response).is_err() {
                    self.disconnect_mcp(id, cx);
                }
                if !connecting {
                    return;
                }
            }
        }
        cx.notify();
    }
}
