"""Generate reference vectors for sylvia_owner::desktop_update's update preparation.

Run with the snapshot's own Windows interpreter, from the repository root:

    .venv/Scripts/python.exe -I crates/sylvia-owner/tests/vectors/generate_preparation_vectors.py

Each scenario is a real portable copy in a temporary folder: the running 0.4.1 copy with its
hash manifest, its isolated data (a small SQLite database and settings), and a retained
verified 0.4.2 download (a signed manifest and a ZIP artifact). The scenario's file tree is
written into the vectors, so the Rust test rebuilds the same bytes. Then a list of steps
drives Python's PreparedUpdate, PortableReplacement, RestartHandshake and extract_portable,
and every reply and the final tree are recorded.

Run-specific values are normalized the same way in both languages: folder identities
(`data_identity`, `app_identity`) become `<identity>`, and every run of exactly 32 hex digits
becomes `<id:N>` in order of first appearance. The signing key comes from a fixed, test-only
seed, so the output reproduces byte for byte. This script is reference tooling for the port
and is retired with the Python source.
"""

from __future__ import annotations

import base64
import os
import hashlib
import io
import json
import re
import shutil
import sqlite3
import sys
import tempfile
import zipfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[3]
sys.path.insert(0, str(ROOT / "src"))
sys.path.insert(0, str(HERE))

from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey  # noqa: E402
from cryptography.hazmat.primitives.serialization import Encoding, PublicFormat  # noqa: E402

from sylvia_gm import __release_channel__, __version__  # noqa: E402
from sylvia_gm.application.desktop_update.manifest import (  # noqa: E402
    KeyRing,
    UpdateError,
    Version,
    canonical_bytes,
    parse_manifest,
)
from sylvia_gm.application.desktop_update.payload import extract_portable  # noqa: E402
from sylvia_gm.application.desktop_update.preparation import PreparedUpdate  # noqa: E402
from sylvia_gm.application.desktop_update.restart import RestartHandshake  # noqa: E402
from sylvia_gm.application.desktop_update.storage import UpdateStore  # noqa: E402
from sylvia_gm.application.desktop_update.launch import Installation  # noqa: E402
from sylvia_gm.application.desktop_update.startup import authorize_startup  # noqa: E402
from sylvia_gm.application.desktop_update.recovery import RecoveryOperation  # noqa: E402
from sylvia_gm.application.desktop_update.recovery_service import RecoveryService  # noqa: E402
from sylvia_gm.portable_artifact import ENTRY_MANIFEST, REQUIRED_PAYLOADS  # noqa: E402
import fault_plan  # noqa: E402

OUTPUT = HERE / "preparation_vectors.json"
KEY_ID = "prep-key"
OP = "0123456789abcdef0123456789abcdef"
ATTEMPT = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
NEW = "0.4.2"
TARGET = "windows-x86_64"
HEX_RUN = re.compile(r"[0-9a-f]+")
TEMP_NAME = re.compile(r"((?:^|/)(?:restoring|restore-payload)/)[0-9a-f]{32}")


def test_key() -> Ed25519PrivateKey:
    """A TEST-ONLY signing key from a fixed, public seed, so the vectors reproduce exactly.

    Anyone can derive it from this file. Its public key must never be added to any production
    KeyRing or to `PUBLIC_KEYS`; a release signed with it must never be trusted.
    """
    return Ed25519PrivateKey.from_private_bytes(hashlib.sha256(b"sylvia-update-vectors test key preparation").digest())


KEY = test_key()
RING = KeyRing({KEY_ID: KEY.public_key().public_bytes(Encoding.Raw, PublicFormat.Raw)})


def payload(version: str, *, extra=(), drop=()) -> dict[str, bytes]:
    """A portable payload: every required file, the two metadata files and the hash manifest."""
    names = sorted((REQUIRED_PAYLOADS | {"BUILD-IDENTITY.json", "SOURCE-INPUTS.json", *extra}) - set(drop))
    files = {}
    for name in names:
        if name == "sylvia-portable.json":
            files[name] = b'{"version":1}\n'
        elif name.endswith(".exe"):
            files[name] = b"MZ" + f" {version} {name}\n".encode()
        else:
            files[name] = f"{version} {name}\n".encode()
    entries = {name: {"sha256": hashlib.sha256(raw).hexdigest(), "bytes": len(raw)} for name, raw in files.items()}
    files[ENTRY_MANIFEST] = json.dumps(entries, indent=2, sort_keys=True).encode() + b"\n"
    return files


def zip_bytes(files: dict[str, bytes], *, mutate=None) -> bytes:
    stream = io.BytesIO()
    with zipfile.ZipFile(stream, "w") as archive:
        for name, raw in sorted(files.items()):
            member = zipfile.ZipInfo(name, (1980, 1, 1, 0, 0, 0))
            member.compress_type = zipfile.ZIP_DEFLATED
            member.external_attr = 0o100644 << 16
            if mutate:
                mutate(member)
            archive.writestr(member, raw)
    return stream.getvalue()


def envelope(files: dict[str, bytes], artifact: bytes, *, inventory=None) -> bytes:
    rows = inventory if inventory is not None else [
        {"path": name, "size": len(raw), "sha256": hashlib.sha256(raw).hexdigest()} for name, raw in sorted(files.items())
    ]
    signed = {
        "format_version": 1,
        "version": NEW,
        "owner_version": NEW,
        "minimum_app_version": "0.4.0",
        "channel": __release_channel__,
        "target": TARGET,
        "distribution": "portable",
        "notes": "Preparation vectors",
        "artifact": {
            "url": f"https://github.com/pneuma-io/sylvia-gm/releases/download/v{NEW}/sylvia-gm-{NEW}-{TARGET}-portable.zip",
            "size": len(artifact),
            "sha256": hashlib.sha256(artifact).hexdigest(),
        },
        "files": rows,
    }
    signature = base64.b64encode(KEY.sign(canonical_bytes(signed))).decode()
    return canonical_bytes({"signed": signed, "key_id": KEY_ID, "signature": signature})


def database_bytes() -> bytes:
    folder = Path(tempfile.mkdtemp(prefix="sylvia-prep-db-"))
    try:
        path = folder / "authority.sqlite3"
        connection = sqlite3.connect(path)
        connection.execute("CREATE TABLE campaigns (campaign_id TEXT PRIMARY KEY, name TEXT)")
        connection.execute("CREATE INDEX campaigns_name ON campaigns (name)")
        connection.execute("INSERT INTO campaigns VALUES ('c1', 'Rift')")
        connection.execute("PRAGMA user_version = 7")
        connection.commit()
        connection.close()
        return path.read_bytes()
    finally:
        shutil.rmtree(folder)


DATABASE = database_bytes()


