use codeview_persistence::{AppDirectories, Appearance};
use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::px;
use gpui_kit::test::TestWindowExt as _;

use super::Ui;

#[test]
fn density_keeps_the_canvas_origin_and_size() -> anyhow::Result<()> {
    let storage = tempfile::tempdir()?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let mut ui = Ui::start(dirs, None);
    ui.wait_for(|view, _| view.preferences_ready && !view.workspace_load.opening);
    let viewport = ui.frame(|_, window, _| window.find("workspace-viewport").bounds());
    ui.click("open-settings");
    ui.click("settings-nav-appearance");
    ui.click("appearance-compact");
    ui.press(&["escape"]);
    ui.frame(|_, window, _| {
        assert_eq!(window.rem_size(), px(18.));
        assert_eq!(window.find("workspace-viewport").bounds(), viewport);
    });
    Ok(())
}

#[test]
fn restore_defaults_control_resets_only_appearance() {
    // Arrange: пользователь изменил все поля Appearance и назначил shortcut.
    let storage = tempfile::tempdir().expect("хранилище настроек");
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let mut ui = Ui::start(dirs, None);
    ui.wait_for(|view, _| view.preferences_ready && !view.workspace_load.opening);
    ui.cx
        .update_window(ui.window, |_, window, cx| {
            ui.view.update(cx, |view, cx| {
                view.preferences.appearance = Appearance::default();
                let appearance = &mut view.preferences.appearance;
                appearance.light = true;
                appearance.interface_font = Some("Custom Interface".into());
                appearance.code_font = Some("Custom Code".into());
                appearance.text_size = 20;
                appearance.compact = false;
                view.preferences
                    .shortcuts
                    .insert("search.paths".into(), "cmd-j".into());
                crate::app::theme::apply(&view.preferences.appearance, window, cx);
            });
        })
        .expect("подготовить пользовательское оформление");
    ui.click("open-settings");
    ui.click("settings-nav-appearance");

    // Act: пользователь нажимает настоящую кнопку Restore defaults.
    ui.click("appearance-reset");

    // Assert: оформление и preview вернулись к исходным, shortcut сохранился.
    ui.cx
        .update_window(ui.window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.find("appearance-preview").visible());
            assert_eq!(window.rem_size(), px(16.));
            let view = ui.view.read(cx);
            assert_eq!(view.preferences.appearance, Appearance::default());
            assert_eq!(
                view.preferences
                    .shortcuts
                    .get("search.paths")
                    .map(String::as_str),
                Some("cmd-j")
            );
            let theme = Theme::global(cx);
            assert_eq!(theme.mode, ThemeMode::Dark);
            assert_eq!(theme.font_size, px(16.));
            assert_eq!(theme.mono_font_size, px(14.));
        })
        .expect("проверить сброс Appearance");
}
