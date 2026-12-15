use std::fs;

use codeview_canvas::{CanvasMode, CanvasStatus};
use codeview_persistence::AppDirectories;
use gpui_kit::test::TestWindowExt as _;

use super::Ui;

#[test]
fn file_matches_follow_the_file_selected_by_global_search() -> anyhow::Result<()> {
    let project = tempfile::tempdir()?;
    let storage = tempfile::tempdir()?;
    fs::write(project.path().join("first.rs"), "fn shared() {}\n")?;
    fs::write(
        project.path().join("second.rs"),
        "// target\nfn shared() {}\n",
    )?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let mut ui = Ui::start(dirs, Some(project.path()));
    ui.wait_for(|view, cx| {
        view.documents.len() == 2 && view.canvas.read(cx).status() == CanvasStatus::Ready
    });
    ui.query("first.rs");
    ui.enter();
    ui.click("navigation-find-in-code");
    ui.cx.update_window(ui.window, |_, window, cx| {
        window.click("find-in-file", cx);
        window.input("shared", cx);
        window.click("find-in-code", cx);
        window.input("target", cx);
    })?;
    ui.cx.run_until_parked();
    ui.frame(|_, window, _| assert!(window.find("search-file:first.rs:3").visible()));

    ui.click("search-code:second.rs:3");

    ui.frame(|_, window, _| {
        assert!(window.try_find("search-file:first.rs:3").is_none());
        assert!(window.find("search-file:second.rs:13").visible());
        assert!(window.find("search-code:second.rs:3").visible());
    });
    Ok(())
}

#[test]
fn code_search_applies_mask_and_case_to_grouped_matches() -> anyhow::Result<()> {
    // Arrange: регистрозависимый запрос и маска оставляют только две строки main.rs.
    let project = tempfile::tempdir()?;
    let storage = tempfile::tempdir()?;
    fs::write(project.path().join("main.rs"), "Alpha\nalpha\nalpha\n")?;
    fs::write(project.path().join("notes.md"), "alpha\n")?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let mut ui = Ui::start(dirs, Some(project.path()));
    ui.wait_for(|view, cx| {
        view.documents.len() == 2 && view.canvas.read(cx).status() == CanvasStatus::Ready
    });
    ui.click("navigation-find-in-code");
    ui.cx.update_window(ui.window, |_, window, cx| {
        window.click("search-code-mask", cx);
        window.input("*.rs", cx);
        window.click("search-code-case", cx);
        window.click("find-in-code", cx);
    })?;

    // Act: пользователь вводит запрос после настройки фильтров.
    ui.cx.update_window(ui.window, |_, window, cx| {
        window.input("alpha", cx);
    })?;
    ui.cx.run_until_parked();

    // Assert: результаты сгруппированы по main.rs и ведут к разным байтовым диапазонам.
    ui.frame(|_, window, _| {
        assert!(window.find("search-code-group:main.rs").visible());
        assert!(window.find("search-code:main.rs:6").visible());
        assert!(window.find("search-code:main.rs:12").visible());
        assert!(window.try_find("search-code:main.rs:0").is_none());
        assert!(window.try_find("search-code-group:notes.md").is_none());
    });
    Ok(())
}

#[test]
fn code_search_navigation_expands_target_group_and_stays_bounded() -> anyhow::Result<()> {
    // Arrange: каждый файл содержит одно совпадение, а группа second.rs свёрнута.
    let project = tempfile::tempdir()?;
    let storage = tempfile::tempdir()?;
    fs::write(project.path().join("first.rs"), "alpha\n")?;
    fs::write(project.path().join("second.rs"), "alpha\n")?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let mut ui = Ui::start(dirs, Some(project.path()));
    ui.wait_for(|view, cx| {
        view.documents.len() == 2 && view.canvas.read(cx).status() == CanvasStatus::Ready
    });
    ui.click("navigation-find-in-code");
    ui.cx.update_window(ui.window, |_, window, cx| {
        window.click("find-in-code", cx);
        window.input("alpha", cx);
    })?;
    ui.cx.run_until_parked();
    ui.click("search-code-group:second.rs");
    ui.frame(|_, window, _| {
        assert!(window.try_find("search-code:second.rs:0").is_none());
    });

    // Act: стрелки проверяют границы и дважды пересекают границу файлов.
    ui.click("search-code-previous");
    ui.canvas("previous-first", CanvasMode::Graph, "first.rs", 0);
    ui.click("search-code-next");
    ui.canvas("next-second", CanvasMode::Graph, "second.rs", 0);
    ui.click("search-code-previous");
    ui.canvas("previous-first", CanvasMode::Graph, "first.rs", 0);
    ui.click("search-code-next");
    ui.click("search-code-next");

    // Assert: последний hit остаётся выбранным, его группа раскрыта, запрос сохранён.
    ui.canvas("next-last", CanvasMode::Graph, "second.rs", 0);
    ui.frame(|_, window, _| {
        assert!(window.find("search-code:second.rs:0").visible());
        assert_eq!(window.find("find-in-code").value(), Some("alpha"));
    });
    Ok(())
}