def newer_database_bytes() -> bytes:
    """The data after the update ran: one more table, so its schema no longer matches."""
    folder = Path(tempfile.mkdtemp(prefix="sylvia-prep-db-"))
    try:
        path = folder / "authority.sqlite3"
        path.write_bytes(DATABASE)
        connection = sqlite3.connect(path)
        connection.execute("CREATE TABLE notes (note_id TEXT PRIMARY KEY)")
        connection.execute("INSERT INTO campaigns VALUES ('c2', 'Later')")
        connection.commit()
        connection.close()
        return path.read_bytes()
    finally:
        shutil.rmtree(folder)


NEWER_DATABASE = newer_database_bytes()


def base_tree(*, live_extra=(), new_extra=("licenses/NEW-NOTICE.md",), new_drop=(), artifact=None, inventory=None,
              phase="verified", config=True):
    """The running copy at `app`, its data at `app/isolated-data`, and the retained download."""
    old = payload(__version__, extra=("licenses/OLD-NOTICE.md", *live_extra))
    new = payload(NEW, extra=new_extra, drop=new_drop)
    archive = artifact(new) if artifact else zip_bytes(new)
    tree = {f"app/{name}": raw for name, raw in old.items()}
    tree["app/isolated-data/authority.sqlite3"] = DATABASE
    tree["backup-source.sqlite3"] = DATABASE
    if config:
        tree["app/isolated-data/config.yaml"] = b"default_model: standin\n"
    updates = "app/isolated-data/.application-updates"
    tree[f"{updates}/{OP}/manifest.json"] = envelope(new, archive, inventory=inventory)
    tree[f"{updates}/{OP}/artifact.verified"] = archive
    tree[f"{updates}/current.json"] = canonical_bytes(
        {"format_version": 1, "operation_id": OP, "phase": phase, "version": NEW, "error_code": None})
    return tree


def make_alias(link, target):
    """A directory alias, as test_desktop_update_path_safety.py makes one: a junction on Windows, a
    symbolic link elsewhere."""
    target.mkdir(parents=True, exist_ok=True)
    if os.name == "nt":
        import subprocess
        subprocess.run(["cmd", "/c", "mklink", "/J", str(link), str(target)], capture_output=True, check=True)
    else:
        link.symlink_to(target, target_is_directory=True)


def outcome(call):
    try:
        return {"ok": call()}
    except UpdateError as error:
        return {"error": [error.code, str(error)]}
    except Exception as error:  # noqa: BLE001 - recorded as Python's class, which a caller reports
        return {"other": type(error).__name__}


def listing(root: Path) -> list:
    rows = []
    for path in sorted(root.rglob("*")):
        # Each restored file gets its own random temporary folder; fold those names so the
        # listing's order does not depend on them.
        relative = TEMP_NAME.sub(r"\1<temp>", path.relative_to(root).as_posix())
        if path.is_dir():
            rows.append([relative, "dir"])
        elif path.suffix == ".json" and ".application-updates/" in relative:
            # Update receipts are compared as values; application files by hash.
            try:
                rows.append([relative, json.loads(path.read_text(encoding="utf-8"))])
            except (UnicodeError, ValueError):
                rows.append([relative, hashlib.sha256(path.read_bytes()).hexdigest()])
        else:
            rows.append([relative, hashlib.sha256(path.read_bytes()).hexdigest()])
    # Sorted by the relative path text, so aliases are numbered the same way in Rust.
    return sorted(rows, key=lambda row: row[0])


def normalize(value):
    if isinstance(value, dict):
        return {key: "<identity>" if key in ("data_identity", "app_identity") else normalize(item)
                for key, item in value.items()}
    if isinstance(value, list):
        return [normalize(item) for item in value]
    return value


def alias(value):
    text = json.dumps(value, sort_keys=True, separators=(",", ":"), ensure_ascii=False)
    seen: dict[str, str] = {}

    def name(match):
        if len(match[0]) != 32:
            return match[0]
        return seen.setdefault(match[0], f"<id:{len(seen) + 1}>")

    return json.loads(HEX_RUN.sub(name, text))


def record(results, files):
    aliased_results, aliased_files = alias([normalize(results), normalize(files)])
    aliased_files.sort(key=lambda row: row[0])
    # A `files` step's listing too: it was sorted by real names, which may be random.
    for result in aliased_results:
        if result.get("op") == "files":
            result["result"]["ok"].sort(key=lambda row: row[0])
    return {"results": aliased_results, "files": aliased_files}


