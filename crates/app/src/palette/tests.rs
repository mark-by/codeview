use std::sync::Arc;

use codeview_persistence::AppDirectories;
use gpui_kit::assets::AllAssets;
use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Bounds, Entity, HeadlessAppContext, NoopTextSystem,
    Window, WindowBounds, WindowOptions, px, size,
};

use crate::app::{install_theme, shell::CodeView};

struct PaletteUi {
    cx: HeadlessAppContext,
    window: AnyWindowHandle,
    view: Entity<CodeView>,
    _storage: tempfile::TempDir,
}

impl PaletteUi {
    fn start() -> Self {
        let storage = tempfile::tempdir().expect("изолированное хранилище теста");
        let directories = AppDirectories::from_roots(
            &storage.path().join("support"),
            &storage.path().join("cache"),
        );
        let mut cx =
            HeadlessAppContext::with_asset_source(Arc::new(NoopTextSystem), Arc::new(AllAssets));
        let (window, view) = cx.update(|cx| {
            gpui_kit::init(cx);
            install_theme(cx);
            crate::bind_keys(cx);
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
                |window, cx| cx.new(|cx| CodeView::new((window, cx), directories, None)),
            )
            .expect("headless CodeView")
        });
        Self {
            cx,
            window,
            view,
            _storage: storage,
        }
    }

    fn frame<R>(&mut self, inspect: impl FnOnce(&CodeView, &mut Window, &App) -> R) -> R {
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                inspect(self.view.read(cx), window, cx)
            })
            .expect("кадр палитры")
    }

    fn click(&mut self, id: &str) {
        self.cx
            .update_window(self.window, |_, window, cx| window.click(id.to_owned(), cx))
            .expect("клик по кнопке палитры");
        self.cx.run_until_parked();
    }

    fn press(&mut self, key: &str) {
        self.cx
            .update_window(self.window, |_, window, cx| window.press(key, cx))
            .expect("клавиша палитры");
        self.cx.run_until_parked();
    }

    fn input(&mut self, text: &str) {
        self.cx
            .update_window(self.window, |_, window, cx| window.input(text, cx))
            .expect("запрос палитры");
        self.cx.run_until_parked();
    }
}

#[test]
fn palette_filters_registry_and_exposes_scope_shortcut_and_disabled_reason() {
    // Arrange: палитра открыта без проекта и выбранного символа.
    let mut ui = PaletteUi::start();
    ui.press("cmd-k");
    ui.input("Settings");
    ui.frame(|_, window, _| {
        assert_eq!(
            window.find("palette-command:workspace.settings").label(),
            Some("Settings… — Workspace — Cmd+,")
        );
    });

    // Act: пользователь заменяет запрос поиском контекстной команды.
    ui.press("secondary-a");
    ui.input("callers");

    // Assert: видны только совпадение, его scope и конкретная причина недоступности.
    ui.frame(|_, window, _| {
        let search = window.find_by_label("Find a command by name or purpose");
        assert_eq!(search.focused(), Some(true));
        assert_eq!(search.value(), Some("callers"));
        assert!(window.try_find_by_label("Show references").is_none());
        let callers = window.find_by_label("Show callers");
        assert_eq!(callers.disabled(), Some(true));
        assert_eq!(
            window.find("palette-command:symbol.callers").label(),
            Some("Show callers — Symbol — Select a symbol")
        );
    });
}

#[test]
fn palette_arrows_skip_disabled_commands_without_dispatching_them() {
    // Arrange: без проекта Show all files disabled, соседние команды графа доступны.
    let mut ui = PaletteUi::start();
    ui.press("cmd-k");
    ui.input("canvas");

    // Act: пользователь переходит вниз от Show code graph и возвращается вверх.
    ui.press("down");
    ui.frame(|_, window, _| {
        assert_eq!(
            window.find_by_label("Graph settings…").selected(),
            Some(true)
        );
        assert_eq!(
            window.find_by_label("Show all files").selected(),
            Some(false)
        );
    });
    ui.press("up");

    // Assert: disabled-строка не получает выбор и не выполняется.
    ui.frame(|view, window, _| {
        assert_eq!(
            window.find_by_label("Show code graph").selected(),
            Some(true)
        );
        assert!(view.error.is_none());
    });
}

#[test]
fn palette_enter_dispatches_and_escape_restores_canvas_focus() {
    // Arrange: палитра открыта кнопкой, которая до этого владела фокусом.
    let mut ui = PaletteUi::start();
    ui.click("open-command-palette");
    ui.frame(|_, window, _| {
        assert_eq!(
            window
                .find_by_label("Find a command by name or purpose")
                .focused(),
            Some(true)
        );
    });

    // Act: Escape закрывает палитру без выполнения команды.
    ui.press("escape");

    // Assert: фокус возвращается на холст, а не остаётся на кнопке открытия.
    ui.frame(|view, window, cx| {
        assert!(window.try_find("command").is_none());
        assert_eq!(window.focused(cx), Some(view.focus_handle.clone()));
        assert!(view.left_visible);
    });

    // Act: повторное открытие и Enter выполняют выбранную зарегистрированную команду.
    ui.press("cmd-k");
    ui.input("Toggle panels");
    ui.press("enter");

    // Assert: существующий dispatch скрыл панели и закрыл палитру.
    ui.frame(|view, window, cx| {
        assert!(!view.left_visible);
        assert!(window.try_find("command").is_none());
        assert_eq!(window.focused(cx), Some(view.focus_handle.clone()));
    });
}
