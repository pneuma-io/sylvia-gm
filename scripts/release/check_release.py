"""Check what a Sylvia GM release ships: its inputs in the source, and the built artifacts.

    python scripts/release/check_release.py source [--forbidden-name-file F]
    python scripts/release/check_release.py windows <release folder> [--forbidden-name-file F]
        [--dictation-model M]
    python scripts/release/check_release.py linux <release folder> [--forbidden-name-file F]

`source` needs only the checkout, cargo and the crate sources; check.sh runs it. `windows` and
`linux` check a release folder the build wrote (build_release.py runs them before it finishes):
the layout and its hashes, the portable ZIP or the AppImage's contents, the payload beside the
owner, notices, and no private names or build-machine paths in what ships. `--dictation-model`
(a folder with the pinned speech model, which does not ship) also transcribes a synthesised clip
with the shipped owner in the portable and installed layouts. Each check prints one line; the
command exits 1 if any fails. docs/rust-port/release-build.md maps each check to the Python test
it replaces.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import shutil
import struct
import subprocess
import sys
import tempfile
import wave
from collections.abc import Callable
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.path.insert(1, str(Path(__file__).resolve().parents[1]))

import build_notices  # noqa: E402
import release_lib as lib  # noqa: E402

ROOT = lib.ROOT
WEBUI_INVENTORY = ROOT / "src-tauri/webui-data-files.json"
FRONTEND = ROOT / "src-tauri/frontend"
# The files the Windows speech runtime loads, by SHA-256 (third-party-ports.md).
SPEECH_NATIVES = {
    "swresample-6.dll": "3d950dfb94a55fc3b25fdd55ea4c49aa0361506d0c304d2615d3fa49a21634ad",
    "avutil-60.dll": "4afe3a74c43b9860d64ebdbdaef30b8758d907a1d3128ff8fc0e28d3b7227008",
    "libscipy_openblas64_-ed4f167a5330424524f45258e7ca2c8d.dll": (
        "ed4f167a5330424524f45258e7ca2c8d7f03c0cba1f30ee4985553ac1f88ecf8"
    ),
    "ctranslate2.dll": "ca1127837d032bf8217d0cbcd68e8cef1f93bda3111eff00ced98795d9e51160",
    "libiomp5md.dll": "982233366b0afcda1e0f55a0b134097e35b779613f54ddb69e685e6cd06b755f",
    "onnxruntime.dll": "aa7737cc5c987286f09f6f12304fa786ea697b11b4ca7ab59a027ff4ce343a9c",
    "onnxruntime_providers_shared.dll": (
        "029af27204cff24103c5837a0eb507e4a31ef269116f400c6b25c5457ddc9a32"
    ),
    "silero_vad_v6.onnx": "4cbf549b8326f60f80f2536d9eefeb450a9abe83365a098031c89719f1be17d2",
}
# Shipped text that must never present WebView2 as a requirement (Windows 11 has it).
NO_WEBVIEW2_REQUIREMENT = ("README.md",)
_REFERENCE = re.compile(r"""(?:src|href)="([^"#?:]+)"|url\(\s*['"]?([^'")#?:]+)['"]?\s*\)""")


class CheckError(Exception):
    """One check's failure, with the reason."""


Results = list[tuple[str, bool, str]]


def run(results: Results, name: str, check: Callable[[], str | None]) -> None:
    try:
        detail = check() or ""
        results.append((name, True, detail))
    except (
        CheckError,
        lib.ReleaseError,
        build_notices.NoticeError,
        OSError,
        ValueError,
        KeyError,
    ) as error:
        results.append((name, False, str(error) or type(error).__name__))


# ---------------------------------------------------------------------------------------------
# Source checks


def check_versions() -> str:
    version = lib.release_version()
    return (
        f"{version.version} on the {version.channel} channel; installer {version.windows_installer}"
    )


