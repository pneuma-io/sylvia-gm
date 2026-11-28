"""The update-path proof: a profile made by a released Sylvia, opened by the frozen Python owner
and by the Rust owner, which must behave the same.

One command, from the repository root, with the snapshot's own interpreter (on Linux,
`.venv/bin/python`):

    .venv/Scripts/python.exe -B crates/sylvia-compare/update-path/generate_update_profiles.py \\
        --tag v0.4.1 --out <a folder outside the checkout>

`--tag` may be repeated (`--tag v0.4.0-alpha.1` makes a 0.4 profile the same way). The command
builds `sylvia-owner` and `sylvia-compare`, then, for each tag:
1. checks the tag out into `<out>/source-<tag>`, a detached worktree of this checkout (fetching
   the tag from `origin` first if it is missing);
2. records `setup.session.json` against that tag's own Python owner (this `.venv`, with the
   worktree's `src` first on `PYTHONPATH`), so the released code makes the profile: a played No
   Ruleset campaign with a finished and an interrupted narration, an archived and a trashed
   campaign, a guided draft mid-interview, a standalone Builder chat and a prepared start locked
   to SRD Lite;
3. keeps the profile's data folder as `<out>/<tag>/seed`, and stages a copy under the
   checkout's ignored `target/update-path/<tag>` (a session's `copy_from` reads checkout files);
4. writes `<out>/<tag>/update.session.json`: it seeds that profile, reads it back (indexes,
   package candidates, every campaign's snapshot, projection and history, the Retry offer),
   answers the draft's next question, saves fresh stand-in settings and plays one more
   narration on the played campaign;
5. records the reference from this checkout's frozen Python owner, checks Python against it
   again (it must reproduce itself), then checks the Rust owner against it.

It prints and writes `<out>/summary.json`: per tag, whether the setup ran, the seed's size, the
Python recheck's and the Rust check's exit codes (0 same, 1 different, 2 could not run) and the
Rust check's first lines. Every v0.4.1 profile holds the bundled packages its first launch
installs (SRD Lite, the SRD reference and Riichi: about 43 MB), and its stand-in credential is
protected for this account, so nothing under `<out>` is ever committed. Reference tooling only.
"""

from __future__ import annotations

import argparse
import json
import os
import shutil
import sqlite3
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPOSITORY = HERE.parents[2]
WINDOWS = os.name == "nt"
EXE = ".exe" if WINDOWS else ""
PYTHON = REPOSITORY / (".venv/Scripts/python.exe" if WINDOWS else ".venv/bin/python")
COMPARE = REPOSITORY / f"target/debug/sylvia-compare{EXE}"
RUST_OWNER = REPOSITORY / f"target/debug/sylvia-gm-owner{EXE}"
OWNER_ARGS = ["--arg", "-B", "--arg", "-m", "--arg", "sylvia_gm.interfaces.owner_process"]


def run(command: list[str], *, cwd: Path, env: dict[str, str] | None = None, check: bool = True) -> int:
    print("$", " ".join(command), flush=True)
    return subprocess.run(command, cwd=cwd, env={**os.environ, **(env or {})}, check=check).returncode


def worktree(out: Path, tag: str) -> Path:
    source = out / f"source-{tag}"
    if not source.exists():
        known = subprocess.run(["git", "rev-parse", "--verify", "--quiet", f"{tag}^{{commit}}"], cwd=REPOSITORY,
                               capture_output=True, check=False)
        if known.returncode != 0:
            run(["git", "fetch", "origin", "tag", tag, "--no-tags"], cwd=REPOSITORY)
        run(["git", "worktree", "add", "--detach", str(source), tag], cwd=REPOSITORY)
    return source


def record(session: Path, out: Path, *, cwd: Path, pythonpath: Path | None = None) -> int:
    env = ["--env", f"PYTHONPATH={pythonpath}"] if pythonpath else []
    if out.exists():
        shutil.rmtree(out)
    return run([str(COMPARE), "record", "--session", str(session), "--out", str(out), "--owner", str(PYTHON),
                *OWNER_ARGS, *env], cwd=cwd, check=False)


def replies(recording: Path) -> list[dict[str, object]]:
    return json.loads(recording.read_text(encoding="utf-8"))["steps"]


