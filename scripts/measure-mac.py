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


def sample(lib, discord, rows):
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
    return next(k for k in data if k[0] == app), data


def snapshot(lib, targets):
    output = subprocess.check_output(["ps", "-A", "-o", "pid=,time=,comm="], text=True)
    rows = [line.split(None, 2) for line in output.splitlines()]
    return [sample(lib, discord, rows) for discord in targets]


def report(samples, elapsed, discord):
    groups = {"Zitter": ["Zitter"], "WebKit only": ["WebKit"],
              "With WebKit": ["Zitter", "WebKit"]}
    if discord:
        groups = {"Discord": ["Discord"]}
    for label, names in groups.items():
        keys = [{k for k in s if k[2] in names} for s in samples]
        memory = [sum(s[k][1] for k in ks) for s, ks in zip(samples, keys)]
        counts = list(map(len, keys))
        processes = str(min(counts)) if min(counts) == max(counts) else f"{min(counts)}–{max(counts)}"
        # Footprints are independent snapshots. CPU deltas need the same
        # processes throughout, including helpers between the endpoints.
        cpu_text = "CPU unavailable (processes changed)"
        if all(ks == keys[0] for ks in keys):
            cpu = sum(samples[-1][k][0] - samples[0][k][0] for k in keys[0])
            cpu_text = f"{cpu:.2f} CPU seconds, {100 * cpu / elapsed:.3f}% of one core"
        print(f"{processes} processes · {label}: {cpu_text}, "
              f"{statistics.median(memory):.1f} MiB median, {max(memory):.1f} MiB sampled peak")


def main():
    if sys.platform != "darwin":
        sys.exit("This measurement requires macOS.")
    lib = ctypes.CDLL(None)
    if not hasattr(lib, "responsibility_get_pid_responsible_for_pid"):
        sys.exit("This macOS version lacks process attribution.")
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--discord", action="store_true", help="Measure Discord only.")
    mode.add_argument("--compare", action="store_true", help="Measure both apps in the same minute.")
    args = parser.parse_args()
    targets = [False, True] if args.compare else [args.discord]
    start = time.monotonic()
    first = snapshot(lib, targets)
    samples = [[data] for _, data in first]
    for i in range(1, 61):
        time.sleep(max(0, start + i - time.monotonic()))
        for index, (app, data) in enumerate(snapshot(lib, targets)):
            if app != first[index][0]:
                sys.exit(f"App restarted at {i}s. Retry after the session settles.")
            samples[index].append(data)
    elapsed = time.monotonic() - start
    print(f"{elapsed:.2f} seconds")
    for series, discord in zip(samples, targets):
        report(series, elapsed, discord)


if __name__ == "__main__":
    main()
