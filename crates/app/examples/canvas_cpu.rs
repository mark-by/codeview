//! Время CPU-кадра canvas на сохранённом ракурсе реального проекта.

use std::{
    hash::{DefaultHasher, Hash as _, Hasher as _},
    io::Write as _,
    path::PathBuf,
    sync::Arc,
    time::Instant,
};

use anyhow::{Context as _, ensure};
use codeview_canvas::{Camera, CanvasContent, CanvasDelta, CanvasView};
use codeview_graph::{FolderId, GraphDelta, StaticGraph};
use codeview_persistence::{AppDirectories, WorkspaceMode, WorkspaceStore};
use codeview_workspace::WorkspaceCoordinator;
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Bounds, Context, Entity, HeadlessAppContext, IntoElement,
    Modifiers, NoopTextSystem, ParentElement as _, Pixels, PlatformInput, Point, Render,
    ScrollDelta, ScrollEvent, Size, Styled as _, Window, WindowBounds, WindowOptions, assets, div,
    init, point, px, size,
};

const EDGE_LIMIT: usize = 1024;
const WARMUP: usize = 16;
const FRAMES: usize = 128;
const LEG: usize = 64;

#[derive(Clone, Copy)]
enum Motion {
    Repeat,
    Continuous,
}

impl Motion {
    const fn frames(self) -> usize {
        match self {
            Self::Repeat => FRAMES,
            Self::Continuous => 4 * LEG,
        }
    }

    fn step(self, i: usize) -> (bool, Point<Pixels>) {
        if matches!(self, Self::Continuous) && i >= WARMUP {
            return match i.abs_diff(WARMUP) / LEG {
                0 => (false, point(px(4.), px(2.))),
                1 => (false, point(px(-4.), px(-2.))),
                2 => (true, point(px(0.), px(0.5))),
                _ => (true, point(px(0.), px(-0.5))),
            };
        }
        let zoom = i % 4 >= 2;
        let sign = if i % 2 == 0 { 1. } else { -1. };
        let delta = if zoom {
            point(px(0.), px(1.25 * sign))
        } else {
            point(px(24. * sign), px(12. * sign))
        };
        (zoom, delta)
    }
}

struct Surface(Entity<CanvasView>);

impl Render for Surface {
    fn render(&mut self, _: &mut Window, _: &mut Context<'_, Self>) -> impl IntoElement {
        div().size_full().flex().flex_col().child(self.0.clone())
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
struct Frame {
    camera: Camera,
    nodes: usize,
    edges: usize,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let (profile, viewport, motion) = arguments()?;
    let storage = tempfile::tempdir()?;
    let dirs = AppDirectories::from_roots(storage.path(), &storage.path().join("cache"));
    std::fs::copy(profile, dirs.workspace_database_path())?;
    let saved = WorkspaceStore::open(&dirs)?
        .load()?
        .context("empty profile")?;
    ensure!(
        saved.mode() == WorkspaceMode::CodeGraph,
        "profile must be in Code Graph mode"
    );
    let root = saved.root().path();
    let coordinator = WorkspaceCoordinator::open(root, &dirs).await?;
    let snapshot = tokio::time::timeout(
        std::time::Duration::from_secs(60),
        coordinator.wait_for_idle(),
    )
    .await??;
    coordinator.shutdown().await?;
    ensure!(
        !snapshot.graph().files().is_empty(),
        "workspace graph is empty"
    );
    let content = canvas_content(&snapshot)?;
    let saved_camera = saved.camera();
    let mut camera = Camera::default();
    #[expect(clippy::cast_possible_truncation, reason = "canvas camera uses f32")]
    let restored = camera.zoom_by(saved_camera.zoom() as f32)
        && camera.pan_by(CanvasDelta::new(
            saved_camera.pan_x() as f32,
            saved_camera.pan_y() as f32,
        ));
    ensure!(restored, "invalid saved camera");

    let mut app =
        HeadlessAppContext::with_asset_source(Arc::new(NoopTextSystem), Arc::new(assets::Assets));
    let (window, canvas) = app.update(|cx| {
        init(cx);
        codeview_app::install_theme(cx);
        cx.set_reduce_motion(true);
        let mut canvas = None;
        let window = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    Point::default(),
                    viewport,
                ))),
                show: false,
                ..Default::default()
            },
            |window, cx| {
                let entity = cx.new(|cx| CanvasView::new(window, cx));
                canvas = Some(entity.clone());
                cx.new(|_| Surface(entity))
            },
        )?;
        Ok::<_, anyhow::Error>((window, canvas.context("canvas was not opened")?))
    })?;
    let handle = window.into();
    app.update_window(handle, |_, window, cx| {
        canvas.update(cx, |view, cx| {
            for path in saved.expansion().paths() {
                view.state_mut()
                    .expansion_mut()
                    .expand(FolderId::new(saved.root().id(), path.clone()));
            }
            view.set_ordinary_edge_limit(EDGE_LIMIT, cx);
            view.set_content(content, cx);
        });
        window.draw(cx).clear(cx);
    })?;

    let mut out = std::io::stdout().lock();
    writeln!(
        out,
        "root={} files={} expanded={} scan_failures={} viewport={}x{} limit={EDGE_LIMIT} camera=({},{},{}) scenario={}",
        root.display(),
        snapshot.graph().files().len(),
        saved.expansion().paths().count(),
        snapshot.failures().len(),
        f32::from(viewport.width),
        f32::from(viewport.height),
        camera.offset().x(),
        camera.offset().y(),
        camera.zoom(),
        match motion {
            Motion::Repeat => "repeat",
            Motion::Continuous => "continuous",
        },
    )?;
    measure(
        (&mut app, &canvas, handle),
        (camera, viewport, motion),
        &mut out,
    )
}

