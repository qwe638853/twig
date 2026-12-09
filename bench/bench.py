#!/usr/bin/env python3
"""Checks twig's resource targets on a generated sample repository.

    python3 bench/bench.py target/release/twig

Measures, in a pseudo-terminal and without Rex (a stand-in REX_BLOCK is enough):
  - time from starting `twig tree` to its first frame       target: under 100 ms
  - the idle tree's resident memory                          target: under 10 MB
  - the idle tree's CPU time over IDLE_SECONDS                target: none (under 1% of a core)
  - `twig view` resident memory with a highlighted file open target: under 30 MB
and exits 1 if any target is missed. Uses the standard library only.

Each target can be changed through an environment variable named after it in capitals,
such as BENCH_TREE_RSS_MB=12, for machines that measure differently (CI runners).
"""

import fcntl
import json
import os
import pty
import select
import shutil
import signal
import socket
import struct
import subprocess
import sys
import tempfile
import termios
import time

IDLE_SECONDS = float(os.environ.get("IDLE_SECONDS", "10"))
TARGETS = {"first_draw_ms": 100.0, "tree_rss_mb": 10.0, "idle_cpu_pct": 1.0, "viewer_rss_mb": 30.0}
TARGETS = {key: float(os.environ.get(f"BENCH_{key.upper()}", value)) for key, value in TARGETS.items()}


def git(repo, *args):
    subprocess.run(
        ["git", "-C", repo, "-c", "user.name=bench", "-c", "user.email=bench@example.com", "-c", "commit.gpgsign=false", *args],
        check=True,
        stdout=subprocess.DEVNULL,
        env={**os.environ, "GIT_CONFIG_GLOBAL": "/dev/null", "GIT_CONFIG_NOSYSTEM": "1"},
    )


def sample_repo(root):
    """About 2,000 files in 50 folders, committed, then some edits and new files."""
    repo = os.path.join(root, "sample")
    os.makedirs(repo)
    git(repo, "init", "-q", "-b", "main")
    body = "".join(f"fn f{i}() -> u32 {{ {i} }}\n" for i in range(50))
    for d in range(50):
        os.makedirs(os.path.join(repo, f"mod{d:02}"))
        for f in range(40):
            with open(os.path.join(repo, f"mod{d:02}", f"file{f:02}.rs"), "w") as out:
                out.write(body)
    git(repo, "add", "-A")
    git(repo, "commit", "-q", "-m", "sample")
    for d in range(20):
        with open(os.path.join(repo, f"mod{d:02}", "file00.rs"), "a") as out:
            out.write("// edited\n")
    for n in range(5):
        with open(os.path.join(repo, f"new{n}.rs"), "w") as out:
            out.write(body)
    return repo


def spawn(argv, env, cols=100, rows=40):
    """Starts `argv` on a new pseudo-terminal of `cols`x`rows`; returns (pid, master fd)."""
    pid, fd = pty.fork()
    if pid == 0:
        os.execvpe(argv[0], argv, env)
    fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", rows, cols, 0, 0))
    return pid, fd


def drain(fd, seconds):
    """Reads whatever the program writes for `seconds`, so it never blocks on a full pty."""
    end = time.monotonic() + seconds
    out = b""
    while (left := end - time.monotonic()) > 0:
        r, _, _ = select.select([fd], [], [], left)
        if not r:
            continue
        try:
            out += os.read(fd, 65536)
        except OSError:
            break
    return out


def rss_mb(pid):
    out = subprocess.run(["ps", "-o", "rss=", "-p", str(pid)], capture_output=True, text=True).stdout.strip()
    return int(out) / 1024


def cpu_seconds(pid):
    """Total CPU time (user + system) the process has used, from ps's [[dd-]hh:]mm:ss[.ff]."""
    out = subprocess.run(["ps", "-o", "time=", "-p", str(pid)], capture_output=True, text=True).stdout.strip()
    days = 0
    if "-" in out:
        d, out = out.split("-", 1)
        days = int(d)
    parts = [float(p) for p in out.split(":")]
    secs = 0.0
    for p in parts:
        secs = secs * 60 + p
    return days * 86400 + secs


