use std::fs;

use codeview_canvas::CanvasStatus;
use codeview_persistence::AppDirectories;
use gpui_kit::test::TestWindowExt as _;

use super::Ui;

#[test]
fn filtering_keeps_the_graph_and_does_not_follow_the_next_root() -> anyhow::Result<()> {
    let first = tempfile::tempdir()?;
    let second = tempfile::tempdir()?;
    let storage = tempfile::tempdir()?;
    fs::write(first.path().join("old.js"), "export const x = 1;")?;
    fs::write(first.path().join("main.rs"), "fn main() {}")?;
    fs::write(second.path().join("main.rs"), "fn main() {}")?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let mut ui = Ui::start(dirs, Some(first.path()));
    ui.wait_for(|view, cx| {
        view.canvas.read(cx).status() == CanvasStatus::Ready && view.documents.len() == 2
    });
    ui.cx.update_window(ui.window, |_, window, cx| {
        window.click("tree-filter", cx);
        window.input("*.js", cx);
    })?;
    ui.wait_for(|view, cx| {
        view.files.row_count() == 1 && view.tree_query.read(cx).value() == "*.js"
    });
    ui.frame(|view, window, cx| {
        assert!(window.find("tree-check:old.js").visible());
        assert!(window.try_find("tree-check:main.rs").is_none());
        assert!(
            view.documents
                .keys()
                .all(|file| view.canvas.read(cx).code_card(file).is_some())
        );
    });
    ui.cx.update_window(ui.window, |_, window, cx| {
        ui.view.update(cx, |view, cx| {
            view.switch_project((second.path().to_owned(), window), cx);
        });
    })?;
    ui.wait_for(|view, cx| {
        view.canvas.read(cx).status() == CanvasStatus::Ready && view.files.row_count() == 1
    });
    ui.frame(|view, window, cx| {
        assert!(view.tree_query.read(cx).value().is_empty());
        assert_eq!(window.find("tree-check:main.rs").checked(), Some(true));
    });
    Ok(())
}

#[test]
fn hiding_a_folder_removes_its_cards_and_edges_and_survives_restart() -> anyhow::Result<()> {
    let project = tempfile::tempdir()?;
    let root = project.path();
    fs::create_dir(root.join("src"))?;
    fs::write(root.join("src/lib.js"), "export const n = 1;")?;
    fs::write(root.join("app.js"), "import {n} from './src/lib.js';")?;
    let storage = tempfile::tempdir()?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let mut ui = Ui::start(dirs.clone(), Some(root));
    ui.wait_for(|view, cx| {
        view.canvas.read(cx).status() == CanvasStatus::Ready && view.documents.len() == 2
    });
    ui.frame(|_, window, _| {
        assert_eq!(window.find("tree-check:src/lib.js").checked(), Some(true));
    });
    ui.click("tree-check:src");
    ui.wait_for(|view, cx| {
        let canvas = view.canvas.read(cx);
        let file = view
            .documents
            .keys()
            .find(|f| f.path().as_str() == "src/lib.js")
            .expect("файл");
        canvas.code_card(file).is_none() && canvas.snapshot().is_some_and(|s| s.edges().is_empty())
    });
    ui.click("tree-fold:src");
    drop(ui);

    let mut ui = Ui::start(dirs, None);
    ui.wait_for(|view, cx| {
        view.canvas.read(cx).status() == CanvasStatus::Ready && view.documents.len() == 2
    });
    ui.frame(|view, window, cx| {
        assert_eq!(window.find("tree-check:src").checked(), Some(false));
        assert!(window.try_find("tree-check:src/lib.js").is_none());
        assert!(
            view.canvas
                .read(cx)
                .snapshot()
                .expect("кадр")
                .edges()
                .is_empty()
        );
    });
    ui.click("tree-fold:src");
    ui.click("tree-check:src/lib.js");
    ui.wait_for(|view, cx| {
        view.canvas
            .read(cx)
            .snapshot()
            .is_some_and(|s| !s.edges().is_empty())
    });
    assert!(root.join("src/lib.js").exists());
    Ok(())
}
