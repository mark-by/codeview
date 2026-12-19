use std::{collections::BTreeSet, fs, path::PathBuf, sync::Arc};

use codeview_canvas::CanvasStatus;
use codeview_model::{RelativePath, RootId};
use codeview_persistence::{AppDirectories, FileTreeState, WorkspaceRoot};

use crate::app::file_tree::{FileTree, Tree};
use gpui_kit::test::{TestEventExt as _, TestWindowExt as _};
use gpui_kit::{MouseButton, SharedString};

use super::Ui;

fn choose_filter(ui: &mut Ui, label: &str) -> anyhow::Result<()> {
    ui.click("tree-filters");
    choose_menu_item(ui, label)
}

fn choose_menu_item(ui: &mut Ui, label: &str) -> anyhow::Result<()> {
    ui.cx.update_window(ui.window, |_, window, cx| {
        window.render_frame(cx);
        let position = window
            .within("popup-menu")
            .find_by_label(label)
            .bounds()
            .center();
        window.pointer_down(position, MouseButton::Left, cx);
        window.pointer_up(position, MouseButton::Left, cx);
    })?;
    ui.cx.run_until_parked();
    Ok(())
}

fn source_tree() -> anyhow::Result<(tempfile::TempDir, Ui)> {
    let workspace = tempfile::tempdir()?;
    let root = workspace.path().join("project");
    fs::create_dir_all(root.join("src"))?;
    fs::write(root.join("src/lib.rs"), "pub fn f() {}")?;
    fs::write(root.join("src/main.rs"), "fn main() {}")?;
    fs::write(root.join("build.rs"), "fn main() {}")?;
    let dirs = AppDirectories::from_roots(
        &workspace.path().join("support"),
        &workspace.path().join("cache"),
    );
    let mut ui = Ui::start(dirs, Some(&root));
    ui.wait_for(|view, cx| {
        view.canvas.read(cx).status() == CanvasStatus::Ready
            && view.files.row_count() == 2
            && view
                .snapshot
                .as_ref()
                .is_some_and(|snapshot| snapshot.status().is_terminal())
    });
    ui.frame(|view, window, cx| {
        assert!(window.try_find("tree-name:src/lib.rs").is_none());
        assert_eq!(view.documents.len(), 3);
        assert!(
            view.documents
                .keys()
                .all(|id| view.canvas.read(cx).code_card(id).is_some())
        );
    });
    ui.click("tree-fold:src");
    ui.wait_for(|view, _| view.files.row_count() == 4);
    // Rust уничтожает переменные в обратном порядке. Сначала закрываем окно с наблюдателем файлов.
    Ok((workspace, ui))
}

#[test]
fn clicking_names_focuses_file_then_folder_and_root_restores_fit() -> anyhow::Result<()> {
    let (_workspace, mut ui) = source_tree()?;

    ui.click("tree-name:src/lib.rs");
    let file_camera = ui.frame(|view, window, cx| {
        assert_eq!(window.find("tree-row:src/lib.rs").selected(), Some(true));
        let canvas = view.canvas.read(cx);
        let file = canvas
            .state()
            .selection()
            .selected_files()
            .next()
            .expect("выбран файл");
        assert_eq!(file.path().as_str(), "src/lib.rs");
        assert!(!canvas.is_fitted());
        *canvas.state().camera()
    });

    ui.click("tree-name:src");
    ui.frame(|view, window, cx| {
        let canvas = view.canvas.read(cx);
        let folder = canvas
            .state()
            .selection()
            .selected_folders()
            .next()
            .expect("выбрана папка");
        assert_eq!(folder.path().as_str(), "src");
        assert_eq!(window.find("tree-row:src").selected(), Some(true));
        assert_eq!(window.find("tree-row:src/lib.rs").selected(), Some(false));
        assert_ne!(*canvas.state().camera(), file_camera);
        assert!(!canvas.is_fitted());
        assert_eq!(window.find("tree-check:src/lib.rs").checked(), Some(true));
    });

    ui.click("tree-name:");
    ui.frame(|view, _, cx| {
        let canvas = view.canvas.read(cx);
        assert!(canvas.is_fitted());
        assert!(!canvas.state().selection().has_selection());
    });
    Ok(())
}

