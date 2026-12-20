use std::fs;

use codeview_persistence::{AppDirectories, NoteId, NoteSource};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{ScrollDelta, point, px};
use serde_json::json;

use super::Ui;
use crate::app::notes::{NoteAction, markdown_link};

fn with_note(
    body: impl FnOnce(String) -> String,
    check: impl FnOnce(&mut Ui, NoteId) -> anyhow::Result<()>,
) -> anyhow::Result<()> {
    let storage = tempfile::tempdir()?;
    let project = tempfile::tempdir()?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    fs::write(project.path().join("main.rs"), "fn main() {}\n")?;
    let mut ui = Ui::start(dirs, Some(project.path()));
    ui.wait_for(|view, _| view.preferences_ready && !view.documents.is_empty());
    let id = ui.cx.update(|cx| {
        ui.view.update(cx, |view, cx| {
            let file = view.documents.keys().next().unwrap();
            let link = markdown_link("End of note", file, None);
            let action = NoteAction::Add("Example".into(), body(link));
            view.edit_notes((action, NoteSource::Human), cx)
                .unwrap()
                .unwrap()
        })
    });
    check(&mut ui, id)
}

#[test]
fn widening_notes_panel_reduces_wrapped_card_height() -> anyhow::Result<()> {
    with_note(
        |_| "The document is still readable at every width. ".repeat(9),
        |ui, id| {
            let card = format!("note-{id}");
            let before = ui.frame(|_, window, _| window.find(card.clone()).bounds());
            ui.cx.update_window(ui.window, |_, window, cx| {
                let edge = window.find("notes-panel").bounds().left() + px(2.);
                let start = point(edge, before.top());
                window.drag(start, start - point(px(200.), px(0.)), cx);
            })?;
            let after = ui.frame(|_, window, _| window.find(card.clone()).bounds());
            assert!(
                after.size.width > before.size.width,
                "{before:?} → {after:?}"
            );
            assert!(
                after.size.height < before.size.height,
                "{before:?} → {after:?}"
            );
            Ok(())
        },
    )
}

#[test]
fn note_link_after_wrapped_prose_uses_the_remaining_line_width() -> anyhow::Result<()> {
    with_note(
        |link| {
            let link = |label| link.replace("End of note", label);
            format!(
                "Нет. {} по-прежнему вызывает syncProject. {} refreshView стояла после catch. \
                 {} она выполняется только после успешного await. При {} управление переходит в \
                 catch. {} пишет в консоль.",
                link("Таймер"),
                link("До исправления"),
                link("Теперь"),
                link("ошибке запроса"),
                link("showError"),
            )
        },
        |ui, id| {
            ui.frame(|_, window, _| {
                let body = window.find(format!("note-body-{id}")).bounds();
                let link = window.find(format!("note-link-{id}-3")).bounds();
                assert!(
                    link.left() > body.left(),
                    "Ссылка после «При» должна продолжать строку: {link:?}, тело: {body:?}",
                );
            });
            Ok(())
        },
    )
}

#[test]
fn scrolling_reaches_link_at_end_of_long_note() -> anyhow::Result<()> {
    with_note(
        |link| format!("{}{link}", "# The next section\n\n".repeat(90)),
        |ui, id| {
            let card = format!("note-{id}");
            let link = format!("note-link-{id}-0");
            let panel = ui.frame(|_, window, _| window.find("notes-panel").bounds());
            ui.cx.update_window(ui.window, |_, window, cx| {
                window.scroll(
                    "notes-panel",
                    ScrollDelta::Pixels(point(px(0.), px(-20_000.))),
                    cx,
                );
            })?;
            ui.frame(|_, window, _| {
                let card = window.find(card).bounds();
                let link = window.find(link).bounds();
                assert!(
                    card.contains(&link.center()) && panel.contains(&link.center()),
                    "Ссылка {link:?} вне карточки {card:?} или панели {panel:?}",
                );
            });
            Ok(())
        },
    )
}

#[test]
fn markdown_destinations_do_not_make_short_notes_taller() -> anyhow::Result<()> {
    with_note(
        |_| "See [file](codeview://missing)".into(),
        |ui, id| {
            let card = format!("note-{id}");
            let height = ui.frame(|_, window, _| window.find(card.clone()).bounds().size.height);
            ui.cx
                .update(|cx| {
                    ui.view.update(cx, |view, cx| {
                        let body = format!("See [file](codeview://{})", "x".repeat(180));
                        view.note_action(NoteAction::Update(id, "Example".into(), body), cx)
                    })
                })
                .map_err(anyhow::Error::msg)?;
            let after = ui.frame(|_, window, _| window.find(card).bounds().size.height);
            assert_eq!(height, after);
            Ok(())
        },
    )
}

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
                        (
                            action,
                            NoteSource::Human,
                            Some((vec![file.clone()], vec![])),
                        ),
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
