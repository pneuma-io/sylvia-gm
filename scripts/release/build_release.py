"""Build the unsigned Sylvia GM release for this platform from a clean checkout.

    python scripts/release/build_release.py windows --output <new folder> --forbidden-name-file F
        --dictation-model M
    python scripts/release/build_release.py linux   --output <new folder> --forbidden-name-file F

Windows writes the NSIS installer and the portable ZIP; Linux (Ubuntu 22.04, so the AppImage runs
on distributions that old) writes the AppImage and LINUX-BUNDLED-LIBRARIES.txt. Both then write
the release layout (release_lib.py) and run check_release.py over it; the build fails if any
check fails. A Windows build needs `--dictation-model`, the pinned speech model's folder (it
does not ship): the checks transcribe a clip with the built owner in its packaged layouts (#611).
Tauri's beforeBuildCommand builds the owner and stages its resources
(src-tauri/scripts/build_owner_sidecar.py). The work folder (Cargo target, bundling tools) is
kept on failure and removed on success unless --keep-work.
"""

from __future__ import annotations

import argparse
import json
import os
import shlex
import shutil
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.path.insert(1, str(Path(__file__).resolve().parents[1]))

import check_release  # noqa: E402
import release_lib as lib  # noqa: E402

ROOT = lib.ROOT
TRIPLES = {"windows": "x86_64-pc-windows-msvc", "linux": "x86_64-unknown-linux-gnu"}
# An AppImage carries the build machine's libraries and needs a C library at least as new as
# theirs. Building on Ubuntu 22.04 keeps the result usable on distributions of that age.
BASELINE_GLIBC = (2, 35)
# The GStreamer plug-ins the web view needs for sound (WebAudio) and nothing else; without a
# folder of its own the bundler copies every plug-in the build machine has.
MEDIA_PLUGINS = (
    "app",
    "audioconvert",
    "audiomixer",
    "audiorate",
    "audioresample",
    "autodetect",
    "coreelements",
    "interleave",
    "playback",
    "pulseaudio",
    "typefindfunctions",
    "volume",
)


def _run(
    command: list[str], *, cwd: Path, env: dict[str, str] | None = None, capture: bool = False
) -> str:
    print("+ " + " ".join(command), flush=True)
    try:
        done = subprocess.run(
            command, cwd=cwd, env=env, check=True, text=True, capture_output=capture
        )
    except (OSError, subprocess.CalledProcessError) as error:
        raise lib.ReleaseError(
            f"{command[0]} {command[1] if len(command) > 1 else ''} failed"
        ) from error
    return done.stdout.strip() if capture else ""


def toolchain() -> dict[str, str]:
    return {
        "cargo": _run(["cargo", "--version"], cwd=ROOT, capture=True),
        "rustc": _run(["rustc", "--version"], cwd=ROOT, capture=True),
        "tauri_cli": _run(["cargo", "tauri", "--version"], cwd=ROOT, capture=True),
    }


