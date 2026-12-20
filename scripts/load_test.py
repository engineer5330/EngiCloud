"""Loopback-only Core benchmark. Uses disposable WAL databases and synthetic traffic."""
from concurrent.futures import ThreadPoolExecutor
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

ROOT = Path(__file__).resolve().parents[1]
BASE = dict(os="Linux", arch="x86_64", model="test", cores=4, frequency=2.3,
            ram=8, capacity=100, ip="192.0.2.1", uptime=100000, cpu=14, memory=40,
            disk=50, load=1, swap=0, read=2, write=1, rx=1, tx=1, rxBytes=0, txBytes=0,
            system=dict(hostname="load", kernel="Linux", virtualization="KVM", swap=1,
                        agent="0.2.0", zone="UTC"), interfaces=[], drives=[])


def extended(base):
    data = dict(base, sampledAt=int(time.time() * 1000), protocol=2, bootId="test",
                system=dict(base["system"], agent="0.3.1"),
                extra=dict(cpuUser=8, cpuSystem=6, cpuSteal=0, cpuIdle=86, cpuIoWait=0,
                           ramTotal=8, ramUsed=3.2, ramFree=2.5, ramCached=1.3, ramAvailable=4.8,
                           ramBuffers=1, load1=1, load5=.95, load15=1.04, swapTotal=1,
                           swapUsed=0, swapFree=1, swapIn=0, swapOut=0, tcpTotal=21,
                           tcpEstablished=17, tcpListen=4, tcpTimeWait=0, tcpCloseWait=0,
                           tcpSynSent=0, tcpSynReceived=0, psiCpu=.1, psiMemory=.12, psiIo=.5, oom=0),
                drives=[dict(name="vda1", mount="/", fs="ext4", capacity=100, used=50, read=2,
                             write=1, iops=13, inodesTotal=100000, inodesUsed=1000, inodesFree=99000)],
                interfaces=[dict(name="eth0", ip=base["ip"], connections=21, errors=0, dropped=0,
                                 ifIndex=2, counted=True, rx=1, tx=1, rxBytes=base["rxBytes"],
                                 txBytes=base["txBytes"])])
    return data


def history_bench(db, first, request, session, devices, proc):
    # Same 30-day legacy history for both revisions, one one-sample peak.
    end = int(time.time() * 1000)
    step = 2700000 if devices else 5000
    count = 30 * 86400000 // step
    db.execute("UPDATE servers SET since=? WHERE id=?", (end - count * step, first))
    db.execute("""WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<?)
        INSERT INTO samples SELECT ?,?-i*?,CASE WHEN i=? THEN 99 ELSE 14 END,
         40,50,1,1,2,1,1,0 FROM n""", (count, first, end, step, 120 if devices else 12000))
    if devices:
        # Stress device cardinality independently of the number of samples.
        sample = {f"net:eth{index}:{field}": index for index in range(256)
                  for field in ("rx", "tx", "rxBytes", "txBytes", "errors", "dropped")}
        db.execute("INSERT INTO measurements SELECT server,time,? FROM samples WHERE server=?",
                   (json.dumps(sample), first))
    db.commit()
    modern = db.execute("PRAGMA user_version").fetchone()[0] == 31
    began = time.monotonic()
    if modern:
        while db.execute("SELECT count(*) FROM pending_rollups WHERE time<=?",
                         (end-2700000,)).fetchone()[0]:
            if time.monotonic() - began > 600:
                raise TimeoutError("aggregation stalled")
            time.sleep(.25)
    preparation = time.monotonic() - began
    times = []
    selector = "&resource=net:eth255" if devices else ""
    for _ in range(3 if devices else 5):
        start = time.monotonic()
        result = request(f"history?range=30d&id={first}{selector}", key=session)[0]
        times.append((time.monotonic()-start)*1000)
    peak = result.get("stats", {}).get("cpu", {}).get("max")
    if modern and peak != 99:
        raise AssertionError("missing CPU peak")
    if devices and (len(result['resources']) != 256 or result['stats']['net:eth255:rx']['max'] != 255
                    or 'net:eth254:rx' in result['stats']):
        raise AssertionError("device selection")
    rss = int(Path(f"/proc/{proc.pid}/status").read_text().split('VmHWM:')[1].split()[0])
    return dict(rows=count, peak_mib=round(rss/1024, 2), rollup_seconds=round(preparation, 1), points=len(result["points"]),
                history_median_ms=round(statistics.median(times), 1), peak=peak,
                max_bucket_mean=max(x["cpu"] for x in result["points"]))


