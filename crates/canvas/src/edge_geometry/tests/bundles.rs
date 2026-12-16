use super::{backwards_edge, test_root};
use crate::canvas::{
    Camera, CanvasDelta, CanvasPoint, CanvasRect, Selection, edge_geometry::EdgeFrame,
    index::IndexedEdges,
};
use codeview_graph::NodeId;
use codeview_model::FileId;

#[test]
fn cold_large_band_first_frame_keeps_budgeted_routes_until_exact_bundles_arrive()
-> Result<(), Box<dyn std::error::Error>> {
    let routes =
        (0..4096).map(|_| backwards_edge(CanvasPoint::default(), CanvasPoint::new(100., 0.), 1));
    let edges = IndexedEdges::new(routes.collect());
    let mut camera = Camera::default();
    assert!(camera.zoom_by(0.10));
    let frame = EdgeFrame::new(
        &camera,
        CanvasRect::new(CanvasPoint::default(), 100., 100.),
        1,
    );
    let (first, pending) = edges.frame_routes(&frame, &Selection::default());
    assert_eq!(
        first
            .iter()
            .map(crate::RenderEdge::count)
            .collect::<Vec<_>>(),
        [1]
    );
    futures::executor::block_on(pending.ok_or("нет уведомления о готовности")?)?;
    let (settled, pending) = edges.frame_routes(&frame, &Selection::default());
    assert!(pending.is_none());
    assert_eq!(
        settled
            .iter()
            .map(crate::RenderEdge::count)
            .collect::<Vec<_>>(),
        [4096]
    );
    Ok(())
}

#[test]
fn crossing_curves_distinct_controls_and_reverse_directions_remain_separate() {
    let route =
        |y, end_y| backwards_edge(CanvasPoint::new(0., y), CanvasPoint::new(1000., end_y), 16);
    let mut bowed = route(0., 100.);
    bowed.world.controls = [CanvasPoint::new(850., 0.), CanvasPoint::new(900., 100.)];
    let edges = IndexedEdges::new(vec![
        route(0., 100.),
        route(100., 0.),
        bowed,
        backwards_edge(CanvasPoint::new(1000., 100.), CanvasPoint::default(), 16),
    ]);
    let mut camera = Camera::default();
    assert!(camera.zoom_by(0.10));
    let viewport = CanvasRect::new(CanvasPoint::default(), 200., 100.);
    let visible = edges.visible(&EdgeFrame::new(&camera, viewport, 5), &Selection::default());
    assert_eq!(
        visible
            .iter()
            .map(crate::RenderEdge::count)
            .collect::<Vec<_>>(),
        [16; 4]
    );
}

#[test]
fn panning_preserves_bundles_but_detail_and_file_focus_restore_original_rows()
-> Result<(), Box<dyn std::error::Error>> {
    let file = FileId::new(test_root(), "source.rs".parse()?);
    let routes = [10., 11., 12.].into_iter().enumerate().map(|(row, y)| {
        let mut edge = backwards_edge(CanvasPoint::new(0., y), CanvasPoint::new(500., 12.), 1);
        edge.source = NodeId::File(file.clone());
        edge.source_row = Some(row);
        edge.pair_count = 3;
        edge
    });
    let edges = IndexedEdges::new(routes.collect());
    let viewport = CanvasRect::new(CanvasPoint::default(), 640., 240.);
    let mut camera = Camera::default();
    assert!(camera.zoom_by(0.04));
    let ordinary = Selection::default();
    let before = edges.visible(&EdgeFrame::new(&camera, viewport, 3), &ordinary);
    let [bundle] = before.as_slice() else {
        return Err("нужен один пучок".into());
    };
    assert_eq!((bundle.route, bundle.count()), (0, 3));
    assert!(camera.pan_by(CanvasDelta::new(2., 4.)));
    let frame = EdgeFrame::new(&camera, viewport, 3);
    let moved = edges.visible(&frame, &ordinary);
    let [moved] = moved.as_slice() else {
        return Err("панорама разделила пучок".into());
    };
    assert_eq!((moved.route, moved.count()), (bundle.route, 3));
    let (_, outgoing) = edges
        .paint_route((bundle.route, bundle.geometry.route_ink()), &frame)
        .ok_or("пучок вышел из кадра")?;
    assert_eq!(outgoing, moved.geometry);
    let mut focused = Selection::default();
    focused.replace_file(file);
    let selected = edges.visible(&EdgeFrame::new(&camera, viewport, 0), &focused);
    let rows = |routes: &[crate::RenderEdge]| {
        routes
            .iter()
            .map(|e| (e.source_row(), e.count()))
            .collect::<Vec<_>>()
    };
    let originals = [(Some(0), 1), (Some(1), 1), (Some(2), 1)];
    assert_eq!(rows(&selected), originals);
    assert!(camera.zoom_by(25.));
    assert_eq!(
        rows(&edges.visible(&EdgeFrame::new(&camera, viewport, 3), &ordinary)),
        originals
    );
    Ok(())
}

#[test]
fn bundle_stroke_grazing_viewport_is_culled_at_its_aggregated_width()
-> Result<(), Box<dyn std::error::Error>> {
    let routes = (0..16).map(|_| {
        backwards_edge(
            CanvasPoint::new(-200., -32.),
            CanvasPoint::new(2000., -32.),
            1,
        )
    });
    let edges = IndexedEdges::new(routes.collect());
    let mut camera = Camera::default();
    assert!(camera.zoom_by(0.05));
    let viewport = CanvasRect::new(CanvasPoint::default(), 40., 20.);
    let frame = EdgeFrame::new(&camera, viewport, 1);
    let visible = edges.visible(&frame, &Selection::default());
    let [route] = visible.as_slice() else {
        return Err("широкий штрих пересекает viewport".into());
    };
    assert_eq!(route.count(), 16);
    assert!((route.geometry.width() - 4.0).abs() < f32::EPSILON);
    assert!(
        edges
            .paint_route((route.route, route.geometry.route_ink()), &frame)
            .is_some()
    );
    Ok(())
}
