"""Loopback Core load check. Only disposable data, monitored Heartbeats and simulated agents."""
from concurrent.futures import ThreadPoolExecutor
from contextlib import closing
import argparse
import http.client
import json
import os
from pathlib import Path
import secrets
import socket
import sqlite3
import statistics
import subprocess
import tempfile
import time

from load_test import BASE, ROOT, extended


def run(binary, data, count, monitors):
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    env = {k: v for k, v in os.environ.items() if not k.startswith("ENGICLOUD_")}
    env.update(ENGICLOUD_DATA=str(data), ENGICLOUD_INSTALLER=str(ROOT / "agent/install.sh"),
               ENGICLOUD_BIND=f"127.0.0.1:{port}")
    proc = subprocess.Popen([binary], env=env)
    session = ""

    def api(path, obj=None, node=None, signal=None):
        with closing(http.client.HTTPConnection("127.0.0.1", port, timeout=30)) as client:
            headers = {"Content-Type": "application/json"}
            if signal:
                headers["Authorization"] = "Bearer " + signal
            else:
                headers["X-EngiCloud-Agent" if node else "X-EngiCloud-Session"] = node or session
            client.request("GET" if obj is None else "POST", "/api/v1/" + path,
                           None if obj is None else json.dumps(obj), headers)
            res = client.getresponse()
            raw = res.read()
            if res.status not in (200, 204):
                raise RuntimeError(path, res.status)
            return json.loads(raw) if raw else None

    def cpu():
        fields = Path(f"/proc/{proc.pid}/stat").read_text().split()
        return (int(fields[13]) + int(fields[14])) / os.sysconf("SC_CLK_TCK")

    def send(key):
        before = time.monotonic()
        api("agent/report", extended(BASE), node=key)
        return (time.monotonic() - before) * 1000

    def signal(item):
        api("heartbeats/" + item["id"], {}, signal=item["secret"])

    try:
        for _ in range(300):
            try:
                api("session")
                break
            except OSError:
                time.sleep(.05)
        session = api("login", dict(email="load@example.test", password=secrets.token_hex(20),
                                    code=(data / "setup-code").read_text().strip()))["session"]
        keys = []
        for i in range(count):
            invite = api("enrollments", dict(name=f"node-{i}", city="Test", country="GB"))
            keys.append(api("agent/enroll", extended(BASE), node=invite["token"])["key"])
        with closing(sqlite3.connect(data / "core.sqlite3")) as db, ThreadPoolExecutor(12) as pool:
            time.sleep(2.6)
            baseline = list(pool.map(send, keys))
            items = []
            for i in range(monitors):
                if i and i % 95 == 0:
                    time.sleep(1.05)
                items.append(api("monitors", dict(name=f"heartbeat-{i}", type="heartbeat",
                                                  interval=60, failures=1, successes=1)))
            time.sleep(2.7)
            before, ticks = time.monotonic(), cpu()
            # Synchronise the deadlines instead of waiting one real minute.
            # Real scheduler drives all the transitions. No alert rows are injected.
            with db:
                db.execute("UPDATE monitors SET due=?", (int(time.time() * 1000),))
            latencies = list(pool.map(send, keys))
            reads = []
            while True:
                start = time.monotonic()
                api("state")
                reads.append((time.monotonic() - start) * 1000)
                pending = db.execute("SELECT count(*) FROM notices WHERE NOT routed").fetchone()[0]
                samples = db.execute("SELECT count(*) FROM monitor_checks").fetchone()[0]
                if samples >= monitors and pending == 0:
                    break
                if time.monotonic() - before > 25:
                    raise TimeoutError("monitor workers stalled")
                time.sleep(.1)
            elapsed = time.monotonic() - before
            start = time.monotonic()
            api("monitors")
            list_ms = (time.monotonic() - start) * 1000
            recovery = time.monotonic()
            list(pool.map(signal, items))
            seconds = time.monotonic() - recovery
            while db.execute("SELECT count(*) FROM notices WHERE NOT routed").fetchone()[0]:
                if time.monotonic() - recovery > 20:
                    raise TimeoutError("notification routing stalled")
                time.sleep(.05)
            cpu_pct = 100 * (cpu() - ticks) / (time.monotonic() - before)
            peak = int(Path(f"/proc/{proc.pid}/status").read_text().split("VmHWM:")[1].split()[0])
            size = db.execute("SELECT page_count*page_size FROM pragma_page_count,pragma_page_size").fetchone()[0]
            events, closed, distinct = db.execute(
                "SELECT count(*),count(ended),count(DISTINCT monitor) FROM events WHERE type='heartbeat'").fetchone()
            notices = db.execute("SELECT count(*) FROM notices n JOIN events e ON n.event=e.id WHERE type='heartbeat'").fetchone()[0]
            recorded = db.execute("SELECT count(*) FROM samples").fetchone()[0]
            stats = dict(nodes=count, monitors=monitors, cpu_pct=round(cpu_pct, 2),
                         peak_mib=round(peak / 1024, 2), db_kib=size // 1024,
                         baseline_ingest_median_ms=round(statistics.median(baseline), 2),
                         mixed_ingest_median_ms=round(statistics.median(latencies), 2),
                         state_median_ms=round(statistics.median(reads), 2),
                         list_ms=round(list_ms, 2), deadline_to_inbox_ms=round(elapsed * 1000),
                         checks_per_sec=round(samples / elapsed, 2), signals_per_sec=round(monitors / seconds, 2),
                         missing_samples=3*count-recorded, missing_incidents=monitors-distinct,
                         duplicates=events-distinct, recovered=closed, notices=notices)
            print(json.dumps(stats), flush=True)
            if (events, closed, distinct, notices, recorded) != (monitors, monitors, monitors, 2*monitors, 3*count):
                raise AssertionError("missing or duplicate events")
    finally:
        proc.terminate()
        proc.wait(timeout=15)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    args = parser.parse_args()
    for servers, checks in [(10, 25), (50, 100), (100, 250)]:
        with tempfile.TemporaryDirectory() as directory:
            run(args.binary.resolve(), Path(directory), servers, checks)
