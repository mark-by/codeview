use std::fs;

use codeview_lsp::{Language, ServerState};
use codeview_model::ByteOffset;
use gpui_kit::test::TestWindowExt as _;

use super::open_project;
use crate::app::commands::ContextTarget;

#[test]
fn symbol_command_and_settings_use_the_second_roots_server() -> anyhow::Result<()> {
    // Arrange: в двух проектах совпадают путь и функция. Сервер есть только у первого.
    let first = tempfile::tempdir()?;
    let second = tempfile::tempdir()?;
    let storage = tempfile::tempdir()?;
    for root in [&first, &second] {
        fs::write(root.path().join("lib.rs"), "fn one() {}\n")?;
    }
    let mut ui = open_project(&first, &storage);
    ui.cx.update(|cx| {
        ui.view
            .update(cx, |view, cx| view.add_folder(second.path().to_owned(), cx));
    });
    ui.wait_for(|view, _| view.documents.len() == 2);
    let file = ui.frame(|view, _, _| {
        let primary = view.settings.as_ref().unwrap().root().id();
        view.documents
            .keys()
            .find(|file| file.root() != primary)
            .unwrap()
            .clone()
    });
    ui.cx.update(|cx| {
        ui.view.update(cx, |view, cx| {
            view.servers.insert(Language::Rust, ServerState::Running);
            view.servers_for_mut(file.root())
                .unwrap()
                .insert(Language::Rust, ServerState::NotInstalled);
            cx.notify();
        });
    });

    // Act: проверяем команду до выбора проекта в настройках.
    let reason = ui.frame(|view, _, cx| {
        let target = ContextTarget::Symbol {
            file: file.clone(),
            offset: ByteOffset::new(3),
        };
        view.context_actions(&target, cx)
            .into_iter()
            .find(|item| item.title() == "Show callers")
            .unwrap()
            .disabled_reason()
    });
    ui.cx.update_window(ui.window, |_, window, cx| {
        ui.view.update(cx, |view, cx| {
            view.open_root_servers((file.root(), window), cx);
        });
    })?;
    ui.cx.run_until_parked();

    // Assert: и команда, и настройки показывают отсутствие сервера второго проекта.
    assert_eq!(reason, Some("Language server not installed"));
    ui.frame(|_, window, _| {
        assert_eq!(
            window.find("language-server-status:rust").label(),
            Some("Not installed")
        );
    });
    Ok(())
}
