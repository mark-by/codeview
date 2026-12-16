use super::{CodeLayout, CodeMeasurements, Extent, GraphDelta, GraphRevision};
use super::{FileId, NodeId, ProjectionOptions, StaticGraph, content, file};
use crate::Rect;

#[test]
fn tallest_rank_balances_small_modules_around_its_dominant_module() {
    let ids = ["a/a", "b/b", "c/c", "z/z"].map(file);
    let sizes = [(10000, 4000), (1000, 1000), (1000, 1000), (10000, 9000)];
    let layout = edit_layout(&ids, &sizes, &[(0, 3), (1, 3), (2, 3)]);
    let [a, b, c, z] = ids.map(|id| file_rect(&layout, id));
    assert_eq!(a.y() + 2000., z.y() + 4500.);
    assert!(b.y().min(c.y()) < a.y() && b.y().max(c.y()) > a.y());
}

#[test]
fn wide_shelf_above_a_module_makes_room_for_one_row_of_files() {
    let ids = ["a/1", "a/2", "a/3", "a/4", "z"].map(file);
    let mut sizes = [(1600, 1200); 5];
    sizes[4] = (8000, 2000);
    let layout = edit_layout(&ids, &sizes, &[]);
    let [a, b, c, d, shelf] = ids.map(|id| file_rect(&layout, id));
    assert_eq!([a.y(), b.y(), c.y(), d.y()], [a.y(); 4]);
    assert!(a.x() < b.x() && b.x() < c.x() && c.x() < d.x());
    assert!(shelf.y() > d.y() + d.height());
}

#[test]
fn parent_changes_cached_child_shape_when_a_neighbor_widens() {
    let files = ["a/1", "a/2", "a/3", "a/4", "a/5", "a/6"].map(file);
    let neighbor = file("z");
    let mut delta = GraphDelta::default();
    for id in &files {
        delta.set_file(id.clone(), content(id, &[&neighbor], 1));
    }
    delta.set_file(neighbor.clone(), content(&neighbor, &[], 1));
    let mut graph = StaticGraph::default();
    graph.apply(GraphRevision::INITIAL, delta).unwrap();
    let projection = graph.project(&ProjectionOptions::default());
    let mut sizes = CodeMeasurements::reference(Extent::new(800, 750), 650);
    let mut layout = CodeLayout::default();
    let node = NodeId::File(neighbor);
    sizes.set_size(node.clone(), Extent::new(100, 100));
    layout.update(&projection, &sizes).unwrap();
    let before = layout.snapshot().rect(&node).unwrap().x();

    sizes.set_size(node.clone(), Extent::new(8000, 5000));
    let dirty = layout.update(&projection, &sizes).unwrap();
    let after = layout.snapshot().rect(&node).unwrap().x();
    assert!(after < before, "До: {before}, после: {after}");
    assert_eq!(dirty.groups().len(), 1);
    for id in files {
        let rect = file_rect(&layout, id);
        assert!(rect.x() + rect.width() < after);
    }
    let mut fresh = CodeLayout::default();
    fresh.update(&projection, &sizes).unwrap();
    assert_eq!(layout.snapshot().rects(), fresh.snapshot().rects());
}

#[test]
fn overview_aligns_first_largest_module_after_a_smaller_sibling() {
    let ids = ["a/a.rs", "b/b.rs", "c/c.rs", "z/z.rs"].map(file);
    let sizes = [(12000, 400), (12000, 3000), (12000, 3000), (12000, 15000)];
    let layout = edit_layout(&ids, &sizes, &[(0, 3), (1, 3), (2, 3)]);
    let [a, b, c, z] = ids.map(|id| file_rect(&layout, id));

    assert_eq!(a.x(), b.x());
    assert_eq!(b.x(), c.x());
    assert_eq!(b.y() + 1500., z.y() + 7500.);
    assert!(a.y() < b.y() && b.y() < c.y());
}

