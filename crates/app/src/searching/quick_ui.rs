use std::fs;

use codeview_canvas::CanvasStatus;
use codeview_persistence::AppDirectories;
use gpui_kit::test::TestWindowExt as _;

use super::Ui;

fn project_ui(root: &std::path::Path, files: usize) -> anyhow::Result<(Ui, tempfile::TempDir)> {
    let storage = tempfile::tempdir()?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let mut ui = Ui::start(dirs, Some(root));
    ui.wait_for(|view, cx| {
        view.documents.len() == files
            && view
                .snapshot
                .as_ref()
                .is_some_and(|s| s.status().is_terminal())
            && view.canvas.read(cx).status() == CanvasStatus::Ready
    });
    Ok((ui, storage))
}

#[test]
fn quick_rapid_typing_replaces_pending_results_before_enter() -> anyhow::Result<()> {
    // Arrange: первый запрос находит другой файл.
    let project = tempfile::tempdir()?;
    fs::write(project.path().join("initial_alpha.rs"), "fn a() {}")?;
    fs::write(project.path().join("initial_hydrogen.rs"), "fn b() {}")?;
    let (mut ui, _storage) = project_ui(project.path(), 2)?;
    ui.query("initial_alpha");

    // Act: вводим исходный запрос без ожидания фонового поиска между буквами.
    ui.cx.update_window(ui.window, |_, window, cx| {
        window.press("secondary-a", cx);
        for ch in "initial_hydrogen.rs".chars() {
            window.input(&ch.to_string(), cx);
        }
    })?;
    ui.cx.run_until_parked();

    // Assert: первый результат не вернулся после завершения всех задач.
    ui.frame(|_, window, _| {
        assert!(window.find("search-path:initial_hydrogen.rs").visible());
        assert!(window.try_find("search-path:initial_alpha.rs").is_none());
    });
    Ok(())
}

#[test]
fn quick_distinguishes_symbols_by_path_and_line_and_clicks_the_second() -> anyhow::Result<()> {
    // Arrange: два объявления с одним именем в разных файлах.
    let project = tempfile::tempdir()?;
    let folder = project.path().join("physics");
    fs::create_dir(&folder)?;
    fs::write(folder.join("a.rs"), "fn populate_hydrogen() {}")?;
    fs::write(folder.join("b.rs"), "\nfn populate_hydrogen() {}")?;
    let (mut ui, _storage) = project_ui(project.path(), 2)?;

    // Act: уточняем запрос с папки до символа и выбираем вторую строку мышью.
    ui.query("phscs");
    ui.frame(|_, window, _| assert!(window.find("search-path:physics").visible()));
    ui.query("pplthdr");
    let second = "quick-symbol:physics/b.rs:4";
    ui.frame(|_, window, _| {
        let label = window.find(second);
        assert!(label.label().is_some_and(|s| s.ends_with("physics/b.rs:2")));
        assert!(window.find("quick-symbol:physics/a.rs:3").visible());
    });
    ui.click(second);

    // Assert: холст подсветил диапазон в выбранном файле, а не только файл.
    ui.frame(|view, window, cx| {
        assert!(window.try_find(second).is_none());
        let canvas = view.canvas.read(cx);
        assert!(canvas.has_navigation_highlight());
        let file = canvas
            .state()
            .selection()
            .selected_files()
            .next()
            .map(|file| file.path().as_str());
        assert_eq!(file, Some("physics/b.rs"));
    });
    Ok(())
}

#[test]
fn quick_keeps_recent_file_when_same_revision_replaces_index() -> anyhow::Result<()> {
    // Arrange: пользователь открыл файл до повторной публикации индекса.
    let project = tempfile::tempdir()?;
    fs::write(project.path().join("main.rs"), "fn main() {}")?;
    let (mut ui, _storage) = project_ui(project.path(), 1)?;
    ui.query("main.rs");
    ui.enter();

    // Act: как при переходе Inventory → Ready, меняется индекс, но не ревизия.
    let snapshot = ui.frame(|view, _, _| view.snapshot.clone());
    let snapshot = snapshot.ok_or_else(|| anyhow::anyhow!("Нет снимка проекта"))?;
    let prepared = crate::app::runtime::prepare_snapshot(&snapshot)?;
    ui.cx.update(|cx| {
        ui.view.update(cx, |view, cx| {
            view.accept_snapshot(&snapshot, cx);
            view.apply_prepared(Ok(prepared), cx);
        });
    });
    ui.press(&["cmd-p"]);

    // Assert: без запроса виден ранее открытый файл.
    ui.frame(|_, window, _| {
        assert!(
            window
                .try_find("search-path:main.rs")
                .is_some_and(|row| row.visible())
        );
    });
    Ok(())
}

#[test]
fn quick_opens_fuzzy_file_with_arrows_then_shows_recent_target() -> anyhow::Result<()> {
    // Arrange: оба имени содержат буквы запроса в одном порядке.
    let project = tempfile::tempdir()?;
    fs::write(project.path().join("initial_alpha.rs"), "fn a() {}")?;
    fs::write(project.path().join("initial_beta.rs"), "fn b() {}")?;
    let (mut ui, _storage) = project_ui(project.path(), 2)?;

    // Act: выбираем второй файл с клавиатуры и снова открываем поиск.
    ui.query("ItLrs");
    ui.press(&["down", "up", "down", "enter"]);
    ui.frame(|view, window, cx| {
        assert!(window.try_find("search-path:initial_beta.rs").is_none());
        let selection = view.canvas.read(cx).state().selection();
        let file = selection
            .selected_files()
            .next()
            .map(|file| file.path().as_str());
        assert_eq!(file, Some("initial_beta.rs"));
    });
    ui.press(&["cmd-p"]);

    // Assert: без запроса виден только открытый файл.
    ui.frame(|_, window, _| {
        assert!(window.find("search-path:initial_beta.rs").visible());
        assert!(window.try_find("search-path:initial_alpha.rs").is_none());
    });
    Ok(())
}

#[test]
fn quick_virtualizes_many_hits_and_scrolls_selection_without_moving_camera() -> anyhow::Result<()> {
    // Arrange: совпадений намного больше, чем видимых строк окна.
    let project = tempfile::tempdir()?;
    for ix in 0..128 {
        fs::write(
            project.path().join(format!("initial_{ix:03}.rs")),
            "fn f() {}",
        )?;
    }
    let (mut ui, _storage) = project_ui(project.path(), 128)?;
    let before = ui.frame(|view, _, cx| *view.canvas.read(cx).state().camera());

    // Act: первый символ исходного запроса совпадает со всеми файлами.
    ui.query("i");
    let last = "search-path:initial_127.rs";
    ui.frame(|_, window, _| {
        assert!(window.find("search-path:initial_000.rs").visible());
        assert!(window.try_find(last).is_none());
    });
    ui.press(&["down"; 127]);

    // Assert: последняя строка появилась в окне. Отмена сохраняет камеру.
    ui.frame(|_, window, _| assert!(window.find(last).visible()));
    ui.press(&["escape"]);
    ui.frame(|view, window, cx| {
        assert!(window.try_find(last).is_none());
        assert_eq!(*view.canvas.read(cx).state().camera(), before);
    });
    Ok(())
}
