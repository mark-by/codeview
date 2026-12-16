use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use std::{fs, thread};

use codeview_canvas::{CanvasMode, CanvasStatus};
use codeview_graph::NodeId;
use codeview_lsp::{Language, ServerState};
use codeview_model::RootId;
use codeview_persistence::{
    AppDirectories, Panel, WorkspaceMode, WorkspaceRoot, WorkspaceSettings, WorkspaceStore,
};
use codeview_search::SearchOutcome;
use gpui_kit::assets::AllAssets;
use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Bounds, Entity, HeadlessAppContext, NoopTextSystem,
    Window, WindowBounds, WindowOptions, px, size,
};

use crate::{CodeView, bind_keys, install_theme};

mod appearance;
mod changes;
mod code_search;
mod connections;
mod context_actions;
mod context_menu;
mod file_tree;
mod history;
mod lenses;
mod mcp;
mod note_explanations;
mod note_links;
mod notes;
mod panel_resize;
mod preferences;
#[path = "../searching/quick_ui.rs"]
mod quick_ui;
mod roots;
mod saved_views;
mod server_control;
mod shortcut_confirmation;
mod symbol_click;
mod title_bar;

const CHECKBOX: &str = "skip-project-gitignore";
const IGNORED: &str = "a-generated/nested/value.js";
const CODE: &str = "z-src/value.js";

struct Ui {
    cx: HeadlessAppContext,
    window: AnyWindowHandle,
    view: Entity<CodeView>,
}

impl Ui {
    fn start(dirs: AppDirectories, root: Option<&Path>) -> Self {
        let mut cx =
            HeadlessAppContext::with_asset_source(Arc::new(NoopTextSystem), Arc::new(AllAssets));
        let (window, view) = cx.update(|cx| {
            gpui_kit::init(cx);
            install_theme(cx);
            bind_keys(cx);
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(1280.), px(900.)),
                    ))),
                    show: false,
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| CodeView::new(window, cx, dirs, root.map(Path::to_owned))),
            )
            .expect("open headless CodeView")
        });
        Self {
            cx,
            window: window.into(),
            view,
        }
    }

    fn frame<R>(&mut self, f: impl FnOnce(&CodeView, &mut Window, &App) -> R) -> R {
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                f(self.view.read(cx), window, cx)
            })
            .expect("headless CodeView frame")
    }

    fn click(&mut self, id: &str) {
        self.cx
            .update_window(self.window, |_, window, cx| window.click(id.to_owned(), cx))
            .expect("dispatch pointer click");
        self.cx.run_until_parked();
    }

    fn press(&mut self, keys: &[&str]) {
        self.cx
            .update_window(self.window, |_, window, cx| {
                for key in keys {
                    window.press(key, cx);
                }
            })
            .expect("dispatch keystrokes");
        self.cx.run_until_parked();
    }

    fn wait_ready(&mut self, skip: bool) {
        self.wait_for(|view, cx| {
            view.snapshot.as_ref().is_some_and(|snapshot| {
                snapshot.status().is_terminal() && snapshot.inventory().len() == 4
            }) && view.canvas.read(cx).status() == CanvasStatus::Ready
                && view.search_index.as_ref().is_some_and(|index| {
                    matches!(index.find_paths(IGNORED), SearchOutcome::Matches(paths)
                        if paths.len() == 1 && paths.iter().all(|path| index.tree_only(path) == skip))
                })
                && view.documents.keys().any(|id| id.path().as_str() == IGNORED) != skip
        });
    }

    fn wait_for(&mut self, ready: impl Fn(&CodeView, &App) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            self.cx.run_until_parked();
            if self.frame(|view, _, cx| ready(view, cx)) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "workspace did not reach ready state"
            );
            // Даем реальным Tokio и watcher потокам доставить snapshot в GPUI.
            thread::park_timeout(Duration::from_millis(2));
        }
    }

    fn checkbox(&mut self, name: &str, expected: bool) {
        self.frame(|_, window, _| {
            let checkbox = window.find(CHECKBOX);
            assert!(checkbox.visible());
            assert_eq!(checkbox.checked(), Some(expected));
            println!(
                "{name}: GPUI checkbox checked={:?} bounds={:?}",
                checkbox.checked(),
                checkbox.bounds()
            );
        });
    }

    fn query(&mut self, text: &str) {
        self.click("navigation-local-files");
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.click("workspace-search", cx);
                window.press("secondary-a", cx);
                window.input(text, cx);
                assert_eq!(window.find("workspace-search").value(), Some(text));
            })
            .expect("type path query");
        self.cx.run_until_parked();
    }

    fn enter(&mut self) {
        self.cx
            .update_window(self.window, |_, window, cx| window.press("enter", cx))
            .expect("submit path query");
        self.cx.run_until_parked();
    }

    fn canvas(&mut self, name: &str, mode: CanvasMode, chosen: &str, edges: usize) {
        self.frame(|view, _, cx| {
            let canvas = view.canvas.read(cx);
            let frame = canvas.snapshot().expect("ready canvas frame");
            let selected = canvas
                .state()
                .selection()
                .selected_files()
                .next()
                .expect("search selected a file")
                .path()
                .as_str();
            assert_eq!(selected, chosen);
            assert_eq!(canvas.mode(), mode);
            assert!(
                frame.nodes().iter().any(|node| matches!(
                    node.id(), NodeId::File(id) if id.path().as_str() == chosen
                )),
                "the selected file must have a rendered node"
            );
            assert_eq!(frame.edges().len(), edges);
            println!(
                "{name}: mode={mode:?} selected={selected} nodes={} edges={edges}",
                frame.nodes().len()
            );
        });
    }
}

