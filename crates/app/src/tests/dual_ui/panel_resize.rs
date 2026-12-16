use codeview_persistence::AppDirectories;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{point, px};

use super::Ui;

#[test]
fn dragging_each_sidebar_moves_only_its_canvas_edge() -> anyhow::Result<()> {
    // Открываем проект и обе боковые панели.
    let storage = tempfile::tempdir()?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let project = storage.path().join("project");
    std::fs::create_dir(&project)?;
    std::fs::write(project.join("lib.rs"), "fn run() {}")?;
    let mut ui = Ui::start(dirs.clone(), Some(&project));
    ui.wait_for(|view, _| view.documents.len() == 1);
    ui.click("open-notes");
    let viewport = |ui: &mut Ui| ui.frame(|_, w, _| w.find("workspace-viewport").bounds());
    let before = viewport(&mut ui);

    // Тянем внутреннюю границу Files вправо.
    ui.cx.update_window(ui.window, |_, window, cx| {
        let start = point(before.left() - px(2.), before.center().y);
        window.drag(start, start + point(px(72.), px(0.)), cx);
    })?;
    let left = viewport(&mut ui);
    assert!(
        left.left() >= before.left() + px(68.),
        "{before:?} → {left:?}"
    );
    assert_eq!(left.right(), before.right());

    // Тянем Notes влево. Ширина Files не должна измениться.
    ui.cx.update_window(ui.window, |_, window, cx| {
        let start = point(left.right() + px(2.), left.center().y);
        window.drag(start, start - point(px(64.), px(0.)), cx);
    })?;
    let both = viewport(&mut ui);
    assert!(
        both.right() <= left.right() - px(60.),
        "{left:?} → {both:?}"
    );
    assert_eq!(both.left(), left.left());
    ui.click("notes-close");
    ui.click("open-notes");
    assert_eq!(viewport(&mut ui), both);
    drop(ui);

    let mut restored = Ui::start(dirs, Some(&project));
    restored.wait_for(|view, _| view.preferences_ready && view.documents.len() == 1);
    if restored.frame(|_, window, _| window.try_find("notes-panel").is_none()) {
        restored.click("open-notes");
    }
    let after = viewport(&mut restored);
    assert_eq!(after.left(), both.left());
    assert_eq!(after.right(), both.right());
    Ok(())
}
