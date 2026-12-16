//! Замер подготовки снимка canvas после pan/zoom, без окна GPUI.

#[path = "viewport_prepare/fixture.rs"]
pub mod fixture;

use std::{error::Error, time::Instant};

use codeview_canvas::{Camera, CanvasDelta, CanvasPoint, CanvasScene, CanvasState, Viewport};

type BenchResult<T> = Result<T, Box<dyn Error>>;

const WARMUP_ROUTES: usize = 3;
const SAMPLE_ROUTES: usize = 24;
const STEPS: usize = 4;

#[expect(
    clippy::print_stdout,
    reason = "конфигурация и сырые замеры для сравнения прогонов"
)]
fn main() -> BenchResult<()> {
    let viewport = Viewport::new(1440.0, 900.0);
    let mut scene = fixture::scene(viewport)?;
    let mut fit = Camera::default();
    assert!(fit.fit_to(scene.snapshot().content(), viewport));
    let anchor = CanvasPoint::new(viewport.width() * 0.5, viewport.height() * 0.5);
    println!(
        "configuration graph_nodes={} distinct_resolved_edges={} viewport_logical_px={}x{} warmup_routes={WARMUP_ROUTES} sample_routes={SAMPLE_ROUTES} steps={STEPS}",
        fixture::NODES,
        fixture::EDGES,
        viewport.width(),
        viewport.height()
    );
    println!(
        "sample_columns scenario,index,operation,zoom,offset_x,offset_y,elapsed_ns,nodes,edges"
    );
    for (name, zoom) in [("overview", fit.zoom()), ("mid", 0.2), ("detail", 0.8)] {
        let mut start = fit;
        assert!(start.zoom_at(anchor, zoom / fit.zoom()));
        measure(
            name,
            &mut scene,
            Route {
                start,
                viewport,
                anchor,
            },
        )?;
    }
    Ok(())
}

#[derive(Clone, Copy)]
struct Route {
    start: Camera,
    viewport: Viewport,
    anchor: CanvasPoint,
}

struct Sample {
    operation: &'static str,
    camera: Camera,
    ns: u128,
    nodes: usize,
    edges: usize,
}

#[expect(clippy::print_stdout, reason = "сырые замеры и итоговый p95")]
fn measure(name: &str, scene: &mut CanvasScene, route: Route) -> BenchResult<()> {
    let state = CanvasState::default();
    scene.refresh(&state, route.viewport)?;
    let revision = scene.snapshot().revision();
    let mut samples = Vec::with_capacity(SAMPLE_ROUTES * STEPS);
    for i in 0..WARMUP_ROUTES + SAMPLE_ROUTES {
        for sample in take_route(scene, route)? {
            if i >= WARMUP_ROUTES {
                samples.push(sample);
            }
        }
    }
    assert_eq!(
        scene.snapshot().revision(),
        revision,
        "camera caused relayout"
    );
    assert!(
        samples
            .iter()
            .all(|sample| sample.nodes > 0 && sample.edges > 0)
    );
    for (i, sample) in samples.iter().enumerate() {
        let offset = sample.camera.offset();
        println!(
            "sample {name},{i},{},{:.6},{:.6},{:.6},{},{},{}",
            sample.operation,
            sample.camera.zoom(),
            offset.x(),
            offset.y(),
            sample.ns,
            sample.nodes,
            sample.edges
        );
    }
    summarize(name, &samples)?;
    Ok(())
}

fn take_route(scene: &mut CanvasScene, route: Route) -> BenchResult<Vec<Sample>> {
    let mut state = CanvasState::default();
    *state.camera_mut() = route.start;
    let mut samples = Vec::with_capacity(STEPS);
    for step in 0..STEPS {
        let started = Instant::now();
        let camera = state.camera_mut();
        let operation = match step {
            0 => ("pan", camera.pan_by(CanvasDelta::new(18.0, -12.0))),
            1 => ("zoom", camera.zoom_at(route.anchor, 1.0625)),
            2 => ("pan", camera.pan_by(CanvasDelta::new(-29.0, 22.0))),
            _ => ("zoom", camera.zoom_at(route.anchor, 1.0 / 1.0625)),
        };
        assert!(operation.1);
        scene.refresh(&state, route.viewport)?;
        let ns = started.elapsed().as_nanos();
        let snapshot = scene.snapshot();
        samples.push(Sample {
            operation: operation.0,
            camera: *state.camera(),
            ns,
            nodes: snapshot.nodes().len(),
            edges: snapshot.edges().len(),
        });
    }
    Ok(samples)
}

#[expect(
    clippy::print_stdout,
    reason = "машинно-читаемый p95 и диапазоны видимости"
)]
fn summarize(name: &str, samples: &[Sample]) -> BenchResult<()> {
    for operation in ["all", "pan", "zoom"] {
        let subset = || {
            samples
                .iter()
                .filter(|s| operation == "all" || s.operation == operation)
        };
        let mut times: Vec<_> = subset().map(|sample| sample.ns).collect();
        times.sort_unstable();
        let rank = times
            .len()
            .checked_mul(95)
            .ok_or("слишком много замеров")?
            .div_ceil(100);
        let p95 = times
            .get(rank.saturating_sub(1))
            .ok_or("no timings for percentile")?;
        println!(
            "summary scenario={name} operation={operation} samples={} p95_ns={p95} visible_nodes={}..{} visible_edges={}..{}",
            times.len(),
            subset().map(|s| s.nodes).min().unwrap_or_default(),
            subset().map(|s| s.nodes).max().unwrap_or_default(),
            subset().map(|s| s.edges).min().unwrap_or_default(),
            subset().map(|s| s.edges).max().unwrap_or_default()
        );
    }
    Ok(())
}