#[test]
fn find_in_file_accepts_input_only_after_selecting_a_code_file() -> anyhow::Result<()> {
    // Arrange: индекс готов, но пользователь ещё не выбрал файл.
    let project = tempfile::tempdir()?;
    let storage = tempfile::tempdir()?;
    fs::write(project.path().join("main.rs"), "fn main() {}\n")?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let mut ui = Ui::start(dirs, Some(project.path()));
    ui.wait_for(|view, cx| {
        view.canvas.read(cx).status() == CanvasStatus::Ready && view.documents.len() == 1
    });
    ui.click("navigation-find-in-code");
    ui.cx.update_window(ui.window, |_, window, cx| {
        window.click("find-in-file", cx);
        window.input("ignored", cx);
        assert_eq!(window.find("find-in-file").value(), Some(""));
    })?;

    // Act: выбираем файл через поиск путей и ищем в нём имя функции.
    ui.query("main.rs");
    ui.enter();
    ui.click("navigation-find-in-code");
    ui.cx.update_window(ui.window, |_, window, cx| {
        window.click("find-in-file", cx);
        window.input("main", cx);
        assert_eq!(window.find("find-in-file").value(), Some("main"));
    })?;
    ui.cx.run_until_parked();

    // Assert: поиск показывает совпадение в первой строке выбранного файла.
    ui.frame(|_, window, _| {
        assert_eq!(
            window.find("search-file:main.rs:3").label(),
            Some("main.rs:1")
        );
    });
    Ok(())
}

#[test]
fn files_sidebar_hides_and_returns_before_opening_a_project() -> anyhow::Result<()> {
    // Arrange: окно без проекта показывает Files и кнопку открытия папки.
    let storage = tempfile::tempdir()?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let mut ui = Ui::start(dirs, None);
    let files_visible = |_: &CodeView, window: &mut Window, _: &App| {
        assert_eq!(window.find("navigation-local-files").selected(), Some(true));
        assert!(window.find("navigation-open-folder").visible());
    };
    ui.frame(files_visible);
    ui.click("workspace-search");

    // Act: скрываем единственную панель и возвращаем её тем же сочетанием.
    ui.press(&["cmd-."]);
    ui.frame(|_, window, _| {
        assert!(window.try_find("navigation-local-files").is_none());
        assert!(window.try_find("navigation-open-folder").is_none());
    });
    ui.press(&["cmd-."]);

    // Assert: снова доступно открытие папки из Files.
    ui.frame(files_visible);
    Ok(())
}