def check_notices() -> str:
    stale = [
        path.relative_to(ROOT).as_posix()
        for path, raw in build_notices.outputs().items()
        if not path.is_file() or path.read_bytes() != raw
    ]
    if stale:
        raise CheckError(f"out of date (run build_notices.py write): {', '.join(stale)}")
    lib.notice_files(ROOT)
    return "dependency-notices.txt and the covered source match the locked crates"


def check_stdlib_notice() -> str:
    """The Rust standard library's notice is the one the pinned toolchain carries."""
    sysroot = subprocess.run(
        ["rustc", "--print", "sysroot"], cwd=ROOT, check=True, capture_output=True, text=True
    ).stdout.strip()
    shipped = (ROOT / "licenses/RUST-STDLIB-COPYRIGHT-library.html").read_bytes()
    toolchain = Path(sysroot) / "share/doc/rust/COPYRIGHT-library.html"
    if not toolchain.is_file():
        return "skipped: this toolchain has no share/doc/rust/COPYRIGHT-library.html"
    if toolchain.read_bytes() != shipped:
        raise CheckError(
            "licenses/RUST-STDLIB-COPYRIGHT-library.html is not the pinned toolchain's"
        )
    return f"matches {Path(sysroot).name}"


def _png_size(raw: bytes) -> list[int]:
    if raw[:8] != b"\x89PNG\r\n\x1a\n" or raw[25] != 6:
        raise CheckError("not an RGBA PNG")
    return list(struct.unpack(">II", raw[16:24]))


def check_tutorial_assets() -> str:
    """The tutorial artwork and every runtime crop keep their recorded bytes and sizes."""
    manifest = json.loads((ROOT / "branding/sprites/provenance.json").read_text(encoding="utf-8"))
    inventory = set(json.loads(WEBUI_INVENTORY.read_text(encoding="utf-8"))["files"])
    for sheet in manifest["sheets"]:
        raw = (ROOT / sheet["file"]).read_bytes()
        if hashlib.sha256(raw).hexdigest() != sheet["sha256"] or _png_size(raw) != sheet["size"]:
            raise CheckError(f"{sheet['file']} differs from its record")
    for sprite in manifest["sprites"]:
        raw = (ROOT / sprite["file"]).read_bytes()
        if hashlib.sha256(raw).hexdigest() != sprite["sha256"] or _png_size(raw) != sprite["size"]:
            raise CheckError(f"{sprite['file']} differs from its record")
        left, top, right, bottom = sprite["source_bounds"]
        if sprite["size"] != [right - left + 12, bottom - top + 12]:
            raise CheckError(f"{sprite['file']} is not its source crop")
        runtime = Path(sprite["file"]).relative_to("src-tauri/frontend").as_posix()
        if runtime not in inventory:
            raise CheckError(f"{runtime} is not in the WebUI inventory")
    return f"{len(manifest['sheets'])} sheets, {len(manifest['sprites'])} crops"


def webui_inventory() -> list[str]:
    inventory = json.loads(WEBUI_INVENTORY.read_text(encoding="utf-8"))
    if inventory.get("format") != 1 or set(inventory) != {"format", "files"}:
        raise CheckError("webui-data-files.json is not format 1")
    files = inventory["files"]
    if files != sorted(set(files)):
        raise CheckError("webui-data-files.json must list each file once, sorted")
    for name in files:
        lib.safe_member(name)
    return files


def check_webui_inventory() -> str:
    """Explicit and complete: listed files exist, and every local file a page uses is listed."""
    files = webui_inventory()
    for name in files:
        lib.regular_file(FRONTEND / name, f"frontend/{name}")
    listed = set(files)
    for page in [name for name in files if name.endswith((".html", ".css"))]:
        text = (FRONTEND / page).read_text(encoding="utf-8")
        for match in _REFERENCE.finditer(text):
            reference = match.group(1) or match.group(2)
            if reference.startswith(("data", "/", "asset")):
                continue
            target = (Path(page).parent / reference).as_posix()
            if target not in listed:
                raise CheckError(f"{page} uses {target}, which the inventory leaves out")
    return f"{len(files)} files; every page reference listed"


