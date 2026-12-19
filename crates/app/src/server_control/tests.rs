use std::sync::Arc;

use codeview_persistence::{AppDirectories, WorkspaceRoot, WorkspaceSettings};
use gpui_kit::{AppContext as _, HeadlessAppContext, NoopTextSystem, assets::AllAssets, px, size};

use super::*;
use crate::app::test_support::open_headless_window;

#[test]
fn local_process_report_preserves_the_new_global_executable() -> anyhow::Result<()> {
    let storage = tempfile::tempdir()?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let root = RootId::new();
    let settings = WorkspaceSettings::new(WorkspaceRoot::new(root, storage.path().to_owned())?);
    let language = Language::Python;
    let old = ServerPreference::with_executable(PathBuf::from("/old/pyright-langserver"));
    let new = PathBuf::from("/new/pyright-langserver");
    let mut cx =
        HeadlessAppContext::with_asset_source(Arc::new(NoopTextSystem), Arc::new(AllAssets));
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::install_theme(cx);
    });
    let (_, owner) = open_headless_window(&mut cx, size(px(1280.), px(900.)), |window, cx| {
        cx.new(|cx| {
            let mut view = CodeView::new((window, cx), dirs, None);
            view.settings = Some(settings);
            view.roots.controls.load(
                (root, BTreeMap::from([(language, old.clone())])),
                &BTreeMap::new(),
            );
            view
        })
    });

    cx.update(|cx| {
        owner.update(cx, |view, _| {
            // Локальный Start взял старый профиль до завершения глобального Verify.
            view.apply_global_server_change(
                ((None, language), PreferenceChange::Executable),
                (
                    &ServerPreference::with_executable(new.clone()),
                    BTreeMap::new(),
                ),
            );
            view.finish_server_action(
                ((Some(root), language), 0, None),
                Ok(worker::Report {
                    state: ServerState::Running,
                    status: Ok(()),
                    profile: old,
                    cancelled: false,
                    updated_peers: BTreeMap::new(),
                }),
            );

            let info = view.server_info(root, language);
            assert_eq!(info.state, ServerState::Running);
            assert_eq!(info.executable, Some(new));
        });
    });
    Ok(())
}
