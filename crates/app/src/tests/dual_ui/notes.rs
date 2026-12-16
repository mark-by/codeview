use std::fs;

use codeview_persistence::{AppDirectories, NoteSource};
use serde_json::json;

use super::Ui;
use crate::app::notes::{NoteAction, markdown_link};

#[test]
fn escape_after_switching_notes_restores_the_first_view() -> anyhow::Result<()> {
    let storage = tempfile::tempdir()?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let project = storage.path().join("project");
    fs::create_dir(&project)?;
    for path in ["a.rs", "b.rs", "c.rs"] {
        fs::write(project.join(path), "fn run() {}\n")?;
    }
    let mut ui = Ui::start(dirs, Some(&project));
    ui.wait_for(|view, _| view.documents.len() == 3);
    let (a, b, original) = ui.cx.update(|cx| {
        ui.view.update(cx, |view, cx| {
            let mut files = view.documents.keys().cloned().collect::<Vec<_>>();
            files.sort();
            let [a, b, c] = files.as_slice() else {
                panic!("Ожидались три файла");
            };
            view.canvas.update(cx, |canvas, cx| {
                canvas.update_selection(|selection| selection.replace_file(c.clone()), cx);
            });
            let mut add = |title: &str, file| {
                let body = markdown_link(title, file, None);
                let action = NoteAction::Add(title.to_owned(), body);
                let id = view
                    .edit_notes_with_files(
                        (action, NoteSource::Human, Some(vec![file.clone()])),
                        cx,
                    )
                    .unwrap()
                    .unwrap();
                (id, file.clone())
            };
            (add("A", a), add("B", b), c.clone())
        })
    });
    for (id, file) in [a, b] {
        ui.click(&format!("note-focus-{id}"));
        ui.frame(|view, _, _| assert_eq!(view.notes.active, Some(id)));
        ui.wait_for(|view, cx| {
            let canvas = view.canvas.read(cx);
            canvas.code_card(&file).is_some() && canvas.code_card(&original).is_none()
        });
    }
    ui.click("notes-close");
    ui.frame(|view, _, cx| {
        assert!(!view.notes.open);
        assert!(view.canvas.read(cx).code_card(&original).is_none());
    });
    ui.press(&["escape"]);
    ui.frame(|view, _, _| assert_eq!(view.notes.active, None));
    ui.wait_for(|view, cx| view.canvas.read(cx).code_card(&original).is_some());
    ui.frame(|view, _, cx| {
        let selection = view.canvas.read(cx).state().selection();
        assert!(selection.selected_files().eq([&original]));
    });
    Ok(())
}

#[test]
fn agent_notes_keep_their_owner_and_resolve_again_after_restart() -> anyhow::Result<()> {
    let storage = tempfile::tempdir()?;
    let project = tempfile::tempdir()?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let source = "fn call() { run(); }\nfn run() {}\n";
    fs::write(project.path().join("main.rs"), source)?;
    let mut ui = Ui::start(dirs.clone(), Some(project.path()));
    ui.wait_for(|view, _| view.documents.len() == 1);
    let id = ui.cx.update(|cx| {
        ui.view.update(cx, |view, cx| {
            let file = view.documents.keys().next().unwrap();
            let link = markdown_link("run", file, Some("symbol=run"));
            let publish = json!({"title":"Call","body":link});
            let agent = |id| Some((id, "Assistant".to_owned()));
            let added = view
                .mcp_request((agent(1), "publish_note", publish), cx)
                .unwrap();
            let update = json!({"id":added.get("id"),"title":"Declaration","body":link});
            assert!(
                view.mcp_request((agent(2), "update_note", update.clone()), cx)
                    .is_err()
            );
            view.mcp_request((agent(1), "update_note", update), cx)
                .unwrap();
            let note = view.settings.as_ref().unwrap().notes().first().unwrap();
            let id = note.id();
            assert_eq!(note.title(), "Declaration");
            let resolved = view
                .note_links(id)
                .first()
                .unwrap()
                .target
                .as_ref()
                .unwrap();
            let offset = resolved.location().unwrap().range().start().get();
            assert_eq!(offset as usize, source.rfind("run").unwrap());
            view.note_action(NoteAction::Trash(id), cx).unwrap();
            assert_eq!(view.note_links(id), []);
            view.note_action(NoteAction::Restore(id), cx).unwrap();
            id
        })
    });
    drop(ui);
    fs::write(project.path().join("main.rs"), "fn call() { run(); }\n")?;
    let mut ui = Ui::start(dirs, None);
    ui.wait_for(|view, _| view.documents.len() == 1);
    ui.frame(|view, _, _| {
        let note = view.settings.as_ref().unwrap().notes().first().unwrap();
        assert_eq!(note.id(), id);
        assert_eq!(note.source(), &NoteSource::Agent("Assistant".into()));
        assert!(view.note_links(id).first().unwrap().target.is_none());
    });
    Ok(())
}
