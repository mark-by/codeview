use crate::{CanvasDelta, CanvasPoint, CanvasRect, RenderEdge};
use codeview_graph::NodeId;
use codeview_model::FileId;

use super::{Camera, EdgeFrame, IndexedEdges, Selection, backwards_edge, test_root};

fn file(path: &str) -> FileId {
    FileId::new(test_root(), path.parse().expect("валидное имя файла"))
}

fn stars(incoming: bool) -> (IndexedEdges, [FileId; 2]) {
    let hubs = [file("a_hub.rs"), file("z_hub.rs")];
    let routes = hubs
        .iter()
        .zip([(0.0, 8), (900.0, 2)])
        .flat_map(|(hub, (top, count))| {
            (0_u8..40).map(move |leaf| {
                let center = CanvasPoint::new(100.0, top + 400.0);
                let branch = CanvasPoint::new(900.0, f32::from(leaf).mul_add(20.0, top));
                let leaf = file(&format!("{}_{leaf}.rs", hub.path().as_str()));
                let endpoints = if incoming {
                    [(branch, leaf), (center, hub.clone())]
                } else {
                    [(center, hub.clone()), (branch, leaf)]
                };
                let [(start, source), (end, target)] = endpoints;
                let mut route = backwards_edge(start, end, count);
                route.source = NodeId::File(source);
                route.target = NodeId::File(target);
                route.cards = [start, end].map(|point| CanvasRect::new(point, 10.0, 10.0));
                route
            })
        })
        .collect();
    (IndexedEdges::new(routes), hubs)
}

#[test]
fn ordinary_budget_represents_both_hubs_and_backfills_by_strength() {
    let viewport = CanvasRect::new(CanvasPoint::default(), 1200.0, 1800.0);
    for incoming in [false, true] {
        let (edges, hubs) = stars(incoming);
        let [hovered, _] = &hubs;
        let hover_counts = {
            let camera = Camera::default();
            let frame = EdgeFrame::new(&camera, viewport, 32).with_hovered_file(Some(hovered));
            edges.visible(&frame, &Selection::default())
        };
        let hubs = hubs.map(NodeId::File);
        let routes = |camera: &Camera, limit| {
            edges.visible(
                &EdgeFrame::new(camera, viewport, limit),
                &Selection::default(),
            )
        };
        let counts = |routes: &[RenderEdge]| {
            hubs.each_ref().map(|hub| {
                routes
                    .iter()
                    .filter(|edge| {
                        (if incoming {
                            edge.target()
                        } else {
                            edge.source()
                        }) == hub
                    })
                    .count()
            })
        };
        let mut camera = Camera::default();
        let outcomes = [1, 2, 32, 90].map(|limit| counts(&routes(&camera, limit)));
        println!("incoming={incoming} budgets 1/2/32/90: {outcomes:?}");
        assert_eq!(outcomes, [[1, 0], [1, 1], [31, 1], [40, 40]]);
        assert_eq!(counts(&hover_counts), [32, 0]);
        let route_ids = |camera: &Camera| {
            routes(camera, 32)
                .into_iter()
                .map(|edge| edge.route)
                .collect::<Vec<_>>()
        };
        let before = route_ids(&camera);
        assert!(camera.pan_by(CanvasDelta::new(9.0, 7.0)));
        assert_eq!(route_ids(&camera), before);
    }
}

#[test]
fn ordinary_budget_represents_both_hubs_at_bundle_zoom() {
    let (edges, [strong, weak]) = stars(false);
    let mut camera = Camera::default();
    assert!(camera.zoom_by(0.1));
    let viewport = CanvasRect::new(CanvasPoint::default(), 120.0, 180.0);
    let frame = EdgeFrame::new(&camera, viewport, 2);
    let visible = edges.visible(&frame, &Selection::default());
    assert_eq!(
        visible.iter().map(RenderEdge::source).collect::<Vec<_>>(),
        [&NodeId::File(strong), &NodeId::File(weak)]
    );
}

#[test]
fn ordinary_budget_does_not_hide_an_independent_weak_pair_beside_a_fan() {
    let fan = file("fan.rs");
    let orphan = file("orphan.rs");
    for partner_visible in [false, true] {
        let route = |source: &FileId, target, y, count, target_visible| {
            let start = CanvasPoint::new(100.0, y);
            let end = CanvasPoint::new(if target_visible { 900.0 } else { 1600.0 }, y);
            let mut route = backwards_edge(start, end, count);
            route.source = NodeId::File(source.clone());
            route.target = NodeId::File(file(target));
            route.cards = [start, end].map(|point| CanvasRect::new(point, 10.0, 10.0));
            route
        };
        let edges = IndexedEdges::new(vec![
            route(&fan, "a.rs", 100.0, 8, partner_visible),
            route(&fan, "b.rs", 150.0, 7, partner_visible),
            route(&orphan, "pair.rs", 300.0, 1, partner_visible),
        ]);
        let viewport = CanvasRect::new(CanvasPoint::default(), 1200.0, 500.0);
        let visible = edges.visible(
            &EdgeFrame::new(&Camera::default(), viewport, 2),
            &Selection::default(),
        );
        assert_eq!(
            visible.iter().map(RenderEdge::count).collect::<Vec<_>>(),
            [8, 1],
            "оба маршрута впервые представляют видимые файлы (видимость цели: {partner_visible})",
        );
    }
}
