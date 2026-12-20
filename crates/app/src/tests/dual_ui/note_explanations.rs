use std::fs;

use codeview_persistence::{AppDirectories, NoteId, NoteSource};
use gpui_kit::MouseButton;
use gpui_kit::test::{TestEventExt as _, TestWindowExt as _};

use super::Ui;
use crate::app::notes::{NoteAction, markdown_link};

fn project() -> anyhow::Result<(tempfile::TempDir, Ui)> {
    let storage = tempfile::tempdir()?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let project = storage.path().join("project");
    fs::create_dir(&project)?;
    fs::write(project.join("main.rs"), "fn run() {}\n")?;
    let mut ui = Ui::start(dirs, Some(&project));
    ui.wait_for(|view, _| view.documents.len() == 1);
    Ok((storage, ui))
}

#[test]
fn hidden_note_highlights_stay_hidden_after_restart() -> anyhow::Result<()> {
    let (storage, mut ui) = project()?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    ui.click("open-notes");
    ui.click("notes-highlights");
    let assert_hidden = |ui: &mut Ui| {
        ui.frame(|_, window, _| {
            assert_eq!(
                window.find("notes-highlights").label(),
                Some("Show all highlights")
            );
        });
    };
    assert_hidden(&mut ui);
    drop(ui);

    let mut reopened = Ui::start(dirs, None);
    reopened.wait_for(|view, _| view.documents.len() == 1);
    reopened.click("open-notes");
    assert_hidden(&mut reopened);
    Ok(())
}

#[test]
fn cancelling_bulk_trash_keeps_the_notes_and_their_menu() -> anyhow::Result<()> {
    let (_storage, mut ui) = project()?;
    let newest = ui.cx.update(|cx| {
        ui.view.update(cx, |view, cx| {
            let mut add = |title: &str| {
                let action = NoteAction::Add(title.to_owned(), "Body".into());
                view.edit_notes((action, NoteSource::Human), cx)
                    .unwrap()
                    .unwrap()
            };
            add("First");
            add("Second")
        })
    });
    ui.click("notes-trash-all");
    ui.press(&["escape"]);
    ui.frame(|view, _, _| {
        let notes = view.settings.as_ref().unwrap().notes();
        assert_eq!(notes.len(), 2);
        assert!(notes.iter().all(|note| !note.trashed()));
    });
    ui.cx.update_window(ui.window, |_, window, cx| {
        window.render_frame(cx);
        let point = window.find(format!("note-{newest}")).bounds().center();
        window.pointer_down(point, MouseButton::Right, cx);
        window.pointer_up(point, MouseButton::Right, cx);
    })?;
    ui.cx.run_until_parked();
    ui.frame(|_, window, _| {
        let menu = window.within("popup-menu");
        assert!(menu.find_by_label("Edit…").visible());
        assert!(menu.find_by_label("Move to Trash").visible());
    });
    Ok(())
}

#[test]
fn linked_symbol_alone_cannot_activate_a_file_projection() -> anyhow::Result<()> {
    let (_storage, mut ui) = project()?;
    ui.cx.update(|cx| {
        ui.view.update(cx, |view, cx| {
            let file = view.documents.keys().next().unwrap();
            let body = markdown_link("run", file, Some("symbol=run"));
            let action = NoteAction::Add("Run".into(), body);
            let id = view
                .edit_notes((action, NoteSource::Human), cx)
                .unwrap()
                .unwrap();
            assert!(view.note_links(id).first().unwrap().target.is_some());

            assert!(view.note_action(NoteAction::Focus(id), cx).is_err());
            assert_eq!(view.notes.active, None);
        });
    });
    Ok(())
}