def socket_path(block):
    """Where `twig view` in pane `block` listens: mirrors twig::protocol::socket_path."""
    base = os.environ.get("XDG_RUNTIME_DIR") or tempfile.gettempdir()
    ident = "".join(c for c in block if c.isascii() and c.isalnum())
    return os.path.join(base, f"twig-{os.getuid()}", f"viewer-{ident[-12:]}.sock")


def stop(pid):
    try:
        os.kill(pid, signal.SIGTERM)
        os.waitpid(pid, 0)
    except (ProcessLookupError, ChildProcessError):
        pass


def main():
    twig = os.path.abspath(sys.argv[1] if len(sys.argv) > 1 else "target/release/twig")
    # A first launch of a freshly built binary is slow on macOS (it gets checked once); that
    # isn't twig's start-up time, so get it out of the way.
    subprocess.run([twig, "--version"], stdout=subprocess.DEVNULL, check=True)
    work = tempfile.mkdtemp(prefix="twig-bench-")
    results = {}
    try:
        repo = sample_repo(work)
        env = {
            **os.environ,
            "TERM": "xterm-256color",
            "GIT_CONFIG_GLOBAL": "/dev/null",
            "XDG_CONFIG_HOME": os.path.join(work, "config"),
            "XDG_STATE_HOME": os.path.join(work, "state"),
        }

        # The tree: time to its first frame, then memory and CPU while nothing happens. The
        # first tree on a new repository also warms git and the file cache, which a busy CI
        # runner can stretch to several times the usual start-up, so one is opened and closed
        # before the one that is timed.
        def first_frame():
            start = time.monotonic()
            pid, fd = spawn([twig, "tree", repo], {**env, "REX_BLOCK": "block:bench-tree"})
            seen = b""
            while b"SAMPLE" not in seen and time.monotonic() - start < 5:
                r, _, _ = select.select([fd], [], [], 0.01)
                if r:
                    seen += os.read(fd, 65536)
            return pid, fd, (time.monotonic() - start) * 1000

        pid, fd, _ = first_frame()
        os.close(fd)  # first, so a tree blocked writing to the full pty gets an error and exits
        stop(pid)
        pid, fd, results["first_draw_ms"] = first_frame()
        drain(fd, 2)  # let the first git run and the watcher settle
        cpu0 = cpu_seconds(pid)
        drain(fd, IDLE_SECONDS)
        results["idle_cpu_pct"] = (cpu_seconds(pid) - cpu0) / IDLE_SECONDS * 100
        results["tree_rss_mb"] = rss_mb(pid)
        stop(pid)
        os.close(fd)

        # The viewer, asked over its socket to show a Rust file, which it highlights.
        block = f"block:bench-viewer-{os.getpid():012d}"
        vpid, vfd = spawn([twig, "view"], {**env, "REX_BLOCK": block})
        path = socket_path(block)
        deadline = time.monotonic() + 5
        while not os.path.exists(path) and time.monotonic() < deadline:
            drain(vfd, 0.05)
        with socket.socket(socket.AF_UNIX) as s:
            s.connect(path)
            target = os.path.join(repo, "mod00", "file00.rs")
            s.sendall((json.dumps({"type": "open", "path": target}) + "\n").encode())
        drain(vfd, 2)
        results["viewer_rss_mb"] = rss_mb(vpid)
        stop(vpid)
        os.close(vfd)
    finally:
        shutil.rmtree(work, ignore_errors=True)

    failed = False
    for key, target in TARGETS.items():
        value = results.get(key)
        ok = value is not None and value < target
        failed |= not ok
        shown = "missing" if value is None else f"{value:.2f}"
        print(f"{'ok  ' if ok else 'FAIL'}  {key:<14} {shown:>8}  (target < {target})")
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