#[test]
fn overview_never_pushes_a_column_outside_the_tallest_rank() {
    let ids = ["a/a.rs", "b/b.rs", "z/z.rs"].map(file);
    let sizes = [(6000, 3000), (6000, 1000), (6000, 6000)];
    let layout = edit_layout(&ids, &sizes, &[(0, 2), (1, 2)]);
    let [_, b, z] = ids.map(|id| file_rect(&layout, id));
    assert_eq!(b.y() + b.height(), z.y() + z.height());
}

#[test]
fn overview_centers_modules_instead_of_the_column_with_an_extra_file() {
    let ids = ["client/main.rs", "service/lib.rs", "notes.md"].map(file);
    let layout = edit_layout(&ids, &[(6000, 2000), (6000, 7500), (650, 400)], &[(0, 1)]);
    let [client, service, notes] = ids.map(|id| file_rect(&layout, id));

    assert!(client.x() < service.x());
    assert!(notes.y() > client.y() + client.height());
    assert_eq!(service.y(), 500.);
    assert_eq!(client.y() + 1000., service.y() + 3750.);
}

#[test]
fn overview_accounts_for_the_gap_on_each_side_of_an_uneven_split() {
    let rects = edit_rects_with(&[(1700, 900), (1700, 600), (1700, 1000)], &[]);
    let [a, b, c] = rects.as_slice() else {
        panic!("Ожидались три файла");
    };
    assert_origin(*a, 0., 0.);
    assert_origin(*b, 0., 1400.);
    assert_origin(*c, 2200., 500.);
}

#[test]
fn overview_keeps_two_balanced_columns_when_a_third_would_reduce_fit() {
    let rects = edit_rects_with(&[(1800, 600), (1800, 900), (1800, 800), (1800, 700)], &[]);
    let [a, b, c, d] = rects.as_slice() else {
        panic!("Ожидались четыре файла");
    };
    assert_origin(*a, 0., 0.);
    assert_origin(*b, 0., 1100.);
    assert_origin(*c, 2300., 0.);
    assert_origin(*d, 2300., 1300.);
}

#[test]
fn overview_uses_the_gap_when_a_third_column_barely_fits() {
    let rects = edit_rects_with(&[(800, 750); 6], &[]);
    let right = rects.iter().map(|r| r.x() + r.width()).fold(0., f64::max);
    let bottom = rects.iter().map(|r| r.y() + r.height()).fold(0., f64::max);
    assert_eq!((right, bottom), (4700., 2000.));
}

#[test]
fn overview_balances_real_heights_without_splitting_a_mutual_pair() {
    let [a, b, c, d] = ["a.rs", "b.rs", "c.rs", "d.rs"].map(file);
    let mut delta = GraphDelta::default();
    delta.set_file(a.clone(), content(&a, &[&b], 1));
    delta.set_file(b.clone(), content(&b, &[&a], 1));
    delta.set_file(c.clone(), content(&c, &[], 1));
    delta.set_file(d.clone(), content(&d, &[], 1));
    let mut sizes = CodeMeasurements::reference(Extent::new(650, 2000), 650);
    sizes.set_size(NodeId::File(d.clone()), Extent::new(650, 9000));

    let layout = measured(delta, &sizes);
    let [a, b, c, d] = [a, b, c, d].map(|id| file_rect(&layout, id));

    assert_eq!(a.x(), b.x());
    assert!(c.x() < d.x(), "Короткая карточка стоит над самой высокой");
    assert_eq!(d.y(), 0.0);
}

#[test]
fn hybrid_places_img2_before_img10_like_the_original() {
    let ids = ["img10.rs", "img2.rs"].map(file);
    let layout = edit_layout(&ids, &[(40, 40); 2], &[]);
    let [img10, img2] = ids.map(|id| file_rect(&layout, id));
    assert_origin(img2, 0.0, 0.0);
    assert_origin(img10, 0.0, 540.0);
}

