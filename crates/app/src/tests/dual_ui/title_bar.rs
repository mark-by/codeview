use codeview_persistence::AppDirectories;
use gpui_kit::test::{TestEventExt as _, TestWindowExt as _};
use gpui_kit::{MouseButton, px};

use super::Ui;

fn ui() -> anyhow::Result<Ui> {
    let storage = tempfile::tempdir()?;
    let directories = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    Ok(Ui::start(directories, None))
}

#[test]
fn go_to_file_search_stays_centered_and_keeps_reference_width() -> anyhow::Result<()> {
    // Arrange: окно CodeView содержит штатный macOS traffic light inset.
    let mut ui = ui()?;

    // Act: выполняем реальный layout Title Bar.
    // Assert: центр поиска совпадает с центром окна, а ширина остаётся 392 px.
    ui.frame(|_, window, _| {
        let search = window.find("workspace-search").bounds();
        let center_error =
            (f32::from(search.center().x) - f32::from(window.bounds().center().x)).abs();
        assert!(center_error <= 0.5, "center error: {center_error}px");
        assert_eq!(search.size.width, px(392.));
    });
    Ok(())
}

#[test]
fn panels_menu_selects_search_through_the_real_action() -> anyhow::Result<()> {
    // Arrange: настоящее окно CodeView без проекта и сохранённого состояния.
    let mut ui = ui()?;
    ui.frame(|_, window, _| {
        assert!(window.try_find("find-in-code").is_none());
    });

    // Act: открываем Panels и активируем именно пункт Search внутри popup-menu.
    ui.click("open-panel-switcher");
    ui.cx.update_window(ui.window, |_, window, cx| {
        window.render_frame(cx);
        let position = window
            .within("popup-menu")
            .find_by_label("Search")
            .bounds()
            .center();
        window.pointer_down(position, MouseButton::Left, cx);
        window.pointer_up(position, MouseButton::Left, cx);
    })?;
    ui.cx.run_until_parked();

    // Assert: существующая команда показывает Search вместо Files.
    ui.frame(|_, window, _| {
        assert!(window.find("find-in-code").visible());
    });
    Ok(())
}
