use std::fs;

use codeview_model::FileId;
use codeview_persistence::AppDirectories;
use gpui_kit::test::TestWindowExt as _;
use serde_json::{Value, json};

use super::Ui;

const SOURCE: &str = "\
// α\nfn on_timer() {\n    println!(\"tick\");\n}\n\n\
mod a { fn repeated() {} }\nmod b { fn repeated() {} }\n";
const EDITED: &str = "// shifted\n// α\nfn on_timer() {\n    println!(\"tick\");\n}\n";
const AGENT: &str = "Fixture";

fn fixture() -> anyhow::Result<(tempfile::TempDir, tempfile::TempDir, Ui, FileId)> {
    let storage = tempfile::tempdir()?;
    let project = tempfile::tempdir()?;
    let directories = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    fs::write(project.path().join("timer.rs"), SOURCE)?;
    let mut ui = Ui::start(directories, Some(project.path()));
    ui.wait_for(|view, _| {
        view.snapshot.as_ref().is_some_and(|snapshot| {
            snapshot.status().is_terminal() && snapshot.inventory().len() == 1
        }) && view.documents.len() == 1
    });
    let file = ui.frame(|view, _, _| view.documents.keys().next().unwrap().clone());
    Ok((storage, project, ui, file))
}

fn read(ui: &mut Ui, file: &FileId, (offset, limit): (usize, usize)) -> Value {
    ui.cx.update(|cx| {
        ui.view.update(cx, |view, cx| {
            let args = json!({"root":file.root(),"path":file.path(),"offset":offset,"limit":limit});
            view.mcp_call(("read_file", args), cx).unwrap()
        })
    })
}

fn fragments(file: &FileId, version: &Value, selectors: &Value) -> Value {
    json!({"root":file.root(),"path":file.path(),"version":version,"fragments":selectors})
}

#[test]
fn read_file_rounds_partial_utf8_pages_without_changing_the_version() -> anyhow::Result<()> {
    let (_storage, _project, mut ui, file) = fixture()?;

    // Первый лимит попадает в середину α. Следующая страница начинается с α.
    let first = read(&mut ui, &file, (0, 4));
    assert_eq!(first.get("text").and_then(Value::as_str), Some("// "));
    assert_eq!(first.get("more").and_then(Value::as_bool), Some(true));
    assert_eq!(first.get("next").and_then(Value::as_u64), Some(3));
    let next = serde_json::from_value(first.get("next").unwrap().clone())?;
    let second = read(&mut ui, &file, (next, 3));
    assert_eq!(second.get("text").and_then(Value::as_str), Some("α\n"));
    assert_eq!(second.get("next").and_then(Value::as_u64), Some(6));

    assert!(
        first
            .get("version")
            .and_then(Value::as_str)
            .is_some_and(|value| !value.is_empty())
    );
    assert_eq!(first.get("version"), second.get("version"));
    Ok(())
}

#[test]
fn active_mcp_fragments_close_with_a_warning_when_source_changes() -> anyhow::Result<()> {
    let (_storage, project, mut ui, file) = fixture()?;
    let response = read(&mut ui, &file, (0, 8));
    let version = response.get("version").unwrap();
    let id = ui.cx.update(|cx| {
        ui.view.update(cx, |view, cx| {
            let attachment = fragments(
                &file,
                version,
                &json!([{"symbol":"on_timer"},{"start":5,"end":5}]),
            );
            let args = json!({"title":"Таймер","body":"Цепочка.","files":[attachment]});
            let result = view
                .mcp_request((Some((1, AGENT.to_owned())), "publish_note", args), cx)
                .unwrap();
            let note = view.settings.as_ref().unwrap().notes().first().unwrap();
            let selection = note.fragments().first().unwrap();
            assert_eq!(selection.ranges(), std::slice::from_ref(&(2..=5)));
            let id = result.get("id").unwrap().clone();
            let focused = view
                .mcp_call(("show_note_files", json!({"id":id})), cx)
                .unwrap();
            assert_eq!(focused.get("focused").and_then(Value::as_bool), Some(true));
            assert!(view.notes.active.is_some());
            id
        })
    });

    fs::write(project.path().join("timer.rs"), EDITED)?;
    ui.wait_for(|view, _| {
        view.documents
            .get(&file)
            .is_some_and(|text| **text == *EDITED)
    });

    assert_ne!(
        read(&mut ui, &file, (0, 8)).get("version").unwrap(),
        version
    );
    ui.frame(|view, window, _| {
        assert!(view.notes.active.is_none());
        assert!(window.find("note-fragments-stale").visible());
    });
    ui.cx.update(|cx| {
        ui.view.update(cx, |view, cx| {
            assert!(
                view.mcp_call(("show_note_files", json!({"id":id})), cx)
                    .is_err()
            );
        });
    });
    Ok(())
}