def run(scenario):
    folder = Path(tempfile.mkdtemp(prefix="sylvia-prep-vectors-")).resolve()
    results = []
    try:
        for relative, digest in scenario["tree"].items():
            path = folder / relative
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(base64.b64decode(BLOBS[digest]))
        live, data = folder / "app", folder / "app" / "isolated-data"
        current = Version.parse(__version__)
        state = {"prepared": None, "handshake": None, "nonce": None}
        quiesced = list(scenario.get("quiesced", []))

        def quiet():
            return quiesced.pop(0) if quiesced else True

        def backup(target):
            shutil.copyfile(folder / "backup-source.sqlite3", target)

        disarm = fault_plan.arm([])
        for op in scenario["ops"]:
            name = op["op"]
            if name == "fault":
                disarm()
                disarm = fault_plan.arm(fault_plan.resolve(op["faults"], folder))
                result = {"ok": None}
            elif name == "clear_faults":
                disarm()
                result = {"ok": None}
            elif name == "files":
                result = {"ok": listing(folder)}
            elif name == "alias":
                make_alias(folder / op["link"], folder / op["target"])
                result = {"ok": None}
            elif name == "hard_link":
                link = folder / op["link"]
                if link.exists():
                    link.unlink()
                os.link(folder / op["source"], link)
                result = {"ok": None}
            elif name == "new":
                def make():
                    state["prepared"] = PreparedUpdate(
                        Path(str(data).replace("isolated-data", op["data"])) if "data" in op else data, live, OP,
                        op.get("attempt", ATTEMPT), current=current, target=TARGET, distribution="portable",
                        verify=RING.verify)
                    return None
                result = outcome(make)
            elif name == "prepare":
                def failing_backup(_target):
                    raise OSError("controlled backup failure")
                result = outcome(lambda: state["prepared"].prepare(
                    failing_backup if op.get("backup_error") else backup, quiet))
            elif name == "require_selected":
                result = outcome(lambda: state["prepared"].require_selected())
            elif name == "apply":
                exited = op.get("exited", True)
                result = outcome(lambda: state["prepared"].apply(lambda: exited))
            elif name == "create_restart":
                def create():
                    state["handshake"] = state["prepared"].create_restart(op["identity"])
                    state["nonce"] = state["handshake"]._load()["nonce"]
                    return state["nonce"]
                result = outcome(create)
            elif name == "launch":
                def launch():
                    return list(state["handshake"].launch_once(lambda arguments: list(arguments)))
                result = outcome(launch)
            elif name in ("authorize", "confirm_handshake"):
                def context():
                    return {"nonce": op.get("nonce", state["nonce"]), "live": live,
                            "desktop_version": op.get("version", NEW), "owner_version": op.get("version", NEW),
                            "target": TARGET, "distribution": "portable", "storage_compatibility": 1}
                method = "authorize" if name == "authorize" else "confirm"
                result = outcome(lambda: getattr(state["handshake"], method)(**context()) and None)
            elif name == "confirmed":
                result = outcome(lambda: state["handshake"].confirmed())
            elif name == "confirm":
                result = outcome(lambda: state["prepared"].confirm())
            elif name == "save_phase":
                result = outcome(lambda: UpdateStore(data / ".application-updates").save(OP, op["phase"], NEW))
            elif name == "write":
                path = folder / op["path"]
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(base64.b64decode(op["b64"]))
                result = {"ok": None}
            elif name == "mkdirs":
                # `count` empty folders named by their index in 32 hex digits.
                for index in range(op["count"]):
                    (folder / op["path"] / f"{index:032x}").mkdir(parents=True)
                result = {"ok": None}
            elif name == "write_fill":
                # `count` copies of one byte, for a file too large to keep in the vectors.
                path = folder / op["path"]
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(bytes.fromhex(op["byte"]) * op["count"])
                result = {"ok": None}
            elif name == "delete":
                (folder / op["path"]).unlink()
                result = {"ok": None}
            elif name == "authorize_startup":
                def authorize():
                    installation = Installation.from_launch(
                        {"live": str(live), "data_root": str(data), "version": __version__, "target": TARGET,
                         "distribution": "portable"}, data)
                    request = {"operation_id": OP, "attempt": ATTEMPT, "nonce": op.get("nonce", state["nonce"])}
                    if op.get("request") is False:  # an ordinary boot, with no update request
                        request = None
                    state["startup"] = authorize_startup(
                        data, installation, request, running=Version.parse(op.get("running", NEW)),
                        desktop_version=op.get("running", NEW), storage_compatibility=1, verify=RING.verify)
                    return None
                result = outcome(authorize)
            elif name == "startup_confirm":
                result = outcome(lambda: state["startup"].confirm())
            elif name == "recovery_new":
                def recover():
                    state["recovery"] = RecoveryOperation(state["prepared"])
                    return None
                result = outcome(recover)
            elif name == "recovery_inspect":
                result = outcome(lambda: state["recovery"].inspect())
            elif name == "recovery_rollback":
                exited = op.get("exited", True)
                result = outcome(lambda: state["recovery"].rollback(op["choice"], lambda: exited))
            elif name == "recovery_create_restart":
                def recovery_restart():
                    handshake = state["recovery"].create_restart(op["identity"])
                    state["nonce"] = handshake._load()["nonce"]
                    return state["nonce"]
                result = outcome(recovery_restart)
            elif name == "recovery_retry":
                exited = op.get("exited", True)
                def retry():
                    handshake = state["recovery"].retry_restart(op.get("nonce", state["nonce"]), op["identity"],
                                                                lambda: exited)
                    state["nonce"] = handshake._load()["nonce"]
                    return state["nonce"]
                result = outcome(retry)
            elif name == "recovery_launch":
                result = outcome(lambda: list(state["recovery"].handshake.launch_once(lambda arguments: list(arguments))))
            elif name == "recovery_confirm_handshake":
                result = outcome(lambda: state["recovery"].handshake.confirm(
                    nonce=state["nonce"], live=live, desktop_version=__version__, owner_version=__version__,
                    target=TARGET, distribution="portable", storage_compatibility=1))
            elif name == "recovery_confirmed":
                result = outcome(lambda: state["recovery"].handshake.confirmed())
            elif name == "recovery_confirm":
                result = outcome(lambda: state["recovery"].confirm())
            elif name in ("service_state", "service_handoff"):
                def serve():
                    installation = Installation.for_recovery(
                        {"live": str(live), "data_root": str(data), "version": op.get("native", __version__),
                         "target": TARGET, "distribution": "portable"}, data)
                    service = RecoveryService(installation, current=Version.parse(op.get("current", __version__)),
                                              verify=RING.verify, native_version=op.get("native", __version__))
                    host = {"version": op.get("native", __version__), "target": TARGET, "distribution": "portable"}
                    if name == "service_state":
                        return service.handle("state", {"host": host})
                    return service.handle("handoff", {"host": host, "operation_id": OP, "choice": op.get("choice", "keep"),
                                                      "restart_nonce": None})
                result = outcome(serve)
            elif name == "authorize_recovery_startup":
                def authorize_recovery():
                    installation = Installation.from_launch(
                        {"live": str(live), "data_root": str(data), "version": __version__, "target": TARGET,
                         "distribution": "portable"}, data)
                    request = {"operation_id": OP, "attempt": ATTEMPT, "nonce": state["nonce"], "recovery": True}
                    state["startup"] = authorize_startup(
                        data, installation, request, running=Version.parse(__version__), desktop_version=__version__,
                        storage_compatibility=1, verify=RING.verify)
                    return None
                result = outcome(authorize_recovery)
            elif name == "extract":
                def extract():
                    base = data / ".application-updates" / OP
                    manifest = parse_manifest((base / "manifest.json").read_bytes(), current=current,
                                              target=TARGET, distribution="portable", verify=RING.verify)
                    (base / "attempts").mkdir(exist_ok=True)
                    (base / "attempts" / ATTEMPT).mkdir(exist_ok=True)
                    extract_portable(base / "artifact.verified", manifest, base / "attempts" / ATTEMPT / "prepared")
                    return None
                result = outcome(extract)
            else:
                raise ValueError(name)
            results.append({"op": name, "result": result})
        disarm()
        files = listing(folder)
    finally:
        fault_plan.arm([])
        shutil.rmtree(folder)
    return record(results, files)


def snapshot(tree, ops, *, storage_compatibility):
    """The tree after `ops`, run by Python with its storage contract set to
    `storage_compatibility`: a retained checkpoint another release wrote, which the Rust reader
    cannot write itself."""
    from sylvia_gm.application.desktop_update import checkpoint, identity
    modules = (checkpoint, identity)
    saved = [module.STORAGE_COMPATIBILITY for module in modules]
    folder = Path(tempfile.mkdtemp(prefix="sylvia-prep-snapshot-")).resolve()
    try:
        for module in modules:
            module.STORAGE_COMPATIBILITY = storage_compatibility
        for relative, raw in tree.items():
            path = folder / relative
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(raw)
        live, data = folder / "app", folder / "app" / "isolated-data"
        prepared = PreparedUpdate(data, live, OP, ATTEMPT, current=Version.parse(__version__), target=TARGET,
                                  distribution="portable", verify=RING.verify)
        for op in ops:
            if op == "prepare":
                prepared.prepare(lambda target: shutil.copyfile(folder / "backup-source.sqlite3", target),
                                 lambda: True)
            elif op == "apply":
                prepared.apply(lambda: True)
            else:
                raise ValueError(op)
        return {path.relative_to(folder).as_posix(): path.read_bytes()
                for path in sorted(folder.rglob("*")) if path.is_file()}
    finally:
        for module, value in zip(modules, saved):
            module.STORAGE_COMPATIBILITY = value
        shutil.rmtree(folder)


