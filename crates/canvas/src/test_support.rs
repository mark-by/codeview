//! Тестовое окно с тем же корневым элементом, что и у приложения.

use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Entity, HeadlessAppContext, Pixels, Render, Size,
    Window, base::Root,
};

pub(super) fn open_headless_window<V: Render>(
    app: &mut HeadlessAppContext,
    size: Size<Pixels>,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V>,
) -> (AnyWindowHandle, Entity<V>) {
    let mut content = None;
    let window = app
        .open_window(size, |window, cx| {
            let view = build(window, cx);
            content = Some(view.clone());
            cx.new(|cx| Root::new(view, window, cx))
        })
        .expect("открыть тестовое окно");
    (window.into(), content.expect("создать содержимое окна"))
}
