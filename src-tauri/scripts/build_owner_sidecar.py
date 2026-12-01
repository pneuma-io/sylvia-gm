"""Build the Rust owner sidecar and stage the files it ships, for Tauri bundling.

Tauri's ``externalBin`` takes ``binaries/sylvia-gm-owner-<target triple>[.exe]`` and installs it
beside the Sylvia GM program as ``sylvia-gm-owner[.exe]``. Tauri's ``resources`` takes
``owner-resources/`` and installs it as ``resources/``: beside the programs on Windows, and in
``usr/lib/<product>/resources`` in the Linux AppImage. The owner finds that folder by its marker
file (``sylvia_base::resources``) and reads every shipped file from it at its repository path:

- the declared data files of ``src-tauri/sidecar-data-files.json`` (the bundled rulesets, the
  Severed Lands Setting and ``src/sylvia_gm/campaign``), except the Builder skill documents,
  which the Rust owner compiles in;
- the selected Campaign Plans (``bundled_plan_files``);
- ``config/config.yaml``, the shipped defaults;
- ``webui/``, the browser files of ``src-tauri/webui-data-files.json``, for ``--webui``;
- on Windows, ``native/``: the speech libraries the ``dictation`` build loads, staged and hash-checked
  by ``docs/rust-port/tools/stage_dictation_natives.sh``.

Python's PyInstaller build carried the same files inside its one-file program. Run from the
repository root as ``uv run --locked --all-extras --python 3.12 python src-tauri/scripts/build_owner_sidecar.py``
(Tauri's ``beforeBuildCommand``, with ``--python 3.12``); the Windows speech staging needs that environment's
``dictation`` extra, Git Bash and the MSVC Build Tools.
"""

from __future__ import annotations

import hashlib
import json
import os
import shlex
import shutil
import subprocess
import sys
from pathlib import Path

from sylvia_gm.application.bundled_campaign_plans import bundled_plan_files
from sylvia_gm.build_workspace import BuildWorkspace
from sylvia_gm.domain.package_library import validate_portable_path

# Declared data roots of sidecar-data-files.json. The owner reads each at its repository path.
_DATA_ROOTS = (
    "rulesets/srd-lite",
    "rulesets/riichi-mahjong",
    "campaign-settings/severed-lands",
    "src/sylvia_gm/agent/skills",
    "src/sylvia_gm/campaign",
)

# Declared, checked, and not staged: `sylvia-agent` compiles the Builder skill documents in.
_COMPILED_IN_ROOTS = ("src/sylvia_gm/agent/skills",)

# The marker `sylvia_base::resources::MARKER` looks for at the top of the staged folder.
_MARKER = "sylvia-gm-resources.json"

# What `dictation::speech::verify` loads from `native/` (stage_dictation_natives.sh checks hashes).
_DICTATION_NATIVES = (
    "swresample-6.dll",
    "avutil-60.dll",
    "libscipy_openblas64_-ed4f167a5330424524f45258e7ca2c8d.dll",
    "ctranslate2.dll",
    "libiomp5md.dll",
    "onnxruntime.dll",
    "onnxruntime_providers_shared.dll",
    "silero_vad_v6.onnx",
)


def _rust_host_triple() -> str:
    completed = subprocess.run(["rustc", "-vV"], check=True, capture_output=True, text=True)
    for line in completed.stdout.splitlines():
        if line.startswith("host: "):
            return line.removeprefix("host: ").strip()
    raise RuntimeError("rustc did not report its host target triple")


def _contained_data_file(root: Path, path: Path) -> Path:
    resolved = path.resolve()
    if (
        resolved != path.absolute()
        or not resolved.is_relative_to(root.resolve())
        or not path.is_file()
    ):
        raise ValueError(
            "Sidecar data file is missing or outside its declared root; aliases are not allowed"
        )
    return path


def _inventory(path: Path, what: str) -> list[str]:
    document = json.loads(path.read_text(encoding="utf-8"))
    if (
        not isinstance(document, dict)
        or set(document) != {"format", "files"}
        or type(document["format"]) is not int
        or document["format"] != 1
        or not isinstance(document["files"], list)
        or not document["files"]
    ):
        raise ValueError(f"{what} inventory is invalid")
    names, seen = [], set()
    for name in document["files"]:
        if not isinstance(name, str):
            raise ValueError(f"{what} inventory path is invalid")
        validate_portable_path(name)
        if name.casefold() in seen:
            raise ValueError(f"{what} inventory path is duplicated")
        seen.add(name.casefold())
        names.append(name)
    return names