#[test]
fn masonry_breaks_equal_size_ties_by_natural_path_like_the_original() {
    let ids = ["img10.rs", "img2.rs"].map(file);
    let mut delta = GraphDelta::default();
    for id in &ids {
        delta.set_file(id.clone(), content(id, &[], 1));
    }
    let layout = measured(delta, &CodeMeasurements::new(Extent::new(40, 40), 500));
    let [img10, img2] = ids.map(|id| file_rect(&layout, id));
    assert_origin(img2, 0.0, 0.0);
    assert_origin(img10, 0.0, 540.0);
}

#[test]
fn hybrid_uses_byte_order_only_when_ranking_without_the_local_mask() {
    let ids = [
        "scope/00.rs",
        "scope/a10.rs",
        "scope/m.rs",
        "scope/Z2/only.rs",
        "out.rs",
    ]
    .map(file);
    // У 00.rs два предшественника из одного цикла. Папка Z2 идёт перед a10.rs
    // по байтам, но после него по +32 и в исходном порядке проекции.
    let mut edges = vec![(1, 0), (3, 0), (1, 2), (2, 3), (3, 1)];
    for external in [false, true] {
        if external {
            edges.push((1, 4));
        }
        let layout = edit_layout(&ids, &[(40, 40); 5], &edges);
        let file = file_rect(&layout, ids[1].clone());
        let folder = NodeId::File(ids[3].clone()).parent().unwrap();
        let a = layout.snapshot().rect(&NodeId::Folder(folder)).unwrap();
        assert_eq!(file.x() < a.x(), external, "a10={file:?}, Z2={a:?}");
    }
}

#[test]
fn hybrid_places_disconnected_cards_in_the_source_rank() {
    let rects = edit_rects(&[(4, 3)]);
    for (rect, [x, y]) in rects.iter().zip([
        [3.0, 505.0],
        [7.0, 1006.0],
        [4.0, 1508.0],
        [508.0, 753.5],
        [0.0, 0.0],
    ]) {
        assert_origin(*rect, x, y);
    }
}

#[test]
fn hybrid_uses_incoming_depth_and_aligns_rank_bounds_instead_of_edges() {
    let rects = edit_rects(&[(0, 4), (1, 3), (2, 3), (3, 4)]);
    for (rect, [x, y]) in rects.iter().zip([
        [0.0, 0.0],
        [4.0, 501.0],
        [1.0, 1003.0],
        [505.0, 501.0],
        [1007.0, 500.5],
    ]) {
        assert_origin(*rect, x, y);
    }
}

#[test]
fn hybrid_orders_equal_depth_by_directed_incidence_before_key() {
    let rects = edit_rects(&[(0, 3), (1, 4), (2, 4)]);
    for (rect, [x, y]) in rects.iter().zip([
        [0.0, 0.0],
        [4.0, 501.0],
        [1.0, 1003.0],
        [511.0, 753.5],
        [505.0, 248.5],
    ]) {
        assert_origin(*rect, x, y);
    }
}

#[test]
fn hybrid_keeps_mutual_pairs_in_rank_but_places_their_other_dependencies() {
    let rects = edit_rects(&[(0, 1), (1, 0), (1, 2)]);
    for (rect, [x, y]) in rects.iter().zip([
        [3.0, 502.0],
        [7.0, 0.0],
        [508.0, 754.5],
        [6.0, 1003.0],
        [0.0, 1507.0],
    ]) {
        assert_origin(*rect, x, y);
    }
}

#[test]
fn hybrid_ranks_reciprocal_dependencies_toward_the_stronger_direction() {
    let rects = edit_rects_with(&[(2, 2); 3], &[(0, 1), (1, 0), (1, 0)]);
    for (rect, [x, y]) in rects.iter().zip([[502.0, 251.0], [0.0, 0.0], [0.0, 502.0]]) {
        assert_origin(*rect, x, y);
    }
}

