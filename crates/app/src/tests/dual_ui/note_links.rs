use std::fs;

use codeview_persistence::{AppDirectories, NoteId, NoteSource};
use gpui_kit::test::TestWindowExt as _;

use super::Ui;
use crate::notes::{NoteAction, markdown_link};

fn with_links(check: impl FnOnce(&mut Ui, NoteId) -> anyhow::Result<()>) -> anyhow::Result<()> {
    let storage = tempfile::tempdir()?;
    let project = tempfile::tempdir()?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let source = format!(
        "fn main() {{ end(); }}\n{}fn end() {{}}",
        "// code\n".repeat(150)
    );
    fs::write(project.path().join("main.rs"), source)?;
    let mut ui = Ui::start(dirs, Some(project.path()));
    ui.wait_for(|view, cx| {
        view.documents
            .keys()
            .any(|file| view.canvas.read(cx).code_card(file).is_some())
    });
    let id = ui.cx.update(|cx| {
        ui.view.update(cx, |view, cx| {
            let file = view.documents.keys().next().unwrap();
            let line = markdown_link("Line", file, Some("L3"));
            let symbol = markdown_link("End", file, Some("symbol=end"));
            let range = markdown_link("Range", file, Some("L40-L152"));
            let file = markdown_link("File", file, None);
            let body = format!("{line} {file} {symbol} {range}");
            let action = NoteAction::Add("Example".into(), body);
            view.edit_notes((action, NoteSource::Human), cx)
                .unwrap()
                .unwrap()
        })
    });
    ui.frame(|_, _, _| ());
    check(&mut ui, id)
}

fn connector(ui: &mut Ui) -> bool {
    ui.cx.update(|cx| {
        ui.view
            .update(cx, |view, cx| view.note_connector(cx).is_some())
    })
}

#[test]
fn keyboard_focus_previews_without_moving_and_enter_centers() -> anyhow::Result<()> {
    with_links(|ui, id| {
        // GPUI не отправляет события фокуса неактивному окну.
        ui.frame(|_, window, _| window.activate_window());
        ui.cx.run_until_parked();
        let camera = ui.frame(|view, _, cx| *view.canvas.read(cx).state().camera());
        let button = format!("note-link-button-{id}-0");
        for _ in 0..64 {
            if ui.frame(|_, window, _| window.find(button.clone()).focused() == Some(true)) {
                break;
            }
            ui.press(&["tab"]);
        }
        ui.frame(|_, window, _| {
            assert!(window.is_window_active());
            assert_eq!(window.find(button).focused(), Some(true));
        });
        assert!(connector(ui));
        ui.frame(|view, _, cx| assert_eq!(*view.canvas.read(cx).state().camera(), camera));
        ui.press(&["enter"]);
        assert_centered(ui, id, camera.zoom());
        ui.press(&["tab"]);
        assert!(connector(ui));
        ui.press(&["tab", "tab", "tab"]);
        assert!(!connector(ui));
        Ok(())
    })
}

#[test]
fn note_symbol_centers_the_declaration_and_range_fits_through_eof() -> anyhow::Result<()> {
    with_links(|ui, id| {
        ui.click(&format!("note-link-{id}-2"));
        ui.frame(|view, _, cx| {
            let canvas = view.canvas.read(cx);
            let symbol = view.note_links(id).get(2).unwrap().target.as_ref().unwrap();
            let location = symbol.location().unwrap();
            let name = canvas.note_symbol_anchor(location, cx).unwrap();
            let center = canvas.visible_bounds().center();
            assert!((name.center().x() - center.x()).abs() < 1.);
            assert!((name.center().y() - center.y()).abs() < 1.);
        });
        ui.cx.update_window(ui.window, |_, window, cx| {
            window.double_click(format!("note-link-{id}-3"), cx);
        })?;
        ui.frame(|view, _, cx| {
            let canvas = view.canvas.read(cx);
            let links = view.note_links(id);
            let row = |index: usize| {
                let location = links
                    .get(index)
                    .unwrap()
                    .target
                    .as_ref()
                    .unwrap()
                    .location()
                    .unwrap();
                canvas.note_line_anchor(location).unwrap()
            };
            let range = row(3).union(row(2));
            let viewport = canvas.visible_bounds();
            assert!((range.center().y() - viewport.center().y()).abs() < 1.);
            assert!(range.height() <= viewport.height());
        });
        Ok(())
    })
}

fn assert_centered(ui: &mut Ui, id: NoteId, zoom: f32) {
    ui.frame(|view, _, cx| {
        let canvas = view.canvas.read(cx);
        assert_eq!(canvas.state().camera().zoom(), zoom);
        let target = view
            .note_links(id)
            .first()
            .unwrap()
            .target
            .as_ref()
            .unwrap();
        let row = canvas.note_line_anchor(target.location().unwrap()).unwrap();
        let center = canvas.visible_bounds().center();
        assert!((row.center().x() - center.x()).abs() < 1.);
        assert!((row.center().y() - center.y()).abs() < 1.);
    });
}

#[test]
fn click_centers_a_note_line_and_double_click_fits_it() -> anyhow::Result<()> {
    with_links(|ui, id| {
        let link = format!("note-link-{id}-0");
        let zoom = ui.frame(|view, _, cx| view.canvas.read(cx).state().camera().zoom());
        ui.click(&link);
        assert_centered(ui, id, zoom);
        ui.cx.update_window(ui.window, |_, window, cx| {
            window.double_click(link, cx);
        })?;
        ui.frame(|view, _, cx| {
            assert!(view.canvas.read(cx).state().camera().zoom() > zoom);
        });
        Ok(())
    })
}
