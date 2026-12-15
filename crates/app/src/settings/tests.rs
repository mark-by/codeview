use codeview_canvas::CanvasView;
use gpui_kit::{AnyWindowHandle, AppContext as _, Entity, TestAppContext, WindowOptions};

use super::update_display_filters;

mod ui;

fn canvas(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<CanvasView>) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        let (window, canvas) = gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| CanvasView::new(window, cx))
        })
        .expect("открыть headless-окно для настроек");
        (window, canvas)
    })
}

#[gpui_kit::test]
fn connection_filters_preserve_shared_limit_visibility_and_layout(cx: &mut TestAppContext) {
    // Arrange: у canvas уже изменены общие настройки графа.
    let (_window, canvas) = canvas(cx);
    cx.update(|cx| {
        canvas.update(cx, |canvas, cx| {
            canvas.set_ordinary_edge_limit(64, cx);
            canvas.set_dependencies_visible(false, cx);
            canvas.set_code_files_only(true, cx);
        });
    });

    // Act: Connections применяет направления, глубину и ограничение путей одним snapshot.
    cx.update(|cx| {
        update_display_filters(&canvas, cx, |filters| {
            filters.set_incoming(false);
            filters.set_outgoing(false);
            filters.set_depth(3);
            filters.set_only_selected_paths(true);
        });
    });

    // Assert: фильтры Connections не затирают остальные настройки canvas.
    cx.update(|cx| {
        let canvas = canvas.read(cx);
        let filters = canvas.state().filters();
        let display = filters.display();
        assert!(!display.incoming());
        assert!(!display.outgoing());
        assert_eq!(display.depth(), 3);
        assert!(display.only_selected_paths());
        assert_eq!(display.ordinary_edge_limit(), 64);
        assert!(!display.dependencies_visible());
        assert!(filters.layout().code_files_only());
    });
}

#[gpui_kit::test]
fn reset_connections_preserves_limit_names_and_highlight(cx: &mut TestAppContext) {
    // Arrange: все фильтры Connections и связанные настройки Graph отличаются от исходных.
    let (_window, canvas) = canvas(cx);
    cx.update(|cx| {
        update_display_filters(&canvas, cx, |filters| {
            filters.set_incoming(false);
            filters.set_outgoing(false);
            filters.set_depth(4);
            filters.set_only_selected_paths(true);
            filters.set_ordinary_edge_limit(256);
            filters.set_show_file_names(false);
            filters.set_highlight_selected_connections(false);
        });
    });

    // Act: пользователь сбрасывает только фильтры Connections.
    cx.update(|cx| {
        update_display_filters(&canvas, cx, |filters| {
            filters.reset_connections();
        });
    });

    // Assert: сброшены обход и пути, а лимит и настройки Graph сохранены.
    cx.update(|cx| {
        let display = canvas.read(cx).state().filters().display();
        assert!(display.incoming());
        assert!(display.outgoing());
        assert_eq!(display.depth(), 1);
        assert!(!display.only_selected_paths());
        assert_eq!(display.ordinary_edge_limit(), 256);
        assert!(!display.show_file_names());
        assert!(!display.highlight_selected_connections());
    });
}
