//! GPUI-оболочка локального исследователя кода `CodeView`.

use std::{cell::RefCell, path::PathBuf, rc::Rc};

use codeview_app::{CodeView, bind_keys, install_theme};
use codeview_persistence::AppDirectories;
use gpui_kit::component::TitleBar;
use gpui_kit::{AppContext, QuitMode, application, assets, init, open_window};

fn main() -> anyhow::Result<()> {
    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "--mcp-stdio")
    {
        anyhow::bail!("Скопируйте конфигурацию HTTP из настроек Agent & MCP");
    }
    let directories = AppDirectories::platform()?;
    let startup_root = std::env::args_os().nth(1).map(PathBuf::from);
    let startup_error = Rc::new(RefCell::new(None));
    let app_startup_error = Rc::clone(&startup_error);
    application().with_assets(assets::AllAssets).run(move |cx| {
        init(cx);
        cx.set_quit_mode(QuitMode::LastWindowClosed);
        install_theme(cx);
        bind_keys(cx);
        let opening = open_window(TitleBar::window_options(), cx, move |window, cx| {
            cx.new(|cx| CodeView::new((window, cx), directories, startup_root))
        });
        cx.spawn(async move |cx| {
            if let Err(error) = opening.await {
                *app_startup_error.borrow_mut() = Some(error);
                cx.update(|cx| cx.quit());
                return;
            }
            #[cfg(target_os = "macos")]
            // Пока AppKit считает стартовое окно скрытым, GPUI не подаёт кадры.
            cx.update(|cx| cx.activate(true));
        })
        .detach();
    });

    let startup_error = startup_error.borrow_mut().take();
    startup_error.map_or(Ok(()), Err)
}