def check_resources() -> str:
    """The Tauri bundle maps only contained files, with the legal texts and notices."""
    total = 0
    for platform in ("windows", "linux"):
        files = lib.tauri_resources(ROOT, platform, include_staged=False)
        total = max(total, len(files))
        for name in (
            lib.NOTICES_PATH,
            *lib.COMPANIONS,
            *(f"licenses/{n}" for n in lib.LEGAL_FILES),
        ):
            if name not in files:
                raise CheckError(f"the {platform} bundle does not map {name}")
        native = [name for name in files if name.startswith("resources/native/")]
        if platform == "linux" and native:
            raise CheckError("the Linux bundle maps the Windows speech runtime")
    return f"{total} mapped files besides the owner's staged resources"


def check_speech_natives_pinned() -> str:
    """The staging script, the port's table and this check pin the same eight files."""
    script = (ROOT / "docs/rust-port/tools/stage_dictation_natives.sh").read_text(encoding="utf-8")
    table = (ROOT / "docs/rust-port/third-party-ports.md").read_text(encoding="utf-8")
    for name, digest in SPEECH_NATIVES.items():
        if f"{digest}  {name}" not in script:
            raise CheckError(f"stage_dictation_natives.sh does not pin {name}")
        if digest not in table:
            raise CheckError(f"third-party-ports.md does not pin {name}")
    return f"{len(SPEECH_NATIVES)} files"


def check_no_webview2_requirement() -> str:
    for name in NO_WEBVIEW2_REQUIREMENT:
        text = (ROOT / name).read_text(encoding="utf-8")
        if re.search(r"WebView2[^.\n]*(required|must)|(requires?|need)[^.\n]*WebView2", text, re.I):
            raise CheckError(f"{name} presents WebView2 as a requirement")
    for raw, label in ((lib.PORTABLE_README, "README-PORTABLE.txt"),):
        if b"WebView2" in raw:
            raise CheckError(f"{label} mentions WebView2")
    return "none"


def identity_check(name_file: Path | None, paths: list[tuple[Path, str]]) -> Callable[[], str]:
    """No private literal name in the scanned files, archives included (external list)."""

    def check() -> str:
        if name_file is None:
            return "skipped: no --forbidden-name-file"
        import check_release_identity as identity

        names = identity.load_names(name_file, ROOT)
        violations, scanned = [], 0
        for base, kind in paths:
            if kind == "source":
                result = identity.check_source(ROOT, name_file)
            else:
                # Links (an AppImage holds library links) point at files scanned in their own right.
                relative = sorted(
                    p.relative_to(base).as_posix()
                    for p in base.rglob("*")
                    if p.is_file() and not p.is_symlink()
                )
                result = identity.scan_paths(base, relative, names)
            violations += result["violations"]
            scanned += result["files_scanned"]
        if violations:
            raise CheckError(f"{len(violations)} private name(s): {violations[:5]}")
        return f"{scanned} files"

    return check


def source_checks(name_file: Path | None) -> Results:
    results: Results = []
    run(results, "version sources agree", check_versions)
    run(results, "notices and covered source are current", check_notices)
    run(results, "Rust standard library notice matches the toolchain", check_stdlib_notice)
    run(results, "tutorial artwork and crops keep their bytes", check_tutorial_assets)
    run(results, "WebUI asset inventory is explicit and complete", check_webui_inventory)
    run(results, "bundle resources are contained and carry the notices", check_resources)
    run(results, "speech runtime files are pinned alike", check_speech_natives_pinned)
    run(results, "no WebView2 requirement in shipped text", check_no_webview2_requirement)
    run(results, "no private names in the source", identity_check(name_file, [(ROOT, "source")]))
    return results


# ---------------------------------------------------------------------------------------------
# Artifact checks