fn explanations(ui: &mut Ui) -> (NoteId, NoteId) {
    let ids = ui.cx.update(|cx| {
        ui.view.update(cx, |view, cx| {
            let file = view.documents.keys().next().unwrap().clone();
            let link = markdown_link("run", &file, Some("symbol=run"));
            let first = NoteAction::Add("First".into(), link.clone());
            let active = view
                .edit_notes_with_files((first, NoteSource::Human, Some((vec![file], vec![]))), cx)
                .unwrap()
                .unwrap();
            let second = NoteAction::Add("Latest".into(), format!("Call {link} then {link}"));
            let newest = view
                .edit_notes((second, NoteSource::Human), cx)
                .unwrap()
                .unwrap();
            let filler = NoteAction::Add("Other".into(), "Separate paragraph\n".repeat(55));
            view.edit_notes((filler, NoteSource::Human), cx).unwrap();
            view.note_action(NoteAction::Collapse(newest), cx).unwrap();
            view.note_action(NoteAction::Close, cx).unwrap();
            view.focus_note_by_id(active, cx).unwrap();
            view.focus_note_by_id(active, cx).unwrap();
            (active, newest)
        })
    });
    ui.wait_for(|view, cx| {
        let canvas = view.canvas.read(cx);
        canvas.status() == codeview_canvas::CanvasStatus::Ready
            && view
                .documents
                .keys()
                .any(|file| canvas.code_card(file).is_some())
    });
    ids
}

fn hover(ui: &mut Ui, id: &str) -> anyhow::Result<()> {
    ui.cx.update_window(ui.window, |_, window, cx| {
        window.render_frame(cx);
        let center = window.find(id.to_owned()).bounds().center();
        window.simulate_mouse_move(center, cx);
    })?;
    ui.cx.run_until_parked();
    Ok(())
}

#[test]
fn leaving_the_excerpt_closes_it_without_opening_notes() -> anyhow::Result<()> {
    let (_storage, mut ui) = project()?;
    let (active, newest) = explanations(&mut ui);
    hover(&mut ui, &format!("note-symbol-{newest}-0"))?;
    hover(&mut ui, "note-excerpt")?;
    hover(&mut ui, "open-notes")?;
    ui.frame(|view, window, _| {
        assert!(window.try_find("note-excerpt").is_none());
        assert!(!view.notes.open);
        assert_eq!(view.notes.active, Some(active));
    });
    Ok(())
}

#[test]
fn escape_dismisses_hover_before_restoring_projection() -> anyhow::Result<()> {
    let (_storage, mut ui) = project()?;
    let (active, newest) = explanations(&mut ui);
    hover(&mut ui, &format!("note-marker-{newest}-0"))?;
    ui.frame(|view, window, _| {
        assert!(!view.notes.open);
        assert_eq!(window.find("note-excerpt").label(), Some("Latest"));
        assert_eq!(window.find("note-more").label(), Some("+1 more"));
    });
    ui.press(&["escape"]);
    ui.frame(|view, window, _| {
        assert!(window.try_find("note-excerpt").is_none());
        assert_eq!(view.notes.active, Some(active));
    });
    ui.press(&["escape"]);
    ui.frame(|view, _, _| assert_eq!(view.notes.active, None));
    Ok(())
}

#[test]
fn open_from_excerpt_and_return_bar_reveals_each_card_without_switching() -> anyhow::Result<()> {
    let (_storage, mut ui) = project()?;
    let (active, newest) = explanations(&mut ui);
    hover(&mut ui, &format!("note-symbol-{newest}-0"))?;
    hover(&mut ui, "note-excerpt")?;
    for (button, id) in [("note-open-linked", newest), ("note-open-active", active)] {
        ui.click(button);
        ui.frame(|view, window, _| {
            assert_eq!(view.notes.active, Some(active));
            assert!(window.try_find("note-excerpt").is_none());
            let card = window.find(format!("note-{id}"));
            assert!(card.visible());
            assert_eq!(card.selected(), Some(true));
            assert!(window.find(format!("note-link-{id}-0")).visible());
        });
        ui.click("notes-close");
    }
    Ok(())
}