#[test]
fn publish_note_rejects_mixing_a_whole_file_and_its_fragments() -> anyhow::Result<()> {
    // Arrange: один файл указан целиком и как фрагмент на актуальной ревизии.
    let (_storage, _project, mut ui, file) = fixture()?;
    let response = read(&mut ui, &file, (0, 8));
    let version = response.get("version").unwrap();
    let whole = json!(file);
    let selection = fragments(&file, version, &json!([{"start":1,"end":1}]));

    ui.cx.update(|cx| {
        ui.view.update(cx, |view, cx| {
            // Act: отправляем запрос в обоих порядках.
            for files in [[&whole, &selection], [&selection, &whole]] {
                let args = json!({"title":"Таймер","body":"Цепочка.","files":files});
                let error = view
                    .mcp_request((Some((1, AGENT.to_owned())), "publish_note", args), cx)
                    .expect_err("Смешанное вложение должно быть отклонено");

                // Assert: заметка не создаётся, ошибка указывает на дубликат.
                assert_eq!(error.to_string(), "Укажите файл с фрагментами один раз.");
                assert_eq!(view.settings.as_ref().unwrap().notes(), &[]);
            }
        });
    });
    Ok(())
}

#[test]
fn publish_note_accepts_the_first_and_last_source_lines() -> anyhow::Result<()> {
    // Arrange: исходник завершается переводом строки, который не добавляет строку.
    let (_storage, _project, mut ui, file) = fixture()?;
    let response = read(&mut ui, &file, (0, 8));
    let version = response.get("version").unwrap();
    let last = SOURCE.lines().count();
    let selectors = json!([{"start":1,"end":1},{"start":last,"end":last}]);
    let attachment = fragments(&file, version, &selectors);

    ui.cx.update(|cx| {
        ui.view.update(cx, |view, cx| {
            // Act: публикуем заметку с двумя однострочными фрагментами.
            let args = json!({"title":"Таймер","body":"Цепочка.","files":[attachment]});
            view.mcp_request((Some((1, AGENT.to_owned())), "publish_note", args), cx)
                .expect("Обе строки входят в исходник");

            // Assert: обе границы сохранены и не расширены.
            let note = view.settings.as_ref().unwrap().notes().first().unwrap();
            let selection = note.fragments().first().unwrap();
            assert_eq!(selection.ranges(), &[1..=1, last..=last]);
        });
    });
    Ok(())
}

#[test]
fn publish_note_rejects_unknown_ambiguous_and_out_of_bounds_fragments() -> anyhow::Result<()> {
    let (_storage, _project, mut ui, file) = fixture()?;
    let response = read(&mut ui, &file, (0, 8));
    let version = response.get("version").unwrap();
    let past_eof = SOURCE.lines().count().saturating_add(1);

    ui.cx.update(|cx| {
        ui.view.update(cx, |view, cx| {
            for selector in [
                json!({"symbol":"missing"}),
                json!({"symbol":"repeated"}),
                json!({"start":1,"end":past_eof}),
            ] {
                let attachment = fragments(&file, version, &json!([selector]));
                let args = json!({"title":"Таймер","body":"Цепочка.","files":[attachment]});
                assert!(
                    view.mcp_request((Some((1, AGENT.to_owned())), "publish_note", args), cx)
                        .is_err(),
                    "Принят неверный селектор: {selector}"
                );
            }
            assert_eq!(view.settings.as_ref().unwrap().notes(), &[]);
        });
    });
    Ok(())
}

#[test]
fn stale_fragment_edits_do_not_create_or_change_a_note() -> anyhow::Result<()> {
    let (_storage, project, mut ui, file) = fixture()?;
    let response = read(&mut ui, &file, (0, 8));
    let version = response.get("version").unwrap();
    let attachment = fragments(&file, version, &json!([{"start":2,"end":3}]));
    let args = json!({"title":"Таймер","body":"Цепочка.","files":[attachment]});
    let id = ui.cx.update(|cx| {
        ui.view.update(cx, |view, cx| {
            view.mcp_request(
                (Some((1, AGENT.to_owned())), "publish_note", args.clone()),
                cx,
            )
            .unwrap()
            .get("id")
            .unwrap()
            .clone()
        })
    });
    fs::write(project.path().join("timer.rs"), EDITED)?;
    ui.wait_for(|view, _| {
        view.documents
            .get(&file)
            .is_some_and(|text| **text == *EDITED)
    });

    ui.cx.update(|cx| {
        ui.view.update(cx, |view, cx| {
            let author = || Some((1, AGENT.to_owned()));
            let update = json!({"id":id,"title":"Новое","body":"Другое.","files":[attachment]});
            let keep_fragments = json!({"id":id,"title":"Новое","body":"Другое."});
            for (tool, args) in [
                ("publish_note", args),
                ("update_note", update),
                ("update_note", keep_fragments),
            ] {
                assert!(view.mcp_request((author(), tool, args), cx).is_err());
            }
            let notes = view.settings.as_ref().unwrap().notes();
            assert_eq!(notes.len(), 1);
            assert_eq!(notes.first().unwrap().title(), "Таймер");
        });
    });
    Ok(())
}
