"""tests/weekend_candidate_lite.cjs against the Rust host, local and private HTTPS.

Lane 1 test audit, gap AH (`docs/rust-port/test-audit/lane-1.md`). Run from the repository root
after `cargo build -p sylvia-owner` (sylvia-gm.exe and sylvia-gm-owner.exe) and `npm ci` in
`tests/`, with a scratch folder outside the repository:

    .venv/Scripts/python.exe -B docs/rust-port/test-audit/run_weekend_candidate_rust.py <scratch folder>

Seeds the data folder exactly as tests/test_weekend_candidate.py does (Python's `seed`), starts the
Rust `sylvia-gm --webui` on it, and runs the Node journey with the environment that test gives it.
"""

import os
import socket
import subprocess
import sys
import time
import urllib.request
from pathlib import Path

ROOT = Path.cwd()
sys.path.insert(0, str(ROOT / "src"))
sys.path.insert(0, str(ROOT))
from tests.test_weekend_candidate import KEY, ORIGIN, seed  # noqa: E402

scratch = Path(sys.argv[1]).resolve()
exe = ROOT / "target" / "debug" / ("sylvia-gm.exe" if os.name == "nt" else "sylvia-gm")
results = {}
for private in (False, True):
    label = "private" if private else "local"
    folder = scratch / label
    folder.mkdir(parents=True, exist_ok=True)
    data = folder / "data"
    identity = seed(data)
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        port = probe.getsockname()[1]
    backend = f"http://127.0.0.1:{port}"
    command = [str(exe), "--webui", "--data-root", str(data), "--port", str(port)]
    if private:
        key = folder / "selected-synthetic-key.txt"
        key.write_text(KEY)
        command += ["--webui-remote-origin", ORIGIN, "--webui-access-key-file", str(key)]
    env = {**os.environ, "SYLVIA_GM_TEST_FULL_AUDIT": "1"}
    log = (folder / "host.log").open("wb")
    host = subprocess.Popen(command, stdout=log, stderr=subprocess.STDOUT, env=env)
    try:
        for _ in range(120):
            try:
                urllib.request.urlopen(backend + "/", timeout=1)
                break
            except Exception as error:  # noqa: BLE001 - not up yet, or an expected refusal page
                if getattr(error, "code", None):
                    break
                time.sleep(0.5)
        journey = subprocess.run(
            ["node", "--test", "tests/weekend_candidate_lite.cjs"],
            env={**env, "SYLVIA_TEST_WEBUI_BACKEND": backend, "SYLVIA_TEST_WEBUI_ORIGIN": ORIGIN if private else backend,
                 "SYLVIA_TEST_WEBUI_PRIVATE": str(int(private)),
                 "SYLVIA_WEBUI_QA_OUTPUT": str(folder / "browser-screenshots")},
            capture_output=True, text=True, timeout=900)
        (folder / "journey.log").write_text(journey.stdout + journey.stderr, encoding="utf-8")
        results[label] = journey.returncode
        tail = [line for line in journey.stdout.splitlines() if line.startswith(("# pass", "# fail", "# tests", "ok", "not ok"))]
        print(label, "exit", journey.returncode, *tail, sep="\n  ")
    finally:
        host.terminate()
        try:
            host.wait(timeout=20)
        except subprocess.TimeoutExpired:
            host.kill()
        log.close()
print(results)
sys.exit(0 if all(code == 0 for code in results.values()) else 1)
