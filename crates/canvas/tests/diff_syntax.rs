//! Проверка синтаксической подсветки по кадру Git diff на macOS.

#[cfg(target_os = "macos")]
#[path = "../../test-support/gpui_test.rs"]
pub mod gpui_test;

#[cfg(target_os = "macos")]
pub use rendering::main;

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
mod rendering {
    use std::{
        collections::{BTreeMap, BTreeSet},
        io::Error,
        ops::Range,
        sync::Arc,
    };

    use codeview_canvas::{
        CanvasContent, CanvasView, DiffHunk, DiffMode, DiffOptions, SourceExcerpt,
    };
    use codeview_graph::{ByteSize, FileGraph, GraphDelta, StaticGraph};
    use codeview_model::{ByteOffset, FileId, GraphRevision, RelativePath, RootId};
    use gpui_kit::{
        AppContext as _, Context, Entity, HeadlessAppContext, IntoElement, Render, Result, Window,
        assets::Assets, div, platform, prelude::*, px, size, test::TestWindowExt as _,
    };
    use image::RgbaImage;
    use num_traits::AsPrimitive;

    struct DiffWindow(Entity<CanvasView>);

    impl Render for DiffWindow {
        fn render(&mut self, _: &mut Window, _: &mut Context<'_, Self>) -> impl IntoElement {
            div().size_full().flex().flex_col().child(self.0.clone())
        }
    }

    struct Frame {
        image: RgbaImage,
        divider: u32,
        unchanged_rows: Range<u32>,
    }

    /// Запускает тест подсветки diff с фильтрами из командной строки.
    pub fn main() -> std::process::ExitCode {
        super::gpui_test::run("diff_syntax", diff_uses_syntax_colors_for_each_revision)
    }

    /// Проверяет цвета совпадающей строки и изменений на реальном кадре.
    fn diff_uses_syntax_colors_for_each_revision() -> Result<()> {
        let contents = [
            "'''before\r\n\treturn 42\r\n'''\r\n",
            "if True:\r\n\treturn 42\r\n# after\r\n",
        ];
        let keyword = [255, 123, 114];
        let string = [165, 214, 255];
        let comment = [139, 148, 158];
        let split = render(DiffMode::Split, contents)?;
        let unified = render(DiffMode::Unified, contents)?;
        let left = 0..split.divider;
        let right = split.divider..split.image.width();
        let split_rows = 0..split.image.height();
        let unified_columns = 0..unified.image.width();
        let unified_rows = 0..unified.image.height();

        assert_eq!(
            [
                shows(&unified.image, (&unified_columns, &unified_rows), string),
                shows(
                    &unified.image,
                    (&unified_columns, &unified.unchanged_rows),
                    keyword
                ),
                shows(&unified.image, (&unified_columns, &unified_rows), comment),
                shows(&split.image, (&left, &split.unchanged_rows), string),
                shows(&split.image, (&right, &split.unchanged_rows), keyword),
                shows(&split.image, (&right, &split_rows), comment),
            ],
            [true; 6],
            "Unified: строка, ключевое слово, комментарий. Split: строка слева, ключевое слово и комментарий справа."
        );
        Ok(())
    }

    fn render(mode: DiffMode, [base, working]: [&str; 2]) -> Result<Frame> {
        let path = "example.py";
        let file = FileId::new(RootId::new(), RelativePath::new(path)?);
        let mut delta = GraphDelta::default();
        let byte_count = u64::try_from(working.len())?;
        delta.set_file(
            file.clone(),
            FileGraph::new(ByteSize::new(byte_count), BTreeMap::new()),
        );
        let mut graph = StaticGraph::default();
        graph.apply(GraphRevision::INITIAL, delta)?;
        let source = SourceExcerpt::for_path(working, path).with_diff(
            Some(Arc::from(base)),
            vec![
                DiffHunk::from_ranges(0..1, 0..1),
                DiffHunk::from_ranges(2..3, 2..3),
            ],
        );
        let content = CanvasContent::new(
            Arc::new(graph),
            [(file.clone(), Arc::new(source))].into(),
            BTreeSet::new(),
        );
        let mut app = HeadlessAppContext::with_platform(
            platform::current_platform(true).text_system(),
            Arc::new(Assets),
            platform::current_headless_renderer,
        );
        app.update(gpui_kit::init);
        let mut view = None;
        let window = app.open_window(size(px(2300.), px(768.)), |window, cx| {
            let canvas = cx.new(|cx| {
                let mut view = CanvasView::new(window, cx);
                let mut options = DiffOptions::default();
                options.mode = mode;
                options.highlight = false;
                view.set_diff_options(options, cx);
                view.set_diff_visible(true, cx);
                view.set_content(content, cx);
                view
            });
            view = Some(canvas.clone());
            let body = cx.new(|_| DiffWindow(canvas));
            cx.new(|cx| gpui_kit::base::Root::new(body, window, cx))
        })?;
        app.run_until_parked();
        let view = view.ok_or_else(|| Error::other("Не создан холст diff"))?;
        let unchanged = working
            .find('\t')
            .ok_or_else(|| Error::other("Нет табуляции в неизменённой строке"))?;
        let unchanged = ByteOffset::new(u32::try_from(unchanged)?);
        let (divider, unchanged_rows) = app
            .update_window(window.into(), |_, window, cx| {
                window.render_frame(cx);
                let canvas = view.read(cx);
                let row = canvas
                    .code_card(&file)
                    .and_then(|card| card.at(unchanged))?;
                let pixel = |value| AsPrimitive::<u32>::as_(value * window.scale_factor());
                Some((
                    pixel(row.center().x()),
                    pixel(row.origin().y())..pixel(row.bottom()),
                ))
            })?
            .ok_or_else(|| Error::other("Нет координат неизменённой строки"))?;
        let image = app.capture_screenshot(window.into())?;
        Ok(Frame {
            image,
            divider,
            unchanged_rows,
        })
    }

    fn shows(
        image: &RgbaImage,
        (columns, rows): (&Range<u32>, &Range<u32>),
        color: [u8; 3],
    ) -> bool {
        image.enumerate_pixels().any(|(x, y, pixel)| {
            columns.contains(&x)
                && rows.contains(&y)
                && pixel.0.iter().zip(color).all(|(a, b)| a.abs_diff(b) <= 8)
        })
    }
}