#[test]
fn files_and_search_share_a_row_above_the_workspace_status() -> anyhow::Result<()> {
    // Arrange: открываем проект с одним файлом.
    let project = tempfile::tempdir()?;
    let storage = tempfile::tempdir()?;
    fs::write(project.path().join("main.rs"), "fn main() {}\n")?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let mut ui = Ui::start(dirs, Some(project.path()));
    ui.wait_for(|view, cx| {
        view.canvas.read(cx).status() == CanvasStatus::Ready
            && view
                .snapshot
                .as_ref()
                .is_some_and(|s| s.status().is_terminal())
    });

    // Act: переходим от дерева к поиску.
    ui.click("navigation-find-in-code");

    // Assert: вкладки остаются рядом, а статус — под поиском.
    ui.frame(|_, window, _| {
        let files = window.find("navigation-local-files").bounds();
        let search = window.find("navigation-find-in-code").bounds();
        assert_eq!(files.top(), search.top());
        assert!(files.right() <= search.left());
        let status = window.find("workspace-status");
        assert_eq!(status.label(), Some("1 file"));
        assert!(status.bounds().top() > window.find("find-in-code").bounds().bottom());
        assert!(status.bounds().left() >= files.left());
        assert!(status.bounds().right() <= search.right());
    });
    ui.press(&["cmd-."]);
    ui.frame(|_, window, _| {
        assert!(window.try_find("navigation-local-files").is_none());
        assert!(window.try_find("workspace-status").is_none());
    });
    Ok(())
}

#[test]
fn legacy_tree_map_opens_files_and_persists_toolbar_return_to_graph() -> anyhow::Result<()> {
    // Arrange: в старом проекте открыты и карта, и её панель.
    let project = tempfile::tempdir()?;
    let storage = tempfile::tempdir()?;
    fs::write(project.path().join("main.rs"), "fn main() {}\n")?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let store = WorkspaceStore::open(&dirs)?;
    let root = WorkspaceRoot::new(RootId::new(), project.path().canonicalize()?)?;
    let mut settings = WorkspaceSettings::new(root);
    settings.set_mode(WorkspaceMode::TreeMap);
    settings.panels_mut().set_visible(Panel::TreeMap, true);
    store.save(&settings)?;
    let mut ui = Ui::start(dirs, None);
    ui.wait_for(|view, cx| view.canvas.read(cx).status() == CanvasStatus::Ready);
    ui.frame(|view, window, cx| {
        assert_eq!(view.canvas.read(cx).mode(), CanvasMode::TreeMap);
        assert_eq!(window.find("navigation-local-files").selected(), Some(true));
        assert!(window.try_find("navigation-tree-map").is_none());
    });

    // Act: возвращаемся к графу через панель холста.
    ui.click("canvas-mode-graph");
    drop(ui);

    // Assert: после закрытия остаются граф и панель файлов.
    let saved = store.load()?.expect("настройки после возврата к графу");
    assert_eq!(saved.mode(), WorkspaceMode::CodeGraph);
    assert!(saved.panels().is_visible(Panel::LocalFiles));
    assert!(!saved.panels().is_visible(Panel::TreeMap));
    Ok(())
}

