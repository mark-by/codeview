use std::{path::PathBuf, sync::Arc};

use codeview_lsp::{Language, ServerState};
use codeview_model::RootId;
use codeview_persistence::{AppDirectories, WorkspaceRoot, WorkspaceSettings};
use gpui_kit::{
    App, AppContext as _, HeadlessAppContext, NoopTextSystem, Window, assets::AllAssets, px, size,
    test::TestWindowExt as _,
};

use crate::CodeView;
use crate::app::test_support::open_headless_window;

#[test]
fn csharp_chooser_offers_detected_local_and_managed_without_installing() -> anyhow::Result<()> {
    // Arrange: приложение обнаружило сервер, но пользователь его ещё не выбрал.
    let path = "/opt/tools/csharp-ls";
    let state = ServerState::Ready {
        executable: path.into(),
    };
    with_server_settings(Some(state), |window, cx| {
        window.click("language-server-open:csharp", cx);
        window.render_frame(cx);
        assert!(window.find("language-server-use").visible());

        // Act: пользователь смотрит источник установки и переходит к ручному пути.
        window.click("language-server-choice-csharp", cx);
        window.render_frame(cx);
        assert!(window.find("language-server-install").visible());
        assert!(window.try_find("language-server-stage").is_none());
        window.click("language-server-choice-local", cx);
        window.render_frame(cx);

        // Assert: исходный путь можно изменить и проверить до сохранения.
        assert_eq!(
            window.find("language-server-executable").value(),
            Some(path)
        );
        assert!(window.find("language-server-browse").visible());
        assert!(window.find("language-server-verify").visible());
        window.click("language-server-back", cx);
        window.render_frame(cx);
        assert!(window.find("language-server-use").visible());
        assert!(window.try_find("language-server-stage").is_none());
    })
}

#[test]
fn python_row_opens_chooser_without_starting_installation() -> anyhow::Result<()> {
    // Arrange: открыт один проект, Python-сервер не установлен.
    with_server_settings(Some(ServerState::NotInstalled), |window, cx| {
        assert!(window.try_find("language-server-project").is_none());
        // Act: пользователь открывает строку языка.
        window.click("language-server-open:python", cx);
        window.render_frame(cx);
        // Assert: выбор пакета доступен, пока загрузка не запущена.
        assert!(window.find("language-server-install").visible());
        assert!(window.try_find("language-server-stage").is_none());
    })
}

#[test]
fn executable_path_is_only_disclosed_after_opening_installation() -> anyhow::Result<()> {
    // Arrange: готовый сервер имеет путь, который не должен быть виден сразу.
    let path = "/opt/codeview-private/pyright-langserver";
    let state = ServerState::Ready {
        executable: PathBuf::from(path),
    };
    with_server_settings(Some(state), |window, cx| {
        window.click("language-server-open:python", cx);
        window.render_frame(cx);
        assert!(window.try_find("language-server-executable-path").is_none());
        // Act: пользователь раскрывает сведения об установке.
        window.click("language-server-installation", cx);
        window.render_frame(cx);
        // Assert: путь появляется там, где пользователь его запросил.
        assert_eq!(
            window.find("language-server-executable-path").label(),
            Some(path)
        );
    })
}

#[test]
fn preferences_are_accessible_without_a_project() -> anyhow::Result<()> {
    with_server_settings(None, |window, cx| {
        window.click("language-server-open:csharp", cx);
        window.render_frame(cx);

        assert!(window.find("language-server-auto-start").visible());
        assert!(window.find("language-server-change").visible());
        assert!(window.try_find("language-server-start").is_none());
    })
}

fn with_server_settings(
    state: Option<ServerState>,
    scenario: impl FnOnce(&mut Window, &mut App),
) -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let dirs = AppDirectories::from_roots(&temp.path().join("support"), &temp.path().join("cache"));
    let root = WorkspaceRoot::new(RootId::new(), temp.path().join("project"))?;
    let mut cx =
        HeadlessAppContext::with_asset_source(Arc::new(NoopTextSystem), Arc::new(AllAssets));
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::install_theme(cx);
    });
    let (window, owner) = open_headless_window(&mut cx, size(px(1280.), px(900.)), |window, cx| {
        cx.new(|cx| {
            let mut view = CodeView::new((window, cx), dirs, None);
            if let Some(state) = state {
                view.settings = Some(WorkspaceSettings::new(root));
                view.servers.insert(Language::CSharp, state.clone());
                view.servers.insert(Language::Python, state);
            }
            view
        })
    });
    cx.update_window(window, |_, window, cx| {
        owner.update(cx, |view, cx| view.open_settings(window, cx));
        window.render_frame(cx);
        window.click("settings-nav-language-servers", cx);
        window.render_frame(cx);
        scenario(window, cx);
    })?;
    Ok(())
}
