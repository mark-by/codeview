//! GPUI-оболочка локального исследователя кода CodeView.

use std::{cell::RefCell, path::PathBuf, rc::Rc};

use codeview_app::{CodeView, bind_keys, install_theme};
use codeview_persistence::AppDirectories;
use gpui_kit::component::TitleBar;
use gpui_kit::*;

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args_os().skip(1);
    if args.next().is_some_and(|arg| arg == "--mcp-stdio") {
        let Some(socket) = args.next().filter(|_| args.next().is_none()) else {
            anyhow::bail!("Укажите сокет из настроек Agent & MCP");
        };
        return codeview_app::run_stdio(std::path::Path::new(&socket));
    }
    let directories = AppDirectories::platform()?;
    let startup_root = std::env::args_os().nth(1).map(PathBuf::from);
    let startup_error = Rc::new(RefCell::new(None));
    let app_startup_error = Rc::clone(&startup_error);
    application().with_assets(assets::AllAssets).run(move |cx| {
        init(cx);
        install_theme(cx);
        bind_keys(cx);
        let directories = directories.clone();
        let startup_root = startup_root.clone();
        match open_window(TitleBar::window_options(), cx, |window, cx| {
            cx.new(|cx| CodeView::new(window, cx, directories, startup_root))
        }) {
            Ok(_) => {
                #[cfg(target_os = "macos")]
                // Пока AppKit считает стартовое окно скрытым, GPUI не подаёт кадры.
                cx.activate(true);
            }
            Err(error) => *app_startup_error.borrow_mut() = Some(error),
        }
    });

    let startup_error = startup_error.borrow_mut().take();
    match startup_error {
        Some(error) => Err(error),
        None => Ok(()),
    }
}
