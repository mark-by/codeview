use codeview_persistence::AppDirectories;
use gpui_kit::component::WindowExt as _;
use gpui_kit::test::TestWindowExt as _;

use super::Ui;

const GO_TO_FILE: &str = "search.paths";
const GO_TO_FILE_ROW: &str = "shortcut-row:search.paths";

#[test]
fn double_click_records_a_shortcut_that_dispatches_after_settings_close() -> anyhow::Result<()> {
    // Arrange: открыт раздел Shortcuts, видна команда Go to file.
    let storage = tempfile::tempdir()?;
    let mut ui = shortcuts_for_go_to_file(storage.path())?;

    // Act: двойной клик начинает запись. Следующее сочетание назначает команду.
    ui.cx.update_window(ui.window, |_, window, cx| {
        window.double_click(GO_TO_FILE_ROW, cx);
    })?;
    ui.frame(|_, window, _| assert!(window.find("shortcut-recording").visible()));
    ui.press(&["secondary-j"]);

    // Assert: запись обновила привязку, но не открыла поиск.
    ui.frame(|view, window, _| {
        assert_eq!(
            view.preferences
                .shortcuts
                .get(GO_TO_FILE)
                .map(String::as_str),
            Some("cmd-j"),
        );
        assert!(!view.quick.is_open());
        assert!(window.find("shortcut-editor").visible());
        assert!(window.try_find("shortcut-recording").is_none());
    });
    ui.press(&["escape", "secondary-j"]);
    ui.frame(|view, _, _| assert!(view.quick.is_open()));
    Ok(())
}

#[test]
fn single_click_focuses_the_row_and_enter_records_until_escape() -> anyhow::Result<()> {
    // Arrange: фокус находится в поле поиска Shortcuts.
    let storage = tempfile::tempdir()?;
    let mut ui = shortcuts_for_go_to_file(storage.path())?;

    // Act: пользователь выбирает строку, запускает запись и отменяет её.
    ui.click(GO_TO_FILE_ROW);
    ui.frame(|_, window, _| {
        assert_eq!(window.find(GO_TO_FILE_ROW).focused(), Some(true));
        assert!(window.try_find("shortcut-recording").is_none());
    });
    ui.enter();
    ui.frame(|_, window, _| assert!(window.find("shortcut-recording").visible()));
    ui.press(&["escape"]);

    // Assert: Escape закрывает запись, но оставляет Shortcuts и привязку.
    ui.frame(|view, window, _| {
        assert!(window.find("shortcut-editor").visible());
        assert!(window.try_find("shortcut-recording").is_none());
        assert!(view.preferences.shortcuts.is_empty());
    });
    Ok(())
}

#[test]
fn enter_records_and_confirmed_conflict_reassigns_shortcut() -> anyhow::Result<()> {
    // Arrange: открыт раздел Shortcuts с готовыми preferences и стандартными привязками.
    let storage = tempfile::tempdir()?;
    let mut ui = shortcuts_for_go_to_file(storage.path())?;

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

fn shortcuts_for_go_to_file(storage: &std::path::Path) -> anyhow::Result<Ui> {
    let dirs = AppDirectories::from_roots(&storage.join("support"), &storage.join("cache"));
    let mut ui = Ui::start(dirs, None);
    ui.wait_for(|view, _| view.preferences_ready && !view.workspace_load.opening);
    ui.click("open-settings");
    ui.click("settings-nav-shortcuts");
    ui.click("shortcut-search");
    ui.cx
        .update_window(ui.window, |_, window, cx| window.input("Go to file", cx))?;
    ui.cx.run_until_parked();
    Ok(ui)
}