fn frame(app: &mut HeadlessAppContext, canvas: &Entity<CanvasView>) -> anyhow::Result<Frame> {
    app.update(|cx| {
        let canvas = canvas.read(cx);
        let snapshot = canvas.snapshot().context("missing canvas snapshot")?;
        Ok::<_, anyhow::Error>(Frame {
            camera: *canvas.state().camera(),
            nodes: snapshot.nodes().len(),
            edges: snapshot.edges().len(),
        })
    })
}

type Samples = [[Vec<(std::time::Duration, usize)>; 2]; 2];
fn report_samples(samples: Samples, mut out: impl std::io::Write) -> anyhow::Result<()> {
    for (edges, gestures) in samples.into_iter().enumerate() {
        for (gesture, mut frames) in ["pan", "zoom"].into_iter().zip(gestures) {
            frames.sort_unstable();
            let n = frames.len();
            let ms = |rank: usize| -> anyhow::Result<f64> {
                Ok(frames
                    .get(rank.checked_sub(1).context("zero percentile rank")?)
                    .context("missing percentile")?
                    .0
                    .as_secs_f64()
                    * 1_000.)
            };
            let min = frames
                .iter()
                .map(|(_, edges)| edges)
                .min()
                .context("no frames")?;
            let max = frames
                .iter()
                .map(|(_, edges)| edges)
                .max()
                .context("no frames")?;
            ensure!(edges == 0 || *min > 0, "enabled arm had no routes");
            writeln!(
                out,
                "edges={} gesture={gesture} n={n} p50_ms={:.3} p95_ms={:.3} max_ms={:.3} routes={min}..{max}",
                edges != 0,
                ms(n.div_ceil(2))?,
                ms(n.checked_mul(95)
                    .context("percentile overflow")?
                    .div_ceil(100))?,
                ms(n)?,
            )?;
        }
    }
    Ok(())
}

fn measure(
    (app, canvas, handle): (
        &mut HeadlessAppContext,
        &Entity<CanvasView>,
        AnyWindowHandle,
    ),
    (camera, viewport, motion): (Camera, Size<Pixels>, Motion),
    mut out: impl std::io::Write,
) -> anyhow::Result<()> {
    let anchor = point(
        px(f32::from(viewport.width) / 2.),
        px(f32::from(viewport.height) / 2.),
    );
    let count = WARMUP
        .checked_add(motion.frames())
        .context("frame count overflow")?;
    let mut reference = Vec::with_capacity(count);
    let mut samples =
        [false, true].map(|_| [false, true].map(|_| Vec::with_capacity(motion.frames())));
    for (pass, edges) in [true, false, false, true].into_iter().enumerate() {
        let mut signature = DefaultHasher::new();
        reset_camera(app, canvas, (camera, edges));
        let initial = frame(app, canvas)?;
        ensure!(
            initial.camera == camera && initial.nodes > 0,
            "saved view was not restored"
        );
        writeln!(
            out,
            "pass={pass} edges={edges} initial_routes={}",
            initial.edges
        )?;
        let mut previous = initial;
        for i in 0..count {
            if matches!(motion, Motion::Continuous) && i == WARMUP {
                reset_camera(app, canvas, (camera, edges));
                previous = frame(app, canvas)?;
            }
            let (zoom, delta) = motion.step(i);
            let elapsed = scroll_frame(app, handle, (anchor, zoom, delta))?;
            let current = frame(app, canvas)?;
            ensure!(
                current.camera != previous.camera,
                "scroll did not move the camera"
            );
            ensure!(
                (current.camera.zoom().to_bits() != previous.camera.zoom().to_bits()) == zoom,
                "wrong scroll gesture"
            );
            ensure!(
                current.edges <= if edges { EDGE_LIMIT } else { 0 },
                "invalid route count"
            );
            previous = current;
            if pass == 0 {
                reference.push(current);
            } else {
                let expected = reference.get(i).context("missing reference frame")?;
                ensure!(
                    current.camera == expected.camera && current.nodes == expected.nodes,
                    "A/B camera or node count diverged: pass={pass} step={i}"
                );
                if edges && i >= WARMUP {
                    ensure!(
                        current.edges == expected.edges,
                        "route count diverged: pass={pass} step={i}: {} vs {}",
                        current.edges,
                        expected.edges
                    );
                }
            }
            if i >= WARMUP {
                let offset = current.camera.offset();
                (
                    offset.x().to_bits(),
                    offset.y().to_bits(),
                    current.camera.zoom().to_bits(),
                    current.nodes,
                    current.edges,
                )
                    .hash(&mut signature);
                samples
                    .get_mut(usize::from(edges))
                    .and_then(|gestures| gestures.get_mut(usize::from(zoom)))
                    .context("missing sample bucket")?
                    .push((elapsed, current.edges));
            }
        }
        writeln!(
            out,
            "pass={pass} edges={edges} camera_nodes_routes={:016x}",
            signature.finish()
        )?;
    }
    report_samples(samples, out)
}