def build_path_needles() -> list[bytes]:
    """Strings that would leak the build machine: the checkout, home, cargo and rustup paths."""
    home = Path.home()
    texts = {str(ROOT), ROOT.as_posix(), str(home), home.as_posix(), "CodexWork"}
    for variable in ("CARGO_HOME", "RUSTUP_HOME"):
        if os.environ.get(variable):
            texts |= {os.environ[variable], Path(os.environ[variable]).as_posix()}
    texts |= {
        str(home / ".cargo"),
        str(home / ".rustup"),
        (home / ".cargo").as_posix(),
        (home / ".rustup").as_posix(),
    }
    needles = []
    for text in sorted(texts):
        if len(text) >= 6:
            needles += [text.encode("utf-8").lower(), text.encode("utf-16-le").lower()]
    return needles


def scan_build_paths(files: dict[str, bytes]) -> str:
    needles = build_path_needles()
    found = [
        name for name, raw in files.items() if any(needle in raw.lower() for needle in needles)
    ]
    if found:
        raise CheckError(f"build-machine paths in: {found[:5]}")
    return f"{len(files)} programs clean"


def check_payload(files: dict[str, bytes], platform: str) -> str:
    """The shipped resources are exactly this build's stage, and the WebUI and natives complete.

    `files` are the shipped files by install-folder path (`resources/...`, `licenses/...`)."""
    expected = lib.tauri_resources(ROOT, platform)
    for name, path in expected.items():
        if name not in files:
            raise CheckError(f"{name} is missing")
        if files[name] != path.read_bytes():
            raise CheckError(f"{name} differs from the source's")
    staged = {name.split("/", 1)[1] for name in expected if name.startswith("resources/")}
    marker = json.loads(files[f"resources/{lib.RESOURCES_MARKER}"])
    if marker.get("format") != 1 or set(marker.get("files", [])) != staged - {lib.RESOURCES_MARKER}:
        raise CheckError("the resources marker does not list exactly the staged files")
    shipped = {name.split("/", 1)[1] for name in files if name.startswith("resources/")}
    if shipped != staged:
        raise CheckError(f"shipped resources differ from the stage: {sorted(shipped ^ staged)[:5]}")
    webui = {name[len("webui/") :] for name in staged if name.startswith("webui/")}
    if webui != set(webui_inventory()):
        raise CheckError("resources/webui is not exactly the WebUI inventory")
    native = {
        name[len("native/") :]: files[f"resources/{name}"]
        for name in staged
        if name.startswith("native/")
    }
    if platform == "windows":
        if set(native) != set(SPEECH_NATIVES):
            odd = sorted(set(native) ^ set(SPEECH_NATIVES))
            raise CheckError(f"resources/native is not the eight speech files: {odd}")
        for name, digest in SPEECH_NATIVES.items():
            if hashlib.sha256(native[name]).hexdigest() != digest:
                raise CheckError(f"speech runtime {name} changed")
    elif native:
        raise CheckError("the Linux build carries the Windows speech runtime")
    for required in (
        "config/config.yaml",
        "rulesets/srd-lite",
        "campaign-plans",
        "campaign-settings/severed-lands",
    ):
        if not any(name == required or name.startswith(required + "/") for name in staged):
            raise CheckError(f"resources/{required} is missing")
    return (
        f"{len(expected)} files, {len(staged)} resources ({len(webui)} WebUI, {len(native)} speech)"
    )


# The dictation check's clip: one sentence from Windows' own speech synthesiser (never a recording
# of a person), and words the pinned model must hear in it.
DICTATION_SENTENCE = "The ranger draws her bow and aims at the goblin by the bridge."
DICTATION_WORDS = ("ranger", "goblin", "bridge")
_SAPI_CLIP = r"""param([string]$Path, [string]$Text)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Speech
$speaker = New-Object System.Speech.Synthesis.SpeechSynthesizer
$english = $speaker.GetInstalledVoices() |
  Where-Object { $_.Enabled -and $_.VoiceInfo.Culture.Name -like 'en-*' } | Select-Object -First 1
if ($english) { $speaker.SelectVoice($english.VoiceInfo.Name) }
$format = New-Object System.Speech.AudioFormat.SpeechAudioFormatInfo(16000,
  [System.Speech.AudioFormat.AudioBitsPerSample]::Sixteen,
  [System.Speech.AudioFormat.AudioChannel]::Mono)
$speaker.SetOutputToWaveFile($Path, $format)
$speaker.Speak($Text)
$speaker.Dispose()
"""


