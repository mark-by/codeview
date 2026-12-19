use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use codeview_graph::{ByteSize, FileGraph, GraphDelta, StaticGraph};
use codeview_model::{
    ByteOffset, FileId, GraphRevision, Location, RelativePath, RootId, SymbolId, TextRange,
};
use gpui_kit::{HeadlessAppContext, NoopTextSystem, assets::Assets, prelude::*, px, size};

use crate::{CanvasContent, CanvasView, DiffMode, DiffOptions, SourceExcerpt};

#[test]
fn navigation_reveals_folded_match_once() -> Result<(), Box<dyn std::error::Error>> {
    check_folded_navigation(CanvasView::reveal_location, false)
}

#[test]
fn navigation_to_folded_answer_retains_symbol_after_replay()
-> Result<(), Box<dyn std::error::Error>> {
    check_folded_navigation(CanvasView::reveal_answer_location, true)
}

fn check_folded_navigation(
    reveal: impl FnOnce(&mut CanvasView, &Location, &mut Context<'_, CanvasView>),
    keep_symbol: bool,
) -> Result<(), Box<dyn std::error::Error>> {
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
    let symbol = SymbolId::new(file.clone(), vec!["origin".into()])?;
    let mut app = HeadlessAppContext::with_asset_source(Arc::new(NoopTextSystem), Arc::new(Assets));
    app.update(gpui_kit::init);
    let viewport = size(px(1024.), px(768.));
    let (_, view) =
        crate::canvas::test_support::open_headless_window(&mut app, viewport, |window, cx| {
            cx.new(|cx| {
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
            })
        });
    app.run_until_parked();

    // Act: до завершения раскладки подсветка не должна появиться на разделителе.
    app.update(|cx| {
        view.update(cx, |canvas, cx| {
            canvas.update_selection(|selection| selection.replace_symbol(symbol.clone()), cx);
            reveal(canvas, &location, cx);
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
                let selection = canvas.state().selection();
                assert!(selection.selected_files().eq([&file]));
                assert_eq!(
                    selection.selected_symbols().next(),
                    keep_symbol.then_some(&symbol)
                );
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
