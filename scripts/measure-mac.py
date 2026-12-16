"""Measure Zitter or Discord with its helper processes on macOS."""

import argparse
import ctypes
import statistics
import subprocess
import sys
import time
from pathlib import Path


class Usage(ctypes.Structure):
    # macOS sys/resource.h, rusage_info_v0
    _fields_ = [("uuid", ctypes.c_uint8 * 16)] + [
        (name, ctypes.c_uint64) for name in
        "user system idle interrupts pageins wired resident footprint start exit".split()
    ]


def cpu_seconds(value):
    result = 0
    for part in value.split(":"):
        result = result * 60 + float(part)
    return result


def sample(lib, discord):
    output = subprocess.check_output(["ps", "-A", "-o", "pid=,time=,comm="], text=True)
    rows = [line.split(None, 2) for line in output.splitlines()]
    executable = "/Discord.app/Contents/MacOS/Discord" if discord else "/Zitter.app/Contents/MacOS/zitter"
    apps = [(int(pid), path) for pid, _, path in rows if path.endswith(executable)]
    if len(apps) != 1:
        name = "Discord" if discord else "Zitter"
        sys.exit(f"Please run exactly one copy of {name}.app.")
    app, executable_path = apps[0]
    bundle = str(Path(executable_path).parent.parent) + "/"
    data = {}
    for pid, cpu, path in rows:
        pid = int(pid)
        if discord:
            if not path.startswith(bundle):
                continue
            group = "Discord"
        elif pid == app:
            group = "Zitter"
        elif (Path(path).name.startswith("com.apple.WebKit.")
              and lib.responsibility_get_pid_responsible_for_pid(pid) == app):
            group = "WebKit"
        else:
            continue
        usage = Usage()
        if lib.proc_pid_rusage(pid, 0, ctypes.byref(usage)):
            sys.exit("Unable to read a process. Retry with a stable session.")
        data[(pid, usage.start, group)] = (cpu_seconds(cpu), usage.footprint / 2**20)
    return app, data


def main():
    if sys.platform != "darwin":
        sys.exit("This measurement requires macOS.")
    lib = ctypes.CDLL(None)
    if not hasattr(lib, "responsibility_get_pid_responsible_for_pid"):
        sys.exit("This macOS version lacks process attribution.")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--discord", action="store_true",
                        help="Measure the running Discord app and its bundled processes.")
    discord = parser.parse_args().discord
    start = time.monotonic()
    app, first = sample(lib, discord)
    samples = [first]
    for i in range(1, 61):
        time.sleep(max(0, start + i - time.monotonic()))
        current, last = sample(lib, discord)
        if current != app or first.keys() != last.keys():
            changed = sorted({k[2] for k in first.keys() ^ last.keys()})
            sys.exit(f"Process set changed at {i}s ({changed}). Retry after the session settles.")
        samples.append(last)
    elapsed = time.monotonic() - start
    print(f"{elapsed:.2f} seconds")
    groups = {"Zitter": ["Zitter"], "WebKit only": ["WebKit"],
              "With WebKit": ["Zitter", "WebKit"]}
    if discord:
        groups = {"Discord": ["Discord"]}
    for label, names in groups.items():
        keys = [k for k in first if k[2] in names]
        print(f"{len(keys)} processes", end=" · ")
        cpu = sum(last[k][0] - first[k][0] for k in keys)
        memory = [sum(s[k][1] for k in keys) for s in samples]
        print(f"{label}: {cpu:.2f} CPU seconds, {100 * cpu / elapsed:.3f}% of one core, "
              f"{statistics.median(memory):.1f} MiB median, {max(memory):.1f} MiB sampled peak")


if __name__ == "__main__":
    main()
