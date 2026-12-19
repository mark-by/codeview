use std::sync::Arc;

use codeview_canvas::CanvasStatus;
use codeview_persistence::AppDirectories;
use gpui_kit::assets::AllAssets;
use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, AppContext as _, HeadlessAppContext, NoopTextSystem, px, size};

use crate::app::test_support::open_headless_window;
use crate::{CodeView, bind_keys, install_theme};

fn click(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: &str) {
    cx.update_window(window, |_, window, cx| window.click(id.to_owned(), cx))
        .expect("нажать control настроек");
    cx.run_until_parked();
}

fn press_escape(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
    cx.update_window(window, |_, window, cx| window.press("escape", cx))
        .expect("закрыть окно настроек");
    cx.run_until_parked();
}

#[test]
fn settings_controls_update_live_canvas_and_reset_only_connections() -> anyhow::Result<()> {
    // Arrange: открыт CodeView с готовым canvas без загрузки внешнего проекта.
    let storage = tempfile::tempdir()?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let mut cx =
        HeadlessAppContext::with_asset_source(Arc::new(NoopTextSystem), Arc::new(AllAssets));
    cx.update(|cx| {
        gpui_kit::init(cx);
        install_theme(cx);
        bind_keys(cx);
    });
    let (window, view) = open_headless_window(&mut cx, size(px(1280.), px(720.)), |window, cx| {
        cx.new(|cx| CodeView::new((window, cx), dirs, None))
    });
    // Act: пользователь открывает Settings и меняет обе настройки отображения Graph.
    click(&mut cx, window, "open-settings");
    cx.update(|cx| {
        view.update(cx, |view, cx| {
            view.canvas.update(cx, |canvas, cx| {
                canvas.set_status(CanvasStatus::Ready, cx);
                canvas.set_code_files_only(true, cx);
            });
        });
    });
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let project = window.find("settings-project").bounds();
        let global = window.find("settings-global").bounds();
        assert!(project.bottom() <= window.find("settings-nav-graph").bounds().top());
        assert!(window.find("settings-nav-indexing").bounds().bottom() <= global.top());
        assert!(global.bottom() <= window.find("settings-nav-language-servers").bounds().top());
        assert!(window.try_find("layout-code-files-only").is_none());
        let content = window.find("settings-content").bounds();
        let expand = window.find("expand-all-folders");
        assert!(expand.visible());
        assert!(expand.bounds().bottom() <= content.bottom());
    })?;
    click(&mut cx, window, "settings-highlight-selected-connections");
    click(&mut cx, window, "settings-show-file-names");

    // Assert: controlled switches обновляют живой canvas.
    cx.update(|cx| {
        let filters = view.read(cx).canvas.read(cx).state().filters();
        assert!(filters.layout().code_files_only());
        assert!(!filters.display().highlight_selected_connections());
        assert!(!filters.display().show_file_names());
    });

    // Act: пользователь меняет и затем сбрасывает фильтры Connections.
    press_escape(&mut cx, window);
    click(&mut cx, window, "canvas-quick-settings");
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("layout-code-files-only").visible());
        assert!(window.find("quick-files").visible());
        assert!(window.find("quick-connections").visible());
    })?;
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.find_by_label("Decrease depth");
        window.find_by_label("Increase depth");
        let reset = window.find("connections-reset-filters").bounds();
        let toolbar = window.find("canvas-controls").bounds();
        assert!(reset.bottom() <= toolbar.top());
    })?;
    click(&mut cx, window, "connections-file-view-folded");
    cx.update(|cx| assert!(view.read(cx).canvas.read(cx).folded()));
    click(&mut cx, window, "connections-file-view-full");
    cx.update(|cx| assert!(!view.read(cx).canvas.read(cx).folded()));
    click(&mut cx, window, "connections-incoming");
    click(&mut cx, window, "connections-outgoing");
    click(&mut cx, window, "connections-depth-increment");
    click(&mut cx, window, "connections-only-selected-paths");
    click(&mut cx, window, "connections-reset-filters");

    // Assert: Reset filters восстанавливает обход, но сохраняет настройки Graph.
    cx.update(|cx| {
        let filters = view.read(cx).canvas.read(cx).state().filters();
        let display = filters.display();
        assert!(display.incoming());
        assert!(display.outgoing());
        assert_eq!(display.depth(), 1);
        assert!(!display.only_selected_paths());
        assert!(!display.highlight_selected_connections());
        assert!(!display.show_file_names());
        assert!(filters.layout().code_files_only());
    });
    Ok(())
}
