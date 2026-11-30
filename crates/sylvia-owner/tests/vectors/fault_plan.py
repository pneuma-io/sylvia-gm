"""The Python side of sylvia-owner's test-only fault plan (src/desktop_update/faults.rs).

Each named point wraps the primitive Python's own fault tests monkeypatch, in the module that
calls it, so it counts exactly the calls the Rust check of the same name sees:

- `<module>.replace`: that module's `os.replace` (through a proxy of `os` for that module only);
- `<module>.copy`: that module's `_copy(source, destination, row)`;
- `<module>.atomic_receipt`: that module's `atomic_receipt(path, value)`;
- `installed.unlink`: `Path.unlink` (the only Rust removal behind that point is installed's);
- `<module>.disk_free`: that module's `shutil.disk_usage(path).free`;
- `storage.save`: `UpdateStore.save`, at its `current.json`;
- `replacement.rollback`: either replacement's `rollback`, at the live copy;
- `diagnostics.replace`, `diagnostics.write`, `diagnostics.writer_start`: local diagnostics' renames,
  its snapshot write and its writer thread's start.

A fault is a dict with the same fields as `faults::Fault`: point, source/target (absolute paths,
under the scenario's folder), exact, pass, times, error ("os", "permission", "exdev", "runtime", or "update"
with its code and message), partial,
after_write ([path, text]), free, late (fail after the primitive did its work) and phase (a
receipt point matches only a receipt whose `phase` is this). `arm(faults)` installs the plan and returns a function that
disarms it. This script is reference tooling for the port and is retired with the Python source.
"""

from __future__ import annotations

import errno
import os
import shutil
from pathlib import Path

import threading

from sylvia_gm.application.desktop_update import checkpoint, drafts, installed, replacement, restart, storage
from sylvia_gm.interfaces import _local_diagnostics as diagnostics

_PLAN: list[dict] = []
_PHASE: list = [None]  # the phase of the receipt being written, while its checks run


def _plain(path) -> Path:
    return Path(str(path))


def _matches(fault, point, source, target) -> bool:
    def fits(filter_, path):
        if filter_ is None:
            return True
        if path is None:
            return False
        filter_, path = _plain(filter_), _plain(path)
        return path == filter_ if fault.get("exact") else path.is_relative_to(filter_)

    phase = fault.get("phase") is None or _PHASE[0] == fault["phase"]
    return (fault["point"] == point and phase and fits(fault.get("source"), source)
            and fits(fault.get("target"), target))


def _error(fault, point):
    kind = fault.get("error")
    if kind == "update":
        from sylvia_gm.application.desktop_update.manifest import UpdateError
        return UpdateError(fault.get("code", ""), fault.get("message") or f"fault plan: {point}")
    if kind == "permission":
        return PermissionError(f"fault plan: {point}")
    if kind == "runtime":
        return RuntimeError(f"fault plan: {point}")
    if kind == "exdev":
        return OSError(errno.EXDEV, f"fault plan: {point}")
    return OSError(f"fault plan: {point}")


def _before(point, source, target, late=False) -> None:
    for entry in _PLAN:
        fault = entry["fault"]
        if (bool(fault.get("late")) != late or fault.get("free") is not None or fault.get("after_write")
                or not _matches(fault, point, source, target)):
            continue
        if entry["seen"] < fault.get("pass", 0):
            entry["seen"] += 1
            continue
        times = fault.get("times")
        if times is not None and entry["fired"] >= times:
            continue
        entry["fired"] += 1
        if fault.get("partial") is not None:
            try:
                Path(target).write_bytes(fault["partial"].encode())
            except OSError:
                pass
        raise _error(fault, point)


def _after(point, source, target) -> None:
    _before(point, source, target, late=True)
    for entry in _PLAN:
        fault = entry["fault"]
        if fault.get("after_write") and _matches(fault, point, source, target):
            path, text = fault["after_write"]
            Path(path).write_bytes(text.encode())


def _free(point, path, actual):
    for entry in _PLAN:
        fault = entry["fault"]
        if fault.get("free") is not None and _matches(fault, point, None, path):
            return fault["free"]
    return actual


class _OsProxy:
    """`os` for one module, with its `replace` behind a point."""

    def __init__(self, point):
        self._point = point

    def __getattr__(self, name):
        return getattr(os, name)

    def replace(self, source, target):
        _before(self._point, source, target)
        os.replace(source, target)
        _after(self._point, source, target)


