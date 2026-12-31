"""Warm-check the Rust sources of Carnage cf810145's eight scenarios.

Run with release binaries on PATH, under the host's exclusive benchmark lock.
Pass --exclusive followed by the Carnage checkout. CARGO_TARGET_DIR supplies scratch space.
Each scenario measures a no-edit check, never execution of the scenario driver.
"""
import os
from pathlib import Path
import shutil
import statistics
import subprocess
import sys
import tempfile
import time

if len(sys.argv) != 3 or sys.argv[1] != "--exclusive":
    sys.exit("Run under the host benchmark lock with --exclusive CARNAGE_CHECKOUT")
repo = Path(sys.argv[2]).resolve()
scratch = Path(tempfile.mkdtemp(dir=os.environ.pop("CARGO_TARGET_DIR")))
os.environ.pop("RUSTC_WRAPPER", None)
os.environ["XDG_CACHE_HOME"] = str(scratch / "cache")
os.environ["CARGO_NET_OFFLINE"] = "true"
examples = {"warm-check-fn-body": "incremental", "deterministic-testing": "concurrency"}
commands = [["bloodrust", "check"], ["carnage", "check", "-w", "."]]


def timed(index, cwd):
    start = time.perf_counter_ns()
    run = subprocess.run(commands[index], cwd=cwd, capture_output=True)
    elapsed = (time.perf_counter_ns() - start) / 1e6
    if run.returncode:
        raise RuntimeError(run.stderr.decode())
    if not index and (run.stdout or run.stderr):
        raise RuntimeError(f"Bloodrust cache miss in {cwd}")
    return elapsed


def interval(samples):
    # 3rd and 10th order statistics cover the median with 96.14% confidence.
    values = sorted(samples)
    return f"{statistics.median(values):.3f} [{values[2]:.3f}, {values[9]:.3f}]"


def measure(scenario):
    cwd = scratch / scenario.name
    (cwd / "src").mkdir(parents=True)
    (cwd / "Cargo.toml").write_text(
        f'[package]\nname="{scenario.name}"\nversion="0.1.0"\nedition="2021"\n[workspace]\n'
    )
    if scenario.name in examples:
        shutil.copy(repo / f"examples/src/{examples[scenario.name]}.rs", cwd / "src/lib.rs")
    else:
        shutil.copy(scenario / "bench.rs", cwd / "src/main.rs")
    subprocess.run(commands[0], cwd=cwd, check=True)
    with (cwd / "target/daemon.log").open("w") as log:
        daemon = subprocess.Popen(["carnage", "daemon", "-w", "."], cwd=cwd,
                                  stdout=log, stderr=log)
        try:
            for _ in range(200):
                status = subprocess.run(["carnage", "status", "-w", "."],
                                        cwd=cwd, capture_output=True)
                if status.returncode == 0 and b"hot_runner=" in status.stdout + status.stderr:
                    break
                if daemon.poll() is not None:
                    raise RuntimeError(f"daemon exited, see {log.name}")
                time.sleep(.05)
            else:
                raise RuntimeError(f"daemon unavailable, see {log.name}")
            timed(1, cwd)
            subprocess.run(commands[0], cwd=cwd, check=True)
            rows = []
            for block in range(13):
                samples = [[], []]
                for index in ([0, 1, 1, 0] if block % 2 else [1, 0, 0, 1]):
                    samples[index].append(timed(index, cwd))
                if block:
                    a, b = map(statistics.mean, samples)
                    rows.append((a, b, a / b))
            assert daemon.poll() is None
            print(scenario.name, *map(interval, zip(*rows)), sep=" | ", flush=True)
        finally:
            if daemon.poll() is None:
                subprocess.run(["carnage", "stop", "-w", "."], cwd=cwd, capture_output=True)
                daemon.wait(timeout=10)


print("scenario | bloodrust ms | Carnage ms | paired B/C", flush=True)
for path in sorted((repo / "scenarios").iterdir()):
    if path.is_dir():
        measure(path)
