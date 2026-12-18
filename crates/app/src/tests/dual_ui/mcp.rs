use std::{
    fs,
    io::{Read as _, Write as _},
    net::{SocketAddr, TcpStream},
    thread,
    time::Duration,
};

use anyhow::Context as _;
use codeview_persistence::AppDirectories;
use serde_json::{Value, json};

use super::Ui;

const PROTOCOL: &str = "2025-11-25";
const TIMEOUT: Duration = Duration::from_secs(5);

struct HttpClient {
    address: SocketAddr,
    session: Option<String>,
}

impl HttpClient {
    fn from_config(config: &str) -> anyhow::Result<Self> {
        let config: Value = serde_json::from_str(config)?;
        let server = config
            .pointer("/mcpServers/codeview")
            .context("Нет CodeView")?;
        assert_eq!(server.get("type"), Some(&json!("http")));
        let port = server
            .get("url")
            .and_then(Value::as_str)
            .and_then(|url| url.strip_prefix("http://127.0.0.1:"))
            .and_then(|url| url.strip_suffix("/mcp"))
            .context("Ожидался локальный URL MCP")?
            .parse::<u16>()?;
        assert!(server.get("headers").is_none());
        Ok(Self {
            address: ([127, 0, 0, 1], port).into(),
            session: None,
        })
    }

    fn post(&mut self, request: &Value, expected: u16) -> anyhow::Result<Value> {
        let mut stream = TcpStream::connect_timeout(&self.address, TIMEOUT)?;
        stream.set_read_timeout(Some(TIMEOUT))?;
        stream.set_write_timeout(Some(TIMEOUT))?;
        let body = request.to_string();
        write!(
            stream,
            "POST /mcp HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n\
             Accept: application/json, text/event-stream\r\n\
             Content-Type: application/json\r\nContent-Length: {}\r\n",
            self.address,
            body.len()
        )?;
        if let Some(session) = &self.session {
            write!(
                stream,
                "Mcp-Session-Id: {session}\r\nMCP-Protocol-Version: {PROTOCOL}\r\n"
            )?;
        }
        write!(stream, "\r\n{body}")?;
        let mut response = String::new();
        stream.read_to_string(&mut response)?;
        let (head, body) = response
            .split_once("\r\n\r\n")
            .context("Нет заголовков HTTP")?;
        let status = head.split_whitespace().nth(1).context("Нет статуса HTTP")?;
        assert_eq!(status.parse::<u16>()?, expected);
        if expected != 200 {
            if expected == 202 {
                assert_eq!(body, "");
            }
            return Ok(Value::Null);
        }
        let header = |name: &str| {
            head.lines()
                .filter_map(|line| line.split_once(':'))
                .find(|(key, _)| key.eq_ignore_ascii_case(name))
                .map(|(_, value)| value.trim())
                .with_context(|| format!("Нет заголовка {name}"))
        };
        assert_eq!(header("Content-Length")?.parse::<usize>()?, body.len());
        assert!(header("Content-Type")?.starts_with("application/json"));
        if self.session.is_none() {
            let session = header("Mcp-Session-Id")?;
            assert!(uuid::Uuid::parse_str(session).is_ok());
            self.session = Some(session.to_owned());
        }
        let reply: Value = serde_json::from_str(body)?;
        assert_eq!(reply.get("id"), request.get("id"));
        Ok(reply)
    }
}

#[test]
fn mcp_toggle_survives_restart_across_projects() -> anyhow::Result<()> {
    // Включаем сервер в первом проекте.
    let storage = tempfile::tempdir()?;
    let first = tempfile::tempdir()?;
    let second = tempfile::tempdir()?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let open = |project: &std::path::Path| {
        let mut ui = Ui::start(dirs.clone(), Some(project));
        ui.wait_for(|view, _| {
            view.preferences_ready && !view.workspace_load.opening && !view.mcp.starting()
        });
        ui.click("open-settings");
        ui.click("settings-nav-agent");
        ui
    };
    let mut ui = open(first.path());
    ui.click("agent-mcp-toggle");
    ui.wait_for(|view, _| view.mcp.enabled());
    let url = ui.frame(|view, _, _| view.mcp.url().unwrap());
    drop(ui);

    // Другой проект должен использовать тот же адрес без повторного включения.
    let mut ui = open(second.path());
    assert_eq!(ui.frame(|view, _, _| view.mcp.url()), Some(url));
    ui.click("agent-mcp-toggle");
    drop(ui);

    // После отключения сервер не запускается и в первом проекте.
    let mut ui = open(first.path());
    ui.frame(|view, _, _| assert!(!view.mcp.enabled() && view.mcp.error().is_none()));
    Ok(())
}

