//! Проверка кадров Notes при прокрутке на macOS.

#[cfg(target_os = "macos")]
#[path = "../../test-support/gpui_test.rs"]
pub mod gpui_test;

#[cfg(target_os = "macos")]
pub use note_scroll_frames::main;

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
mod note_scroll_frames {
    use std::{
        fs,
        sync::Arc,
        thread,
        time::{Duration, Instant},
    };

    use anyhow::Context as _;
    use codeview_app::{CodeView, bind_keys, install_theme};
    use codeview_model::RootId;
    use codeview_persistence::{
        AppDirectories, NoteSource, WorkspaceRoot, WorkspaceSettings, WorkspaceStore,
    };
    use gpui_kit::{
        AnyWindowHandle, App, AppContext as _, Bounds, HeadlessAppContext, Pixels, PlatformInput,
        Point, ScrollDelta, ScrollEvent, Window, assets::AllAssets, platform, point, px, size,
        test::TestWindowExt as _,
    };
    use num_traits::AsPrimitive;

    #[path = "../fixtures/note_markdown.rs"]
    mod note_markdown;
    mod return_to_note;

    use note_markdown::agent_markdown;

    const STEP: f32 = 24.;
    const STEPS: usize = 64;

    /// Запускает тест кадров Notes с фильтрами из командной строки.
    pub fn main() -> std::process::ExitCode {
        super::gpui_test::run("note_scroll_frames", run)
    }

    /// Проверяет непрерывную прокрутку и возврат к длинной заметке.
    ///
    /// # Errors
    ///
    /// Возвращает ошибку, если кадр Notes меняется без прокрутки.
    fn run() -> anyhow::Result<()> {
        let short = scroll_agent_note(None);
        let long = scroll_agent_note(Some(return_to_note::long_prefix()));
        short.and(long)
    }

    fn scroll_agent_note(prefix: Option<String>) -> anyhow::Result<()> {
        let storage = tempfile::tempdir()?;
        let project = tempfile::tempdir()?;
        let root_path = project.path().canonicalize()?;
        let dirs = AppDirectories::from_roots(
            &storage.path().join("support"),
            &storage.path().join("cache"),
        );
        fs::write(root_path.join("main.rs"), "fn run() {}\n")?;
        let root = RootId::new();
        let file_link = format!("[Файл main.rs](codeview://{}/main.rs)", root.as_uuid());
        let symbol_link = format!(
            "[Функция run](codeview://{}/main.rs#symbol=run)",
            root.as_uuid()
        );
        let mut settings = WorkspaceSettings::new(WorkspaceRoot::new(root, root_path.clone())?);
        let body = agent_markdown(&file_link, &symbol_link)?;
        let next = if prefix.is_some() {
            Some(settings.add_note(
                NoteSource::Agent("Assistant".into()),
                ("Следующая заметка".into(), body.clone()),
            )?)
        } else {
            None
        };
        let body = match prefix {
            Some(prefix) => format!("{prefix}{file_link} и {symbol_link}.\n\n{body}"),
            None => body,
        };
        let note = settings.add_note(
            NoteSource::Agent("Assistant".into()),
            ("Проверка прокрутки".into(), body),
        )?;
        WorkspaceStore::open(&dirs)?.save(&settings)?;

        let mut app = HeadlessAppContext::with_platform(
            platform::current_platform(true).text_system(),
            Arc::new(AllAssets),
            platform::current_headless_renderer,
        );
        app.update(|cx| {
            gpui_kit::init(cx);
            install_theme(cx);
            bind_keys(cx);
        });
        let window = app.open_window(size(px(1280.), px(900.)), |window, cx| {
            let view = cx.new(|cx| CodeView::new((window, cx), dirs, Some(root_path)));
            cx.new(|cx| gpui_kit::base::Root::new(view, window, cx))
        })?;
        let start = Instant::now();
        let first = format!("note-link-{note}-0");
        let card = format!("note-{note}");
        loop {
            app.run_until_parked();
            let ready = app.update_window(window.into(), |_, window, cx| {
                window.render_frame(cx);
                if window.try_find("notes-panel").is_none()
                    && window.try_find("open-notes").is_some()
                {
                    window.click("open-notes", cx);
                }
                window
                    .try_find(first.clone())
                    .zip(window.try_find(card.clone()))
                    .is_some_and(|(link, card)| {
                        next.is_none()
                            || f32::from(link.bounds().top()) - f32::from(card.bounds().top())
                                > 500.
                    })
            })?;
            if ready {
                break;
            }
            anyhow::ensure!(
                start.elapsed() < Duration::from_secs(8),
                "Не отрисовалась первая ссылка"
            );
            thread::park_timeout(Duration::from_millis(2));
        }
        if let Some(next) = next {
            let next_card = format!("note-{next}");
            return return_to_note::check(&mut app, window.into(), [&card, &first, &next_card]);
        }
        compare_frames(&mut app, window.into())
    }