#[test]
fn repeated_hide_preserves_the_manual_exclusion_and_current_selection() -> anyhow::Result<()> {
    let (_workspace, mut ui) = source_tree()?;
    let hide_library = |ui: &mut Ui| {
        ui.cx.update(|cx| {
            ui.view
                .update(cx, |view, cx| view.hide_tree_path("src/lib.rs", cx));
        });
        ui.cx.run_until_parked();
    };

    ui.click("tree-check:src/main.rs");
    hide_library(&mut ui);
    ui.click("tree-name:build.rs");
    ui.frame(|view, window, cx| {
        assert_eq!(window.find("tree-check:src/lib.rs").checked(), Some(false));
        assert!(view.canvas.read(cx).state().selection().has_selection());
    });

    hide_library(&mut ui);

    ui.frame(|view, window, cx| {
        assert_eq!(window.find("tree-check:src/lib.rs").checked(), Some(false));
        assert_eq!(window.find("tree-check:src/main.rs").checked(), Some(false));
        let selection = view.canvas.read(cx).state().selection();
        let selected = selection
            .selected_files()
            .next()
            .expect("выделение сохранено");
        assert_eq!(selected.path().as_str(), "build.rs");
    });
    Ok(())
}

#[test]
fn hiding_the_last_visible_file_unchecks_its_mixed_folder() -> anyhow::Result<()> {
    let (_workspace, mut ui) = source_tree()?;
    ui.cx.update_window(ui.window, |_, window, cx| {
        let at = window.find("tree-name:src/lib.rs").bounds().center();
        window.pointer_down(at, MouseButton::Right, cx);
        window.pointer_up(at, MouseButton::Right, cx);
    })?;
    ui.cx.run_until_parked();
    choose_menu_item(&mut ui, "Hide file")?;
    ui.frame(|view, window, _| {
        assert_eq!(window.find("tree-check:src/lib.rs").checked(), Some(false));
        assert_eq!(
            view.files.check_state(Some("src")),
            gpui_kit::base::CheckboxState::Indeterminate
        );
    });

    ui.click("tree-check:src/main.rs");
    ui.frame(|_, window, _| {
        assert_eq!(window.find("tree-check:src").checked(), Some(false));
        assert_eq!(window.find("tree-check:build.rs").checked(), Some(true));
    });
    Ok(())
}

#[test]
fn file_filter_preferences_survive_restart_independently_of_the_canvas() -> anyhow::Result<()> {
    let storage = tempfile::tempdir()?;
    let project = tempfile::tempdir()?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    for file in ["main.rs", ".hidden.rs", "README.md"] {
        fs::write(project.path().join(file), "fn main() {}")?;
    }
    let mut ui = Ui::start(dirs.clone(), Some(project.path()));
    ui.wait_for(|view, _| view.files.row_count() == 3);
    choose_filter(&mut ui, "Only code")?;
    choose_filter(&mut ui, "Show hidden files")?;
    ui.wait_for(|view, _| view.files.row_count() == 1);
    drop(ui);

    let mut reopened = Ui::start(dirs, None);
    reopened.wait_for(|view, _| view.files.row_count() > 0 && view.documents.len() == 3);
    reopened.frame(|view, window, cx| {
        assert_eq!(view.files.row_count(), 1);
        assert!(window.find("tree-check:main.rs").visible());
        assert!(
            !view
                .canvas
                .read(cx)
                .state()
                .filters()
                .layout()
                .code_files_only()
        );
    });
    Ok(())
}