#[test]
fn hybrid_walks_weak_components_before_ranking_cycles() {
    let edges = [
        (0, 8),
        (1, 3),
        (1, 6),
        (3, 2),
        (4, 2),
        (5, 1),
        (5, 3),
        (5, 7),
        (6, 2),
        (6, 4),
        (6, 5),
        (6, 7),
        (7, 1),
        (8, 2),
        (8, 4),
    ];
    let rects = edit_rects_with(&[(2, 2); 9], &edges);
    for (rect, [x, y]) in rects.iter().zip([
        [0.0, 251.0],
        [1506.0, 251.0],
        [3012.0, 251.0],
        [2008.0, 502.0],
        [2510.0, 251.0],
        [502.0, 0.0],
        [2008.0, 0.0],
        [1004.0, 251.0],
        [502.0, 502.0],
    ]) {
        assert_origin(*rect, x, y);
    }
}

#[test]
fn hybrid_ranks_the_whole_weak_component_before_unconnected_local_components() {
    let paths = [
        "p/q/a.rs", "p/q/b.rs", "p/q/c.rs", "p/q/d.rs", "p/q/e.rs", "x.rs", "y.rs",
    ];
    let ids = paths.map(file);
    let layout = edit_layout(&ids, &[(20, 20); 7], &[(0, 1), (3, 4), (0, 5)]);
    let folder = NodeId::File(ids[0].clone()).parent().unwrap();
    let frame = layout.snapshot().rect(&NodeId::Folder(folder)).unwrap();
    for (id, [x, y]) in ids.into_iter().zip([
        [80.0, 340.0],
        [600.0, 340.0],
        [1120.0, 600.0],
        [1120.0, 80.0],
        [1640.0, 340.0],
    ]) {
        assert_origin(file_rect(&layout, id), frame.x() + x, frame.y() + y);
    }
}

#[test]
fn hybrid_lifts_external_links_from_descendants_to_their_folder() {
    let ids = [
        "p/q/a/z.rs",
        "p/q/b.rs",
        "p/q/c.rs",
        "p/q/d.rs",
        "p/q/e.rs",
        "x.rs",
        "y.rs",
    ]
    .map(file);
    let layout = edit_layout(&ids, &[(20, 20); 7], &[(0, 1), (3, 4), (0, 5)]);
    let folder = NodeId::File(ids[1].clone()).parent().unwrap();
    let frame = layout.snapshot().rect(&NodeId::Folder(folder)).unwrap();
    let descendant = NodeId::File(ids[0].clone()).parent().unwrap();
    for (node, [x, y]) in [
        (NodeId::Folder(descendant), [80.0, 340.0]),
        (NodeId::File(ids[1].clone()), [1100.0, 340.0]),
        (NodeId::File(ids[2].clone()), [1620.0, 600.0]),
    ] {
        let rect = layout.snapshot().rect(&node).unwrap();
        assert_origin(rect, frame.x() + x, frame.y() + y);
    }
}

#[test]
fn hybrid_counts_external_records_in_equal_rank_order_without_adding_local_edges() {
    let ids = [
        "p/q/a.rs", "p/q/b.rs", "p/q/c.rs", "p/q/d.rs", "p/q/e.rs", "x.rs", "y.rs",
    ]
    .map(file);
    for (count, ys) in [(1, [80.0, 600.0]), (3, [600.0, 80.0])] {
        let mut edges = vec![(0, 1), (3, 4), (0, 5)];
        edges.extend(std::iter::repeat_n((2, 5), count));
        let layout = edit_layout(&ids, &[(20, 20); 7], &edges);
        let folder = NodeId::File(ids[0].clone()).parent().unwrap();
        let frame = layout.snapshot().rect(&NodeId::Folder(folder)).unwrap();
        for (id, y) in [&ids[0], &ids[2]].into_iter().zip(ys) {
            assert_origin(
                file_rect(&layout, id.clone()),
                frame.x() + 80.0,
                frame.y() + y,
            );
        }
    }
}