def sidecar_data_files(repository_root: Path) -> list[tuple[Path, str]]:
    """The declared data files to stage, as (source, path under resources/)."""
    inventory = _contained_data_file(
        repository_root, repository_root / "src-tauri/sidecar-data-files.json"
    )
    selected, covered = [], set()
    for name in _inventory(inventory, "Sidecar data"):
        source_root = next((root for root in _DATA_ROOTS if name.startswith(root + "/")), None)
        if source_root is None:
            raise ValueError("Sidecar data inventory path has no declared data root")
        covered.add(source_root)
        declared_root = repository_root / source_root
        if not declared_root.resolve().is_relative_to(repository_root.resolve()):
            raise ValueError("Sidecar data root is outside the repository")
        source = _contained_data_file(declared_root, repository_root / name)
        if source_root not in _COMPILED_IN_ROOTS:
            selected.append((source, name))
    if covered != set(_DATA_ROOTS):
        raise ValueError("Sidecar data inventory must cover every declared data root")
    return selected


def campaign_plan_files(repository_root: Path) -> list[tuple[Path, str]]:
    """The selected public Plans, never unrelated drafts or working directories."""
    root = repository_root / "campaign-plans"
    return [
        (path, (Path("campaign-plans") / path.relative_to(root)).as_posix())
        for path in bundled_plan_files(root)
    ]


def webui_files(repository_root: Path) -> list[tuple[Path, str]]:
    """The declared browser assets, with containment checked before reads."""
    inventory = _contained_data_file(
        repository_root, repository_root / "src-tauri/webui-data-files.json"
    )
    names = _inventory(inventory, "WebUI data")
    if "app.html" not in {name.casefold() for name in names}:
        raise ValueError("WebUI data inventory must include app.html")
    frontend = repository_root / "src-tauri/frontend"
    return [(_contained_data_file(frontend, frontend / name), f"webui/{name}") for name in names]


def stage_resources(staging: Path, files: list[tuple[Path, str]]) -> list[str]:
    """Copy each file to its path under a fresh staging folder and write the marker."""
    staging.mkdir()
    staged, seen = [], set()
    for source, name in files:
        validate_portable_path(name)
        if name.casefold() in seen or name == _MARKER:
            raise ValueError(f"Owner resource path is duplicated: {name}")
        seen.add(name.casefold())
        target = staging / name
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(source, target)
        staged.append(name)
    staged.sort()
    marker = {"format": 1, "files": staged}
    (staging / _MARKER).write_text(json.dumps(marker, indent=1) + "\n", encoding="utf-8", newline="\n")
    return staged


def stage_dictation(repository_root: Path, work: Path) -> tuple[Path, Path]:
    """Windows: the shipped speech libraries and the import libraries the build links against."""
    # The pinned library hashes are the CPython 3.12 wheels' (onnxruntime's DLLs differ by
    # Python version), the reference interpreter the port and 0.4.1 used.
    if sys.version_info[:2] != (3, 12):
        raise RuntimeError("Build the Windows owner from a Python 3.12 environment (uv run --python 3.12)")
    bash = shutil.which("bash")
    if bash is None:
        raise RuntimeError("The Windows owner build needs Git Bash to stage the speech libraries")
    folder = work / "dictation"
    subprocess.run(
        [bash, "docs/rust-port/tools/stage_dictation_natives.sh", folder.as_posix()],
        cwd=repository_root,
        check=True,
    )
    native = folder / "native"
    missing = [name for name in _DICTATION_NATIVES if not (native / name).is_file()]
    if missing:
        raise RuntimeError(f"Speech library staging is incomplete: {missing}")
    return native, folder / "ct2-lib"


