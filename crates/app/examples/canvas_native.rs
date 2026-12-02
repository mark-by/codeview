//! Реплей прокрутки в отдельном нативном окне.

use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use codeview_app::{CodeView, bind_keys, install_theme};
use codeview_persistence::AppDirectories;
use gpui_kit::component::TitleBar;
use gpui_kit::*;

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
        let directories = directories.clone();
        let root = root.clone();
        let gate = gate.clone();
        match open_window(TitleBar::window_options(), cx, |window, cx| {
            run(window, cx, &gate);
            cx.new(|cx| CodeView::new(window, cx, directories, Some(root)))
        }) {
            Ok(_) => cx.activate(true),
            Err(error) => tracing::error!("{error}"),
        }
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
                        let deadline = Instant::now() + Duration::from_secs(45);
                        while Instant::now() < deadline {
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
    let total = seconds.floor() * 0.2
        + if leg < 0.5 {
            leg * 2.0
        } else {
            1.0 - (leg - 0.5) * 1.6
        };
    let delta = total - replay.last;
    let (x, y, modifiers) = match replay.phase {
        Motion::Pan => (delta * 180.0, delta * 80.0, Modifiers::none()),
        Motion::Zoom => (0.0, delta * -45.0, Modifiers::command()),
    };
    let size = window.viewport_size();
    window.dispatch_event(
        PlatformInput::Scroll(ScrollEvent {
            position: point(size.width * 0.50, size.height * 0.45),
            delta: ScrollDelta::Pixels(point(px(x), px(y))),
            modifiers,
            touch_phase: TouchPhase::Moved,
            ..Default::default()
        }),
        cx,
    );
    replay.last = total;
    replay.frames += 1;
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
    eprintln!(
        "native_replay {phase:?} {boundary} {} {steps}",
        epoch.as_nanos()
    );
}