#[test]
fn break_ranks_never_cuts_through_linked_cards() {
    let rects = edit_rects_with(&[(2, 2); 9], &[(0, 1), (1, 0), (1, 2), (2, 1)]);
    for (rect, [x, y]) in rects.iter().zip([
        [0.0, 753.0],
        [0.0, 251.0],
        [0.0, 1255.0],
        [502.0, 502.0],
        [502.0, 1004.0],
        [1004.0, 0.0],
        [1004.0, 502.0],
        [1004.0, 1004.0],
        [1004.0, 1506.0],
    ]) {
        assert_origin(*rect, x, y);
    }
}

#[test]
fn hybrid_breaks_tall_disconnected_ranks_at_default_threshold() {
    let [a, b, c] = ["a.rs", "b.rs", "c.rs"].map(file);
    let mut delta = GraphDelta::default();
    for id in [&a, &b, &c] {
        delta.set_file(id.clone(), content(id, &[], 1));
    }
    let layout = measured(delta, &CodeMeasurements::reference(Extent::new(4, 4), 1300));
    for (id, [x, y]) in [a, b, c]
        .into_iter()
        .zip([[0.0, 0.0], [0.0, 1004.0], [1004.0, 502.0]])
    {
        assert_origin(file_rect(&layout, id), x, y);
    }
}

#[test]
fn singleton_file_keeps_packing_margins_but_shares_its_visible_frame() {
    let source = file("outer/inner/end.rs");
    let inner = NodeId::File(source.clone()).parent().unwrap();
    let outer = inner.parent().unwrap();
    let mut delta = GraphDelta::default();
    delta.set_file(source.clone(), content(&source, &[], 1));
    let layout = measured(
        delta,
        &CodeMeasurements::reference(Extent::new(600, 400), 650).with_folder_header(26),
    );
    let folder_rect = |folder| layout.snapshot().rect(&NodeId::Folder(folder)).unwrap();
    let inner = folder_rect(inner);
    assert_eq!(folder_rect(outer), inner);
    let leaf = file_rect(&layout, source);
    assert_eq!(inner, leaf);
    assert_origin(leaf, 500.0, 500.0);
}

#[test]
fn recursive_footprint_positions_the_next_rank_independently_of_the_frame() {
    let [a, b, next] = ["outer/inner/a.rs", "outer/inner/b.rs", "next.rs"].map(file);
    let mut delta = GraphDelta::default();
    delta.set_file(a.clone(), content(&a, &[&next], 1));
    delta.set_file(b.clone(), content(&b, &[&next], 1));
    delta.set_file(next.clone(), content(&next, &[], 1));
    let mut graph = StaticGraph::default();
    graph.apply(GraphRevision::INITIAL, delta).unwrap();
    let options = ProjectionOptions::default();
    let projection = graph.project(&options);
    let mut layout = CodeLayout::default();
    let base = CodeMeasurements::reference(Extent::new(650, 3100), 650);
    let inner = NodeId::File(a.clone()).parent().unwrap();
    let outer = NodeId::Folder(inner.parent().unwrap());
    for (measure, x, y, gap, frame) in [
        (base.clone(), 500., 500., 500., 80.),
        (
            base.clone().with_reference_spacing([31, 13, 29, 77]),
            13.,
            29.,
            31.,
            77.,
        ),
        (
            base.with_reference_spacing([31, 13, 29, 7]),
            13.,
            29.,
            31.,
            7.,
        ),
    ] {
        let mut measure = measure;
        measure.set_size(NodeId::File(b.clone()), Extent::new(650, 3114));
        measure.set_size(outer.clone(), Extent::new(20_000, 20_000));
        assert!(!layout.update(&projection, &measure).unwrap().is_clean());
        let mut children = [file_rect(&layout, a.clone()), file_rect(&layout, b.clone())];
        children.sort_by(|a, b| a.y().total_cmp(&b.y()));
        let [first, second] = children;
        assert_origin(first, x, y);
        assert_origin(second, x, y + first.height() + gap);
        let bounds = layout.snapshot().rect(&outer).unwrap();
        assert_origin(bounds, x - frame, y - frame);
        assert_eq!(bounds.width(), frame.mul_add(2., 650.));
        assert_eq!(bounds.height(), frame.mul_add(2., 6214. + gap));
        assert_eq!(
            layout.snapshot().rect(&NodeId::Folder(inner.clone())),
            Some(bounds)
        );
        assert_eq!(
            file_rect(&layout, next.clone()).x(),
            x.mul_add(2., 650.) + gap
        );
        assert!(
            layout
                .update(&projection, &measure.with_folder_header(1234))
                .unwrap()
                .is_clean()
        );
    }
}

