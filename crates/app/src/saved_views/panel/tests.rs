use std::fs;
use std::sync::Arc;
use std::time::{Duration, Instant};

use codeview_canvas::CanvasStatus;
use codeview_persistence::AppDirectories;
use gpui_kit::assets::AllAssets;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AppContext as _, Bounds, HeadlessAppContext, NoopTextSystem, WindowBounds, WindowOptions, px,
    size,
};

use crate::app::shell::{CodeView, NavigationSection};

#[test]
fn saved_views_save_button_opens_name_input() {
    // Arrange: открываем проект с одним исходным файлом.
    let storage = tempfile::tempdir().expect("изолированное хранилище теста");
    let project = storage.path().join("project");
    fs::create_dir(&project).expect("каталог проекта");
    fs::write(project.join("main.rs"), "fn main() {}").expect("исходный файл проекта");
    let directories = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let mut cx =
        HeadlessAppContext::with_asset_source(Arc::new(NoopTextSystem), Arc::new(AllAssets));
    let (window, view) = cx.update(|cx| {
        gpui_kit::init(cx);
        crate::install_theme(cx);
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
            |window, cx| cx.new(|cx| CodeView::new((window, cx), directories, Some(project))),
        )
        .expect("тестовое окно CodeView")
    });
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        cx.run_until_parked();
        if cx.update(|cx| {
            let view = view.read(cx);
            view.documents.len() == 1 && view.canvas.read(cx).status() == CanvasStatus::Ready
        }) {
            break;
        }
        assert!(Instant::now() < deadline, "проект не загрузился");
        std::thread::park_timeout(Duration::from_millis(2));
    }
    cx.update(|cx| {
        view.update(cx, |view, cx| {
            view.navigation = NavigationSection::SavedViews;
            cx.notify();
        });
    });

    // Act: открываем диалог через кнопку панели.
    cx.update_window(window, |_, window, cx| {
        window.click("saved-views-save", cx);
    })
    .expect("клик по кнопке сохранения");
    cx.run_until_parked();

    // Assert: при открытии диалога поле имени получает фокус.
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let name = window.find("saved-view-name");
        assert!(name.visible());
        assert_eq!(name.focused(), Some(true));
    })
    .expect("кадр диалога сохранения");
}