#[test]
fn disconnect_revokes_an_initialized_http_client() -> anyhow::Result<()> {
    let storage = tempfile::tempdir()?;
    let project = tempfile::tempdir()?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let file = project.path().join("main.rs");
    fs::write(&file, "fn main() {}\n")?;
    let mut ui = Ui::start(dirs, Some(project.path()));
    ui.wait_for(|view, _| view.documents.len() == 1);
    ui.click("open-settings");
    ui.click("settings-nav-agent");
    ui.click("agent-mcp-toggle");
    ui.wait_for(|view, _| view.mcp.enabled() || view.mcp.error().is_some());
    let config = ui.frame(|view, _, _| view.mcp.config().unwrap());
    let mut client = HttpClient::from_config(&config)?;
    // Пока клиент ждёт HTTP-ответы, GPUI обрабатывает вызовы инструментов.
    let worker = thread::spawn(move || -> anyhow::Result<_> {
        let init = json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":PROTOCOL,"capabilities":{},"clientInfo":{"name":"Fixture","version":"1"}}});
        let ready = json!({"jsonrpc":"2.0","method":"notifications/initialized"});
        let read = json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"read_graph","arguments":{}}});
        let write = json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"write_file","arguments":{"path":"main.rs","text":"changed"}}});
        let publish = |id, title| json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":"publish_note","arguments":{"title":title,"body":"See the entry point."}}});
        let init = client.post(&init, 200)?;
        assert_eq!(
            init.pointer("/result/protocolVersion"),
            Some(&json!(PROTOCOL))
        );
        client.post(&ready, 202)?;
        let graph = client.post(&read, 200)?;
        assert!(graph.get("result").unwrap().to_string().contains("main.rs"));
        let denied = client.post(&write, 200)?;
        assert!(denied.get("error").is_some());
        for request in [publish(4, "A"), publish(5, "B")] {
            assert!(client.post(&request, 200)?.get("result").is_some());
        }
        Ok(client)
    });
    ui.wait_for(|_, _| worker.is_finished());
    let mut client = worker.join().unwrap()?;
    let id = ui.frame(|view, _, _| {
        let clients = view.mcp.clients();
        let notes = view.settings.as_ref().unwrap().notes();
        let titles = notes.iter().map(codeview_persistence::Note::title).collect::<Vec<_>>();
        assert_eq!(titles, ["B", "A"]);
        assert!(notes.iter().all(|note| matches!(note.source(), codeview_persistence::NoteSource::Agent(name) if name == "Fixture")));
        let (id, name) = clients.first().unwrap();
        assert_eq!(name, "Fixture");
        *id
    });
    ui.cx.update_window(ui.window, |_, window, cx| {
        use gpui_kit::test::TestWindowExt as _;
        window.click(("agent-disconnect", id), cx);
    })?;
    ui.wait_for(|view, _| view.mcp.clients().is_empty());
    let probe = thread::spawn(move || {
        let ping = json!({"jsonrpc":"2.0","id":6,"method":"ping"});
        client.post(&ping, 404)
    });
    ui.wait_for(|_, _| probe.is_finished());
    probe.join().unwrap()?;
    ui.click("agent-mcp-toggle");
    ui.frame(|view, _, _| assert!(!view.mcp.enabled()));
    assert_eq!(fs::read_to_string(file)?, "fn main() {}\n");
    Ok(())
}