#[test]
fn ordinary_edge_limit_controls_share_state_and_restore_after_restart() -> anyhow::Result<()> {
    let project = tempfile::tempdir()?;
    let storage = tempfile::tempdir()?;
    fs::write(project.path().join("main.rs"), "fn main() {}\n")?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let store = WorkspaceStore::open(&dirs)?;
    let root = WorkspaceRoot::new(RootId::new(), project.path().to_path_buf())?;
    // Снимок без переопределения кодируется так же, как до появления лимита.
    store.save(&WorkspaceSettings::new(root))?;
    let connections = "connections-ordinary-edge-limit";
    let dialog = "settings-ordinary-edge-limit";
    let ready = |view: &CodeView, cx: &App| view.canvas.read(cx).status() == CanvasStatus::Ready;

    let mut ui = Ui::start(dirs.clone(), None);
    ui.wait_for(ready);
    ui.click("canvas-quick-settings");
    ui.frame(|_, window, _| {
        assert_eq!(
            window.find(connections).label(),
            Some("Max visible edges: 128")
        );
    });
    // Act: меняем лимит в быстрых настройках и проверяем его в Graph.
    ui.click(connections);
    ui.press(&["down", "enter"]);
    ui.frame(|_, window, _| {
        assert_eq!(
            window.find(connections).label(),
            Some("Max visible edges: 32")
        );
    });
    ui.press(&["escape"]);
    ui.click("open-settings");
    ui.frame(|_, window, _| {
        assert_eq!(window.find(dialog).label(), Some("Max visible edges: 32"));
    });
    ui.click(dialog);
    ui.press(&["down", "down", "enter"]);
    ui.frame(|_, window, _| {
        assert_eq!(window.find(dialog).label(), Some("Max visible edges: 64"));
    });
    // Assert: обратное изменение видно сразу и после перезапуска.
    ui.press(&["escape"]);
    ui.click("canvas-quick-settings");
    ui.frame(|_, window, _| {
        assert_eq!(
            window.find(connections).label(),
            Some("Max visible edges: 64")
        );
    });
    drop(ui);

    assert_eq!(
        store
            .load()?
            .expect("сохранённые настройки")
            .filters()
            .ordinary_edge_limit(),
        Some(64),
    );
    let mut ui = Ui::start(dirs, None);
    ui.wait_for(ready);
    ui.click("canvas-quick-settings");
    ui.frame(|_, window, _| {
        assert_eq!(
            window.find(connections).label(),
            Some("Max visible edges: 64")
        );
    });
    Ok(())
}

#[test]
fn dependency_switch_changes_only_a_ready_graph_and_tracks_both_panels() -> anyhow::Result<()> {
    let storage = tempfile::tempdir()?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let mut ui = Ui::start(dirs.clone(), None);
    ui.click("open-settings");
    ui.frame(|_, window, _| {
        assert_eq!(window.find("settings-dependencies").disabled(), Some(true));
    });
    drop(ui);

    let project = tempfile::tempdir()?;
    fs::write(project.path().join("main.rs"), "fn main() {}\n")?;
    let mut ui = Ui::start(dirs, Some(project.path()));
    ui.wait_for(|view, cx| view.canvas.read(cx).status() == CanvasStatus::Ready);
    let visible = |view: &CodeView, _: &mut Window, cx: &App| {
        view.canvas
            .read(cx)
            .state()
            .filters()
            .display()
            .dependencies_visible()
    };
    let initial = ui.frame(visible);
    ui.click("canvas-quick-settings");
    ui.click("connections-dependencies");
    assert_ne!(ui.frame(visible), initial);
    ui.press(&["escape"]);
    ui.click("open-settings");
    ui.frame(|_, window, _| {
        assert_eq!(
            window.find("settings-dependencies").checked(),
            Some(!initial)
        );
    });
    ui.click("settings-dependencies");
    assert_eq!(ui.frame(visible), initial);
    Ok(())
}

#[test]
fn language_servers_navigation_shows_all_states_without_executable_paths() -> anyhow::Result<()> {
    // Arrange: в открытом Settings есть Graph и два языка с фиктивными путями серверов.
    let storage = tempfile::tempdir()?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let executable = PathBuf::from("/opt/codeview-private/rust-analyzer");
    let executable_text = executable.to_string_lossy();
    let mut ui = Ui::start(dirs, None);
    ui.cx.update(|cx| {
        ui.view.update(cx, |view, cx| {
            for language in [Language::CSharp, Language::Rust] {
                view.servers.insert(
                    language,
                    ServerState::Ready {
                        executable: executable.clone(),
                    },
                );
            }
            cx.notify();
        });
    });
    ui.click("open-settings");
    ui.frame(|_, window, _| {
        assert!(window.find("settings-ordinary-edge-limit").visible());
    });

    // Act: пользователь переходит из Graph в Language servers.
    ui.click("settings-nav-language-servers");

    // Assert: навигация заменяет Graph списком языков с человекочитаемыми именами.
    ui.frame(|_, window, _| {
        assert!(window.try_find("settings-ordinary-edge-limit").is_none());
        assert_eq!(
            window.find("language-server-name:csharp").label(),
            Some("C#")
        );
        assert_eq!(
            window.find("language-server-name:rust").label(),
            Some("Rust")
        );
    });

    let states = [
        (ServerState::NotInstalled, "Not installed"),
        (
            ServerState::Ready {
                executable: executable.clone(),
            },
            "Ready",
        ),
        (ServerState::Starting, "Starting"),
        (ServerState::Running, "Running"),
        (
            ServerState::Failed {
                reason: "Handshake failed".to_owned(),
            },
            "Failed",
        ),
    ];
    for (state, expected) in states {
        // Act: владелец меняет состояние Rust, пока Language servers открыт.
        ui.cx.update(|cx| {
            ui.view.update(cx, |view, cx| {
                view.servers.insert(Language::Rust, state);
                cx.notify();
            });
        });

        // Assert: открытый список показывает новый статус, но не раскрывает executable path.
        ui.frame(|_, window, _| {
            assert_eq!(
                window.find("language-server-status:rust").label(),
                Some(expected)
            );
            let labels = window
                .elements()
                .into_iter()
                .filter_map(|element| element.label().map(str::to_owned))
                .collect::<Vec<_>>();
            assert!(
                !labels
                    .iter()
                    .any(|label| label.contains(executable_text.as_ref())),
                "executable path leaked into accessibility labels: {labels:?}"
            );
            let failure = window.try_find("language-server-failure:rust");
            assert_eq!(
                failure.as_ref().and_then(|element| element.label()),
                (expected == "Failed").then_some("Handshake failed")
            );
        });
    }
    Ok(())
}

