use codeview_persistence::AppDirectories;
use gpui_kit::component::WindowExt as _;
use gpui_kit::test::TestWindowExt as _;

use super::Ui;

#[test]
fn enter_records_and_confirmed_conflict_reassigns_shortcut() -> anyhow::Result<()> {
    // Arrange: открыт раздел Shortcuts с готовыми preferences и стандартными привязками.
    let storage = tempfile::tempdir()?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let mut ui = Ui::start(dirs, None);
    ui.wait_for(|view, _| view.preferences_ready && !view.workspace_load.opening);
    ui.click("open-settings");
    ui.click("settings-nav-shortcuts");
    ui.click("shortcut-search");
    ui.cx
        .update_window(ui.window, |_, window, cx| window.input("Go to file", cx))?;
    ui.cx.run_until_parked();

    // Act: пользователь начинает запись из поля поиска.
    ui.enter();

    // Assert: Settings остаётся открытым и показывает активную запись.
    ui.cx.update_window(ui.window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.has_active_dialog(cx));
        assert!(window.find("shortcut-recording").visible());
    })?;

    // Act: пользователь вводит занятое сочетание cmd-k.
    ui.press(&["secondary-k"]);

    // Assert: вместо команды палитры показан конфликт, preferences не изменились.
    ui.cx.update_window(ui.window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.has_active_dialog(cx));
        assert!(window.find("shortcut-conflict").visible());
        assert!(window.try_find("shortcut-recording").is_none());
        assert!(window.find("shortcuts-restore-defaults").visible());
    })?;
    ui.frame(|view, _, _| {
        assert!(view.preferences.shortcuts.is_empty());
    });

    // Act: пользователь явно подтверждает замену занятого сочетания.
    ui.click("shortcut-conflict-replace");

    // Assert: Go to file получило cmd-k, прежний владелец отключён явно.
    ui.frame(|view, _, _| {
        let preferences = &view.preferences;
        assert_eq!(
            preferences
                .shortcuts
                .get("search.paths")
                .map(String::as_str),
            Some("cmd-k")
        );
        assert_eq!(
            preferences
                .shortcuts
                .get("workspace.command_palette")
                .map(String::as_str),
            Some("")
        );
    });
    ui.cx.update_window(ui.window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.has_active_dialog(cx));
        assert!(window.try_find("shortcut-conflict").is_none());
        assert!(window.find("shortcuts-restore-defaults").visible());
    })?;
    Ok(())
}