#[test]
fn resetting_filters_keeps_canvas_exclusions_and_restores_dotfiles() -> anyhow::Result<()> {
    let project = tempfile::tempdir()?;
    let storage = tempfile::tempdir()?;
    let root = project.path();
    fs::create_dir(root.join("src"))?;
    fs::write(root.join("src/lib.rs"), "pub fn f() {}")?;
    fs::write(root.join("src/main.rs"), "fn main() {}")?;
    fs::write(root.join("README.md"), "# Test")?;
    fs::write(root.join(".gitignore"), "target/\n")?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let mut ui = Ui::start(dirs, Some(root));
    ui.wait_for(|view, cx| {
        view.canvas.read(cx).status() == CanvasStatus::Ready && view.files.row_count() == 3
    });
    ui.click("tree-fold:src");
    ui.wait_for(|view, _| view.files.row_count() == 5);
    ui.click("tree-check:src/lib.rs");
    choose_filter(&mut ui, "Show hidden files")?;
    ui.wait_for(|view, _| view.files.row_count() == 4);
    ui.frame(|_, window, _| assert!(window.try_find("tree-check:.gitignore").is_none()));
    choose_filter(&mut ui, "Only code")?;
    ui.wait_for(|view, _| view.files.row_count() == 3);
    choose_filter(&mut ui, "Collapse all")?;
    ui.wait_for(|view, _| view.files.row_count() == 1);
    choose_filter(&mut ui, "Expand all")?;
    ui.wait_for(|view, _| view.files.row_count() == 3);
    ui.cx.update_window(ui.window, |_, window, cx| {
        window.click("tree-filter", cx);
        window.input("main.*", cx);
    })?;
    ui.wait_for(|view, _| view.files.row_count() == 2);

    choose_filter(&mut ui, "Reset filters")?;
    ui.wait_for(|view, cx| {
        view.tree_query.read(cx).value().is_empty() && view.files.row_count() == 5
    });
    ui.frame(|_, window, _| {
        assert!(window.find("tree-check:.gitignore").visible());
        assert_eq!(window.find("tree-check:src/lib.rs").checked(), Some(false));
    });
    ui.click("tree-check:src");
    ui.frame(|_, window, _| {
        assert_eq!(window.find("tree-check:src/lib.rs").checked(), Some(true));
        assert_eq!(window.find("tree-check:").checked(), Some(true));
    });
    Ok(())
}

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
    ui.click("tree-fold:src");
    ui.wait_for(|view, _| view.files.row_count() == 3);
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
        assert_eq!(view.canvas.read(cx).snapshot().expect("кадр").edges(), []);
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

fn multi_root_fixture() -> (WorkspaceRoot, WorkspaceRoot, Arc<Tree>) {
    let first = WorkspaceRoot::new(RootId::new(), PathBuf::from("/tmp/first")).expect("корень");
    let second = WorkspaceRoot::new(RootId::new(), PathBuf::from("/tmp/second")).expect("корень");
    let tree = Arc::new(Tree::new(
        ["src/lib.rs", "src/main.rs"]
            .into_iter()
            .map(|path| RelativePath::new(path).expect("путь")),
    ));
    (first, second, tree)
}

#[test]
fn selecting_two_files_releases_the_automatic_tree_focus() -> anyhow::Result<()> {
    let (_workspace, mut ui) = source_tree()?;
    ui.click("tree-fold:src");
    ui.wait_for(|view, _| view.files.row_count() == 2);
    let [first, second] = ui.frame(|view, _, _| {
        ["src/lib.rs", "src/main.rs"].map(|path| {
            view.documents
                .keys()
                .find(|file| file.path().as_str() == path)
                .expect("файл проекта")
                .clone()
        })
    });
    // Один файл раскрывает папку, два возвращают ручное состояние дерева.
    for (file, rows) in [(first, 4), (second, 2)] {
        ui.cx.update(|cx| {
            ui.view.update(cx, |view, cx| {
                view.canvas.update(cx, |canvas, _| {
                    canvas.state_mut().selection_mut().toggle_file(file);
                });
                view.sync_tree_focus(cx);
            });
        });
        ui.wait_for(|view, _| view.files.row_count() == rows);
    }
    ui.frame(|_, window, _| {
        assert!(window.try_find("tree-row:src/lib.rs").is_none());
    });
    Ok(())
}

