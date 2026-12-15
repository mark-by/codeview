use std::fs;

use codeview_persistence::AppDirectories;
use serde_json::json;

use super::Ui;

#[cfg(unix)]
#[test]
fn bridge_fixture() -> anyhow::Result<()> {
    let Some(path) = std::env::var_os("CODEVIEW_TEST_BRIDGE") else {
        return Ok(());
    };
    crate::run_stdio(std::path::Path::new(&path))
}

#[cfg(unix)]
#[test]
fn disconnect_revokes_an_initialized_stdio_client() -> anyhow::Result<()> {
    use serde_json::Value;
    use std::{
        io::{BufRead as _, BufReader, Write as _},
        process::{Command, Stdio},
    };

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
    let json: Value = serde_json::from_str(&config)?;
    let config = json.pointer("/mcpServers/codeview").unwrap();
    let args = config.get("args").unwrap().as_array().unwrap();
    let [flag, socket] = args.as_slice() else {
        panic!("Ожидались флаг и путь сокета")
    };
    assert_eq!(flag, "--mcp-stdio");
    let binary = std::env::var_os("CODEVIEW_TEST_BINARY");
    let harness = binary.is_none();
    let mut command = if let Some(path) = binary {
        let mut command = Command::new(path);
        command.args(args.iter().map(|arg| arg.as_str().unwrap()));
        command
    } else {
        let mut command = Command::new(config.get("command").unwrap().as_str().unwrap());
        command
            .args([
                "--exact",
                "tests::dual_ui::mcp::bridge_fixture",
                "--nocapture",
            ])
            .env("CODEVIEW_TEST_BRIDGE", socket.as_str().unwrap());
        command
    };
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut input = child.stdin.take().unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap());
    let (tx, rx) = std::sync::mpsc::channel();
    let client = std::thread::spawn(move || {
        let mut banner = String::new();
        while harness && !banner.contains("running 1 test") {
            assert_ne!(output.read_line(&mut banner).unwrap(), 0);
        }
        let init = json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"Fixture","version":"1"}}});
        let ready = json!({"jsonrpc":"2.0","method":"notifications/initialized"});
        let read = json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"read_graph","arguments":{}}});
        let write = json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"write_file","arguments":{"path":"main.rs","text":"changed"}}});
        for request in [init, ready, read, write] {
            writeln!(input, "{request}").unwrap();
            if request.get("id").is_some() {
                let mut line = String::new();
                output.read_line(&mut line).unwrap();
                tx.send(serde_json::from_str::<Value>(&line).unwrap())
                    .unwrap();
            }
        }
        for line in output.lines() {
            assert!(!line.unwrap().contains("jsonrpc"));
        }
    });
    let replies = std::cell::RefCell::new(Vec::new());
    ui.wait_for(|_, _| {
        replies.borrow_mut().extend(rx.try_iter());
        replies.borrow().len() == 3
    });
    let replies = replies.into_inner();
    let [init, graph, denied] = replies.as_slice() else {
        anyhow::bail!("Клиент не получил три ответа");
    };
    assert!(init.get("result").is_some());
    assert!(graph.get("result").unwrap().to_string().contains("main.rs"));
    assert!(denied.get("error").is_some());
    let id = ui.frame(|view, _, _| {
        let clients = view.mcp.clients();
        let (id, name) = clients.first().unwrap();
        assert_eq!(name, "Fixture");
        *id
    });
    ui.cx.update_window(ui.window, |_, window, cx| {
        use gpui_kit::test::TestWindowExt as _;
        window.click(("agent-disconnect", id), cx);
    })?;
    ui.wait_for(|view, _| view.mcp.clients().is_empty());
    ui.wait_for(|_, _| client.is_finished());
    client.join().unwrap();
    assert!(child.wait()?.success());
    ui.click("agent-mcp-toggle");
    ui.frame(|view, _, _| assert!(!view.mcp.enabled()));
    assert_eq!(fs::read_to_string(file)?, "fn main() {}\n");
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
