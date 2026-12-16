use codeview_persistence::{AppDirectories, WorkspaceStore};
use gpui_kit::test::TestWindowExt as _;

use super::Ui;

#[test]
fn manual_update_check_remains_available_when_automatic_checks_are_off() -> anyhow::Result<()> {
    // Arrange: настройки загружены без открытого проекта.
    let storage = tempfile::tempdir()?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let mut ui = Ui::start(dirs, None);
    ui.wait_for(|view, _| view.preferences_ready && !view.workspace_load.opening);
    ui.click("open-settings");
    ui.click("settings-nav-updates");

    // Act: отключаем фоновую проверку и запускаем ручную в тестовой сборке без сервера.
    ui.click("updates-automatic");
    ui.click("updates-check");

    // Assert: ошибка конфигурации не блокирует повторную проверку.
    ui.frame(|view, window, _| {
        assert_eq!(view.preferences.automatic_updates, Some(false));
        assert!(window.find("updates-retry").visible());
    });
    Ok(())
}

#[test]
fn view_update_opens_the_toolbar_and_later_preserves_the_offer() -> anyhow::Result<()> {
    // Arrange: проверка нашла пакет, но не должна открывать окно самостоятельно.
    let storage = tempfile::tempdir()?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let mut ui = Ui::start(dirs, None);
    ui.wait_for(|view, _| view.preferences_ready && !view.workspace_load.opening);
    let offer = crate::app::updates::Updates::available_fixture()?;
    ui.cx.update(|cx| {
        ui.view.update(cx, |view, cx| {
            view.updates = offer;
            cx.notify();
        });
    });
    ui.frame(|_, window, _| {
        assert!(window.find("updates-toolbar").visible());
        assert!(window.try_find("updates-confirm").is_none());
    });

    // Act: переходим к предложению из настроек и откладываем установку.
    ui.click("open-settings");
    ui.click("settings-nav-updates");
    ui.click("updates-view");
    ui.frame(|_, window, _| {
        assert!(window.try_find("settings-content").is_none());
        assert!(window.find("updates-confirm").visible());
    });
    ui.click("updates-later");

    // Assert: предложение снова открывается из панели без запроса к серверу.
    ui.frame(|_, window, _| assert!(window.try_find("updates-confirm").is_none()));
    ui.click("updates-toolbar");
    ui.frame(|_, window, _| assert!(window.find("updates-confirm").visible()));
    Ok(())
}

#[test]
fn enter_records_a_shortcut_without_dismissing_settings() -> anyhow::Result<()> {
    let storage = tempfile::tempdir()?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let mut ui = Ui::start(dirs, None);
    ui.wait_for(|view, _| view.preferences_ready && !view.workspace_load.opening);
    ui.click("open-settings");
    ui.click("settings-nav-shortcuts");
    ui.cx.update_window(ui.window, |_, window, cx| {
        window.click("shortcut-search", cx);
        window.input("Go to file", cx);
    })?;
    ui.cx.run_until_parked();
    ui.enter();
    ui.press(&["secondary-k"]);
    ui.frame(|view, window, _| {
        assert!(window.find("shortcut-conflict").visible());
        assert!(view.preferences.shortcuts.is_empty());
    });
    ui.press(&["escape"]);
    ui.frame(|view, window, _| {
        assert!(window.find("shortcut-editor").visible());
        assert!(window.try_find("shortcut-conflict").is_none());
        assert!(view.preferences.shortcuts.is_empty());
    });
    Ok(())
}

#[test]
fn live_shortcut_replaces_the_default_and_updates_the_palette() -> anyhow::Result<()> {
    let storage = tempfile::tempdir()?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let mut ui = Ui::start(dirs, None);
    ui.wait_for(|view, _| view.preferences_ready && !view.workspace_load.opening);
    ui.click("workspace-search");
    ui.press(&["escape"]);
    ui.cx.update_window(ui.window, |_, window, cx| {
        ui.view.update(cx, |view, cx| {
            view.preferences
                .shortcuts
                .insert("search.paths".into(), "cmd-j".into());
            view.apply_shortcuts(window, cx);
        });
    })?;
    ui.press(&["secondary-p"]);
    ui.frame(|view, _, _| assert!(!view.quick.is_open()));
    ui.press(&["secondary-j"]);
    ui.frame(|view, _, _| assert!(view.quick.is_open()));
    ui.press(&["escape", "secondary-k"]);
    ui.cx.update_window(ui.window, |_, window, cx| {
        window.input("Go to file", cx);
    })?;
    ui.cx.run_until_parked();
    ui.frame(|_, window, _| {
        let item = window.find("palette-command:search.paths");
        assert!(item.label().is_some_and(|label| label.contains("Cmd+J")));
    });
    Ok(())
}

#[test]
fn preferences_are_available_without_a_project_and_survive_restart() -> anyhow::Result<()> {
    let storage = tempfile::tempdir()?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let mut ui = Ui::start(dirs.clone(), None);
    ui.wait_for(|view, _| view.preferences_ready && !view.workspace_load.opening);
    ui.click("open-settings");
    ui.frame(|_, window, _| {
        assert!(window.find("settings-nav-appearance").visible());
        assert!(window.find("settings-nav-shortcuts").visible());
    });
    ui.press(&["escape"]);
    ui.cx.update(|cx| {
        ui.view.update(cx, |view, cx| {
            view.preferences.appearance.text_size = 16;
            view.preferences
                .shortcuts
                .insert("search.paths".into(), "cmd-j".into());
            view.save_preferences(cx);
        });
    });
    drop(ui);

    let store = WorkspaceStore::open(&dirs)?;
    assert!(store.load()?.is_none());
    let mut restored = Ui::start(dirs, None);
    restored.wait_for(|view, _| view.preferences_ready && !view.workspace_load.opening);
    restored.frame(|view, _, _| {
        assert_eq!(view.preferences.appearance.text_size, 16);
        assert_eq!(
            view.preferences
                .shortcuts
                .get("search.paths")
                .map(String::as_str),
            Some("cmd-j")
        );
    });
    restored.press(&["secondary-p"]);
    restored.frame(|view, _, _| assert!(!view.quick.is_open()));
    restored.press(&["secondary-j"]);
    restored.frame(|view, _, _| assert!(view.quick.is_open()));
    Ok(())
}