fn arguments() -> anyhow::Result<(PathBuf, Size<Pixels>, Motion)> {
    let mut args = std::env::args_os().skip(1);
    let usage = "usage: canvas_cpu PROFILE_BACKUP.sqlite3 WIDTH HEIGHT [repeat|continuous]";
    let (Some(profile), Some(width), Some(height)) = (args.next(), args.next(), args.next()) else {
        anyhow::bail!("{usage}");
    };
    let scenario = args.next();
    let motion = match scenario.as_deref().and_then(std::ffi::OsStr::to_str) {
        Some("continuous") => Motion::Continuous,
        Some("repeat") => Motion::Repeat,
        None if scenario.is_none() => Motion::Repeat,
        _ => anyhow::bail!("{usage}"),
    };
    ensure!(args.next().is_none(), "{usage}");
    let dimension = |value: &std::ffi::OsStr| -> anyhow::Result<f32> {
        let value: f32 = value
            .to_str()
            .context("expected a logical dimension")?
            .parse()?;
        ensure!(value.is_finite() && value >= 256., "invalid viewport size");
        Ok(value)
    };
    let viewport = size(px(dimension(&width)?), px(dimension(&height)?));
    Ok((PathBuf::from(profile), viewport, motion))
}

fn canvas_content(
    snapshot: &codeview_workspace::RevisionSnapshot,
) -> anyhow::Result<CanvasContent> {
    let mut delta = GraphDelta::default();
    for (file, content) in snapshot.graph().files() {
        delta.set_file(file.clone(), content.as_ref().clone());
    }
    let mut graph = StaticGraph::default();
    graph.apply(graph.revision(), delta)?;
    let sources = snapshot
        .source()
        .files()
        .filter_map(|source| {
            let file = source.metadata().id();
            let text = std::str::from_utf8(source.content()).ok()?;
            Some((
                file.clone(),
                Arc::new(codeview_canvas::SourceExcerpt::for_path(
                    text,
                    file.path().as_str(),
                )),
            ))
        })
        .collect();
    let content = CanvasContent::new(
        Arc::new(graph),
        sources,
        std::collections::BTreeSet::default(),
    )
    .with_inventory(Arc::clone(snapshot.inventory()));
    Ok(content)
}

fn scroll_frame(
    app: &mut HeadlessAppContext,
    handle: AnyWindowHandle,
    (anchor, zoom, delta): (Point<Pixels>, bool, Point<Pixels>),
) -> anyhow::Result<std::time::Duration> {
    let event = PlatformInput::Scroll(ScrollEvent {
        position: anchor,
        delta: ScrollDelta::Pixels(delta),
        modifiers: Modifiers {
            platform: zoom,
            control: zoom,
            ..Default::default()
        },
        ..Default::default()
    });
    let start = Instant::now();
    // TestPlatform рисует грязное окно при завершении update_window.
    app.update_window(handle, |_, window, cx| {
        window.dispatch_event(event, cx);
    })?;
    Ok(start.elapsed())
}

fn reset_camera(
    app: &mut HeadlessAppContext,
    canvas: &Entity<CanvasView>,
    (camera, edges): (Camera, bool),
) {
    app.update(|cx| {
        canvas.update(cx, |view, cx| {
            *view.state_mut().camera_mut() = camera;
            view.set_dependencies_visible(edges, cx);
        });
    });
}