def dictation_check(files: dict[str, bytes], model: Path | None) -> Callable[[], str]:
    """The shipped owner transcribes a clip in the packaged layout (#611).

    `files` are one layout's files by install-folder path. They are written to a fresh folder and
    the owner runs `--dictation-check` there with the environment the desktop gives its speech
    worker, except that `PATH` holds only Windows' own folders and nothing else is passed: no
    `SYLVIA_*` override, so the owner finds `resources\\native` itself, as an installed copy does.
    """

    def check() -> str:
        if model is None:
            return "skipped: no --dictation-model"
        if os.name != "nt":
            raise CheckError("the Windows speech runtime can only run on Windows")
        with tempfile.TemporaryDirectory() as work:
            base = Path(work)
            layout = base / "layout"
            for name, raw in files.items():
                if name == lib.PORTABLE_OWNER or name.startswith("resources/"):
                    (layout / name).parent.mkdir(parents=True, exist_ok=True)
                    (layout / name).write_bytes(raw)
            script, spoken, clip = base / "clip.ps1", base / "spoken.wav", base / "clip.wav"
            script.write_text(_SAPI_CLIP, encoding="utf-8")
            powershell = ["powershell.exe", "-NoProfile", "-NonInteractive"]
            try:
                subprocess.run(
                    [*powershell, "-ExecutionPolicy", "Bypass", "-File", str(script)]
                    + [str(spoken), DICTATION_SENTENCE],
                    check=True,
                    capture_output=True,
                    timeout=120,
                )
                # The worker reads the WAV it writes itself (a 16-byte `fmt ` chunk); SAPI writes
                # WAVEFORMATEX's 18 bytes, so copy the samples into the worker's form.
                with wave.open(str(spoken), "rb") as source, wave.open(str(clip), "wb") as target:
                    target.setparams(source.getparams())
                    target.writeframes(source.readframes(source.getnframes()))
            except (subprocess.SubprocessError, wave.Error, EOFError) as error:
                raise CheckError(f"Windows' speech synthesiser wrote no clip: {error}") from None
            system = os.environ.get("SYSTEMROOT", r"C:\Windows")
            environment = {
                key: os.environ[key]
                for key in ("SYSTEMROOT", "WINDIR", "TEMP", "TMP", "LOCALAPPDATA")
                if key in os.environ
            }
            environment.update(
                PATH=f"{system}\\System32;{system}",
                OMP_NUM_THREADS="2",
                MKL_NUM_THREADS="2",
            )
            owner = [str(layout / lib.PORTABLE_OWNER), "--dictation-check"]
            try:
                # An owner without the mode reads its protocol from stdin: give it none.
                done = subprocess.run(
                    [*owner, str(model.resolve()), str(clip)],
                    cwd=base,
                    env=environment,
                    stdin=subprocess.DEVNULL,
                    capture_output=True,
                    timeout=600,
                )
            except subprocess.TimeoutExpired:
                raise CheckError("the owner did not finish within 10 minutes") from None
        code = done.returncode & 0xFFFFFFFF
        if code != 0:
            output = done.stdout.decode("utf-8", "replace").strip()[:200]
            raise CheckError(f"the owner exited with 0x{code:08X}: {output or 'no output'}")
        text = json.loads(done.stdout)["text"]
        heard = text.lower()
        missing = [word for word in DICTATION_WORDS if word not in heard]
        if missing:
            raise CheckError(f"the transcript {text!r} lacks {missing}")
        return f"heard {text!r}"

    return check