#[test]
fn masonry_orders_by_height_then_width_before_testing_packings() {
    let ids = ["a.rs", "b.rs", "c.rs"].map(file);
    let mut delta = GraphDelta::default();
    let mut sizes = CodeMeasurements::new(Extent::new(1, 1), 0);
    for (id, (w, h)) in ids.iter().zip([(5, 1), (1, 2), (4, 3)]) {
        delta.set_file(id.clone(), content(id, &[], 1));
        sizes.set_size(NodeId::File(id.clone()), Extent::new(w, h));
    }
    let layout = measured(delta, &sizes);
    for (id, [x, y]) in ids.into_iter().zip([[0.0, 3.0], [4.0, 0.0], [0.0, 0.0]]) {
        assert_origin(file_rect(&layout, id), x, y);
    }
}

fn edit_rects(edges: &[(usize, usize)]) -> Vec<Rect> {
    edit_rects_with(&[(5, 1), (1, 2), (4, 3), (2, 4), (8, 5)], edges)
}

fn edit_rects_with(extents: &[(u32, u32)], edges: &[(usize, usize)]) -> Vec<Rect> {
    let ids: Vec<_> = (0..extents.len())
        .map(|i| file(&format!("{i:02}.rs")))
        .collect();
    let layout = edit_layout(&ids, extents, edges);
    ids.into_iter().map(|id| file_rect(&layout, id)).collect()
}

fn edit_layout(ids: &[FileId], extents: &[(u32, u32)], edges: &[(usize, usize)]) -> CodeLayout {
    let mut delta = GraphDelta::default();
    let mut sizes = CodeMeasurements::reference(Extent::new(1, 1), 650);
    for (i, (id, (w, h))) in ids.iter().zip(extents.iter().copied()).enumerate() {
        let targets: Vec<_> = edges
            .iter()
            .filter(|&&(source, _)| source == i)
            .map(|&(_, target)| ids.get(target).unwrap())
            .collect();
        delta.set_file(id.clone(), content(id, &targets, 1));
        sizes.set_size(NodeId::File(id.clone()), Extent::new(w, h));
    }
    measured(delta, &sizes)
}

fn measured(delta: GraphDelta, sizes: &CodeMeasurements) -> CodeLayout {
    let mut graph = StaticGraph::default();
    graph.apply(GraphRevision::INITIAL, delta).unwrap();
    let mut layout = CodeLayout::default();
    layout
        .update(&graph.project(&ProjectionOptions::default()), sizes)
        .unwrap();
    layout
}

fn file_rect(layout: &CodeLayout, id: FileId) -> Rect {
    layout.snapshot().rect(&NodeId::File(id)).unwrap()
}

fn assert_origin(rect: Rect, x: f64, y: f64) {
    assert!(
        (rect.x() - x).abs() < 1e-8 && (rect.y() - y).abs() < 1e-8,
        "{rect:?} != ({x}, {y})"
    );
}
