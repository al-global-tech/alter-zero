#!/usr/bin/env python3
"""Keystroke-echo latency under load, measured on a raw pty.

Starts the binary on a pseudo-terminal of its own (answering its startup
cursor query itself), puts it under a load — a streaming reply, a thinking
model, a command flooding output — and types unique marker characters into
the composer one at a time, timing each from the write to the moment its
bytes first appear in what the app paints. Reports the percentiles, how many
echoes never came, and the CPU the app burned meanwhile. Nothing here reaches
the network: the load is the offline dummy, or a stand-in provider served on
the loopback. See docs/input-latency.md.

    cargo build && scripts/input_latency.py                      # the default survey
    scripts/input_latency.py --bin target/release/alter-zero --load think --tps 1000 --lead 20
    scripts/input_latency.py --load bash --command 'seq 1 5000000'
    scripts/input_latency.py --load idle --keys 200

Python 3 standard library only; Linux (it reads /proc for the CPU).
"""

import argparse
import fcntl
import http.server
import json
import os
import pty
import shutil
import signal
import socketserver
import statistics
import struct
import subprocess
import sys
import tempfile
import termios
import threading
import time

# Single-width characters no demo reply contains: each keystroke types the
# next one, so its first appearance after the write is its echo.
MARKERS = [chr(c) for c in range(0x0410, 0x044F)] + [chr(c) for c in range(0x0531, 0x0556)]

LOADS = ("idle", "dummy", "text", "think", "longline", "bash", "write")


# ---------------------------------------------------------------------------
# The terminal side: a pty, a reader thread, the echo bookkeeping.
# ---------------------------------------------------------------------------
class Pty:
    def __init__(self, argv, env, cols, rows):
        pid, fd = pty.fork()
        if pid == 0:
            fcntl.ioctl(0, termios.TIOCSWINSZ, struct.pack("HHHH", rows, cols, 0, 0))
            os.execve(argv[0], argv, env)
        self.pid, self.fd = pid, fd
        self.lock = threading.Lock()
        self.buf = bytearray()
        self.dsr_pos = 0
        self.pending = {}  # marker bytes -> (t_sent, search_from)
        self.echoes = []  # latency of each echo, seconds
        threading.Thread(target=self._read, daemon=True).start()

    def _read(self):
        while True:
            try:
                data = os.read(self.fd, 1 << 16)
            except OSError:
                return
            if not data:
                return
            now = time.perf_counter()
            with self.lock:
                self.buf += data
                # Answer every cursor-position query once: the startup read
                # waits on it (term::query).
                while True:
                    at = self.buf.find(b"\x1b[6n", self.dsr_pos)
                    if at < 0:
                        self.dsr_pos = max(self.dsr_pos, len(self.buf) - 3)
                        break
                    self.dsr_pos = at + 4
                    os.write(self.fd, b"\x1b[1;1R")
                for marker, (sent, start) in list(self.pending.items()):
                    if self.buf.find(marker, start) >= 0:
                        self.echoes.append(now - sent)
                        del self.pending[marker]

    def write(self, data):
        os.write(self.fd, data)

    def type_slowly(self, text, gap=0.02):
        # Slower than a paste burst (paste::PasteBurst), so it reads as typing.
        for ch in text:
            self.write(ch.encode())
            time.sleep(gap)

    def mark(self, ch):
        marker = ch.encode()
        with self.lock:
            self.pending[marker] = (time.perf_counter(), max(0, len(self.buf) - len(marker)))
        os.write(self.fd, marker)

    def seen(self, needle, since=0):
        with self.lock:
            return self.buf.find(needle, since) >= 0

    def wait_for(self, needle, timeout, since=0):
        end = time.time() + timeout
        while time.time() < end:
            if self.seen(needle, since):
                return True
            time.sleep(0.01)
        return False

    def wait_quiet(self, quiet, timeout):
        end = time.time() + timeout
        last, stamp = len(self.buf), time.time()
        while time.time() < end:
            time.sleep(0.02)
            if len(self.buf) != last:
                last, stamp = len(self.buf), time.time()
            elif time.time() - stamp >= quiet:
                return True
        return False

    def cpu_ticks(self):
        with open(f"/proc/{self.pid}/stat") as f:
            fields = f.read().rsplit(")", 1)[1].split()
        return int(fields[11]) + int(fields[12])  # utime + stime

    def rss_mb(self):
        with open(f"/proc/{self.pid}/status") as f:
            for line in f:
                if line.startswith("VmRSS:"):
                    return int(line.split()[1]) // 1024
        return 0

    def kill(self):
        try:
            os.kill(self.pid, signal.SIGKILL)
            os.waitpid(self.pid, 0)
        except (ProcessLookupError, ChildProcessError):
            pass