    fn compare_frames(app: &mut HeadlessAppContext, window: AnyWindowHandle) -> anyhow::Result<()> {
        let (panel, shift, previous) = app.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let panel = window.find("notes-panel").bounds();
            let shift: usize = (STEP * window.scale_factor()).round().as_();
            Ok::<_, anyhow::Error>((panel, shift, sample(window, panel)?))
        })??;
        anyhow::ensure!(
            previous.has_text_contrast(),
            "В начальном кадре нет отрисованного текста Notes"
        );
        let position = scroll_position(panel);
        let mut previous = previous;
        let mut worst = (0, 0.);
        let mut above_budget = 0_usize;
        for step in 1..=STEPS {
            let next = app.update_window(window, |_, window, cx| {
                scroll_frame(window, cx, (position, -STEP));
                sample(window, panel)
            })??;
            let ratio = previous.changed_after_scroll(&next, shift)?;
            if ratio > worst.1 {
                worst = (step, ratio);
            }
            if ratio > 0.005 {
                above_budget = above_budget.saturating_add(1);
            }
            previous = next;
        }
        anyhow::ensure!(
            above_budget == 0,
            "После компенсации прокрутки изменились {above_budget} из {STEPS} кадров. \
             Максимум различий: {:.3}% на шаге {}",
            worst.1 * 100.,
            worst.0,
        );
        Ok(())
    }

    fn scroll_position(panel: Bounds<Pixels>) -> Point<Pixels> {
        point(px(f32::from(panel.right()) - 8.), panel.center().y)
    }

    fn scroll_frame(window: &mut Window, cx: &mut App, (position, dy): (Point<Pixels>, f32)) {
        let event = ScrollEvent {
            position,
            delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
            ..ScrollEvent::default()
        };
        window.dispatch_event(PlatformInput::Scroll(event), cx);
        window.render_frame(cx);
    }

    struct Sample {
        pixels: Vec<u8>,
        width: usize,
    }

    impl Sample {
        fn has_text_contrast(&self) -> bool {
            let min = self.pixels.iter().min();
            let max = self.pixels.iter().max();
            min.zip(max)
                .is_some_and(|(min, max)| max.abs_diff(*min) > 16)
        }

        fn changed_after_scroll(&self, next: &Self, shift: usize) -> anyhow::Result<f64> {
            let offset = self
                .width
                .checked_mul(shift)
                .context("Переполнение смещения кадра")?;
            let previous = self
                .pixels
                .get(offset..)
                .context("Слишком большой шаг прокрутки")?;
            let changed = previous
                .iter()
                .zip(&next.pixels)
                .filter(|(before, after)| before.abs_diff(**after) > 16)
                .count();
            Ok(AsPrimitive::<f64>::as_(changed) / AsPrimitive::<f64>::as_(previous.len()))
        }
    }

    fn sample(window: &Window, panel: Bounds<Pixels>) -> anyhow::Result<Sample> {
        let image = window.render_to_image()?;
        let scale = window.scale_factor();
        let pixel = |value: f32| -> u32 { (value * scale).round().as_() };
        let left = pixel(f32::from(panel.left()) + 26.);
        let right = pixel(f32::from(panel.right()) - 26.);
        let top = pixel(f32::from(panel.top()) + 110.);
        let bottom = pixel(f32::from(panel.bottom()) - 16.);
        anyhow::ensure!(
            left < right && right <= image.width() && top < bottom && bottom <= image.height(),
            "Область сравнения Notes выходит за границы кадра"
        );
        let columns = left..right;
        let width = columns.len();
        let pixels = (top..bottom)
            .flat_map(|y| columns.clone().map(move |x| (x, y)))
            .map(|(x, y)| image.get_pixel(x, y).0[0])
            .collect();
        Ok(Sample { pixels, width })
    }
}
