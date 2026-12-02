# /// script
# requires-python = ">=3.11"
# dependencies = []
# ///
# Запуск: python3 tools/native_canvas_fps.py CANVAS_NATIVE PROJECT SEED_DB OUTPUT_DIR
"""Замер кадров потока окна macOS при панорамировании и зуме CodeView."""

import csv
import hashlib
import json
import os
import re
import selectors
import signal
import sqlite3
import subprocess
import sys
import tempfile
import time
from collections.abc import Callable, Iterator
from contextlib import closing, contextmanager
from dataclasses import dataclass
from math import ceil
from pathlib import Path
from types import FrameType
from typing import Final

STATE: Final = Path("Library/Application Support/dev.CodeView.CodeView/workspace.sqlite3")
READY: Final = re.compile(r'event=render .*stage=Some\("Ready"\).* nodes=[1-9]\d* edges=(\d+)')


class MeasurementError(Exception):
    """Замер не удовлетворяет условиям сопоставимости."""


@dataclass(frozen=True, slots=True)
class Run:
    binary: Path
    project: Path
    seed: Path
    output: Path
    motion: Path


@dataclass(frozen=True, slots=True)
class Capture:
    app: subprocess.Popen[bytes]
    log: Path
    gate: Path


def settings_blob(db: sqlite3.Connection) -> str:
    row = db.execute("SELECT settings FROM workspace WHERE singleton = 1").fetchone()
    if row is None or not isinstance(row[0], str):
        raise MeasurementError("В базе нет сохранённой сцены")
    return row[0]


def state_uri(path: Path) -> str:
    return path.as_uri() + "?mode=ro"


def seed_profile(run: Run, home: Path, *, edges: bool) -> Path:
    state = home / STATE
    state.parent.mkdir(parents=True)
    with closing(sqlite3.connect(state_uri(run.seed), uri=True)) as source:
        settings = json.loads(settings_blob(source))
        if Path(settings["root"]["path"]).resolve() != run.project or settings["mode"] != "CodeGraph":
            raise MeasurementError("Нужна сохранённая сцена CodeGraph для указанного проекта")
        flags = settings["filters"]["display"]["active"]
        flags[:] = [flag for flag in flags if flag != "hide-dependencies"]
        if not edges:
            flags.append("hide-dependencies")
        with closing(sqlite3.connect(state)) as dest:
            source.backup(dest)
            dest.execute("UPDATE workspace SET settings=?", (json.dumps(settings),))
            dest.commit()
    return state


def camera(path: Path) -> tuple[float, float, float]:
    with closing(sqlite3.connect(state_uri(path), uri=True)) as db:
        saved = json.loads(settings_blob(db))["camera"]
    return float(saved["pan_x"]), float(saved["pan_y"]), float(saved["zoom"])


@contextmanager
def child(command: list[str], log: Path, *, env: dict[str, str] | None = None) -> Iterator[subprocess.Popen[bytes]]:
    with log.open("wb") as stream, subprocess.Popen(
        command, env=env, stdout=stream, stderr=subprocess.STDOUT,
    ) as process:
        try:
            yield process
        finally:
            if process.poll() is None:
                process.terminate()
                try:
                    process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait()


def wait_for(process: subprocess.Popen[bytes], log: Path, predicate: Callable[[str], bool]) -> None:
    deadline = time.monotonic() + 20
    with log.open(encoding="utf-8", errors="replace") as stream:
        while process.poll() is None and time.monotonic() < deadline:
            line = stream.readline()
            if line and predicate(line):
                return
            if not line:
                time.sleep(0.025)
    raise MeasurementError(f"Не дождались ожидаемого события; см. {log}")


def summarize(samples: list[str], output: Path) -> str:
    size, duration = samples[0].split()
    times = list(map(float, samples[1:]))
    if len(times) < 2:
        raise MeasurementError(f"{output.stem}: поток не дал двух полных кадров")
    gaps = sorted(b - a for a, b in zip(times, times[1:]))
    with output.open("w", newline="") as stream:
        writer = csv.writer(stream)
        writer.writerow(("display_ms_from_first_input",))
        writer.writerows((timestamp,) for timestamp in times)
    print(f"{output.stem}: {len(times)} кадров, {len(times) / float(duration):.2f} FPS потока, "
          f"p95={gaps[ceil(.95 * len(gaps)) - 1]:.2f} ms, max={gaps[-1]:.2f} ms", flush=True)
    return size