def build_owner(repository_root: Path, target_triple: str, link_path: Path | None) -> Path:
    """`cargo build --release` of the owner for the target, with speech on Windows."""
    windows = target_triple.endswith("windows-msvc")
    command = [
        "cargo", "build", "--release", "--locked",
        "-p", "sylvia-owner", "--bin", "sylvia-gm-owner",
        "--target", target_triple,
    ]
    environment = os.environ.copy()
    if windows:
        command.extend(["--features", "dictation"])
        environment["LIBRARY_PATH"] = str(link_path)
    # Source paths compiled into the program (panic locations) name no folder on this machine.
    home = Path.home()
    remaps = {
        repository_root.resolve(): "sylvia-gm",
        Path(environment.get("CARGO_HOME") or home / ".cargo").resolve(): "cargo",
        Path(environment.get("RUSTUP_HOME") or home / ".rustup").resolve(): "rustup",
    }
    # CARGO_ENCODED_RUSTFLAGS separates flags with 0x1F, so paths with spaces stay whole.
    flags = environment.pop("RUSTFLAGS", "").split()
    flags += [f"--remap-path-prefix={source}={alias}" for source, alias in remaps.items()]
    environment["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join(flags)
    target_dir = Path(environment.get("CARGO_TARGET_DIR") or repository_root / "target")
    # C and C++ compiled by build scripts (ct2rs's cxx bridge on Windows) keep `__FILE__`, which
    # --remap-path-prefix doesn't reach: MSVC trims the same folders with /d1trimfile, GCC and
    # Clang with -ffile-prefix-map. CC_SHELL_ESCAPED_FLAGS lets the quoted paths keep their spaces.
    folders = [target_dir.resolve(), *remaps]
    if windows:
        c_flags = [f"/d1trimfile:{folder}\\" for folder in folders]
    else:
        c_flags = [f"-ffile-prefix-map={folder}=." for folder in folders]
    triple = target_triple.replace("-", "_")
    for name in (f"CFLAGS_{triple}", f"CXXFLAGS_{triple}"):
        existing = environment.get(name, "").strip()
        environment[name] = " ".join(filter(None, [existing, *(shlex.quote(flag) for flag in c_flags)]))
    environment["CC_SHELL_ESCAPED_FLAGS"] = "1"
    subprocess.run(command, cwd=repository_root, env=environment, check=True)
    built = target_dir / target_triple / "release" / f"sylvia-gm-owner{'.exe' if windows else ''}"
    if not built.is_file() or built.stat().st_size == 0:
        raise RuntimeError(f"cargo did not create {built}")
    return built


def main() -> int:
    tauri_root = Path(__file__).resolve().parents[1]
    repository_root = tauri_root.parent
    target_triple = os.environ.get("TAURI_ENV_TARGET_TRIPLE") or _rust_host_triple()
    windows = target_triple.endswith("windows-msvc")
    suffix = ".exe" if windows else ""

    # Each build owns a fresh directory under its source checkout. Never clean a global build
    # root that may belong to another live task.
    owned_parent = repository_root / ".owner-build"
    owned_parent.mkdir(parents=True, exist_ok=True)
    invocation = BuildWorkspace.create(owned_parent)
    work_root = invocation.path
    if not work_root.is_relative_to(owned_parent.resolve()):
        raise RuntimeError("Sidecar build directory escaped its owning checkout")

    files = [
        *sidecar_data_files(repository_root),
        *campaign_plan_files(repository_root),
        (_contained_data_file(repository_root, repository_root / "config/config.yaml"), "config/config.yaml"),
        *webui_files(repository_root),
    ]
    link_path = None
    if windows:
        native, link_path = stage_dictation(repository_root, work_root)
        files.extend((native / name, f"native/{name}") for name in _DICTATION_NATIVES)

    built = build_owner(repository_root, target_triple, link_path)

    # Tauri bundles owner-resources/ as resources/; a fresh folder keeps stale files out.
    resources = tauri_root / "owner-resources"
    if resources.exists():
        shutil.rmtree(resources)
    staged = stage_resources(resources, files)
    print(f"Staged {len(staged)} owner resources in {resources}")

    binaries = tauri_root / "binaries"
    binaries.mkdir(parents=True, exist_ok=True)
    destination = binaries / f"sylvia-gm-owner-{target_triple}{suffix}"
    shutil.copy2(built, destination)
    digest = hashlib.sha256(destination.read_bytes()).hexdigest()
    print(f"Built {destination} ({destination.stat().st_size} bytes, sha256={digest})")
    receipt = invocation.finish(destination, keep=os.environ.get("SYLVIA_KEEP_OWNER_BUILD") == "1")
    print(f"Invocation build work: {receipt['cleanup']}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