def check_windows(
    folder: Path, name_file: Path | None, dictation_model: Path | None = None
) -> Results:
    results: Results = []
    version = lib.release_version()
    manifest: dict = {}

    def layout() -> str:
        manifest.update(lib.verify_layout(folder, lib.WINDOWS, version))
        return f"{len(manifest['artifacts'])} artifacts, format {manifest['format_version']}"

    run(results, "release layout, hashes and SHA256SUMS", layout)
    if not manifest:
        return results
    names = {record["kind"]: folder / record["name"] for record in manifest["artifacts"]}
    portable: dict[str, bytes] = {}

    def portable_zip() -> str:
        lib.verify_portable(names["portable-exe-zip"])
        portable.update(lib.read_zip(names["portable-exe-zip"]))
        identity = json.loads(portable["BUILD-IDENTITY.json"])
        if identity["source"] != manifest["provenance"]:
            raise CheckError("the portable ZIP was built from another commit")
        inputs = json.loads(portable["SOURCE-INPUTS.json"])
        built_here = (ROOT / ".git").exists() and (
            lib.git(ROOT, "rev-parse", "HEAD").strip() == identity["source"]["source_commit"]
        )
        if built_here and inputs != lib.source_inputs(ROOT):
            raise CheckError("SOURCE-INPUTS.json differs from this checkout")
        rebuilt = folder.parent / f".rebuilt-{os.getpid()}.zip"
        try:
            lib.write_zip(rebuilt, portable)
            if rebuilt.read_bytes() != names["portable-exe-zip"].read_bytes():
                raise CheckError("the portable ZIP is not reproducible from its own members")
        finally:
            rebuilt.unlink(missing_ok=True)
        return f"{len(portable)} files; deterministic; marker and identity verified"

    run(results, "portable ZIP recipe", portable_zip)
    if portable:
        run(
            results,
            "portable payload matches the source",
            lambda: check_payload(portable, "windows"),
        )
        run(
            results,
            "no build-machine paths in the programs",
            lambda: scan_build_paths(
                {name: portable[name] for name in (lib.PORTABLE_DESKTOP, lib.PORTABLE_OWNER)}
            ),
        )
    installed: dict[str, bytes] = {}

    def installer() -> str:
        seven = shutil.which("7z") or next(
            (
                str(p)
                for p in (
                    Path(os.environ.get("PROGRAMFILES", "C:/Program Files")) / "7-Zip/7z.exe",
                )
                if p.is_file()
            ),
            None,
        )
        if seven is None:
            return "skipped: 7-Zip is not installed, so the installer's payload was not opened"
        with tempfile.TemporaryDirectory() as work:
            subprocess.run(
                [seven, "x", "-y", f"-o{work}", str(names["nsis-installer"])],
                check=True,
                capture_output=True,
            )
            base = Path(work)
            for path in base.rglob("*"):
                if path.is_file() and not path.relative_to(base).as_posix().startswith("$"):
                    installed[path.relative_to(base).as_posix()] = path.read_bytes()
        expected = {
            name
            for name in portable
            if name
            not in {
                lib.PORTABLE_MARKER,
                "README-PORTABLE.txt",
                *lib.LEGAL_FILES,
                *lib.PORTABLE_METADATA,
                "ENTRY-HASHES.json",
                lib.PORTABLE_DESKTOP,
            }
        }
        missing = sorted(expected - set(installed))
        if missing:
            raise CheckError(f"the installer lacks {missing[:5]}")
        for name in expected:
            if name != lib.PORTABLE_OWNER and installed[name] != portable[name]:
                raise CheckError(f"the installer's {name} differs from the portable's")
        if installed[lib.PORTABLE_OWNER] != portable[lib.PORTABLE_OWNER]:
            raise CheckError("the installed owner differs from the portable owner")
        return f"{len(installed)} files; payload equals the portable's"

    run(results, "installer payload", installer)
    if portable:
        run(
            results,
            "portable dictation transcribes",
            dictation_check(portable, dictation_model),
        )
    if installed:
        run(
            results,
            "installed dictation transcribes",
            dictation_check(installed, dictation_model),
        )
    with tempfile.TemporaryDirectory() as work:
        base = Path(work)
        for name, raw in {
            **portable,
            **{f"installer/{k}": v for k, v in installed.items()},
        }.items():
            (base / name).parent.mkdir(parents=True, exist_ok=True)
            (base / name).write_bytes(raw)
        run(
            results,
            "no private names in the release",
            identity_check(name_file, [(folder, "files"), (base, "files")]),
        )
    return results