def stage_seed(work_data: Path, seed: Path, staged: Path) -> list[dict[str, object]]:
    """Keep the profile's data folder; return the `seed_files` entries that recreate it."""
    for folder in (seed, staged):
        if folder.exists():
            shutil.rmtree(folder)
    connection = sqlite3.connect(work_data / "authority.sqlite3")
    connection.execute("PRAGMA wal_checkpoint(TRUNCATE)")
    connection.close()
    entries: list[dict[str, object]] = []
    skipped = {"authority.sqlite3-shm", "authority.sqlite3-wal", "authority.sqlite3.authority-owner.owner.lock"}
    for path in sorted(work_data.rglob("*")):
        relative = path.relative_to(work_data).as_posix()
        if path.is_dir() or path.name in skipped or relative.startswith("diagnostics/"):
            continue
        for root in (seed, staged):
            (root / relative).parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(path, root / relative)
        entries.append({"path": f"data/{relative}",
                        "copy_from": (staged / relative).relative_to(REPOSITORY).as_posix()})
    return entries


def main() -> None:
    parser = argparse.ArgumentParser(description="The update-path proof; see the module documentation.")
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--tag", action="append", required=True)
    arguments = parser.parse_args()
    out: Path = arguments.out.resolve()
    if out.is_relative_to(REPOSITORY):
        raise SystemExit("--out must be outside the checkout")
    out.mkdir(parents=True, exist_ok=True)
    run(["cargo", "build", "-p", "sylvia-owner", "-p", "sylvia-compare"], cwd=REPOSITORY)
    summary: dict[str, object] = {}
    for tag in arguments.tag:
        source = worktree(out, tag)
        folder = out / tag
        folder.mkdir(exist_ok=True)
        if record(HERE / "setup.session.json", folder / "setup", cwd=source, pythonpath=source / "src") != 0:
            summary[tag] = {"setup": "failed: the released owner did not run the setup to the end"}
            continue
        steps = replies(folder / "setup" / "setup.recording.json")
        seed_files = stage_seed(folder / "setup" / "setup.work" / "data", folder / "seed",
                                REPOSITORY / "target" / "update-path" / tag)
        session = update_session(tag, steps, seed_files)
        session_path = folder / "update.session.json"
        session_path.write_text(json.dumps(session, indent=1) + "\n", encoding="utf-8")
        if record(session_path, folder / "reference", cwd=REPOSITORY) != 0:
            summary[tag] = {"setup": "ok", "reference": "failed: the frozen Python owner did not run it to the end"}
            continue
        recording = folder / "reference" / f"{session['name']}.recording.json"
        for stale in ("python-again", "rust"):
            if (folder / stale).exists():
                shutil.rmtree(folder / stale)
        again = run([str(COMPARE), "check", "--session", str(session_path), "--reference", str(recording),
                     "--work", str(folder / "python-again"), "--owner", str(PYTHON), *OWNER_ARGS],
                    cwd=REPOSITORY, check=False)
        rust = subprocess.run([str(COMPARE), "check", "--session", str(session_path), "--reference", str(recording),
                               "--work", str(folder / "rust"), "--owner", str(RUST_OWNER), "--limit", "40"],
                              cwd=REPOSITORY, capture_output=True, text=True, check=False)
        print(rust.stdout, rust.stderr, flush=True)
        seed_bytes = sum(path.stat().st_size for path in (folder / "seed").rglob("*") if path.is_file())
        summary[tag] = {"setup": "ok", "steps": len(session["steps"]), "seed_files": len(seed_files),
                        "seed_bytes": seed_bytes, "python_again": again, "rust": rust.returncode,
                        "rust_report": (rust.stdout + rust.stderr).splitlines()[:60]}
    (out / "summary.json").write_text(json.dumps(summary, indent=1) + "\n", encoding="utf-8")
    print(json.dumps({tag: {key: value for key, value in result.items() if key != "rust_report"}
                      if isinstance(result, dict) else result for tag, result in summary.items()}, indent=1))