# ---------------------------------------------------------------------------
# The load side: a stand-in OpenAI-compatible provider on the loopback.
# ---------------------------------------------------------------------------
SECTION = (
    "## Section {n}\n\nThis paragraph is ordinary prose with **bold**, *italic* and `code` "
    "that wraps across a couple of rows at this width, so the renderer has real work on "
    "every line it commits (part {n}).\n\n"
    "```python\n"
    "def handler_{n}(request, response):\n"
    "    total = sum(item.price * item.quantity for item in request.items)\n"
    "    response.write(f\"total: {{total}} for {{len(request.items)}} items\")\n"
    "    return response\n"
    "```\n\n"
    "| Key | Value | Notes |\n|---|---|---|\n| alpha | {n} | first |\n| beta | {n}{n} | second |\n\n"
    "- a bullet point with a few words\n- another one, slightly longer than the first\n\n"
)
END_MARK = "The end of the reply."


def pieces(text, size=4):
    return [text[i:i + size] for i in range(0, len(text), size)]


class Stub:
    load = "text"
    tps = 200.0
    units = 200
    command = "seq 1 5000000"


class StubHandler(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def do_GET(self):
        body = json.dumps({"data": [{"id": "stub-model", "object": "model",
                                     "context_length": 200000}]}).encode()
        self.send_response(200)
        self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def _body(self):
        if self.headers.get("transfer-encoding", "").lower() != "chunked":
            return self.rfile.read(int(self.headers.get("content-length") or 0))
        chunks = []
        while True:
            size = int(self.rfile.readline().strip() or b"0", 16)
            if size == 0:
                self.rfile.readline()
                return b"".join(chunks)
            chunks.append(self.rfile.read(size))
            self.rfile.readline()

    def _send(self, frame):
        self.wfile.write(f"data: {json.dumps(frame)}\n\n".encode())
        self.wfile.flush()

    def _paced(self, frames):
        start = time.perf_counter()
        for i, frame in enumerate(frames):
            self._send(frame)
            delay = start + (i + 1) / Stub.tps - time.perf_counter()
            if delay > 0:
                time.sleep(delay)

    def do_POST(self):
        body = self._body()
        followup = b'"role":"tool"' in body or b'"role": "tool"' in body
        self.send_response(200)
        self.send_header("content-type", "text/event-stream")
        self.send_header("connection", "close")
        self.end_headers()
        content = lambda piece: {"choices": [{"index": 0, "delta": {"content": piece}}]}
        finish = "stop"
        try:
            if followup:
                self._paced([content(p) for p in pieces(f"Done with the tool. {END_MARK}\n")])
            elif Stub.load == "text":
                reply = "".join(SECTION.format(n=i) for i in range(Stub.units)) + END_MARK + "\n"
                self._paced([content(p) for p in pieces(reply)])
            elif Stub.load == "think":
                thought = "".join(
                    f"Considering step {i}: the user wants a thorough answer, so weigh option "
                    f"{i} against the alternatives before writing anything. "
                    for i in range(Stub.units * 20))
                frames = [{"choices": [{"index": 0, "delta": {"reasoning": p}}]}
                          for p in pieces(thought)]
                frames += [content(p) for p in pieces(f"Section 0 after thinking. {END_MARK}\n")]
                self._paced(frames)
            elif Stub.load == "longline":
                para = "".join(f"word{i} and more prose that never breaks the line at all "
                               for i in range(Stub.units * 30))
                self._paced([content(p) for p in pieces(f"Section 0\n\n{para}\n\n{END_MARK}\n")])
            else:  # bash, write: one tool call, then the follow-up's short answer
                self._paced([content(p) for p in pieces("Section 0: running the tool now.\n\n")])
                if Stub.load == "bash":
                    name = "bash"
                    args = [json.dumps({"command": Stub.command, "wait": 600,
                                        "description": "flood"})]
                else:
                    name = "write"
                    text = "".join(f"def function_{i}(a, b):\n    return a * {i} + b  # line {i}\n"
                                   for i in range(Stub.units * 50))
                    args = pieces(json.dumps({"path": os.path.join(os.getcwd(), "generated.py"),
                                              "content": text}), 16)
                frames = [{"choices": [{"index": 0, "delta": {"tool_calls": [
                    {"index": 0, "id": "call_1", "type": "function",
                     "function": {"name": name, "arguments": ""}}]}}]}]
                frames += [{"choices": [{"index": 0, "delta": {"tool_calls": [
                    {"index": 0, "function": {"arguments": a}}]}}]} for a in args]
                self._paced(frames)
                finish = "tool_calls"
            self._send({"choices": [{"index": 0, "delta": {}, "finish_reason": finish}],
                        "usage": {"prompt_tokens": 100, "completion_tokens": 50,
                                  "total_tokens": 150}})
            self.wfile.write(b"data: [DONE]\n\n")
            self.wfile.flush()
        except (BrokenPipeError, ConnectionResetError):
            pass
        self.close_connection = True

    def log_message(self, *_args):
        pass


class Server(socketserver.ThreadingMixIn, http.server.HTTPServer):
    daemon_threads = True


def start_stub():
    server = Server(("127.0.0.1", 0), StubHandler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server.server_address[1]


# ---------------------------------------------------------------------------
# The measurement.
# ---------------------------------------------------------------------------
def percentile(values, p):
    ordered = sorted(values)
    return ordered[min(len(ordered) - 1, max(0, round(p / 100 * (len(ordered) - 1))))]


def type_markers(term, count, interval, offset):
    first = len(term.echoes)
    for i in range(count):
        term.mark(MARKERS[(offset + i) % len(MARKERS)])
        time.sleep(interval)
    end = time.time() + 2.0
    while term.pending and time.time() < end:
        time.sleep(0.01)
    with term.lock:
        lost = len(term.pending)
        term.pending.clear()
        return [s * 1e3 for s in term.echoes[first:]], lost


# A word only the first message carries: on screen only while the Ctrl+O
# transcript shows its top.
TOP_MARK = "zqxjtopmark"


def page_to_top(term, count):
    """Open Ctrl+O, then `count` times: Home, timed until the transcript's top
    paints; End, back to following the load."""
    term.write(b"\x0f")  # Ctrl+O
    term.wait_quiet(0.3, 3)
    latencies, lost = [], 0
    for _ in range(count):
        since = len(term.buf)
        sent = time.perf_counter()
        term.write(b"\x1b[H")  # Home
        end = time.time() + 2.0
        while time.time() < end and not term.seen(TOP_MARK.encode(), since):
            time.sleep(0.0005)
        if term.seen(TOP_MARK.encode(), since):
            latencies.append((time.perf_counter() - sent) * 1e3)
        else:
            lost += 1
        term.write(b"\x1b[F")  # End
        time.sleep(0.15)
    return latencies, lost


def report(name, latencies, lost, cpu_seconds, wall, note=""):
    if not latencies:
        print(f"{name:<12} no echoes ({lost} lost)")
        return
    print(f"{name:<12} n={len(latencies):>3}  p50 {percentile(latencies, 50):6.1f}  "
          f"p90 {percentile(latencies, 90):6.1f}  p99 {percentile(latencies, 99):6.1f}  "
          f"max {max(latencies):6.1f}  mean {statistics.mean(latencies):6.1f} ms  "
          f"lost {lost}  cpu {100 * cpu_seconds / wall:5.1f}%{note}")


def perf_binary():
    found = shutil.which("perf")
    if found:
        return found
    for root in sorted(os.listdir("/usr/lib")) if os.path.isdir("/usr/lib") else []:
        candidate = os.path.join("/usr/lib", root, "perf")
        if root.startswith("linux-tools") and os.path.exists(candidate):
            return candidate
    return None


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--bin", default="target/debug/alter-zero")
    ap.add_argument("--load", default="dummy", choices=LOADS,
                    help="idle; the offline dummy's markdown tour; or a stand-in provider "
                         "streaming text, a thought, one long line, a flooding bash call, "
                         "a streamed write")
    ap.add_argument("--cols", type=int, default=120)
    ap.add_argument("--rows", type=int, default=40)
    ap.add_argument("--keys", type=int, default=100, help="markers typed")
    ap.add_argument("--interval", type=float, default=0.05, help="seconds between keys")
    ap.add_argument("--tps", type=float, default=1000.0, help="stand-in pieces a second")
    ap.add_argument("--units", type=int, default=60, help="stand-in reply length")
    ap.add_argument("--command", default=Stub.command, help="the bash load's command")
    ap.add_argument("--chunk-ms", type=int, default=10, help="the dummy's pace")
    ap.add_argument("--lead", type=float, default=0.0,
                    help="seconds of load before typing starts")
    ap.add_argument("--resume", help="a rollout file to --resume first")
    ap.add_argument("--recall", metavar="HISTORY",
                    help="an input-history file whose newest entry ↑ recalls into the composer first")
    ap.add_argument("--overlay", action="store_true",
                    help="time the Ctrl+O transcript instead: Home pressed while it follows "
                         "the load, until the transcript's top is on screen")
    ap.add_argument("--perf", metavar="FILE", help="perf record the typing window into FILE")
    args = ap.parse_args()

    tmp = tempfile.mkdtemp(prefix="az-latency-")
    for sub in ("cfg", "skills", "agents", "sessions", "home", "work"):
        os.makedirs(os.path.join(tmp, sub))
    env = {
        "PATH": os.environ.get("PATH", "/usr/bin:/bin"),
        "HOME": os.path.join(tmp, "home"),
        "TERM": "xterm-256color",
        "LANG": "C.UTF-8",
        "TMPDIR": tmp,
        "ALTER_ZERO_CONFIG_DIR": os.path.join(tmp, "cfg"),
        "ALTER_ZERO_SESSIONS_DIR": os.path.join(tmp, "sessions"),
        "ALTER_ZERO_SKILLS_DIR": os.path.join(tmp, "skills"),
        "ALTER_ZERO_AGENTS_DIR": os.path.join(tmp, "agents"),
        "ALTER_ZERO_HISTORY_FILE": os.path.abspath(args.recall) if args.recall else "/dev/null",
        "ALTER_ZERO_CHECKPOINTS": "0",
        "ALTER_ZERO_PROJECT_CONFIG": "0",
        "ALTER_ZERO_PROJECT_DOC_MAX_BYTES": "0",
        "ALTER_ZERO_TELEMETRY": "0",
        "ALTER_ZERO_UPDATE_CHECK": "0",
        "ALTER_ZERO_TIPS": "0",
        "ALTER_ZERO_IMAGES": "0",
        "ALTER_ZERO_LINK_TARGETS": "show",
        "ALTER_ZERO_PERMISSION_MODE": "master",
        "ALTER_ZERO_FIRST_VERB": "Hatching",
        "ALTER_ZERO_STARTUP_DELAY_MS": "100",
        "ALTER_ZERO_CHUNK_DELAY_MS": str(args.chunk_ms),
    }
    stub = args.load not in ("idle", "dummy")
    if stub:
        Stub.load, Stub.tps, Stub.units, Stub.command = args.load, args.tps, args.units, args.command
        providers = os.path.join(tmp, "providers.toml")
        with open(providers, "w") as f:
            f.write(f'[providers.stub]\nname = "Stub"\n\n[providers.stub.kwargs]\n'
                    f'api_base = "http://127.0.0.1:{start_stub()}/v1"\n')
        env.update({
            "ALTER_ZERO_PROVIDERS_FILE": providers,
            "ALTER_ZERO_PROVIDER": "stub",
            "ALTER_ZERO_MODEL": "stub-model",
            "STUB_API_KEY": "stand-in",
            "NO_PROXY": "127.0.0.1",
            "no_proxy": "127.0.0.1",
        })
    argv = [os.path.abspath(args.bin)]
    if args.resume:
        argv += ["--resume", os.path.abspath(args.resume)]
    os.chdir(os.path.join(tmp, "work"))
    term = Pty(argv, env, args.cols, args.rows)
    try:
        term.wait_quiet(0.6, 30)
        print(f"# {os.path.basename(argv[0])} {args.cols}x{args.rows} load={args.load} "
              f"keys={args.keys} every {int(args.interval * 1000)} ms lead={args.lead}s "
              f"rss={term.rss_mb()} MB")
        if args.recall:
            term.write(b"\x1b[A")  # ↑: the newest entry into the composer
            term.wait_quiet(0.5, 30)
            term.write(b"\x1b[F")  # End: the caret after the recalled text
            term.wait_quiet(0.5, 30)
        since = len(term.buf)
        if args.load != "idle":
            prompt = "stream some markdown" if args.load == "dummy" else "go"
            term.type_slowly(f"{prompt} {TOP_MARK}" if args.overlay else prompt)
            time.sleep(0.3)
            term.write(b"\r")
            started = b"Considering" if args.load == "think" else (
                b"markdown tour" if args.load == "dummy" else b"Section 0")
            if not term.wait_for(started, 30, since):
                sys.exit("the load never started")
            time.sleep(args.lead)
        recorder = None
        if args.perf:
            binary = perf_binary()
            if not binary:
                sys.exit("--perf: no perf binary found")
            recorder = subprocess.Popen([binary, "record", "-F", "1999", "--per-thread", "-p",
                                         str(term.pid), "-o", args.perf],
                                        stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            time.sleep(0.3)
        cpu0, wall0 = term.cpu_ticks(), time.time()
        if args.overlay:
            latencies, lost = page_to_top(term, args.keys)
        else:
            latencies, lost = type_markers(term, args.keys, args.interval, 0)
        wall = time.time() - wall0
        cpu = (term.cpu_ticks() - cpu0) / os.sysconf("SC_CLK_TCK")
        if recorder:
            recorder.send_signal(signal.SIGINT)
            recorder.wait()
        done = END_MARK.encode() if stub else b"Two commands away"
        note = ""
        if args.load != "idle" and term.seen(done, since):
            note = "  (the load ended inside the window)"
        report(args.load, latencies, lost, cpu, wall, note)
        print(f"# rss after {term.rss_mb()} MB")
    finally:
        term.kill()
        shutil.rmtree(tmp, ignore_errors=True)


if __name__ == "__main__":
    main()
