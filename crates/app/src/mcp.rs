use std::collections::BTreeMap;

use codeview_commands::{Capability, CommandDescriptor, CommandId, CommandRegistry, EnabledPolicy};
use gpui_kit::{Context, Task};
use serde_json::json;

use crate::CodeView;
use protocol::Session;
use transport::{Event, Server};

mod note_files;
mod protocol;
mod tools;
mod transport;

#[cfg(test)]
#[tokio::test]
async fn setup_explains_note_files_without_authorization() -> anyhow::Result<()> {
    let (events, _receiver) = tokio::sync::mpsc::channel(1);
    let server = Server::start(events, 0)?;
    let mcp = Mcp {
        server: Some(server),
        ..Mcp::default()
    };
    let instructions = mcp.instructions().unwrap();
    assert!(!instructions.contains("Authorization"));
    assert!(instructions.contains(&mcp.url().unwrap()));
    assert!(instructions.split_whitespace().any(|word| word == "files"));
    assert!(instructions.contains("show_note_files"));
    Ok(())
}

#[cfg(test)]
#[tokio::test]
async fn configuration_needs_only_the_local_http_url() -> anyhow::Result<()> {
    let (events, _receiver) = tokio::sync::mpsc::channel(1);
    let mcp = Mcp {
        server: Some(Server::start(events, 0)?),
        ..Mcp::default()
    };
    let config: serde_json::Value = serde_json::from_str(&mcp.config().unwrap())?;
    assert_eq!(
        config,
        json!({"mcpServers":{"codeview":{"type":"http","url":mcp.url().unwrap()}}})
    );
    Ok(())
}

pub(super) fn register(registry: &mut CommandRegistry) -> anyhow::Result<()> {
    for &tool in protocol::TOOLS {
        let id = CommandId::new(&format!("mcp.{tool}"))?;
        let capability = match tool {
            "focus_file" | "show_note_files" => Capability::MutateView,
            "publish_note" | "update_note" => Capability::MutateWorkspace,
            "read_graph" | "read_selection" | "read_file" | "search_files" | "list_notes" => {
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
pub(super) struct Mcp {
    server: Option<Server>,
    task: Option<Task<()>>,
    sessions: BTreeMap<u64, Session>,
    authors: BTreeMap<codeview_persistence::NoteId, u64>,
    error: Option<String>,
}

impl Mcp {
    pub(crate) const fn enabled(&self) -> bool {
        self.server.is_some()
    }

    pub(crate) const fn starting(&self) -> bool {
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
        let server = self.server.as_ref()?;
        let config = json!({"mcpServers":{"codeview":{
            "type":"http",
            "url":server.url()
        }}});
        Some(config.to_string())
    }

    pub(crate) fn url(&self) -> Option<String> {
        self.server.as_ref().map(Server::url)
    }

    pub(crate) fn instructions(&self) -> Option<String> {
        let url = self.url()?;
        Some(format!(
            "Подключитесь к CodeView через Streamable HTTP по адресу {url}. \
             Вызовите read_graph для получения root и относительных путей. \
             Используйте read_file и read_selection для чтения, focus_file для перехода. \
             Публикуйте заметки через publish_note с полями title и body. \
             Для точных ссылок используйте [имя](codeview://UUID/путь#symbol=имя) или #L16. \
             Обновляйте свои заметки через update_note с полем id. \
             В publish_note и update_note передавайте в поле files массив объектов с полями root и path. \
             При обновлении пропустите files, если список не меняется и фрагменты актуальны. \
             Передайте [] для очистки списка. \
             Для показа фрагментов добавьте к файлу version из read_file и поле fragments: \
             массив объектов с symbol или парой start и end. Номера строк начинаются с 1; конец входит в диапазон. \
             Чтобы показать файлы на холсте, вызовите show_note_files с полем id заметки. Запись файлов запрещена."
        ))
    }

    pub(crate) fn reset_authors(&mut self) {
        self.authors.clear();
    }
}

impl CodeView {
    pub(crate) fn set_mcp_enabled(&mut self, enabled: bool, cx: &mut Context<'_, Self>) {
        if self.preferences.mcp_enabled == enabled {
            return;
        }
        self.preferences.mcp_enabled = enabled;
        self.save_preferences(cx);
        self.apply_mcp_preference(cx);
    }

    pub(super) fn apply_mcp_preference(&mut self, cx: &mut Context<'_, Self>) {
        self.mcp = Mcp::default();
        if self.preferences.mcp_enabled {
            match self.start_mcp(cx) {
                Ok(task) => self.mcp.task = Some(task),
                Err(error) => self.mcp.error = Some(error),
            }
        }
    }

    fn start_mcp(&self, cx: &Context<'_, Self>) -> Result<Task<()>, String> {
        let (events, mut receiver) = tokio::sync::mpsc::channel(32);
        let port = self.preferences.mcp_port;
        let start = self
            .runtime
            .spawn(async move { Server::start(events, port) })?;
        Ok(cx.spawn(async move |owner, cx| {
            let result = start
                .await
                .map_err(anyhow::Error::from)
                .and_then(|result| result);
            if owner
                .update(cx, |view, cx| {
                    match result {
                        Ok(server) => {
                            if port == 0 {
                                view.preferences.mcp_port = server.port();
                                view.save_preferences(cx);
                            }
                            view.mcp.server = Some(server);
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
        }))
    }

    pub(crate) fn disconnect_mcp(&mut self, id: u64, cx: &mut Context<'_, Self>) {
        if let Some(server) = &self.mcp.server {
            server.disconnect(id);
        }
        self.mcp.sessions.remove(&id);
        self.mcp.authors.retain(|_, client| *client != id);
        cx.notify();
    }

    fn mcp_event(&mut self, event: Event, cx: &mut Context<'_, Self>) {
        match event {
            Event::Connected(id) => {
                self.mcp.sessions.insert(id, Session::default());
            }
            Event::Disconnected(id) => {
                self.mcp.sessions.remove(&id);
                self.mcp.authors.retain(|_, client| *client != id);
            }
            Event::Line { id, bytes, reply } => {
                let Some(mut session) = self.mcp.sessions.remove(&id) else {
                    return;
                };
                let connecting = session.name().is_none();
                let author = session.name().map(|name| (id, name.to_owned()));
                let response = session.handle(&bytes, |tool, args| {
                    self.mcp_request((author, tool, args), cx)
                });
                self.mcp.sessions.insert(id, session);
                if reply.send(response).is_err() {
                    tracing::debug!(id, "HTTP-клиент не дождался ответа MCP");
                }
                if !connecting {
                    return;
                }
            }
        }
        cx.notify();
    }
}