def capture(args: list[str], phase: str, target: Capture) -> list[str]:
    with subprocess.Popen(args, stdin=subprocess.PIPE, stdout=subprocess.PIPE) as stream:
        try:
            assert stream.stdout is not None
            with selectors.DefaultSelector() as selector:
                selector.register(stream.stdout, selectors.EVENT_READ)
                if not selector.select(timeout=10):
                    raise MeasurementError("Поток не запустился")
                ready = stream.stdout.readline().decode().strip()
                if not ready.startswith("READY "):
                    raise MeasurementError("Поток завершился до запуска")
            (target.gate / phase).touch()
            prefix = f"native_replay {phase.title()} "
            wait_for(target.app, target.log, lambda line: line.startswith(prefix + "end "))
            marks = [
                line.split()[3:]
                for line in target.log.read_text().splitlines()
                if line.startswith(prefix)
            ]
            (start, _), (end, steps) = marks
            print(f"{phase}: {steps} событий GPUI", flush=True)
            output, _ = stream.communicate(input=f"{start} {end}\n".encode(), timeout=5)
            if stream.returncode != 0:
                raise MeasurementError(f"Захват завершился с кодом {stream.returncode}")
            return output.decode().splitlines()
        finally:
            if stream.poll() is None:
                stream.kill()
                stream.wait()


def record(run: Run, home: Path, *, edges: bool) -> tuple[list[str], list[tuple[float, float, float]]]:
    arm = "edges-on" if edges else "edges-off"
    state = seed_profile(run, home, edges=edges)
    initial = camera(state)
    app_log = run.output / f"{arm}-app.log"
    env = dict(os.environ, HOME=str(home), CFFIXED_USER_HOME=str(home), CODEVIEW_WORKSPACE_TRACE="1")
    with child([str(run.binary), str(run.project), str(home)], app_log, env=env) as app:
        def ready(line: str) -> bool:
            match = READY.search(line)
            return match is not None and (int(match[1]) > 0) == edges

        wait_for(app, app_log, ready)
        args = [str(run.motion), str(app.pid)]
        time.sleep(1.5)
        cameras = [initial]
        sizes = []
        for axis, name in ((0, "pan"), (2, "zoom")):
            samples = capture(args, name, Capture(app, app_log, home))
            time.sleep(0.25)
            cameras.append(camera(state))
            if cameras[-1][axis] == cameras[-2][axis]:
                raise MeasurementError(f"{arm}/{name}: ввод не изменил камеру: {cameras}")
            sizes.append(summarize(samples, run.output / f"{arm}-{name}.csv"))
        print(f"{arm} pid={app.pid} window={sizes} camera={cameras}", flush=True)
    return sizes, cameras


def main() -> None:
    if len(sys.argv) != 5:
        raise SystemExit(
            __doc__ + "\npython3 tools/native_canvas_fps.py CANVAS_NATIVE PROJECT SEED_DB OUTPUT_DIR",
        )
    binary, project, seed, output = (Path(arg).expanduser().resolve() for arg in sys.argv[1:])
    output.mkdir()

    def interrupt(_number: int, _frame: FrameType | None) -> None:
        raise KeyboardInterrupt

    signal.signal(signal.SIGTERM, interrupt)
    with tempfile.TemporaryDirectory(prefix="codeview-fps-") as tmp:
        motion = Path(tmp) / "motion"
        subprocess.run(["swiftc", "-O", Path(__file__).with_name("native_canvas_motion.swift"),
                        "-o", motion], check=True, timeout=30)
        snapshot = Path(tmp) / "seed.sqlite3"
        with (
            closing(sqlite3.connect(state_uri(seed), uri=True)) as source,
            closing(sqlite3.connect(snapshot)) as destination,
        ):
            source.backup(destination)
        run = Run(binary, project, snapshot, output, motion)
        with binary.open("rb") as stream:
            print("binary sha256:", hashlib.file_digest(stream, "sha256").hexdigest(), flush=True)
        on = record(run, Path(tmp) / "on", edges=True)
        off = record(run, Path(tmp) / "off", edges=False)
        if on[0] != off[0] or any(
            abs(a - b) > max(0.002, abs(a) * 1e-5)
            for left, right in zip(on[1], off[1]) for a, b in zip(left, right)
        ):
            raise MeasurementError(f"Размер окна или конечная камера разошлись: {on}, {off}")


if __name__ == "__main__":
    try:
        main()
    except (MeasurementError, KeyboardInterrupt) as error:
        raise SystemExit(str(error) or "Замер прерван") from error