#[test]
fn canvas_focus_scrolls_to_the_file_and_preserves_manual_branches() -> anyhow::Result<()> {
    let workspace = tempfile::tempdir()?;
    let root = workspace.path().join("project");
    for folder in ["manual", "src/deep", "src/another"] {
        fs::create_dir_all(root.join(folder))?;
        fs::write(root.join(folder).join("lib.rs"), "pub fn f() {}")?;
    }
    for index in 0..60 {
        fs::write(root.join(format!("manual/{index}.rs")), "fn f() {}")?;
    }
    let dirs = AppDirectories::from_roots(
        &workspace.path().join("support"),
        &workspace.path().join("cache"),
    );
    let mut ui = Ui::start(dirs, Some(&root));
    ui.wait_for(|view, cx| {
        view.canvas.read(cx).status() == CanvasStatus::Ready && view.documents.len() == 63
    });
    ui.click("tree-fold:manual");
    ui.wait_for(|view, _| view.files.row_count() == 63);
    let file = ui.frame(|view, _, _| {
        view.documents
            .keys()
            .find(|file| file.path().as_str() == "src/deep/lib.rs")
            .expect("вложенный файл")
            .clone()
    });

    ui.cx.update(|cx| {
        ui.view.update(cx, |view, cx| {
            view.canvas.update(cx, |canvas, cx| {
                canvas.reveal(&codeview_graph::NodeId::File(file), cx);
            });
        });
    });

    ui.wait_for(|view, _| view.files.row_count() == 66);
    ui.frame(|view, window, _| {
        let row = window.find("tree-row:src/deep/lib.rs");
        assert!(row.visible());
        assert_eq!(row.selected(), Some(true));
        assert!(window.try_find("tree-row:src/another/lib.rs").is_none());
        let settings = view.settings.as_ref().expect("настройки");
        let manual = RelativePath::new("manual").expect("папка");
        assert_eq!(settings.file_tree().expanded(), &BTreeSet::from([manual]));
    });
    ui.click("tree-fold:src/another");
    ui.wait_for(|view, _| view.files.row_count() == 67);
    ui.click("tree-name:");
    ui.wait_for(|view, _| view.files.row_count() == 66);
    ui.frame(|view, _, _| {
        let rows = view.files.row_keys();
        assert!(rows.iter().any(|key| key.ends_with(":src/another/lib.rs")));
        assert!(!rows.iter().any(|key| key.ends_with(":src/deep/lib.rs")));
    });
    Ok(())
}

#[test]
fn identical_paths_have_independent_visibility_and_qualified_rows() {
    let (first, second, tree) = multi_root_fixture();
    let hidden = [RelativePath::new("src/lib.rs").expect("путь")].into();
    let first_state = FileTreeState::new(hidden, BTreeSet::default(), (false, false));
    let mut files = FileTree::default();
    let visibility = files.load_roots([
        (first.clone(), Arc::clone(&tree), first_state),
        (second.clone(), Arc::clone(&tree), FileTreeState::default()),
    ]);
    files.rebuild_rows("");

    assert!(visibility.hides(first.id(), "src/lib.rs"));
    assert!(!visibility.hides(second.id(), "src/lib.rs"));
    assert!(files.is_root_path_hidden(first.id(), "src/lib.rs"));
    assert!(!files.is_root_path_hidden(second.id(), "src/lib.rs"));
    assert_eq!(files.row_count(), 4);
    for root in [first.id(), second.id()] {
        files.install_root_visibility(root, files.fold(root, Some("src")));
    }
    files.rebuild_rows("");
    assert_eq!(
        files.row_keys(),
        [
            format!("{}:", first.id().as_uuid()),
            format!("{}:src", first.id().as_uuid()),
            format!("{}:src/lib.rs", first.id().as_uuid()),
            format!("{}:src/main.rs", first.id().as_uuid()),
            format!("{}:", second.id().as_uuid()),
            format!("{}:src", second.id().as_uuid()),
            format!("{}:src/lib.rs", second.id().as_uuid()),
            format!("{}:src/main.rs", second.id().as_uuid()),
        ]
    );
}

