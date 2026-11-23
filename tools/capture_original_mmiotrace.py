#!/usr/bin/env python3
"""Record every BAR access the original driver makes to one GPU.

Original-driver observation only. The kernel's mmiotrace tracer records MMIO
on mappings created while it is active, so this script enables the tracer,
rebinds one idle GPU to the original `nvidia` driver so that its registers are
mapped again, runs the native CUDA workload on that GPU, and stops the tracer.
The replacement driver is never loaded.

System-wide effect: while mmiotrace is active the kernel takes every CPU but
one offline, and brings them back when the tracer is turned off. The traced
accesses are slow. Nothing else should be running on the machine.

Requires sudo and --confirm repeating the PCI function.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import threading
import time

ROOT = Path(__file__).resolve().parents[1]
TRACING = Path("/sys/kernel/tracing")
ORIGINAL = Path("/sys/bus/pci/drivers/nvidia")
parser = argparse.ArgumentParser(description=__doc__,
                                 formatter_class=argparse.RawTextHelpFormatter)
parser.add_argument("--pci", required=True)
parser.add_argument("--confirm", required=True)
parser.add_argument("--label", required=True)
parser.add_argument("--buffer-mib", type=int, default=1024)
arguments = parser.parse_args()
if os.geteuid() != 0:
    raise SystemExit("run with sudo")
if not re.fullmatch(r"[0-9a-f]{4}:[0-9a-f]{2}:[0-9a-f]{2}\.[0-7]", arguments.pci):
    parser.error("a lowercase domain:bus:device.function is required")
if arguments.confirm != arguments.pci:
    parser.error("--confirm must repeat --pci")
if not re.fullmatch(r"[A-Za-z0-9_-]+", arguments.label):
    parser.error("label must contain only letters, digits, underscores or hyphens")
if Path("/sys/module/nvidia_rs").exists():
    raise SystemExit("nvidia_rs is loaded; this capture is for the original driver only")
bdf = arguments.pci
device = Path("/sys/bus/pci/devices") / bdf
out = ROOT / "reports" / f"original-mmiotrace-{arguments.label}"
out.mkdir(parents=True, exist_ok=True)
trace_path = out / "mmiotrace.txt"


def write(path, text):
    with open(path, "w") as handle:
        handle.write(text)


def driver():
    link = device / "driver"
    return link.resolve().name if link.exists() else None


def online_cpus():
    return Path("/sys/devices/system/cpu/online").read_text().strip()


def smi_index():
    rows = subprocess.run(["nvidia-smi", "--query-gpu=index,pci.bus_id,memory.used",
                           "--format=csv,noheader,nounits"], capture_output=True, text=True,
                          timeout=120).stdout.splitlines()
    for row in rows:
        index, bus, used = (field.strip() for field in row.split(","))
        if bus.lower().endswith(bdf):
            return int(index), int(used)
    raise SystemExit(f"nvidia-smi does not list {bdf}")


def mark(text):
    write(TRACING / "trace_marker", text + "\n")


if driver() != "nvidia":
    raise SystemExit(f"{bdf} is bound to {driver()}, not the original driver")
index, used = smi_index()
busy = subprocess.run(["nvidia-smi", "--query-compute-apps=pid", "--format=csv,noheader"],
                      capture_output=True, text=True, timeout=120).stdout.strip()
if used != 0 or busy:
    raise SystemExit("a GPU is in use; refusing to offline CPUs under running work")
uuid = subprocess.run(["nvidia-smi", "-i", str(index), "--query-gpu=uuid", "--format=csv,noheader"],
                      capture_output=True, text=True, timeout=120).stdout.strip()
report = {"label": arguments.label, "pci": bdf, "gpu_uuid": uuid, "kernel": os.uname().release,
          "evidence_category": "original-driver observation",
          "original_version": Path("/proc/driver/nvidia/version").read_text(),
          "cpus_online_before": online_cpus(), "steps": []}
stop = threading.Event()
copied = [0]


def drain():
    with open(TRACING / "trace_pipe", "rb", buffering=0) as pipe, open(trace_path, "wb") as sink:
        os.set_blocking(pipe.fileno(), False)
        while True:
            try:
                chunk = pipe.read(1 << 20)
            except BlockingIOError:
                chunk = None
            if chunk:
                sink.write(chunk)
                copied[0] += len(chunk)
            elif stop.is_set():
                break
            else:
                time.sleep(0.05)


failure = None
reader = None
tracing = False
try:
    write(TRACING / "buffer_size_kb", str(arguments.buffer_mib * 1024))
    write(TRACING / "current_tracer", "mmiotrace")
    tracing = True
    report["cpus_online_during"] = online_cpus()
    reader = threading.Thread(target=drain, daemon=True)
    reader.start()
    mark(f"nv_rs unbind {bdf}")
    write(ORIGINAL / "unbind", bdf)
    mark(f"nv_rs bind {bdf}")
    write(ORIGINAL / "bind", bdf)
    if driver() != "nvidia":
        raise RuntimeError("the GPU did not rebind to the original driver")
    mark("nv_rs workload start")
    workload = ROOT / "target/hardware-hello"
    started = time.time()
    result = subprocess.run([str(workload / "native-hello"),
                             str(workload / "native_hello.sm70.cubin"), bdf, str(0x12F04321)],
                            capture_output=True, text=True, timeout=3600)
    mark("nv_rs workload end")
    report["workload"] = {"exit_code": result.returncode, "seconds": round(time.time() - started, 1),
                          "stdout": result.stdout[-4000:], "stderr": result.stderr[-4000:]}
    if result.returncode != 0 or json.loads(result.stdout).get("verified_words") != 64:
        raise RuntimeError("the native workload failed under tracing")
    # Let the driver finish its last-close teardown before the tracer stops.
    time.sleep(5)
    mark("nv_rs capture end")
except Exception as error:  # the tracer must still be turned off
    failure = str(error)
finally:
    if tracing:
        time.sleep(1)
        stop.set()
        if reader:
            reader.join(timeout=120)
        write(TRACING / "current_tracer", "nop")
report["cpus_online_after"] = online_cpus()
report["driver_final"] = driver()
report["trace_bytes"] = copied[0]
if trace_path.exists():
    digest = hashlib.sha256()
    lines = maps = 0
    with trace_path.open("rb") as handle:
        for line in handle:
            digest.update(line)
            lines += 1
            maps += line.startswith(b"MAP ")
    report.update(trace_sha256=digest.hexdigest(), trace_lines=lines, map_records=maps)
report["error"] = failure
report["passed"] = (failure is None and report["driver_final"] == "nvidia"
                    and report["cpus_online_after"] == report["cpus_online_before"]
                    and report.get("map_records", 0) > 0)
(out / "capture.json").write_text(json.dumps(report, indent=2) + "\n")
print(json.dumps({key: report.get(key) for key in (
    "passed", "error", "trace_lines", "map_records", "trace_bytes", "cpus_online_during",
    "cpus_online_after", "driver_final")}, indent=2))
raise SystemExit(0 if report["passed"] else 1)
