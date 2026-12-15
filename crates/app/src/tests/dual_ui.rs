use std::{
    fs,
    path::Path,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use codeview_canvas::{CanvasMode, CanvasStatus};
use codeview_graph::NodeId;
use codeview_model::RootId;
use codeview_persistence::{AppDirectories, WorkspaceRoot, WorkspaceSettings, WorkspaceStore};
use codeview_search::SearchOutcome;
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Bounds, Entity, HeadlessAppContext, NoopTextSystem,
    Window, WindowBounds, WindowOptions, assets::Assets, px, size, test::TestWindowExt as _,
};

use crate::{CodeView, bind_keys, install_theme};

mod file_tree;
mod symbol_click;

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
            HeadlessAppContext::with_asset_source(Arc::new(NoopTextSystem), Arc::new(Assets));
        let (window, view) = cx.update(|cx| {
            gpui_kit::init(cx);
            install_theme(cx);
            codeview_canvas::bind_keys(cx);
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
    let inspector = "inspector-ordinary-edge-limit";
    let dialog = "settings-ordinary-edge-limit";
    let ready = |view: &CodeView, cx: &App| view.canvas.read(cx).status() == CanvasStatus::Ready;

    let mut ui = Ui::start(dirs.clone(), None);
    ui.wait_for(ready);
    ui.frame(|_, window, _| {
        assert_eq!(
            window.find(inspector).label(),
            Some("Max visible edges: 128")
        );
    });
    ui.click(inspector);
    ui.press(&["down", "enter"]);
    ui.cx.update_window(ui.window, |_, window, cx| {
        ui.view
            .update(cx, |view, cx| view.open_settings(window, cx));
    })?;
    ui.frame(|_, window, _| {
        assert_eq!(window.find(dialog).label(), Some("Max visible edges: 32"));
    });
    ui.click(dialog);
    ui.press(&["down", "down", "enter"]);
    ui.frame(|_, window, _| {
        assert_eq!(window.find(dialog).label(), Some("Max visible edges: 64"));
        assert_eq!(
            window.find(inspector).label(),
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
    ui.frame(|_, window, _| {
        assert_eq!(
            window.find(inspector).label(),
            Some("Max visible edges: 64")
        );
    });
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
    ui.click("navigation-tree-map");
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
    ui.click(&format!("search-path:{IGNORED}"));
    ui.canvas("select-tree-only", CanvasMode::TreeMap, IGNORED, 0);

    ui.click("navigation-tree-map");
    ui.click(CHECKBOX);
    ui.wait_ready(false);
    ui.checkbox("toggled-off", false);
    ui.click("navigation-mode-graph");
    ui.query(IGNORED);
    ui.enter();
    ui.canvas("graph-off", CanvasMode::Graph, IGNORED, 1);
    ui.click("navigation-tree-map");
    drop(ui);

    let store = WorkspaceStore::open(&dirs)?;
    let saved = store.load()?.expect("checkbox policy persisted");
    assert!(!saved.skip_gitignore());
    let mut ui = Ui::start(dirs.clone(), None);
    ui.wait_ready(false);
    ui.checkbox("restored-off", false);
    ui.query(IGNORED);
    ui.enter();
    ui.canvas("restored-graph", CanvasMode::Graph, IGNORED, 1);
    ui.click("navigation-tree-map");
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
