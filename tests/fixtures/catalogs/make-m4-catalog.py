#!/usr/bin/env python3
"""Writes `m4-catalog.sqlite3`: a catalog made by the imgstow server of M4
(commit 6b8407e, schema 0032, before accounts), for the upgrade test
`a_catalog_of_m4_is_taken_over` (M5 step 9).

Usage (standard library only):
    git worktree add /tmp/imgstow-m4 6b8407e
    CARGO_TARGET_DIR=/tmp/imgstow-m4-target cargo build -p imgstow-server --manifest-path /tmp/imgstow-m4/Cargo.toml
    python3 tests/fixtures/catalogs/make-m4-catalog.py /tmp/imgstow-m4-target/debug/imgstow-server

The old server catalogs three generated fixture photos under
/tmp/imgstow-m4-fixture/media and gets a library with ratings, a flag, a
favourite, tags and an album, through its HTTP API with a random access
key that is not kept. The catalog is then compacted with `VACUUM INTO`.
"""

import json
import secrets
import shutil
import signal
import sqlite3
import subprocess
import sys
import time
import urllib.request
from pathlib import Path

HERE = Path(__file__).resolve().parent
FIXTURES = HERE.parent / "media"
ROOT = Path("/tmp/imgstow-m4-fixture")
PHOTOS = ["exif-full-rot6.jpg", "exif-south-west.jpg", "iptc-latin1.jpg"]


def main() -> None:
    binary = sys.argv[1]
    shutil.rmtree(ROOT, ignore_errors=True)
    media = ROOT / "media" / "2024"
    media.mkdir(parents=True)
    for name in PHOTOS:
        shutil.copy(FIXTURES / name, media / name)
    data = ROOT / "data"
    key = secrets.token_hex(32)
    server = subprocess.Popen(
        [binary, "--bind", "127.0.0.1:0", "--data-dir", str(data), "--media-root", str(ROOT / "media")],
        env={"IMGSTOW_ACCESS_KEY": key, "RUST_LOG": "warn", "PATH": "/usr/bin:/bin"},
        stdout=subprocess.PIPE,
        text=True,
    )
    try:
        base = None
        for line in server.stdout:
            if "listening on " in line:
                base = line.rsplit("listening on ", 1)[1].strip()
                break
        assert base, "the server did not start"
        cookie = sign_in(base, key)

        def call(method: str, path: str, body=None):
            return request(base, method, path, body, cookie)

        library = call("POST", "/api/v1/libraries", {"name": "Family"})["id"]
        folder = call("POST", f"/api/v1/libraries/{library}/folders", {"path": str(ROOT / "media")})["id"]
        job = call("POST", f"/api/v1/folders/{folder}/scans")["id"]
        for _ in range(600):
            state = call("GET", f"/api/v1/jobs/{job}")
            if state["status"] != "running":
                break
            time.sleep(0.1)
        assert state["status"] == "succeeded", state
        items = call("GET", f"/api/v1/libraries/{library}/assets")["items"]
        assert len(items) == 3, items
        items.sort(key=lambda item: item["file_name"] if "file_name" in item else item["id"])
        first, second = items[0], items[1]

        def change(item, body):
            body["items"] = [{"id": item["id"], "revision": item["revision"]}]
            result = call("POST", f"/api/v1/libraries/{library}/assets/changes", body)
            assert not result["conflicts"], result

        change(first, {"rating": 4, "flag": "pick", "add_tags": ["Holiday / Lake"]})
        change(second, {"favorite": True, "add_tags": ["Family"]})
        album = call("POST", f"/api/v1/libraries/{library}/albums", {"name": "Best of", "kind": "album"})["id"]
        call("POST", f"/api/v1/albums/{album}/items", {"add": [first["id"], second["id"]]})
    finally:
        server.send_signal(signal.SIGTERM)
        server.wait(timeout=30)

    target = HERE / "m4-catalog.sqlite3"
    target.unlink(missing_ok=True)
    with sqlite3.connect(data / "catalog.sqlite3") as db:
        db.execute("VACUUM INTO ?", (str(target),))
    print(f"wrote {target}")


def sign_in(base: str, key: str) -> str:
    req = urllib.request.Request(
        base + "/api/v1/session",
        data=json.dumps({"access_key": key}).encode(),
        method="POST",
        headers={"Content-Type": "application/json", "Origin": base, "X-Imgstow-Request": "1"},
    )
    with urllib.request.urlopen(req) as reply:
        return reply.headers["Set-Cookie"].split(";")[0]


def request(base: str, method: str, path: str, body, cookie: str):
    headers = {"Origin": base, "X-Imgstow-Request": "1", "Cookie": cookie}
    data = None
    if body is not None:
        data = json.dumps(body).encode()
        headers["Content-Type"] = "application/json"
    req = urllib.request.Request(base + path, data=data, method=method, headers=headers)
    with urllib.request.urlopen(req) as reply:
        raw = reply.read()
        return json.loads(raw) if raw else None


if __name__ == "__main__":
    main()
