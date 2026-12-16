use std::{
    fmt::Write as _,
    fs,
    path::Path,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use codeview_analysis::SymbolKind;
use codeview_canvas::CanvasStatus;
use codeview_graph::NodeId;
use codeview_persistence::AppDirectories;
use gpui_kit::assets::AllAssets;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Bounds, Entity, HeadlessAppContext, NoopTextSystem,
    Window, WindowBounds, WindowOptions, px, size,
};

use crate::{CodeView, bind_keys, install_theme};

struct Ui {
    cx: HeadlessAppContext,
    window: AnyWindowHandle,
    view: Entity<CodeView>,
    _storage: tempfile::TempDir,
}

impl Ui {
    fn start(root: &Path, files: usize) -> anyhow::Result<Self> {
        let storage = tempfile::tempdir()?;
        let directories = AppDirectories::from_roots(
            &storage.path().join("support"),
            &storage.path().join("cache"),
        );
        let mut cx =
            HeadlessAppContext::with_asset_source(Arc::new(NoopTextSystem), Arc::new(AllAssets));
        let (window, view) = cx.update(|cx| {
            gpui_kit::init(cx);
            install_theme(cx);
            bind_keys(cx);
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        gpui_kit::Point::default(),
                        size(px(1280.), px(900.)),
                    ))),
                    show: false,
                    ..Default::default()
                },
                cx,
                |window, cx| {
                    cx.new(|cx| CodeView::new((window, cx), directories, Some(root.to_path_buf())))
                },
            )
            .expect("headless CodeView")
        });
        let mut ui = Self {
            cx,
            window,
            view,
            _storage: storage,
        };
        ui.wait_for(|view, cx| {
            view.documents.len() == files
                && view
                    .snapshot
                    .as_ref()
                    .is_some_and(|s| s.status().is_terminal())
                && view.canvas.read(cx).status() == CanvasStatus::Ready
        });
        Ok(ui)
    }

    fn frame<R>(&mut self, inspect: impl FnOnce(&CodeView, &mut Window, &App) -> R) -> R {
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                inspect(self.view.read(cx), window, cx)
            })
            .expect("кадр File Outline")
    }

    fn wait_for(&mut self, ready: impl Fn(&CodeView, &App) -> bool) {
        let start = Instant::now();
        loop {
            self.cx.run_until_parked();
            if self.frame(|view, _, cx| ready(view, cx)) {
                return;
            }
            assert!(
                start.elapsed() < Duration::from_secs(8),
                "workspace did not become ready"
            );
            thread::yield_now();
        }
    }

    fn open(&mut self, path: &str) {
        self.cx
            .update_window(self.window, |_, window, cx| {
                self.view.update(cx, |view, cx| {
                    let file = view
                        .documents
                        .keys()
                        .find(|file| file.path().as_str() == path)
                        .expect("файл контекстного меню")
                        .clone();
                    view.open_file_outline((&file, window), cx);
                });
            })
            .expect("открытие File Outline");
        self.cx.run_until_parked();
    }

    fn click(&mut self, id: &str) {
        self.cx
            .update_window(self.window, |_, window, cx| window.click(id.to_owned(), cx))
            .expect("клик по строке File Outline");
        self.cx.run_until_parked();
    }

    fn symbol_id(&mut self, path: &str, ix: usize) -> String {
        self.frame(|view, _, _| {
            let file = view
                .documents
                .keys()
                .find(|file| file.path().as_str() == path)
                .expect("файл с символами");
            let block = view
                .snapshot
                .as_ref()
                .expect("снимок workspace")
                .symbol_blocks(file)
                .iter()
                .filter(|block| matches!(block.kind(), SymbolKind::Function | SymbolKind::Method))
                .nth(ix)
                .expect("объявление функции");
            format!(
                "file-outline-symbol:{path}:{}",
                block.name_range().start().get()
            )
        })
    }

    fn import_id(&mut self, path: &str) -> String {
        self.frame(|view, _, _| {
            let file = view
                .documents
                .keys()
                .find(|file| file.path().as_str() == path)
                .expect("файл с импортом");
            let range = view
                .snapshot
                .as_ref()
                .expect("снимок workspace")
                .graph()
                .files()
                .get(file)
                .expect("граф файла")
                .edges()
                .values()
                .next()
                .expect("первый импорт")
                .range();
            format!("file-outline-import:{path}:{}", range.start().get())
        })
    }
}