#[test]
fn collapsing_one_root_does_not_collapse_the_other() {
    let (first, second, tree) = multi_root_fixture();
    let mut files = FileTree::default();
    files.load_roots([
        (first.clone(), Arc::clone(&tree), FileTreeState::default()),
        (second.clone(), Arc::clone(&tree), FileTreeState::default()),
    ]);
    let first_state = files.fold(first.id(), None);
    let second_state = files.fold(second.id(), Some("src"));
    assert!(first_state.root_collapsed());
    assert!(!second_state.root_collapsed());

    files.load_roots([
        (first.clone(), Arc::clone(&tree), first_state),
        (second.clone(), tree, second_state),
    ]);
    files.rebuild_rows("");

    assert_eq!(
        files.row_keys(),
        [
            format!("{}:", first.id().as_uuid()),
            format!("{}:", second.id().as_uuid()),
            format!("{}:src", second.id().as_uuid()),
            format!("{}:src/lib.rs", second.id().as_uuid()),
            format!("{}:src/main.rs", second.id().as_uuid()),
        ]
    );
}

#[test]
fn workspace_ui_toggles_only_the_selected_root() -> anyhow::Result<()> {
    let storage = tempfile::tempdir()?;
    let first = storage.path().join("first");
    let second = storage.path().join("second");
    for root in [&first, &second] {
        fs::create_dir_all(root.join("src"))?;
        fs::write(root.join("src/lib.rs"), "pub fn same() {}")?;
    }
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let mut ui = Ui::start(dirs, Some(&first));
    ui.wait_for(|view, _| view.documents.len() == 1);
    ui.cx.update(|cx| {
        ui.view
            .update(cx, |view, cx| view.add_folder(second.clone(), cx));
    });
    ui.wait_for(|view, _| view.files.is_multi_root() && view.files.row_count() == 4);
    let (first_id, second_id) = ui.frame(|view, _, _| {
        let roots = &view.settings.as_ref().expect("настройки").roots();
        let mut roots = roots.iter();
        (
            roots.next().expect("первый корень").id(),
            roots.next().expect("второй корень").id(),
        )
    });
    let key = |root: RootId, path: &str| format!("{}:{path}", root.as_uuid());

    let second_file = codeview_model::FileId::new(second_id, RelativePath::new("src/lib.rs")?);
    ui.cx.update(|cx| {
        ui.view.update(cx, |view, cx| {
            view.navigate_node(&codeview_graph::NodeId::File(second_file), cx);
        });
    });
    ui.wait_for(|view, _| view.files.row_count() == 5);
    ui.frame(|_, window, _| {
        let row = |root| SharedString::from(format!("tree-row:{}", key(root, "src/lib.rs")));
        assert!(window.try_find(row(first_id)).is_none());
        assert_eq!(window.find(row(second_id)).selected(), Some(true));
    });
    ui.click(&format!("tree-fold:{}", key(first_id, "src")));
    ui.wait_for(|view, _| view.files.row_count() == 6);
    ui.click(&format!("tree-name:{}", key(first_id, "src/lib.rs")));
    ui.wait_for(|view, _| view.files.row_count() == 5);
    ui.click(&format!("tree-fold:{}", key(second_id, "src")));
    ui.wait_for(|view, _| view.files.row_count() == 6);
    ui.click(&format!("tree-check:{}", key(first_id, "src/lib.rs")));
    ui.frame(|_, window, _| {
        assert_eq!(
            window
                .find(SharedString::from(format!(
                    "tree-check:{}",
                    key(first_id, "src/lib.rs")
                )))
                .checked(),
            Some(false)
        );
        assert_eq!(
            window
                .find(SharedString::from(format!(
                    "tree-check:{}",
                    key(second_id, "src/lib.rs")
                )))
                .checked(),
            Some(true)
        );
    });

    ui.click(&format!("tree-fold:{}", key(first_id, "")));
    ui.wait_for(|view, _| view.files.row_count() == 4);
    ui.frame(|_, window, _| {
        assert!(
            window
                .find(SharedString::from(format!(
                    "tree-name:{}",
                    key(second_id, "src/lib.rs")
                )))
                .visible()
        );
    });

    ui.click(&format!("workspace-root-menu:{}", second_id.as_uuid()));
    choose_menu_item(&mut ui, "Sync changes")?;
    ui.frame(|view, _, _| {
        let settings = view.settings.as_ref().expect("настройки");
        assert!(
            settings
                .options_for(first_id)
                .expect("первый")
                .sync_changes()
        );
        assert!(
            !settings
                .options_for(second_id)
                .expect("второй")
                .sync_changes()
        );
    });
    Ok(())
}