class _ShutilProxy:
    """`shutil` for one module, with its `disk_usage` behind a point."""

    def __init__(self, point):
        self._point = point

    def __getattr__(self, name):
        return getattr(shutil, name)

    def disk_usage(self, path):
        value = shutil.disk_usage(path)
        return value._replace(free=_free(self._point, path, value.free))


def _wrap_copy(module, point):
    original = module._copy

    def copy(source, destination, row):
        _before(point, source, destination)
        original(source, destination, row)
        _after(point, source, destination)

    return original, copy


def _wrap_receipt(module, point):
    original = module.atomic_receipt

    def receipt(path, value):
        _PHASE[0] = value.get("phase") if isinstance(value, dict) else None
        try:
            _before(point, None, path)
            original(path, value)
            _after(point, None, path)
        finally:
            _PHASE[0] = None

    return original, receipt


_installed: list[tuple[object, str, object]] = []


def _install() -> None:
    """Put every point in place once; with an empty plan each passes straight through."""
    if _installed:
        return

    def put(owner, name, value):
        _installed.append((owner, name, getattr(owner, name)))
        setattr(owner, name, value)

    for module, name in [(installed, "installed"), (replacement, "replacement"), (checkpoint, "checkpoint")]:
        put(module, "os", _OsProxy(f"{name}.replace"))
        put(module, "_copy", _wrap_copy(module, f"{name}.copy")[1]) if hasattr(module, "_copy") else None
    for module, name in [(installed, "installed"), (replacement, "replacement")]:
        put(module, "shutil", _ShutilProxy(f"{name}.disk_free"))
    for module, name in [(installed, "installed"), (replacement, "replacement"), (checkpoint, "checkpoint"),
                         (restart, "restart"), (drafts, "drafts")]:
        put(module, "atomic_receipt", _wrap_receipt(module, f"{name}.atomic_receipt")[1])
    unlink = Path.unlink

    def guarded_unlink(path, *args, **kwargs):
        _before("installed.unlink", None, path)
        return unlink(path, *args, **kwargs)

    put(Path, "unlink", guarded_unlink)
    save = storage.UpdateStore.save

    def guarded_save(self, identity, phase, *args, **kwargs):
        _PHASE[0] = phase
        try:
            _before("storage.save", None, self.root / "current.json")
        finally:
            _PHASE[0] = None
        return save(self, identity, phase, *args, **kwargs)

    put(storage.UpdateStore, "save", guarded_save)
    # Local diagnostics: its os.replace (the snapshot and a saved report), its snapshot write, and
    # its writer thread's start.
    put(diagnostics, "os", _OsProxy("diagnostics.replace"))
    write_snapshot = diagnostics.LocalDiagnostics._write_snapshot

    def guarded_write_snapshot(self, rows):
        _before("diagnostics.write", None, self.path)
        return write_snapshot(self, rows)

    put(diagnostics.LocalDiagnostics, "_write_snapshot", guarded_write_snapshot)
    thread_start = threading.Thread.start

    def guarded_start(self):
        owner = getattr(getattr(self, "_target", None), "__self__", None)
        if self.name == "local-diagnostics" and isinstance(owner, diagnostics.LocalDiagnostics):
            _before("diagnostics.writer_start", None, owner.path)
        return thread_start(self)

    put(threading.Thread, "start", guarded_start)
    for cls in (replacement.PortableReplacement, installed.InstalledReplacement):
        def guarded_rollback(self, *args, _original=cls.rollback, **kwargs):
            _before("replacement.rollback", None, self.live)
            return _original(self, *args, **kwargs)

        put(cls, "rollback", guarded_rollback)


def arm(faults: list[dict]):
    """Arm `faults`; returns the function that disarms them."""
    _install()
    for fault in faults:
        assert fault.get("source") is not None or fault.get("target") is not None, fault
    _PLAN[:] = [{"fault": dict(fault), "seen": 0, "fired": 0} for fault in faults]

    def disarm():
        _PLAN.clear()

    return disarm


def resolve(faults: list[dict], root: Path) -> list[dict]:
    """A scenario's faults, with their paths relative to `root` made absolute."""
    resolved = []
    for fault in faults:
        fault = dict(fault)
        for key in ("source", "target"):
            if fault.get(key) is not None:
                fault[key] = str(root / fault[key])
        if fault.get("after_write"):
            path, text = fault["after_write"]
            fault["after_write"] = [str(root / path), text]
        resolved.append(fault)
    return resolved
