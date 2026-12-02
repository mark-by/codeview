use super::{CodeLayout, CodeMeasurements, Extent, GraphDelta, GraphRevision};
use super::{FileId, NodeId, ProjectionOptions, StaticGraph, content, file};
use crate::Rect;

#[test]
fn tall_code_cards_get_open_vertical_and_horizontal_corridors() {
    let hub = file("pkg/start.rs");
    let targets = ["pkg/a.rs", "pkg/b.rs"].map(file);
    let mut delta = GraphDelta::default();
    delta.set_file(
        hub.clone(),
        content(&hub, &targets.iter().collect::<Vec<_>>(), 1),
    );
    for target in &targets {
        delta.set_file(target.clone(), content(target, &[], 1));
    }
    let layout = layout(delta, Extent::new(800, 4000));
    let card = |id| layout.snapshot().rect(&NodeId::File(id)).unwrap();
    let source = card(hub);
    let mut targets = targets.map(card);
    targets.sort_by(|a, b| a.y().total_cmp(&b.y()));
    let [top, bottom] = targets;
    assert!(top.x() - source.x() - source.width() >= 400.0);
    assert!(bottom.y() - top.y() - top.height() >= 300.0);
}

#[test]
fn unequal_folder_columns_share_an_axis_with_or_without_links() {
    let ids = ["a/code.rs", "b/code.rs", "c/code.rs"].map(file);
    for linked in [false, true] {
        let [a, b, c] = &ids;
        let mut delta = GraphDelta::default();
        let targets = if linked { vec![b, c] } else { Vec::new() };
        delta.set_file(a.clone(), content(a, &targets, 1));
        for id in [b, c] {
            delta.set_file(id.clone(), content(id, &[], 1));
        }
        let layout = layout(delta, Extent::new(2000, 2000));
        let mut frames = ids.each_ref().map(|id| frame(&layout, id));
        frames.sort_by(|a, b| a.x().total_cmp(&b.x()));
        let [a, b, c] = frames;
        let (single, stack) = if (a.x() - b.x()).abs() < 1e-8 {
            (c, [a, b])
        } else {
            (a, [b, c])
        };
        let [top, bottom] = stack;
        assert!((top.x() - bottom.x()).abs() < 1e-8, "{frames:?}");
        let corridor = (single.x() - top.x()).abs() - top.width();
        assert!(corridor >= 0.1 * top.width(), "{frames:?}");
        let low = top.y().min(bottom.y());
        let high = (top.y() + top.height()).max(bottom.y() + bottom.height());
        assert!(high - low > 2.0 * top.height(), "{frames:?}");
        assert!(
            (2.0f64.mul_add(single.y(), single.height()) - (low + high)).abs() < 1e-8,
            "{frames:?}"
        );
    }
}

#[test]
fn independent_root_folders_put_support_left_of_the_largest_frame() {
    let main = file("alpha/code.rs");
    let support = file("zulu/guide.md");
    let leaf = file("readme.md");
    let mut delta = GraphDelta::default();
    for id in [&main, &support, &leaf] {
        delta.set_file(id.clone(), content(id, &[], 1));
    }
    let mut measurements = CodeMeasurements::new(Extent::new(2000, 1800), 32);
    measurements.set_size(NodeId::File(main.clone()), Extent::new(8000, 5000));
    let layout = measured_layout(delta, &measurements);

    let main = frame(&layout, &main);
    let support = frame(&layout, &support);
    assert!(
        support.x() + support.width() < main.x(),
        "{support:?} {main:?}"
    );
    let vertical_center = |rect: Rect| rect.height().mul_add(0.5, rect.y());
    assert!((vertical_center(main) - vertical_center(support)).abs() < 1e-8);
}

fn layout(delta: GraphDelta, size: Extent) -> CodeLayout {
    measured_layout(delta, &CodeMeasurements::new(size, 32))
}

fn measured_layout(delta: GraphDelta, measurements: &CodeMeasurements) -> CodeLayout {
    let mut graph = StaticGraph::default();
    graph.apply(GraphRevision::INITIAL, delta).unwrap();
    let mut layout = CodeLayout::default();
    layout
        .update(&graph.project(&ProjectionOptions::default()), measurements)
        .unwrap();
    layout
}

fn frame(layout: &CodeLayout, id: &FileId) -> Rect {
    let parent = NodeId::File(id.clone()).parent().unwrap();
    layout.snapshot().rect(&NodeId::Folder(parent)).unwrap()
}