def build_environment(work: Path, platform: str) -> dict[str, str]:
    """Cargo's target in the work folder, and no build-machine path in panic locations."""
    environment = dict(os.environ, CARGO_TARGET_DIR=str(work / "target"), CARGO_INCREMENTAL="0")
    if environment.get("RUSTFLAGS", "").strip():
        raise lib.ReleaseError(
            "Pass extra Rust flags through CARGO_ENCODED_RUSTFLAGS, not RUSTFLAGS"
        )
    cargo_home = Path(environment.get("CARGO_HOME") or Path.home() / ".cargo")
    rustup_home = Path(environment.get("RUSTUP_HOME") or Path.home() / ".rustup")
    remaps = [
        (ROOT, "/sylvia/source"),
        (cargo_home, "/cargo"),
        (rustup_home, "/rustup"),
        (Path.home(), "/build-home"),
    ]
    flags = [flag for flag in environment.get("CARGO_ENCODED_RUSTFLAGS", "").split("\x1f") if flag]
    for path, replacement in remaps:
        for spelling in {str(path), path.as_posix()}:
            flags.append(f"--remap-path-prefix={spelling}={replacement}")
    if platform == "windows":
        flags += [
            "-C",
            "link-arg=/PDBALTPATH:%_PDB%",
        ]  # no build path in the program's debug record
        # C and C++ that crates compile with cl.exe (CTranslate2's cxx bridge) keep __FILE__ in
        # assertions; trim the build folders off it as --remap-path-prefix does for Rust.
        # The folders can hold spaces, so the flags are shell-quoted (single quotes keep the
        # backslashes) and cc is told to read them that way.
        trims = " ".join(
            shlex.quote(f"/d1trimfile:{path}\\") for path in (work / "target", ROOT, cargo_home)
        )
        environment["CC_SHELL_ESCAPED_FLAGS"] = "1"
        for name in ("CFLAGS", "CXXFLAGS"):
            variable = f"{name}_x86_64_pc_windows_msvc"
            environment[variable] = " ".join(filter(None, [environment.get(variable, ""), trims]))
    environment["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join(flags)
    return environment


def _glibc() -> tuple[int, int]:
    name, _, version = os.confstr("CS_GNU_LIBC_VERSION").partition(" ")  # type: ignore[attr-defined]
    major, minor = version.split(".")[:2]
    if name != "glibc":
        raise lib.ReleaseError("The build machine's C library is not glibc")
    return int(major), int(minor)


def _os_release() -> str:
    for line in Path("/etc/os-release").read_text(encoding="utf-8").splitlines():
        if line.startswith("PRETTY_NAME="):
            return line.partition("=")[2].strip().strip('"')
    raise lib.ReleaseError("The build machine does not describe its system")


def _tools_digest(folder: Path) -> str:
    import hashlib

    digest = hashlib.sha256()
    for path in sorted(p for p in folder.iterdir() if p.is_file() and not p.is_symlink()):
        digest.update(path.name.encode() + b"\0" + hashlib.sha256(path.read_bytes()).digest())
    return digest.hexdigest()


def build(
    platform: str,
    output: Path,
    name_file: Path,
    keep_work: bool,
    allow_newer_glibc: bool,
    qualification: dict[str, str],
    tools_copy: Path | None = None,
    tools_sha256: str | None = None,
    dictation_model: Path | None = None,
) -> None:
    version = lib.release_version()
    if platform == "windows" and dictation_model is None:
        raise lib.ReleaseError("A Windows build needs --dictation-model for the dictation check")
    lib.require_clean_tree(ROOT)
    if output.exists():
        raise lib.ReleaseError(f"{output} already exists")
    if platform == "linux":
        if not sys.platform.startswith("linux"):
            raise lib.ReleaseError("Build the Linux release on Linux")
        if _glibc() > BASELINE_GLIBC and not allow_newer_glibc:
            raise lib.ReleaseError(
                "Build Linux releases on Ubuntu 22.04 (glibc 2.35) so they run on older systems"
            )
    elif os.name != "nt":
        raise lib.ReleaseError("Build the Windows release on Windows")
    source_failures = [row for row in check_release.source_checks(name_file) if not row[1]]
    if source_failures:
        raise lib.ReleaseError(
            f"Source checks failed: {[row[0] + ': ' + row[2] for row in source_failures]}"
        )
    inputs = lib.source_inputs(ROOT)
    notices = lib.notice_files(ROOT)
    source = lib.provenance(ROOT)
    tools = toolchain()
    work = output.parent / f".{output.name}-work"
    work.mkdir(parents=True, exist_ok=False)
    print(f"work folder (kept on failure): {work}", flush=True)
    environment = build_environment(work, platform)
    command = ["cargo", "tauri", "build", "--ci", "--no-sign", "--bundles"]
    if platform == "windows":
        command += [
            "nsis",
            "--config",
            json.dumps({"version": version.windows_installer}, separators=(",", ":")),
        ]
    else:
        environment["XDG_CACHE_HOME"] = str(work / "cache")
        if tools_copy is not None:
            # A kept copy of the bundling tools an earlier build ran; the bundler downloads them
            # (one from a moving "continuous" release) only when its cache lacks them.
            if _tools_digest(tools_copy) != tools_sha256:
                raise lib.ReleaseError(
                    "The kept AppImage tools do not match their recorded SHA-256"
                )
            (work / "cache/tauri").mkdir(parents=True)
            for item in sorted(tools_copy.iterdir()):
                if item.is_file() and not item.is_symlink():
                    shutil.copyfile(item, work / "cache/tauri" / item.name)
                    (work / "cache/tauri" / item.name).chmod(0o755)
        environment["APPIMAGE_EXTRACT_AND_RUN"] = "1"
        plugins = work / "media-plugins"
        plugins.mkdir()
        system = Path(f"/usr/lib/{os.uname().machine}-linux-gnu/gstreamer-1.0")
        for name in MEDIA_PLUGINS:
            shutil.copyfile(
                lib.regular_file(system / f"libgst{name}.so", f"GStreamer plug-in {name}"),
                plugins / f"libgst{name}.so",
            )
        environment["GSTREAMER_PLUGINS_DIR"] = str(plugins)
        environment.pop("GSTREAMER_INCLUDE_BAD_PLUGINS", None)
        command += ["appimage"]
    _run(command, cwd=ROOT / "src-tauri", env=environment)
    if lib.source_inputs(ROOT) != inputs or lib.notice_files(ROOT) != notices:
        raise lib.ReleaseError("The source changed during the build")
    bundle = work / "target/release/bundle"
    if platform == "windows":
        installers = sorted((bundle / "nsis").glob("*.exe"))
        if len(installers) != 1:
            raise lib.ReleaseError("Tauri must produce exactly one NSIS installer")
        portable = work / f"sylvia-gm-{version.version}-windows-x86_64-portable.zip"
        owner = ROOT / f"src-tauri/binaries/sylvia-gm-owner-{TRIPLES['windows']}.exe"
        members = lib.portable_members(
            ROOT, desktop=work / "target/release/sylvia-gm.exe", owner=owner
        )
        lib.assemble_portable(
            portable, members=members, source=source, toolchain=tools, inputs=inputs
        )
        lib.assemble_layout(
            output=output,
            platform=lib.WINDOWS,
            version=version,
            artifacts=[(installers[0], "nsis-installer"), (portable, "portable-exe-zip")],
            source=source,
            toolchain=tools,
            qualification=qualification,
            notices=notices,
            license_bytes=(ROOT / "LICENSE").read_bytes(),
        )
        results = check_release.check_windows(output, name_file, dictation_model)
    else:
        import build_linux_bundled_notices as bundled

        images = sorted((bundle / "appimage").glob("*.AppImage"))
        appdirs = sorted(path for path in (bundle / "appimage").glob("*.AppDir") if path.is_dir())
        if len(images) != 1 or len(appdirs) != 1:
            raise lib.ReleaseError("Tauri must produce exactly one AppImage and its AppDir")
        product = json.loads((ROOT / "src-tauri/tauri.conf.json").read_text(encoding="utf-8"))[
            "productName"
        ]
        system = _os_release()
        notice_path = work / bundled.NOTICES_NAME
        bundled.write_notices(appdirs[0], notice_path, own_folder=str(product), build_system=system)
        glibc = _glibc()
        digest = _tools_digest(work / "cache/tauri")
        if tools_sha256 is not None and digest != tools_sha256:
            raise lib.ReleaseError("The bundler replaced or added to the kept AppImage tools")
        lib.assemble_layout(
            output=output,
            platform=lib.LINUX,
            version=version,
            artifacts=[(images[0], "appimage")],
            source=source,
            toolchain={
                **tools,
                "appimage_tools_sha256": digest,
                "appimage_tools_source": "kept copy" if tools_copy else "downloaded by the bundler",
                "build_system": system,
                "glibc": f"{glibc[0]}.{glibc[1]}",
            },
            qualification=qualification,
            notices=notices,
            license_bytes=(ROOT / "LICENSE").read_bytes(),
            bundled_notices=notice_path.read_bytes(),
        )
        results = check_release.check_linux(output, name_file)
    for name, passed, detail in results:
        print(f"{'ok  ' if passed else 'FAIL'} {name}{': ' + detail if detail else ''}")
    if not all(passed for _name, passed, _detail in results):
        raise lib.ReleaseError(f"The release checks failed; the release folder is {output}")
    if not keep_work:
        shutil.rmtree(work, ignore_errors=True)
    print(f"built {output}")


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    parser.add_argument("platform", choices=("windows", "linux"))
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--forbidden-name-file", type=Path, required=True)
    parser.add_argument("--keep-work", action="store_true")
    parser.add_argument("--allow-newer-glibc", action="store_true", help="trial Linux builds only")
    parser.add_argument(
        "--qualification",
        default="pending",
        choices=lib.QUALIFICATION_STATES,
        help="the state recorded for every qualification field (default pending)",
    )
    parser.add_argument(
        "--appimage-tools", type=Path, help="a kept copy of the AppImage bundling tools"
    )
    parser.add_argument(
        "--appimage-tools-sha256", help="the appimage_tools_sha256 an earlier build recorded for it"
    )
    parser.add_argument(
        "--dictation-model",
        type=Path,
        help="the pinned speech model's folder (required for windows; it does not ship)",
    )
    arguments = parser.parse_args(argv)
    if (arguments.appimage_tools is None) != (arguments.appimage_tools_sha256 is None):
        parser.error("--appimage-tools and --appimage-tools-sha256 go together")
    keys = lib.PLATFORMS[arguments.platform].qualification_keys
    try:
        build(
            arguments.platform,
            arguments.output.resolve(),
            arguments.forbidden_name_file,
            arguments.keep_work,
            arguments.allow_newer_glibc,
            dict.fromkeys(keys, arguments.qualification),
            arguments.appimage_tools,
            arguments.appimage_tools_sha256,
            arguments.dictation_model,
        )
    except lib.ReleaseError as error:
        print(f"release build: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