#[test]
fn selected_file_symbol_navigation_keeps_outline_and_marks_row() -> anyhow::Result<()> {
    // Arrange: выбранный файл содержит импорт и функцию.
    let project = tempfile::tempdir()?;
    fs::write(
        project.path().join("main.rs"),
        "mod util;\n\nfn main() { util::run(); }\n",
    )?;
    fs::write(project.path().join("util.rs"), "pub fn run() {}\n")?;
    let mut ui = Ui::start(project.path(), 2)?;
    ui.cx.update_window(ui.window, |_, _, cx| {
        ui.view.update(cx, |view, cx| {
            let file = view
                .documents
                .keys()
                .find(|file| file.path().as_str() == "main.rs")
                .expect("выбранный файл")
                .clone();
            view.navigate_node(&NodeId::File(file), cx);
        });
    })?;
    let symbol = ui.symbol_id("main.rs", 0);

    // Act: открываем outline в боковой панели и выбираем объявление.
    ui.open("main.rs");
    ui.frame(|view, window, cx| {
        assert!(window.find(symbol.clone()).visible());
        assert!(!view.canvas.read(cx).has_navigation_highlight());
    });
    ui.click(&symbol);

    // Assert: панель остаётся открытой, строка выбрана, объявление подсвечено.
    ui.frame(|view, window, cx| {
        assert!(window.find(symbol.clone()).visible());
        assert_eq!(window.find(symbol.clone()).selected(), Some(true));
        let canvas = view.canvas.read(cx);
        assert!(canvas.has_navigation_highlight());
        assert_eq!(
            view.selected_file(cx)
                .as_ref()
                .map(|file| file.path().as_str()),
            Some("main.rs")
        );
    });
    Ok(())
}

#[test]
fn context_file_import_navigation_ignores_previous_file_selection() -> anyhow::Result<()> {
    // Arrange: на холсте выбран другой файл, а outline открыт для main.rs.
    let project = tempfile::tempdir()?;
    fs::write(project.path().join("main.rs"), "mod util;\nfn main() {}\n")?;
    fs::write(project.path().join("util.rs"), "pub fn run() {}\n")?;
    let mut ui = Ui::start(project.path(), 2)?;
    ui.cx.update_window(ui.window, |_, _, cx| {
        ui.view.update(cx, |view, cx| {
            let file = view
                .documents
                .keys()
                .find(|file| file.path().as_str() == "util.rs")
                .expect("другой файл")
                .clone();
            view.navigate_node(&NodeId::File(file), cx);
        });
    })?;
    let import = ui.import_id("main.rs");

    // Act: открываем произвольный файл по tuple API и выбираем import.
    ui.open("main.rs");
    ui.click(&import);

    // Assert: переход относится к main.rs:1, а не к прежнему util.rs.
    ui.frame(|view, window, cx| {
        assert!(window.find(import.clone()).visible());
        assert_eq!(window.find(import).selected(), Some(true));
        let canvas = view.canvas.read(cx);
        assert!(canvas.has_navigation_highlight());
        assert_eq!(
            view.selected_file(cx)
                .as_ref()
                .map(|file| file.path().as_str()),
            Some("main.rs")
        );
    });
    Ok(())
}

#[test]
fn large_outline_renders_only_visible_symbol_rows() -> anyhow::Result<()> {
    // Arrange: один файл содержит 128 функций.
    let project = tempfile::tempdir()?;
    let mut source = String::new();
    for ix in 0..128 {
        writeln!(source, "fn function_{ix:03}() {{}}")?;
    }
    fs::write(project.path().join("large.rs"), source)?;
    let mut ui = Ui::start(project.path(), 1)?;

    let first = ui.symbol_id("large.rs", 0);
    let last = ui.symbol_id("large.rs", 127);

    // Act: открываем виртуализированный список.
    ui.open("large.rs");

    // Assert: первая строка существует, последняя не построена за пределами viewport.
    ui.frame(|_, window, _| {
        assert!(window.find(first).visible());
        assert!(window.try_find(last).is_none());
    });
    Ok(())
}
