use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use codeview_graph::{ByteSize, FileGraph, GraphDelta, StaticGraph};
use codeview_model::{
    ByteOffset, FileId, GraphRevision, Location, RelativePath, RootId, TextRange,
};
use gpui_kit::{HeadlessAppContext, NoopTextSystem, WindowOptions, assets::Assets, prelude::*};

use crate::{CanvasContent, CanvasView, DiffMode, DiffOptions, SourceExcerpt};

#[test]
fn navigation_reveals_folded_match_once() -> Result<(), Box<dyn std::error::Error>> {
    // Arrange: искомое слово находится в конце свёрнутого файла.
    let file = FileId::new(RootId::new(), RelativePath::new("hidden.rs")?);
    let mut delta = GraphDelta::default();
    delta.set_file(
        file.clone(),
        FileGraph::new(ByteSize::new(203), BTreeMap::new()),
    );
    let mut graph = StaticGraph::default();
    graph.apply(GraphRevision::INITIAL, delta)?;
    let text = format!("{}foo", "a\n".repeat(100));
    let source = Arc::new(SourceExcerpt::new(&text));
    let sources = [(file.clone(), source)].into();
    let content = CanvasContent::new(Arc::new(graph), sources, BTreeSet::new());
    let range = TextRange::new(ByteOffset::new(200), ByteOffset::new(203))?;
    let location = Location::new(file.clone(), range);
    let mut app = HeadlessAppContext::with_asset_source(Arc::new(NoopTextSystem), Arc::new(Assets));
    let mut canvas = None;
    app.update(|cx| {
        gpui_kit::init(cx);
        let options = WindowOptions {
            show: false,
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, |window, cx| {
            let view = cx.new(|cx| {
                let mut view = CanvasView::new(window, cx);
                let diff = DiffOptions {
                    mode: DiffMode::Split,
                    collapse: true,
                    ..Default::default()
                };
                view.set_diff_options(diff, cx);
                view.set_diff_visible(true, cx);
                view.set_content(content, cx);
                view
            });
            canvas = Some(view.clone());
            view
        })
    })?;
    let view = canvas.ok_or("нет холста")?;
    app.run_until_parked();

    // Act: до завершения раскладки подсветка не должна появиться на разделителе.
    app.update(|cx| {
        view.update(cx, |canvas, cx| {
            canvas.reveal_location(&location, cx);
            assert!(!canvas.has_navigation_highlight());
            assert!(canvas.diff_options().expanded.contains(&(file.clone(), 0)));
        });
    });
    app.run_until_parked();

    // Assert: после раскрытия центрирована строка, а повторная публикация не меняет камеру.
    let (row, viewport) = app
        .update(|cx| {
            view.update(cx, |canvas, cx| {
                assert!(canvas.has_navigation_highlight());
                assert!(!canvas.replay_pending_navigation(cx));
                let row = canvas.code_card(&file)?.at(range.start())?;
                Some((row, canvas.visible_bounds()))
            })
        })
        .ok_or("нет целевой строки")?;
    assert!(
        (row.center().y() - viewport.center().y()).abs() < 1.,
        "{row:?} {viewport:?}"
    );
    Ok(())
}
