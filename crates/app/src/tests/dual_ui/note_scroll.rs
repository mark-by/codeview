use std::{fs, time::Instant};

use anyhow::{Context as _, anyhow};
use codeview_persistence::{AppDirectories, NoteId};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Bounds, Pixels, PlatformInput, ScrollDelta, ScrollEvent, point, px};
use serde_json::json;

use super::Ui;
use crate::app::notes::markdown_link;

#[path = "../../../tests/fixtures/note_markdown.rs"]
mod note_markdown;
use note_markdown::{SECTIONS, agent_markdown};

const STEP: f32 = 23.;
const STEPS: usize = 96;

#[test]
fn agent_note_keeps_visible_links_stable_during_incremental_scroll() -> anyhow::Result<()> {
    let storage = tempfile::tempdir()?;
    let project = tempfile::tempdir()?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    fs::write(project.path().join("main.rs"), "fn run() {}\n")?;
    let mut ui = Ui::start(dirs, Some(project.path()));
    ui.wait_for(|view, _| view.preferences_ready && !view.documents.is_empty());
    let id = publish_agent_note(&mut ui)?;
    let card = format!("note-{id}");
    let links: Vec<_> = (0..SECTIONS * 2)
        .map(|index| format!("note-link-{id}-{index}"))
        .collect();
    let panel = ui.frame(|_, window, _| window.find("notes-panel").bounds());
    let position = point(panel.right() - px(8.), panel.center().y);
    let mut before = ui.frame(|_, window, _| window.find(card.clone()).bounds());
    let mut checked = [false; SECTIONS * 2];
    let mut deviations = Vec::new();
    let started = Instant::now();

    for step in 1..=STEPS {
        let (after, positions) = ui.cx.update_window(ui.window, |_, window, cx| {
            let event = ScrollEvent {
                position,
                delta: ScrollDelta::Pixels(point(px(0.), px(-STEP))),
                ..ScrollEvent::default()
            };
            window.dispatch_event(PlatformInput::Scroll(event), cx);
            window.render_frame(cx);
            let bounds = window
                .try_find(card.clone())
                .map(|element| element.bounds());
            let positions = links
                .iter()
                .map(|id| window.try_find(id.clone()).map(|element| element.bounds()))
                .collect::<Vec<_>>();
            (bounds, positions)
        })?;
        let after = after.with_context(|| format!("Карточка исчезла на кадре {step}"))?;
        if before.size != after.size || (before.top() - after.top() - px(STEP)).abs() > px(0.5) {
            deviations.push(format!("кадр {step}: {before:?} → {after:?}"));
        }
        let repeat = ui.frame(|_, window, _| {
            links
                .iter()
                .map(|id| window.try_find(id.clone()).map(|element| element.bounds()))
                .collect::<Vec<_>>()
        });
        for (index, ((first, next), seen)) in positions
            .into_iter()
            .zip(repeat)
            .zip(&mut checked)
            .enumerate()
        {
            if first
                .into_iter()
                .chain(next)
                .any(|link| inside(panel, link))
            {
                *seen = true;
                if first != next {
                    deviations.push(format!("кадр {step}, ссылка {index}: {first:?} → {next:?}"));
                }
            }
        }
        before = after;
    }

    let checked = checked.into_iter().filter(|seen| *seen).count();
    eprintln!(
        "{STEPS} шагов прокрутки, {checked} разных ссылок, {} отклонений, {:?}",
        deviations.len(),
        started.elapsed(),
    );
    assert!(
        checked > SECTIONS,
        "Прокрутка охватила только {checked} ссылок"
    );
    assert!(
        deviations.is_empty(),
        "{:?}",
        deviations.get(..deviations.len().min(8))
    );
    Ok(())
}

fn inside(panel: Bounds<Pixels>, link: Bounds<Pixels>) -> bool {
    // Исключаем шапку и ссылки, частично попавшие в маску прокрутки.
    f32::from(link.top()) > f32::from(panel.top()) + 96.
        && f32::from(link.bottom()) < f32::from(panel.bottom()) - 24.
}

fn publish_agent_note(ui: &mut Ui) -> anyhow::Result<NoteId> {
    ui.cx.update(|cx| {
        ui.view.update(cx, |view, cx| {
            let file = view
                .documents
                .keys()
                .next()
                .context("Нет тестового файла")?;
            let file_link = markdown_link("Файл main.rs", file, None);
            let symbol_link = markdown_link("Функция run", file, Some("symbol=run"));
            let body = agent_markdown(&file_link, &symbol_link)?;
            let args = json!({"title": "Проверка прокрутки", "body": body});
            let call = (Some((1, "Assistant".to_owned())), "publish_note", args);
            let result = view.mcp_request(call, cx).map_err(|error| anyhow!(error))?;
            let id: NoteId = result
                .get("id")
                .and_then(serde_json::Value::as_str)
                .context("MCP не вернул ID")?
                .parse()?;
            let resolved = view.note_links(id);
            assert_eq!(resolved.len(), SECTIONS * 2);
            assert!(resolved.iter().all(|link| link.target.is_some()));
            Ok(id)
        })
    })
}