def crashed_wal_files() -> dict[str, bytes]:
    """The database files a WAL-mode writer leaves when it commits and exits without closing."""
    import subprocess
    folder = Path(tempfile.mkdtemp(prefix="sylvia-prep-wal-"))
    try:
        database = folder / "authority.sqlite3"
        database.write_bytes(DATABASE)
        subprocess.run([sys.executable, "-I", "-c",
                        "import os,sqlite3,sys; c=sqlite3.connect(sys.argv[1]); "
                        "c.execute('PRAGMA journal_mode=WAL'); "
                        "c.execute('CREATE TABLE committed_wal_progress(value TEXT)'); "
                        "c.execute(\"INSERT INTO committed_wal_progress VALUES ('committed WAL progress')\"); "
                        "c.commit(); os._exit(0)", str(database)], check=True)
        return {path.name: path.read_bytes() for path in sorted(folder.iterdir())}
    finally:
        shutil.rmtree(folder)


def b64(raw: bytes) -> str:
    return base64.b64encode(raw).decode()


BLOBS: dict[str, str] = {}

IDENTITY = {"format_version": 1, "product": "Sylvia GM", "component": "owner", "version": NEW,
            "storage_compatibility": 1, "target": TARGET}


def scenarios():
    def encoded(tree):
        tree_rows = {}
        for path, raw in sorted(tree.items()):
            digest = hashlib.sha256(raw).hexdigest()
            BLOBS[digest] = b64(raw)
            tree_rows[path] = digest
        return tree_rows

    full = [{"op": "new"}, {"op": "prepare"}, {"op": "require_selected"}, {"op": "apply"},
            {"op": "create_restart", "identity": IDENTITY}, {"op": "confirmed"}, {"op": "launch"},
            {"op": "launch"}, {"op": "authorize", "version": "0.4.3"}, {"op": "authorize"},
            {"op": "confirm_handshake"}, {"op": "confirm_handshake"}, {"op": "confirmed"}, {"op": "confirm"}]
    yield {"name": "prepare, apply, restart and confirm", "tree": encoded(base_tree()), "ops": full}
    yield {"name": "the updated owner authorizes and confirms its start", "tree": encoded(base_tree()),
           "ops": [{"op": "new"}, {"op": "prepare"}, {"op": "apply"}, {"op": "create_restart", "identity": IDENTITY},
                   {"op": "authorize_startup"}, {"op": "launch"}, {"op": "authorize_startup", "running": "0.4.3"},
                   {"op": "authorize_startup", "nonce": "d" * 32}, {"op": "authorize_startup"},
                   {"op": "startup_confirm"}, {"op": "startup_confirm"}, {"op": "confirm"}, {"op": "startup_confirm"},
                   {"op": "startup_confirm"}]}
    old_identity = {**IDENTITY, "version": __version__}
    live_db = "app/isolated-data/authority.sqlite3"
    recovered = [{"op": "new"}, {"op": "prepare"}, {"op": "apply"}, {"op": "recovery_new"}]
    yield {"name": "recovery keeps current data", "tree": encoded(base_tree()),
           "ops": [*recovered, {"op": "recovery_inspect"}, {"op": "service_state"}, {"op": "service_handoff"},
                   {"op": "recovery_rollback", "choice": "Keep current data", "exited": False},
                   {"op": "recovery_rollback", "choice": "keep"},
                   {"op": "recovery_rollback", "choice": "Keep current data"}, {"op": "recovery_inspect"},
                   {"op": "recovery_rollback", "choice": "Keep current data"},
                   {"op": "recovery_create_restart", "identity": IDENTITY},
                   {"op": "recovery_create_restart", "identity": old_identity},
                   {"op": "recovery_create_restart", "identity": old_identity}, {"op": "recovery_inspect"},
                   {"op": "recovery_confirmed"}, {"op": "recovery_launch"}, {"op": "authorize_recovery_startup"}, {"op": "startup_confirm"},
                   {"op": "recovery_confirm"}, {"op": "recovery_confirm_handshake"}, {"op": "startup_confirm"}, {"op": "recovery_confirm"}, {"op": "startup_confirm"},
                   {"op": "recovery_inspect"}, {"op": "service_state"}]}
    yield {"name": "recovery restores pre-update data", "tree": encoded(base_tree()),
           "ops": [*recovered, {"op": "write", "path": live_db, "b64": b64(NEWER_DATABASE)}, {"op": "recovery_inspect"},
                   {"op": "recovery_rollback", "choice": "Keep current data"},
                   {"op": "recovery_rollback", "choice": "Restore pre-update data"}, {"op": "recovery_inspect"},
                   {"op": "recovery_rollback", "choice": "Restore pre-update data"},
                   {"op": "recovery_create_restart", "identity": old_identity}]}
    yield {"name": "recovery before apply", "tree": encoded(base_tree()),
           "ops": [{"op": "new"}, {"op": "prepare"}, {"op": "recovery_new"}, {"op": "recovery_inspect"},
                   {"op": "recovery_rollback", "choice": "Keep current data"}, {"op": "recovery_inspect"}]}
    yield {"name": "recovery restart retried", "tree": encoded(base_tree()),
           "ops": [*recovered, {"op": "recovery_rollback", "choice": "Keep current data"},
                   {"op": "recovery_create_restart", "identity": old_identity}, {"op": "recovery_launch"},
                   {"op": "recovery_retry", "identity": old_identity, "nonce": "e" * 32},
                   {"op": "recovery_retry", "identity": old_identity, "exited": False},
                   {"op": "recovery_retry", "identity": old_identity}, {"op": "recovery_inspect"},
                   {"op": "recovery_launch"}, {"op": "recovery_confirm_handshake"}, {"op": "recovery_confirm"}]}
    yield {"name": "recovery service for another app version", "tree": encoded(base_tree()),
           "ops": [*recovered, {"op": "service_state", "native": "0.4.0", "current": "0.4.0"}]}
    # test_desktop_update_recovery_service.py: a mixed pair (the old desktop with the new owner)
    # is read-only recovery.
    yield {"name": "recovery service for a mixed pair", "tree": encoded(base_tree()),
           "ops": [*recovered, {"op": "service_state", "native": __version__, "current": NEW},
                   {"op": "service_handoff", "native": __version__, "current": NEW}, {"op": "recovery_inspect"}]}
    # The test audit's recovery additions (test_desktop_update_recovery.py).
    for phase in ("rolling_back", "rollback_ready", "rollback_awaiting_restart"):
        yield {"name": f"an ordinary boot is fenced while {phase}", "tree": encoded(base_tree()),
               "ops": [{"op": "new"}, {"op": "prepare"}, {"op": "apply"}, {"op": "save_phase", "phase": phase},
                       {"op": "authorize_startup", "request": False, "running": __version__}]}
    yield {"name": "a changed restored payload cannot acknowledge or start", "tree": encoded(base_tree()),
           "ops": [*recovered, {"op": "recovery_rollback", "choice": "Keep current data"},
                   {"op": "recovery_create_restart", "identity": old_identity}, {"op": "recovery_launch"},
                   {"op": "write", "path": "app/sylvia-gm-owner.exe", "b64": b64(b"changed inert app")},
                   {"op": "authorize_recovery_startup"}, {"op": "recovery_confirmed"}]}
    yield {"name": "an old success receipt cannot reverse a recovery decision", "tree": encoded(base_tree()),
           "ops": [{"op": "new"}, {"op": "prepare"}, {"op": "apply"}, {"op": "create_restart", "identity": IDENTITY},
                   {"op": "launch"}, {"op": "authorize_startup"}, {"op": "startup_confirm"}, {"op": "confirmed"},
                   {"op": "confirm"}, {"op": "recovery_new"}, {"op": "recovery_rollback", "choice": "Keep current data"},
                   {"op": "confirm"}, {"op": "apply"}, {"op": "recovery_confirm"}]}
    # test_desktop_update_retry.py: with the recovery start folders one short of their limit, the
    # state says so before a handoff, which is refused and leaves the selected start alone.
    yield {"name": "the recovery start limit is visible before a handoff", "tree": encoded(base_tree()),
           "ops": [*recovered, {"op": "recovery_rollback", "choice": "Keep current data"},
                   {"op": "recovery_create_restart", "identity": old_identity}, {"op": "recovery_launch"},
                   {"op": "mkdirs", "path": f"app/isolated-data/.application-updates/{OP}/attempts/{ATTEMPT}/rollback-starts",
                    "count": 63},
                   {"op": "recovery_inspect"}, {"op": "service_state"}, {"op": "service_handoff"},
                   {"op": "recovery_inspect"}]}
    # test_desktop_update_recovery_service.py: a reader cannot apply a checkpoint written under
    # another storage contract without that release's helper. Python's test raises the reader's
    # contract; here the checkpoint carries the other one (2), which is the same comparison.
    # This reader's own apply refuses that checkpoint too, so it is retained before apply.
    other = snapshot(base_tree(), ["prepare"], storage_compatibility=2)
    yield {"name": "a checkpoint of another storage contract needs its own helper", "tree": encoded(other),
           "ops": [{"op": "new"}, {"op": "recovery_new"}, {"op": "recovery_inspect"}, {"op": "service_state"},
                   {"op": "recovery_rollback", "choice": "Keep current data"}, {"op": "recovery_inspect"},
                   {"op": "apply"}]}
    yield {"name": "without settings", "tree": encoded(base_tree(config=False)),
           "ops": [{"op": "new"}, {"op": "prepare"}, {"op": "require_selected"}]}
    yield {"name": "deferred download prepares too", "tree": encoded(base_tree(phase="deferred")),
           "ops": [{"op": "new"}, {"op": "prepare"}]}
    yield {"name": "not selected for preparation", "tree": encoded(base_tree(phase="available")),
           "ops": [{"op": "new"}, {"op": "prepare"}, {"op": "require_selected"}]}
    # The settings file is checked for size before it is read (the test audit's addition).
    yield {"name": "settings too large to checkpoint", "tree": encoded(base_tree()),
           "ops": [{"op": "new"}, {"op": "write_fill", "path": "app/isolated-data/config.yaml", "byte": "23",
                                   "count": 8 * 1024 * 1024 + 1}, {"op": "prepare"}]}
    yield {"name": "busy before preparing", "tree": encoded(base_tree()), "quiesced": [False],
           "ops": [{"op": "new"}, {"op": "prepare"}]}
    yield {"name": "work starts during the checkpoint", "tree": encoded(base_tree()), "quiesced": [True, True, False],
           "ops": [{"op": "new"}, {"op": "prepare"}, {"op": "prepare"}, {"op": "new", "attempt": "b" * 32},
                   {"op": "prepare"}]}
    yield {"name": "work starts after the checkpoint", "tree": encoded(base_tree()), "quiesced": [True, True, True, False],
           "ops": [{"op": "new"}, {"op": "prepare"}]}
    tampered = base_tree()
    tampered[f"app/isolated-data/.application-updates/{OP}/artifact.verified"] += b"!"
    yield {"name": "tampered download", "tree": encoded(tampered), "ops": [{"op": "new"}]}
    changed = base_tree()
    changed["app/README-PORTABLE.txt"] = b"changed by hand\n"
    yield {"name": "live copy changed by hand", "tree": encoded(changed), "ops": [{"op": "new"}, {"op": "prepare"}]}
    yield {"name": "an unowned file in the way", "tree": encoded(
        {**base_tree(), "app/licenses/NEW-NOTICE.md": b"someone else's file\n"}),
           "ops": [{"op": "new"}, {"op": "prepare"}]}
    elsewhere = base_tree()
    for path in [path for path in elsewhere if path.startswith("app/isolated-data/.application-updates/")]:
        elsewhere[path.replace("app/isolated-data/", "app/elsewhere/")] = elsewhere[path]
    yield {"name": "data outside the portable copy", "tree": encoded(elsewhere),
           "ops": [{"op": "new", "data": "elsewhere"}]}
    yield {"name": "apply while processes run", "tree": encoded(base_tree()),
           "ops": [{"op": "new"}, {"op": "prepare"}, {"op": "apply", "exited": False}, {"op": "apply"}]}
    yield {"name": "restart before apply finished", "tree": encoded(base_tree()),
           "ops": [{"op": "new"}, {"op": "prepare"}, {"op": "create_restart", "identity": IDENTITY}]}
    yield {"name": "wrong owner identity", "tree": encoded(base_tree()),
           "ops": [{"op": "new"}, {"op": "prepare"}, {"op": "apply"},
                   {"op": "create_restart", "identity": {**IDENTITY, "version": "0.4.3"}},
                   {"op": "create_restart", "identity": {**IDENTITY, "storage_compatibility": True}},
                   {"op": "create_restart", "identity": IDENTITY}, {"op": "create_restart", "identity": IDENTITY}]}
    base = f"app/isolated-data/.application-updates/{OP}"
    yield {"name": "selection superseded", "tree": encoded(base_tree()),
           "ops": [{"op": "new"}, {"op": "prepare"},
                   {"op": "write", "path": f"{base}/selected-attempt.json",
                    "b64": b64(canonical_bytes({"format_version": 1, "attempt": "c" * 32}))},
                   {"op": "require_selected"}]}
    yield {"name": "prepared binding changed", "tree": encoded(base_tree()),
           "ops": [{"op": "new"}, {"op": "prepare"},
                   {"op": "write", "path": f"{base}/attempts/{ATTEMPT}/prepared-update.json", "b64": b64(b"{}")},
                   {"op": "require_selected"}]}
    yield {"name": "retained helper changed", "tree": encoded(base_tree()),
           "ops": [{"op": "new"}, {"op": "prepare"},
                   {"op": "write", "path": f"{base}/attempts/{ATTEMPT}/helper/sylvia-gm-owner.exe", "b64": b64(b"MZ!")},
                   {"op": "require_selected"}]}
    yield {"name": "checkpoint database changed", "tree": encoded(base_tree()),
           "ops": [{"op": "new"}, {"op": "prepare"},
                   {"op": "write", "path": f"{base}/attempts/{ATTEMPT}/data-checkpoint/authority.sqlite3", "b64": b64(b"x")},
                   {"op": "require_selected"}]}
    yield {"name": "confirm before the restart acknowledged", "tree": encoded(base_tree()),
           "ops": [{"op": "new"}, {"op": "prepare"}, {"op": "apply"}, {"op": "create_restart", "identity": IDENTITY},
                   {"op": "launch"}, {"op": "confirm"}]}
    yield {"name": "an apply resumed after an interruption", "tree": encoded(base_tree()),
           "ops": [{"op": "new"}, {"op": "prepare"}, {"op": "save_phase", "phase": "applying"},
                   {"op": "delete", "path": "app/licenses/OLD-NOTICE.md"}, {"op": "apply"}]}

    # The test audit's fault scenarios (test_desktop_update_replacement.py), through the test-only
    # fault plan (fault_plan.py here, desktop_update::faults in Rust).
    for completed in (0, 1, 3, 9):
        yield {"name": f"fault: apply acknowledgement lost after {completed} files, then resumed",
               "tree": encoded(base_tree()),
               "ops": [{"op": "new"}, {"op": "prepare"},
                       {"op": "fault", "faults": [{"point": "replacement.replace", "target": "app",
                                                    "pass": completed}]},
                       {"op": "apply"}, {"op": "files"}, {"op": "clear_faults"}, {"op": "new"},
                       {"op": "apply"}, {"op": "require_selected"}]}

    # test_desktop_update_replacement.py: a mixed update (two new-only files, one old-only)
    # rolled back from each partial boundary of its apply, through recovery keeping data.
    stage = f"app/isolated-data/.application-updates/{OP}/attempts/{ATTEMPT}"
    mixed = encoded(base_tree(new_extra=("licenses/NEW-NOTICE.md", "new/nested.lib", "z-added.exe")))
    keep = {"op": "recovery_rollback", "choice": "Keep current data"}
    rolled_back = [{"op": "new"}, {"op": "recovery_new"}, keep, keep, {"op": "files"}]
    boundaries = {
        "before the first new-only file": {"point": "replacement.replace", "target": "app/new/nested.lib",
                                           "exact": True},
        "after the first new-only file": {"point": "replacement.replace", "target": "app/new/nested.lib",
                                          "exact": True, "late": True},
        "before the second new-only file": {"point": "replacement.replace", "target": "app/z-added.exe",
                                            "exact": True},
        "after the second new-only file": {"point": "replacement.replace", "target": "app/z-added.exe",
                                           "exact": True, "late": True},
        "after retiring the old-only file": {"point": "replacement.replace", "source": "app/licenses/OLD-NOTICE.md",
                                             "exact": True, "late": True},
    }
    yield {"name": "fault: mixed rollback, prepared only", "tree": mixed,
           "ops": [{"op": "new"}, {"op": "prepare"}, *rolled_back]}
    for boundary, fault in boundaries.items():
        yield {"name": f"fault: mixed rollback, interrupted {boundary}", "tree": mixed,
               "ops": [{"op": "new"}, {"op": "prepare"}, {"op": "fault", "faults": [fault]}, {"op": "apply"},
                       {"op": "files"}, {"op": "clear_faults"}, *rolled_back]}
    yield {"name": "fault: mixed rollback, complete", "tree": mixed,
           "ops": [{"op": "new"}, {"op": "prepare"}, {"op": "apply"}, *rolled_back]}
    # A rollback whose retention of a new-only file loses its acknowledgement, then resumes.
    yield {"name": "fault: new-only rollback interrupted after retaining a file", "tree": mixed,
           "ops": [{"op": "new"}, {"op": "prepare"}, {"op": "apply"}, {"op": "recovery_new"},
                   {"op": "fault", "faults": [{"point": "replacement.replace",
                                               "target": f"{stage}/failed-new/new/nested.lib",
                                               "exact": True, "late": True}]},
                   keep, {"op": "files"}, {"op": "clear_faults"}, *rolled_back]}
    # A changed backup is never used; a missing or changed new-only file is never assumed absent.
    yield {"name": "fault: changed backup refused for rollback", "tree": mixed,
           "ops": [{"op": "new"}, {"op": "prepare"}, {"op": "apply"},
                   {"op": "write", "path": f"{stage}/previous/sylvia-gm-owner.exe", "b64": b64(b"swapped backup")},
                   {"op": "recovery_new"}, keep, {"op": "files"}]}
    yield {"name": "fault: new-only file missing from the live copy after apply", "tree": mixed,
           "ops": [{"op": "new"}, {"op": "prepare"}, {"op": "apply"}, {"op": "delete", "path": "app/z-added.exe"},
                   {"op": "recovery_new"}, keep, {"op": "files"}]}
    yield {"name": "fault: new-only file missing from the staged copy before apply", "tree": mixed,
           "ops": [{"op": "new"}, {"op": "prepare"}, {"op": "delete", "path": f"{stage}/prepared/z-added.exe"},
                   {"op": "recovery_new"}, keep, {"op": "files"}]}
    yield {"name": "fault: new-only file changed in the staged copy before apply", "tree": mixed,
           "ops": [{"op": "new"}, {"op": "prepare"},
                   {"op": "write", "path": f"{stage}/prepared/z-added.exe", "b64": b64(b"manual change")},
                   {"op": "recovery_new"}, keep, {"op": "files"}]}

    # test_desktop_update_checkpoint.py: a data restore interrupted before the settings are published
    # resumes its saved phases; settings changed by hand meanwhile are never overwritten.
    config = "app/isolated-data/config.yaml"
    database = "app/isolated-data/authority.sqlite3"
    restore = {"op": "recovery_rollback", "choice": "Restore pre-update data"}
    newer = [{"op": "write", "path": database, "b64": b64(NEWER_DATABASE)},
             {"op": "write", "path": config, "b64": b64(b"post-checkpoint settings\n")}]
    publish_fault = {"op": "fault", "faults": [{"point": "checkpoint.replace", "target": config, "exact": True}]}
    yield {"name": "fault: interrupted restore resumes its saved phases", "tree": encoded(base_tree()),
           "ops": [{"op": "new"}, {"op": "prepare"}, {"op": "apply"}, *newer, {"op": "recovery_new"}, publish_fault,
                   restore, {"op": "files"}, {"op": "clear_faults"}, {"op": "new"}, {"op": "recovery_new"}, restore,
                   {"op": "recovery_inspect"}, {"op": "files"}]}
    yield {"name": "fault: settings changed by hand during an interrupted restore are kept", "tree": encoded(base_tree()),
           "ops": [{"op": "new"}, {"op": "prepare"}, {"op": "apply"}, *newer, {"op": "recovery_new"}, publish_fault,
                   restore, {"op": "clear_faults"},
                   {"op": "write", "path": config, "b64": b64(b"independent manual recovery settings\n")},
                   {"op": "new"}, {"op": "recovery_new"}, restore, {"op": "files"}]}
    # test_desktop_update_preparation.py: a failed backup leaves the attempt retryable with a fresh one.
    yield {"name": "fault: a failed backup is retried as a fresh attempt", "tree": encoded(base_tree()),
           "ops": [{"op": "new"}, {"op": "prepare", "backup_error": True}, {"op": "files"},
                   {"op": "new", "attempt": "b" * 32}, {"op": "prepare"}, {"op": "require_selected"},
                   {"op": "new"}, {"op": "require_selected"}]}
    # test_desktop_update_recovery.py: the data restore succeeds, then the binary rollback fails; the
    # same choice retries, another choice is refused, and the retained data is kept.
    yield {"name": "fault: a binary rollback failure after the data restore retries the same choice",
           "tree": encoded(base_tree()),
           "ops": [{"op": "new"}, {"op": "prepare"}, {"op": "apply"}, *newer, {"op": "recovery_new"},
                   {"op": "fault", "faults": [{"point": "replacement.rollback", "target": "app"}]}, restore,
                   {"op": "files"}, {"op": "recovery_rollback", "choice": "Keep current data"}, {"op": "clear_faults"},
                   restore, {"op": "recovery_inspect"}, {"op": "files"}]}
    # test_desktop_update_recovery.py: an exit just after retaining the current database or settings,
    # or after publishing the restored database; a fresh process inspects and resumes the restore.
    for boundary, fault in [
        ("the database retained", {"point": "checkpoint.replace", "source": database, "exact": True, "late": True}),
        ("the settings retained", {"point": "checkpoint.replace", "source": config, "exact": True, "late": True}),
        ("the database published", {"point": "checkpoint.replace", "target": database, "exact": True, "late": True}),
    ]:
        yield {"name": f"fault: recovery resumes after an exit with {boundary}", "tree": encoded(base_tree()),
               "ops": [{"op": "new"}, {"op": "prepare"}, {"op": "apply"}, *newer, {"op": "recovery_new"},
                       {"op": "fault", "faults": [fault]}, restore, {"op": "files"}, {"op": "clear_faults"},
                       {"op": "new"}, {"op": "recovery_new"}, {"op": "recovery_inspect"}, {"op": "service_state"},
                       {"op": "recovery_rollback", "choice": "Keep current data"}, restore, {"op": "recovery_inspect"},
                       {"op": "files"}]}

    # test_desktop_update_crash_recovery.py: an interruption at each publication point of an apply or a
    # rollback, then a fresh process resumes. Python's test ends a child process there (os._exit); here a
    # failure at the same point stands in for it, and the fresh objects resume from the files left.
    journal = f"{stage}/replacement.json"
    def publication(target, *, late, phase=None, point="replacement.replace"):
        fault = {"point": point, "target": target, "exact": True, "late": late}
        if phase:
            fault["phase"] = phase
        return fault
    crash_points = [
        ("apply", "the live executable, before", publication("app/Sylvia GM.exe", late=False)),
        ("apply", "the live executable, after", publication("app/Sylvia GM.exe", late=True)),
        ("apply", "a new-only file, after", publication("app/new/nested.lib", late=True)),
        ("apply", "the retired old-only file, after",
         publication(f"{stage}/retired/licenses/OLD-NOTICE.md", late=True)),
        ("apply", "the journal, before", publication(journal, late=False, phase="awaiting_restart",
                                                     point="replacement.atomic_receipt")),
        ("apply", "the journal, after", publication(journal, late=True, phase="awaiting_restart",
                                                    point="replacement.atomic_receipt")),
        ("rollback", "the live executable, after", publication("app/Sylvia GM.exe", late=True)),
        ("rollback", "a retained new-only file, after",
         publication(f"{stage}/failed-new/new/nested.lib", late=True)),
        ("rollback", "the journal, before", publication(journal, late=False, phase="rolled_back",
                                                        point="replacement.atomic_receipt")),
        ("rollback", "the journal, after", publication(journal, late=True, phase="rolled_back",
                                                       point="replacement.atomic_receipt")),
    ]
    resume_rollback = [{"op": "new"}, {"op": "recovery_new"}, keep, keep, {"op": "files"}]
    for action, where, fault in crash_points:
        interrupted = ([{"op": "fault", "faults": [fault]}, {"op": "apply"}] if action == "apply" else
                       [{"op": "apply"}, {"op": "recovery_new"}, {"op": "fault", "faults": [fault]}, keep])
        resumed = ([{"op": "new"}, {"op": "apply"}, {"op": "apply"}, {"op": "files"}] if action == "apply" else [])
        yield {"name": f"fault: {action} interrupted at {where}, then resumed", "tree": mixed,
               "ops": [{"op": "new"}, {"op": "prepare"}, *interrupted, {"op": "files"}, {"op": "clear_faults"},
                       *resumed, *resume_rollback]}

    # test_desktop_update_restart.py: the launch receipt cannot be written (journal_failed); the launch is
    # never replayed, and the started app's correlated acknowledgement still reconciles it.
    yield {"name": "fault: a lost launch receipt never replays the launch", "tree": encoded(base_tree()),
           "ops": [{"op": "new"}, {"op": "prepare"}, {"op": "apply"}, {"op": "create_restart", "identity": IDENTITY},
                   {"op": "fault", "faults": [{"point": "restart.atomic_receipt", "target": f"{stage}/restart.json",
                                               "exact": True, "phase": "launched", "error": "update",
                                               "code": "journal_failed",
                                               "message": "Controlled lost launch acknowledgement"}]},
                   {"op": "launch"}, {"op": "launch"}, {"op": "clear_faults"}, {"op": "confirm_handshake"},
                   {"op": "confirmed"}, {"op": "files"}]}
    # test_desktop_update_retry.py: a new recovery start that fails before its selection is committed never
    # replaces the selected one; the retry then makes a third generation.
    old_identity = {**IDENTITY, "version": __version__}
    yield {"name": "fault: a recovery start interrupted before its selection keeps the selected one",
           "tree": encoded(base_tree()),
           "ops": [{"op": "new"}, {"op": "prepare"}, {"op": "apply"}, {"op": "recovery_new"}, keep,
                   {"op": "recovery_create_restart", "identity": old_identity}, {"op": "recovery_launch"},
                   {"op": "recovery_retry", "identity": old_identity},
                   {"op": "fault", "faults": [{"point": "restart.atomic_receipt",
                                               "target": f"{stage}/rollback-restart.json", "exact": True}]},
                   {"op": "recovery_retry", "identity": old_identity}, {"op": "files"}, {"op": "clear_faults"},
                   {"op": "recovery_retry", "identity": old_identity}, {"op": "files"}]}

    # test_desktop_update_path_safety.py: an added file whose new parent folder is an alias is refused
    # before anything is created outside.
    aliased = base_tree(new_extra=("licenses/NEW-NOTICE.md", "z-added/newdir/fixture.exe"))
    aliased["outside/sentinel"] = b"unchanged"
    yield {"name": "fault: an added file under an aliased parent is refused", "tree": encoded(aliased),
           "ops": [{"op": "new"}, {"op": "prepare"}, {"op": "alias", "link": "app/z-added", "target": "outside"},
                   {"op": "apply"}, {"op": "files"}]}
    # test_desktop_update_preparation.py and test_desktop_update_checkpoint.py: the data ownership lock
    # hard-linked to another file is refused before apply or a restore writes to it.
    lock = "app/isolated-data/authority.sqlite3.authority-owner.owner.lock"
    foreign = {**base_tree(), "other-owned-empty-file": b""}
    yield {"name": "fault: an aliased data ownership lock refuses apply", "tree": encoded(foreign),
           "ops": [{"op": "new"}, {"op": "prepare"}, {"op": "hard_link", "source": "other-owned-empty-file", "link": lock},
                   {"op": "apply"}, {"op": "files"}]}
    yield {"name": "fault: an aliased data ownership lock refuses a restore", "tree": encoded(foreign),
           "ops": [{"op": "new"}, {"op": "prepare"}, {"op": "apply"},
                   {"op": "write", "path": database, "b64": b64(NEWER_DATABASE)}, {"op": "recovery_new"},
                   {"op": "hard_link", "source": "other-owned-empty-file", "link": lock}, restore, {"op": "files"}]}

    # test_desktop_update_checkpoint.py: a WAL committed by a writer that then exited abruptly is
    # retained byte for byte before the restore. The generator makes the files once: a child process
    # commits in WAL mode on a copy of the live database and exits without closing.
    crashed = crashed_wal_files()
    yield {"name": "fault: a committed WAL from an unclean exit is retained before the restore",
           "tree": encoded(base_tree()),
           "ops": [{"op": "new"}, {"op": "prepare"}, {"op": "apply"},
                   *[{"op": "write", "path": f"app/isolated-data/{name}", "b64": b64(raw)}
                     for name, raw in crashed.items()],
                   {"op": "recovery_new"}, {"op": "files"}, restore, {"op": "recovery_inspect"}, {"op": "files"}]}

    # Archive checks, each through extract_portable on its own download.
    new = payload(NEW, extra=("licenses/NEW-NOTICE.md",))

    def archive_case(name, archive, *, inventory=None, files=None):
        tree = base_tree()
        tree[f"{base}/manifest.json"] = envelope(files or new, archive, inventory=inventory)
        tree[f"{base}/artifact.verified"] = archive
        return {"name": f"archive: {name}", "tree": encoded(tree), "ops": [{"op": "extract"}]}

    yield archive_case("complete", zip_bytes(new))
    yield archive_case("stored members", zip_bytes(new, mutate=lambda m: setattr(m, "compress_type", zipfile.ZIP_STORED)))
    yield archive_case("member outside the inventory", zip_bytes({**new, "licenses/EXTRA.md": b"x\n"}), files=new)
    yield archive_case("member missing", zip_bytes({k: v for k, v in new.items() if k != "licenses/NEW-NOTICE.md"}),
                       files=new)
    yield archive_case("unsafe member path", zip_bytes({**{k: v for k, v in new.items()}, "../x": b"x"}), files=new)
    yield archive_case("directory member", zip_bytes({**new, "licenses/": b""}), files=new)
    yield archive_case("symbolic link member", zip_bytes(new, mutate=lambda m: setattr(
        m, "external_attr", (0o120777 << 16) if m.filename == "README-PORTABLE.txt" else m.external_attr)))
    wrong_size = [{"path": k, "size": len(v) + (1 if k == "COPYRIGHT" else 0),
                   "sha256": hashlib.sha256(v).hexdigest()} for k, v in sorted(new.items())]
    yield archive_case("size differs from the inventory", zip_bytes(new), inventory=wrong_size)
    wrong_hash = [{"path": k, "size": len(v), "sha256": ("0" * 64 if k == "COPYRIGHT" else hashlib.sha256(v).hexdigest())}
                  for k, v in sorted(new.items())]
    yield archive_case("hash differs from the inventory", zip_bytes(new), inventory=wrong_hash)
    # A stored member with one changed byte: its CRC no longer matches (`BadZipFile`).
    corrupt = bytearray(zip_bytes(new, mutate=lambda m: setattr(m, "compress_type", zipfile.ZIP_STORED)))
    first = sorted(new)[0]
    corrupt[corrupt.find(b"PK\x03\x04") + 30 + len(first.encode())] ^= 0xFF
    yield archive_case("corrupt member", bytes(corrupt))
    yield archive_case("not a ZIP", b"not a zip archive at all")
    bad_marker = {**new, "sylvia-portable.json": b'{"version":2}\n'}
    yield archive_case("marker of another format", zip_bytes(bad_marker), files=bad_marker)
    bad_exe = {**new, "Sylvia GM.exe": b"ZM not an executable\n"}
    yield archive_case("desktop is not an executable", zip_bytes(bad_exe), files=bad_exe)


def main() -> None:
    vectors = {
        "python": sys.version.split()[0],
        "public_key": KEY.public_key().public_bytes(Encoding.Raw, PublicFormat.Raw).hex(),
        "key_id": KEY_ID,
        "scenarios": [],
    }
    for scenario in scenarios():
        vectors["scenarios"].append({**scenario, "recorded": run(scenario)})
    vectors["blobs"] = dict(sorted(BLOBS.items()))
    OUTPUT.write_text(json.dumps(vectors, indent=1, ensure_ascii=True) + "\n", encoding="utf-8", newline="\n")


if __name__ == "__main__":
    main()