def identities(setup_steps: list[dict[str, object]]) -> dict[str, dict[str, str]]:
    """The setup's campaigns, sessions and chat, from its own replies."""
    found: dict[str, dict[str, str]] = {}
    for step in setup_steps:
        method, params = step.get("method"), step.get("params") or {}
        reply = step.get("reply") or {}
        result = reply.get("result") if reply.get("ok") else None  # type: ignore[union-attr]
        if not isinstance(result, dict):
            continue
        if method == "create_guided_campaign_draft":
            key = str(params["operation_id"]).split("-")[1]  # type: ignore[index]
            found[key] = {"campaign": result["campaign_id"], "builder": result["builder_session_id"]}
        elif method == "finalize_campaign_construction":
            for entry in found.values():
                if entry["campaign"] == params["campaign_id"]:  # type: ignore[index]
                    entry["session"] = result["handoff"]["dm_session_id"]
        elif method == "create_builder_chat":
            found["chat"] = {"session": result["session"]["session_id"]}
        elif method == "start_ready_campaign":
            found["ready"] = {"campaign": result["campaign_id"], "session": result["dm_session_id"]}
    return found


def update_session(tag: str, setup_steps: list[dict[str, object]], seed_files: list[dict[str, object]]) -> dict[str, object]:
    ids = identities(setup_steps)
    storm, ready = ids["storm"], ids["ready"]

    def history(session: str) -> dict[str, object]:
        return {"method": "session_history_page", "params": {"session_id": session, "before_sequence": None, "limit": 50}}

    def projection(campaign: str) -> dict[str, object]:
        return {"method": "player_projection_page", "params": {"campaign_id": campaign, "after_sequence": 0, "load_id": None}}

    steps: list[dict[str, object]] = [
        {"method": "campaign_index"},
        {"method": "builder_chat_index"},
        {"method": "package_candidates"},
    ]
    for key in ("storm", "lantern", "ash", "ready"):
        steps.append({"method": "display_snapshot", "params": {"campaign_id": ids[key]["campaign"]}})
    steps += [
        projection(storm["campaign"]),
        history(storm["session"]),
        {"method": "retryable_interruption", "params": {"campaign_id": storm["campaign"], "failed_attempt_id": "attempt-update-2"},
         "save": {"storm_turn": "/result/turn_id"}},
        projection(ready["campaign"]),
        history(ready["session"]),
        history(ids["lantern"]["session"]),
        history(ids["chat"]["session"]),
        {"method": "advance_guided_campaign_draft", "params": {
            "operation_id": "update-harbour-name", "campaign_id": ids["harbour"]["campaign"],
            "builder_session_id": ids["harbour"]["builder"], "expected_construction_revision": 1,
            "current_step": "name", "visible_answer": "Harbour Lights", "answer": {"display_name": "Harbour Lights"}}},
        {"method": "save_provider_settings", "expect_ok": True, "params": {
            "provider_id": "standin", "preset_id": "custom", "display_name": "Stand-in", "base_url": "${standin_url}",
            "credential": "${standin_key}", "model_id": "${standin_model}", "model_name": "Stand-in Narrator",
            "context_window": 4000000, "max_output_tokens": 4096, "transport": "chat_completions"}},
        {"method": "submit_session_input", "timeout_s": 600, "params": {
            "session_id": storm["session"], "turn_id": "${storm_turn}", "attempt_id": "attempt-update-3",
            "message_id": "message-attempt-update-3", "user_text": "I step inside.", "ooc_text": None,
            "allow_public_web": False, "builder_start": False, "player_action_id": None, "automatic_response": False,
            "redirect_interruption_id": None, "campaign_ending_choice": None}},
        projection(storm["campaign"]),
        {"method": "campaign_index"},
        {"method": "shutdown"},
    ]
    return {
        "name": f"update-{tag}",
        "description": f"Open a profile made by Sylvia {tag} and read it back, then play on: every campaign, "
                       "chat, draft and Retry offer as the release left them.",
        "standin": True,
        "standin_narration": "journey",
        "summarise_tables": ["^package_", "^packages$"],
        "seed_files": seed_files,
        "steps": steps,
        "rules": {
            "ignore_keys": ["elapsed_ms", "quiet_ms", "activity_timing/revision"],
            "alias": [
                {"name": "inference", "pattern": "inference-[0-9a-f]{32}", "keys": ["message_id", "inference_id"]},
                {"name": "interruption",
                 "pattern": "^interruption-[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$",
                 "keys": ["interruption_id", "redirect_interruption_id"]},
            ],
            "scrub": [{"pattern": "data: [A-Za-z0-9+/=]{40,}", "with": "data: <protected credential>"}],
            "volatile_files": ["^diagnostics/"],
            "ignore_headers_row_8": ["User-Agent", "Accept-Encoding", "Connection", "X-Stainless-*"],
            "header_name_case_row_40": True,
        },
    }


if __name__ == "__main__":
    main()
