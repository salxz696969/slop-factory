#!/usr/bin/env python3
"""Keep git-checked-out file timestamps stable across CI cache restores.

`actions/checkout` gives every file a fresh mtime, which makes Cargo recompile
unchanged path dependencies (`patched/epaint`, `patched/egui_glow`, `rust`,
`webview`, `counters`) even when their build outputs were restored from cache.

Usage:
  ci-mtimes.py restore <target-dir>  # run after cache restore, before Cargo
  ci-mtimes.py stamp <target-dir>    # run after Cargo finishes, before cache save
"""

import hashlib
import json
import os
import subprocess
import sys
import time


def manifest_for(target_dir: str) -> str:
    return os.path.join(target_dir, ".ci-file-mtimes.json")


def restore(target_dir: str) -> None:
    os.makedirs(target_dir, exist_ok=True)
    manifest_path = manifest_for(target_dir)

    old_build_end = 0
    old_files: dict[str, list] = {}
    if os.path.exists(manifest_path):
        try:
            with open(manifest_path, "r", encoding="utf-8") as handle:
                data = json.load(handle)
            old_build_end = int(data.get("build_end", 0))
            old_files = data.get("files", {})
        except Exception:
            old_build_end = 0
            old_files = {}

    tracked = subprocess.check_output(
        ["git", "ls-files", "-z", "--", "rust", "rust-ui", "assets"]
    ).split(b"\0")

    now_sec = int(time.time())
    dirty_sec = max(now_sec - 2, old_build_end + 2) if old_build_end > 0 else now_sec - 2

    new_files: dict[str, list] = {}
    fresh = 0
    changed = 0
    for raw in tracked:
        if not raw:
            continue
        path = raw.decode("utf-8")
        if not os.path.isfile(path):
            continue
        with open(path, "rb") as handle:
            digest = hashlib.sha256(handle.read()).hexdigest()
        prev = old_files.get(path)
        if prev and len(prev) == 2 and prev[0] == digest:
            mtime_sec = int(prev[1])
            fresh += 1
        else:
            mtime_sec = dirty_sec
            changed += 1
        os.utime(path, (mtime_sec, mtime_sec))
        new_files[path] = [digest, mtime_sec]

    # Ensure Cargo runs strictly after `dirty_sec` (even with 1-second tar resolution).
    wait_until = dirty_sec + 2
    remaining = wait_until - time.time()
    if remaining > 0:
        time.sleep(remaining)

    with open(manifest_path, "w", encoding="utf-8") as handle:
        json.dump({"build_end": int(time.time()), "files": new_files}, handle)

    print(f"Restored mtimes in {target_dir}: {fresh} fresh, {changed} changed.")


def stamp(target_dir: str) -> None:
    manifest_path = manifest_for(target_dir)
    if not os.path.exists(manifest_path):
        return
    with open(manifest_path, "r", encoding="utf-8") as handle:
        data = json.load(handle)
    data["build_end"] = int(time.time())
    with open(manifest_path, "w", encoding="utf-8") as handle:
        json.dump(data, handle)


def main() -> None:
    if len(sys.argv) != 3 or sys.argv[1] not in ("restore", "stamp"):
        raise SystemExit("Usage: ci-mtimes.py <restore|stamp> <target-dir>")
    mode, target_dir = sys.argv[1], sys.argv[2]
    if mode == "restore":
        restore(target_dir)
    else:
        stamp(target_dir)


if __name__ == "__main__":
    main()
