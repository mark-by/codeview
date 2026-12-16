//! Реплей прокрутки в отдельном нативном окне.

use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use codeview_app::{CodeView, bind_keys, install_theme};
use codeview_persistence::AppDirectories;
use gpui_kit::component::TitleBar;
use gpui_kit::{
    App, AppContext as _, Modifiers, PlatformInput, ScrollDelta, ScrollEvent, TouchPhase, Window,
    application, assets, init, open_window, point, px,
};

const MOTION: Duration = Duration::from_secs(3);

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args_os().skip(1);
    let root = args.next().map(PathBuf::from);
    let gate = args.next().map(PathBuf::from);
    let (Some(root), Some(gate)) = (root, gate) else {
        anyhow::bail!("usage: canvas_native PROJECT TEMP_GATE_DIR");
    };
    let directories = AppDirectories::platform()?;
    application().with_assets(assets::Assets).run(move |cx| {
        init(cx);
        install_theme(cx);
        codeview_canvas::bind_keys(cx);
        bind_keys(cx);
        let opening = open_window(TitleBar::window_options(), cx, move |window, cx| {
            run(window, cx, &gate);
            cx.new(|cx| CodeView::new((window, cx), directories, Some(root)))
        });
        cx.spawn(async move |cx| match opening.await {
            Ok(_) => cx.update(|cx| cx.activate(true)),
            Err(error) => {
                tracing::error!("{error}");
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
    });
    Ok(())
}

fn run(window: &Window, cx: &App, gate: &Path) {
    let pan = gate.join("pan");
    let zoom = gate.join("zoom");
    let executor = cx.background_executor().clone();
    window
        .spawn(cx, async move |cx| {
            for (file, phase) in [(pan, Motion::Pan), (zoom, Motion::Zoom)] {
                let ready = executor
                    .spawn(async move {
                        let start = Instant::now();
                        while start.elapsed() < Duration::from_secs(45) {
                            if file.is_file() {
                                return true;
                            }
                            std::thread::sleep(Duration::from_millis(5));
                        }
                        false
                    })
                    .await;
                if !ready {
                    return;
                }
                if let Err(error) = cx.update(|window, _| {
                    window.on_next_frame(move |window, cx| {
                        report(phase, "start", 0);
                        advance(window, cx, Replay::new(phase));
                    });
                }) {
                    tracing::error!("{error}");
                    return;
                }
            }
        })
        .detach();
}

#[derive(Clone, Copy, Debug)]
enum Motion {
    Pan,
    Zoom,
}

struct Replay {
    phase: Motion,
    start: Instant,
    last: f32,
    frames: u32,
}

impl Replay {
    fn new(phase: Motion) -> Self {
        Self {
            phase,
            start: Instant::now(),
            last: 0.0,
            frames: 0,
        }
    }
}

fn advance(window: &mut Window, cx: &mut App, mut replay: Replay) {
    let elapsed = replay.start.elapsed();
    let seconds = elapsed.min(MOTION).as_secs_f32();
    let leg = seconds.fract();
    let leg_delta = if leg < 0.5 {
        leg * 2.0
    } else {
        (leg - 0.5).mul_add(-1.6, 1.0)
    };
    let total = seconds.floor().mul_add(0.2, leg_delta);
    let delta = total - replay.last;
    let (x, y, modifiers) = match replay.phase {
        Motion::Pan => (delta * 180.0, delta * 80.0, Modifiers::none()),
        Motion::Zoom => (0.0, delta * -45.0, Modifiers::command()),
    };
    let size = window.viewport_size();
    window.dispatch_event(
        PlatformInput::Scroll(ScrollEvent {
            position: point(
                px(f32::from(size.width) * 0.50),
                px(f32::from(size.height) * 0.45),
            ),
            delta: ScrollDelta::Pixels(point(px(x), px(y))),
            modifiers,
            touch_phase: TouchPhase::Moved,
            ..Default::default()
        }),
        cx,
    );
    replay.last = total;
    let Some(frames) = replay.frames.checked_add(1) else {
        tracing::error!("Переполнение счётчика кадров");
        return;
    };
    replay.frames = frames;
    if elapsed < MOTION {
        window.on_next_frame(move |window, cx| advance(window, cx, replay));
    } else {
        report(replay.phase, "end", replay.frames);
    }
}

#[expect(clippy::print_stderr, reason = "метки фаз для внешнего захвата окна")]
fn report(phase: Motion, boundary: &str, steps: u32) {
    let Ok(epoch) = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) else {
        return;
    };
    let phase = match phase {
        Motion::Pan => "Pan",
        Motion::Zoom => "Zoom",
    };
    eprintln!(
        "native_replay {phase} {boundary} {} {steps}",
        epoch.as_nanos()
    );
}