def check_linux(folder: Path, name_file: Path | None) -> Results:
    results: Results = []
    version = lib.release_version()
    manifest: dict = {}

    def layout() -> str:
        manifest.update(lib.verify_layout(folder, lib.LINUX, version))
        return f"{len(manifest['artifacts'])} artifact, format {manifest['format_version']}"

    run(results, "release layout, hashes and SHA256SUMS", layout)
    if not manifest:
        return results
    appimage = folder / manifest["artifacts"][0]["name"]
    with tempfile.TemporaryDirectory() as work:
        files: dict[str, bytes] = {}

        def extract() -> str:
            if not sys.platform.startswith("linux"):
                raise CheckError("the AppImage can only be opened on Linux")
            subprocess.run(
                [str(appimage), "--appimage-extract"],
                cwd=work,
                check=True,
                capture_output=True,
                env={**os.environ, "APPIMAGE_EXTRACT_AND_RUN": "1"},
            )
            base = Path(work) / "squashfs-root"
            for path in base.rglob("*"):
                if path.is_file() and not path.is_symlink():
                    files[path.relative_to(base).as_posix()] = path.read_bytes()
            for name in ("usr/bin/sylvia-gm", "usr/bin/sylvia-gm-owner"):
                if name not in files:
                    raise CheckError(f"the AppImage lacks {name}")
            return f"{len(files)} files"

        run(results, "AppImage opens", extract)
        if files:
            prefix = "usr/lib/Sylvia GM/"
            run(
                results,
                "AppImage payload matches the source",
                lambda: check_payload(
                    {
                        name[len(prefix) :]: raw
                        for name, raw in files.items()
                        if name.startswith(prefix)
                    },
                    "linux",
                ),
            )
            run(
                results,
                "no build-machine paths in the programs",
                lambda: scan_build_paths(
                    {name: files[name] for name in ("usr/bin/sylvia-gm", "usr/bin/sylvia-gm-owner")}
                ),
            )

            def bundled() -> str:
                notices = (folder / "licenses/LINUX-BUNDLED-LIBRARIES.txt").read_text(
                    encoding="utf-8"
                )
                libraries = {
                    Path(name).name
                    for name in files
                    if re.search(r"\.so(\.[0-9]+)*$", name) and not name.startswith(prefix)
                }
                missing = sorted(name for name in libraries if name not in notices)
                if missing:
                    raise CheckError(f"libraries without notices: {missing[:5]}")
                return f"{len(libraries)} bundled libraries named"

            run(results, "every bundled library has its notice", bundled)
            run(
                results,
                "no private names in the release",
                identity_check(
                    name_file, [(folder, "files"), (Path(work) / "squashfs-root", "files")]
                ),
            )
    return results


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    parser.add_argument("what", choices=("source", "windows", "linux"))
    parser.add_argument("folder", nargs="?", type=Path, help="the release folder (windows, linux)")
    parser.add_argument("--forbidden-name-file", type=Path, help="external list of private names")
    parser.add_argument(
        "--dictation-model", type=Path, help="the pinned speech model's folder (windows)"
    )
    arguments = parser.parse_args(argv)
    if arguments.what == "source":
        results = source_checks(arguments.forbidden_name_file)
    elif arguments.folder is None:
        parser.error("a release folder is required")
    elif arguments.what == "windows":
        results = check_windows(
            arguments.folder.resolve(), arguments.forbidden_name_file, arguments.dictation_model
        )
    else:
        results = check_linux(arguments.folder.resolve(), arguments.forbidden_name_file)
    for name, passed, detail in results:
        print(f"{'ok  ' if passed else 'FAIL'} {name}{': ' + detail if detail else ''}")
    return 0 if all(passed for _name, passed, _detail in results) else 1


if __name__ == "__main__":
    raise SystemExit(main())