def offline_agent(binary, key, session, first, request):
    """Collect real procfs data against a refused loopback connection, restart,
    then exercise the Core HTTP handlers with the exact saved samples.
    The driver submits the packets. No change to the service TLS policy.
    """
    with tempfile.TemporaryDirectory() as directory, socket.socket() as offline:
        root = Path(directory)
        secret_file = root / "key"
        secret_file.touch(mode=0o600)
        secret_file.write_text(key)
        offline.bind(("127.0.0.1", 0))  # Reserve the port without listening.
        url = f"https://127.0.0.1:{offline.getsockname()[1]}/api/v1"
        env = dict(CREDENTIALS_DIRECTORY=directory, STATE_DIRECTORY=directory)
        for expected in (2, 4):
            child = subprocess.Popen([binary.resolve(), "run", url], env=env,
                                     stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            try:
                deadline = time.monotonic() + 25
                while len(list((root / "queue").glob("*.json"))) < expected:
                    if time.monotonic() > deadline or child.poll() is not None:
                        raise RuntimeError("agent did not persist reports")
                    time.sleep(.1)
            finally:
                child.terminate()
                child.wait(timeout=10)
        paths = sorted((root / "queue").glob("*.json"))
        if any(p.stat().st_mode & 0o077 for p in paths):
            raise RuntimeError("queue permissions")
        saved = [json.loads(p.read_bytes()) for p in paths]
        times = [r["sampledAt"] for r in saved]
        if len(saved) != 4 or times != sorted(set(times)):
            raise RuntimeError("missing or repeated timestamps")
        request("agent/report", saved[-1], key, True)
        for _ in range(2):
            request("agent/batch", dict(samples=saved[-2::-1]), key, True)
        state = request("state", key=session)["metrics"][0]
        history = request("history?range=live&resource=host&id=" + first, key=session)[0]
        if state["time"] != times[-1] or "ramTotal" not in history["stats"]:
            raise RuntimeError("live data or detailed history missing")
        return times


def bench(binary, count, rounds, data, panel, history, v2, devices, agent):
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    env = {k: v for k, v in os.environ.items() if not k.startswith("ENGICLOUD_")}
    env.update(ENGICLOUD_DATA=str(data), ENGICLOUD_INSTALLER=str(ROOT / 'agent/install.sh'),
               ENGICLOUD_BIND=f"127.0.0.1:{port}")
    proc = subprocess.Popen([binary], env=env)
    try:
        def request(path, payload=None, key="", agent=False):
            client = http.client.HTTPConnection("127.0.0.1", port, timeout=20)
            try:
                headers = {"Content-Type": "application/json",
                           "X-EngiCloud-Agent" if agent else "X-EngiCloud-Session": key}
                client.request("GET" if payload is None else "POST", "/api/v1/" + path,
                               None if payload is None else json.dumps(payload), headers)
                res = client.getresponse()
                result = res.read()
                if res.status not in (200, 204):
                    raise RuntimeError(path, res.status)
                return json.loads(result) if result else None
            finally:
                client.close()

        for _ in range(100):
            try:
                request("session")
                break
            except OSError:
                time.sleep(.05)
        session = request("login", dict(email="bench@example.org", password=secrets.token_hex(16),
                                        code=(data / "setup-code").read_text().strip()))["session"]
        keys = []
        for i in range(count):
            invite = request("enrollments", dict(name=f"host-{i}", city="Test", country="GB"), session)
            keys.append(request("agent/enroll", extended(BASE) if v2 else BASE, invite["token"], True)["key"])
        first = request("state", key=session)["servers"][0]["id"]
        db = sqlite3.connect(data / "core.sqlite3")
        if agent:
            try:
                times = offline_agent(agent, keys[0], session, first, request)
                rows = db.execute("SELECT time FROM measurements ORDER BY time").fetchall()
                if [r[0] for r in rows] != times:
                    raise RuntimeError("duplicate or missing measurements")
                return dict(restarts=1, samples=len(rows), batches=2, lost=0, duplicates=0)
            finally:
                db.close()
        if history or devices:
            try:
                return history_bench(db, first, request, session, devices, proc)
            finally:
                db.close()
        latency, chart, writes = [], [], []
        failures = 0

        def ticks():
            stat = Path(f"/proc/{proc.pid}/stat").read_text().split()
            return (int(stat[13]) + int(stat[14])) / os.sysconf("SC_CLK_TCK")

        def send(key):
            try:
                request("agent/report", payload, key, True)
                return 0
            except (OSError, RuntimeError, http.client.HTTPException):
                return 1

        with ThreadPoolExecutor(16) as pool:
            start, cpu = time.monotonic(), ticks()
            for r in range(1, rounds + 1):
                time.sleep(max(0, start + r * 5 - time.monotonic()))
                payload = dict(BASE, uptime=100000 + r * 5000, rxBytes=r * 5000000, txBytes=r * 5000000)
                if v2:
                    payload = extended(payload)
                before = time.monotonic()
                batch = list(pool.map(send, keys))
                writes.append((count - sum(batch)) / (time.monotonic() - before))
                failures += sum(batch)
                for path, dest in [("state", latency), (f"history?range=30d&id={first}", chart)]:
                    before = time.monotonic()
                    try:
                        request(path, key=session)
                    except (OSError, RuntimeError, http.client.HTTPException):
                        failures += 1
                    dest.append(1000 * (time.monotonic() - before))
        cpu_pct = 100 * (ticks() - cpu) / (time.monotonic() - start)
        rss = int(Path(f"/proc/{proc.pid}/status").read_text().split('VmHWM:')[1].split()[0])
        recorded = db.execute("SELECT COUNT(*) FROM samples").fetchone()[0] - count
        logical = db.execute("SELECT page_count*page_size FROM pragma_page_count,pragma_page_size").fetchone()[0]
        db.close()
        render_ms = None
        if panel:
            render_ms = int(subprocess.check_output(
                ["node", ROOT / "scripts/load_chart.mjs"],
                input=json.dumps(dict(session=session, id=first, port=port, dist=str(panel.resolve()))),
                text=True, timeout=120))
        return dict(nodes=count, render_ms=render_ms, rounds=rounds, cpu_pct=round(cpu_pct, 2), peak_mib=round(rss/1024, 2),
                    db_kib=logical//1024, burst_per_sec=round(statistics.mean(writes), 1),
                    state_ms=round(statistics.mean(latency), 2), history_ms=round(statistics.mean(chart), 2),
                    errors=failures, lost=count * rounds - recorded)
    finally:
        proc.terminate()
        proc.wait(timeout=10)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('binary', type=Path)
    parser.add_argument('--rounds', type=int, default=6)
    parser.add_argument('--panel', type=Path, help='production VITE_DATA_SOURCE=api build directory')
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument('--history', action='store_true', help='one month of 5s measurements')
    mode.add_argument('--v2', action='store_true', help='send detailed protocol 2 metrics')
    mode.add_argument('--devices', action='store_true', help='30 days of 256 interface rollups')
    mode.add_argument('--agent', type=Path, help='exercise Linux Agent offline queue and Core replay')
    args = parser.parse_args()
    if args.rounds < 1:
        parser.error('at least one round is required')
    for n in ((1,) if args.history or args.devices or args.agent else (10, 50, 100)):
        with tempfile.TemporaryDirectory() as tmp:
            print(json.dumps(bench(args.binary.resolve(), n, args.rounds, Path(tmp), args.panel, args.history, args.v2, args.devices, args.agent)), flush=True)
