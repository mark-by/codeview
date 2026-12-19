use std::fmt;

use anyhow::Context as _;
use gpui_kit::{AnyWindowHandle, HeadlessAppContext, Window, test::TestWindowExt as _};

use super::{sample, scroll_frame, scroll_position};

const STEP: f32 = 31.5;
const MAX_STEPS: usize = 300;

pub(super) fn long_prefix() -> String {
    let paragraph = "При открытии рабочей области приложение читает дерево файлов, \
                     строит граф зависимостей и разрешает ссылки на объявления. \
                     Эта часть заметки содержит текст до первой ссылки.\n\n";
    let prefix = format!("## Подготовка рабочей области\n\n{}", paragraph.repeat(18));
    assert!(prefix.len() > 4096);
    prefix
}

pub(super) fn check(
    app: &mut HeadlessAppContext,
    handle: AnyWindowHandle,
    [card, link, next_card]: [&str; 3],
) -> anyhow::Result<()> {
    let (panel, baseline) = app.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        (
            window.find("notes-panel").bounds(),
            geometry(window, (card, link)),
        )
    })?;
    let baseline = baseline.context("Первая заметка не отрисовалась")?;
    let position = scroll_position(panel);
    let mut exited = false;
    for _ in 0..MAX_STEPS {
        exited = app.update_window(handle, |_, window, cx| {
            scroll_frame(window, cx, (position, -STEP));
            window.try_find(card.to_owned()).is_none()
                && window.try_find(next_card.to_owned()).is_some()
        })?;
        if exited {
            break;
        }
    }
    anyhow::ensure!(exited, "Первая заметка не вышла из виртуального списка");
    app.run_until_parked();

    let mut returned = None;
    for _ in 0..MAX_STEPS {
        returned = app.update_window(handle, |_, window, cx| {
            scroll_frame(window, cx, (position, STEP));
            geometry(window, (card, link))
                .map(|first| sample(window, panel).map(|pixels| (first, pixels)))
                .transpose()
        })??;
        if returned.is_some() {
            break;
        }
    }
    let (first, first_pixels) = returned.context("Первая заметка не вернулась после прокрутки")?;
    app.run_until_parked();
    let (settled, settled_pixels) = app.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        Ok::<_, anyhow::Error>((geometry(window, (card, link)), sample(window, panel)?))
    })??;
    let settled = settled.context("Заметка исчезла после обработки фоновых задач")?;
    let changed = first_pixels.changed_after_scroll(&settled_pixels, 0)?;
    anyhow::ensure!(
        first == baseline && settled == baseline,
        "При возврате изменилась высота карточки или положение ссылки внутри неё. \
         До ухода: {baseline}. Первый кадр: {first}. После фоновой работы: {settled}. \
         Различия пикселей: {:.3}%",
        changed * 100.,
    );
    anyhow::ensure!(
        changed <= 0.005,
        "При возврате изменилось {:.3}% пикселей без прокрутки",
        changed * 100.,
    );
    Ok(())
}

#[derive(PartialEq)]
struct NoteGeometry {
    height: f32,
    link_offset: Option<f32>,
}

impl fmt::Display for NoteGeometry {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "высота {} px, ", self.height)?;
        match self.link_offset {
            Some(offset) => write!(formatter, "ссылка на {offset} px ниже верха карточки"),
            None => formatter.write_str("ссылка отсутствует"),
        }
    }
}

fn geometry(window: &Window, (card, link): (&str, &str)) -> Option<NoteGeometry> {
    let card = window.try_find(card.to_owned())?.bounds();
    Some(NoteGeometry {
        height: f32::from(card.size.height),
        link_offset: window
            .try_find(link.to_owned())
            .map(|element| f32::from(element.bounds().top()) - f32::from(card.top())),
    })
}