#[test]
fn note_files_are_independent_of_links_and_only_the_owner_can_replace_them() -> anyhow::Result<()> {
    // Arrange: ссылка ведёт в один файл, а список содержит другой.
    let storage = tempfile::tempdir()?;
    let project = tempfile::tempdir()?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    for path in ["a.rs", "b.rs"] {
        fs::write(project.path().join(path), "fn run() {}\n")?;
    }
    let mut ui = Ui::start(dirs, Some(project.path()));
    ui.wait_for(|view, _| {
        view.documents.len() == 2
            && view
                .snapshot
                .as_ref()
                .is_some_and(|s| s.inventory().len() == 2)
    });
    let (id, linked, explicit) = ui.cx.update(|cx| {
        ui.view.update(cx, |view, cx| {
            let files = view.snapshot.as_ref().unwrap().inventory();
            let linked = files.keys().next().unwrap().clone();
            let explicit = files.keys().next_back().unwrap().clone();
            let body = crate::app::notes::markdown_link("A", &linked, None);
            let agent = |id| Some((id, "Assistant".to_owned()));
            let publish = json!({"title":"A","body":body,"files":[explicit]});
            let result = view
                .mcp_request((agent(1), "publish_note", publish), cx)
                .unwrap();
            let id = result.get("id").unwrap();
            assert!(view.notes.active.is_none());

            // Act: запрещаем подмену файлов и проверяем правку без files.
            let update = json!({"id":id,"title":"B","body":body});
            for file in [
                json!({"root":codeview_model::RootId::new(),"path":linked.path()}),
                json!({"root":linked.root(),"path":"missing.rs"}),
            ] {
                let invalid = json!({"id":id,"title":"X","body":"X","files":[linked,file]});
                assert!(
                    view.mcp_request((agent(1), "update_note", invalid), cx)
                        .is_err()
                );
            }
            let foreign = json!({"id":id,"title":"X","body":"X","files":[]});
            assert!(
                view.mcp_request((agent(2), "update_note", foreign), cx)
                    .is_err()
            );
            assert_eq!(
                view.settings
                    .as_ref()
                    .unwrap()
                    .notes()
                    .first()
                    .unwrap()
                    .title(),
                "A"
            );
            view.mcp_request((agent(1), "update_note", update), cx)
                .unwrap();

            // Assert: только отдельная команда меняет вид. Повторный вызов не снимает фокус.
            let note = view.settings.as_ref().unwrap().notes().first().unwrap();
            assert_eq!(note.files(), std::slice::from_ref(&explicit));
            let note_id = note.id();
            let command = codeview_commands::CommandId::new("mcp.show_note_files").unwrap();
            let registry = view.commands.as_ref().unwrap();
            assert_eq!(
                registry.descriptor(&command).unwrap().capability(),
                codeview_commands::Capability::MutateView
            );
            for _ in 0..2 {
                view.mcp_call(("show_note_files", json!({"id":id})), cx)
                    .unwrap();
                assert_eq!(view.notes.active, Some(note_id));
            }
            (note_id, linked, explicit)
        })
    });
    ui.wait_for(|view, cx| {
        let canvas = view.canvas.read(cx);
        canvas.code_card(&explicit).is_some() && canvas.code_card(&linked).is_none()
    });
    ui.cx.update(|cx| {
        ui.view.update(cx, |view, cx| {
            for files in [vec![linked], vec![]] {
                let update = json!({"id":id,"title":"B","body":"B","files":files});
                let author = Some((1, "Assistant".to_owned()));
                view.mcp_request((author, "update_note", update), cx)
                    .unwrap();
                assert_eq!(
                    view.settings
                        .as_ref()
                        .unwrap()
                        .notes()
                        .first()
                        .unwrap()
                        .files(),
                    files
                );
            }
        });
    });
    Ok(())
}

#[test]
fn tools_read_only_open_documents_and_never_execute_a_write() -> anyhow::Result<()> {
    let storage = tempfile::tempdir()?;
    let project = tempfile::tempdir()?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let source = project.path().join("lib.rs");
    fs::write(&source, "mod util;\n")?;
    fs::write(project.path().join("util.rs"), "pub fn run() {}\n")?;
    let mut ui = Ui::start(dirs, Some(project.path()));
    ui.wait_for(|view, _| view.documents.len() == 2);
    ui.cx.update(|cx| {
        ui.view.update(cx, |view, cx| {
            assert!(!view.mcp.enabled());
            assert!(view.mcp.config().is_none());
            let graph = view.mcp_call(("read_graph", json!({})), cx).unwrap();
            let files = graph.get("files").unwrap().as_array().unwrap();
            assert_eq!(files.len(), 2);
            let root = files.first().unwrap().get("root").unwrap();
            assert!(!graph.to_string().contains(project.path().to_str().unwrap()));
            let file = json!({"root":root,"path":"lib.rs"});
            let text = view.mcp_call(("read_file", file.clone()), cx).unwrap();
            assert_eq!(text.get("text"), Some(&json!("mod util;\n")));
            assert!(view.mcp_call(("write_file", file.clone()), cx).is_err());
            assert!(view.mcp_call(("workspace.rescan", json!({})), cx).is_err());
            let invalid = json!({"root":root,"path":"../lib.rs"});
            assert!(view.mcp_call(("read_file", invalid), cx).is_err());
            view.mcp_call(("focus_file", file), cx).unwrap();
            let selection = view.mcp_call(("read_selection", json!({})), cx).unwrap();
            assert!(selection.to_string().contains("lib.rs"));
        });
    });
    assert_eq!(fs::read_to_string(source)?, "mod util;\n");
    Ok(())
}
