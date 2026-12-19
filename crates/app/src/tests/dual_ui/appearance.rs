use codeview_canvas::CanvasView;
use codeview_persistence::{AppDirectories, Appearance};
use gpui_kit::component::{ActiveTheme as _, Theme, ThemeMode};
use gpui_kit::test::{TestEventExt as _, TestWindowExt as _};
use gpui_kit::{MouseButton, px};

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
                appearance.maximum_code_text_size = 96;
                appearance.compact = false;
                view.preferences
                    .shortcuts
                    .insert("search.paths".into(), "cmd-j".into());
                view.apply_appearance(window, cx);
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

#[test]
fn maximum_code_text_size_selected_without_a_project_applies_after_restart() -> anyhow::Result<()> {
    let storage = tempfile::tempdir()?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let mut ui = Ui::start(dirs.clone(), None);
    ui.wait_for(|view, _| view.preferences_ready && !view.workspace_load.opening);
    ui.click("open-settings");
    ui.click("settings-nav-appearance");
    ui.click("appearance-maximum-code-text-size");

    ui.cx.update_window(ui.window, |_, window, cx| {
        window.render_frame(cx);
        let menu = window.within("popup-menu");
        assert_eq!(menu.find_by_label("48 px").checked(), Some(true));
        assert!(menu.find_by_label("224 px").visible());
        let option = menu.find_by_label("64 px").bounds().center();
        window.pointer_down(option, MouseButton::Left, cx);
        window.pointer_up(option, MouseButton::Left, cx);
    })?;
    ui.cx.run_until_parked();
    drop(ui);

    let mut restarted = Ui::start(dirs, None);
    restarted.wait_for(|view, _| view.preferences_ready && !view.workspace_load.opening);
    restarted.cx.update(|cx| {
        let canvas = restarted.view.read(cx).canvas.clone();
        canvas.update(cx, CanvasView::zoom_to_center);
        let size = f32::from(cx.theme().mono_font_size) * canvas.read(cx).state().camera().zoom();
        assert!((size - 64.).abs() < 0.001);
    });
    Ok(())
}
