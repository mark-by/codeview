use std::fs;

use codeview_canvas::CanvasStatus;
use codeview_persistence::AppDirectories;
use gpui_kit::test::{TestEventExt as _, TestWindowExt as _};
use gpui_kit::{MouseButton, point, px};

use super::Ui;

#[test]
fn background_menu_opens_on_release_and_escape_restores_the_canvas() -> anyhow::Result<()> {
    let project = tempfile::tempdir()?;
    let storage = tempfile::tempdir()?;
    fs::write(project.path().join("main.rs"), "fn main() {}\n")?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let mut ui = Ui::start(dirs, Some(project.path()));
    ui.wait_for(|view, cx| view.canvas.read(cx).status() == CanvasStatus::Ready);
    let camera = ui.frame(|view, _, cx| *view.canvas.read(cx).state().camera());
    ui.cx.update_window(ui.window, |_, window, cx| {
        let at = point(px(310.), px(66.));
        window.pointer_down(at, MouseButton::Right, cx);
        window.render_frame(cx);
        assert!(window.try_find("popup-menu").is_none());
        window.pointer_up(at, MouseButton::Right, cx);
    })?;
    ui.cx.run_until_parked();
    ui.frame(|_, window, _| {
        let menu = window.within("popup-menu");
        assert!(menu.find_by_label("Fit project").visible());
        assert!(menu.find_by_label("Graph settings…").visible());
    });
    ui.press(&["escape"]);
    ui.frame(|view, window, cx| {
        assert!(window.try_find("popup-menu").is_none());
        assert_eq!(view.canvas.read(cx).state().camera(), &camera);
    });
    Ok(())
}