#[test]
fn gitignore_checkbox_updates_search_and_canvas_and_restores_after_restart() -> anyhow::Result<()> {
    let project = tempfile::tempdir()?;
    let storage = tempfile::tempdir()?;
    let root = project.path();
    fs::create_dir_all(root.join("a-generated/nested"))?;
    fs::create_dir_all(root.join("z-src"))?;
    fs::write(root.join(".gitignore"), "a-generated/\n")?;
    fs::write(
        root.join("main.js"),
        "import './a-generated/nested/value.js';\n",
    )?;
    fs::write(root.join(IGNORED), "export const generated = 1;\n")?;
    fs::write(root.join(CODE), "export const normal = 2;\n")?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );

    let mut ui = Ui::start(dirs.clone(), Some(root));
    ui.wait_ready(true);
    ui.checkbox("startup-on", true);
    ui.query("value.js");
    ui.frame(|_, window, _| {
        let code = window.find(format!("search-path:{CODE}"));
        let tree = window.find(format!("search-path:{IGNORED}"));
        assert!(code.visible() && tree.visible());
        assert!(code.bounds().top() < tree.bounds().top());
        println!(
            "mixed search: code y={:?}, tree y={:?}",
            code.bounds().top(),
            tree.bounds().top()
        );
    });
    ui.enter();
    ui.canvas("enter-top-code", CanvasMode::Graph, CODE, 0);
    ui.query("value.js");
    ui.click(&format!("search-path:{IGNORED}"));
    ui.canvas("select-tree-only", CanvasMode::TreeMap, IGNORED, 0);

    ui.click(CHECKBOX);
    ui.wait_ready(false);
    ui.checkbox("toggled-off", false);
    ui.click("canvas-mode-graph");
    ui.query(IGNORED);
    ui.enter();
    ui.canvas("graph-off", CanvasMode::Graph, IGNORED, 1);
    drop(ui);

    let store = WorkspaceStore::open(&dirs)?;
    let saved = store.load()?.expect("checkbox policy persisted");
    assert_eq!(saved.mode(), WorkspaceMode::CodeGraph);
    assert!(!saved.skip_gitignore());
    let mut ui = Ui::start(dirs.clone(), None);
    ui.wait_ready(false);
    ui.checkbox("restored-off", false);
    ui.query(IGNORED);
    ui.enter();
    ui.canvas("restored-graph", CanvasMode::Graph, IGNORED, 1);
    ui.click(CHECKBOX);
    ui.wait_ready(true);
    ui.checkbox("returned-on", true);
    ui.query(IGNORED);
    ui.enter();
    ui.canvas("returned-tree-only", CanvasMode::TreeMap, IGNORED, 0);
    drop(ui);
    assert!(
        store
            .load()?
            .expect("final checkbox policy persisted")
            .skip_gitignore()
    );
    Ok(())
}
