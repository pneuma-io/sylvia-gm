"""Shared pieces of the Rust release build: versions, the release layout and archives.

Maintainer tooling, Python standard library only; nothing here ships. The layout keeps the
0.4.1 shape (format 3 became 4 when the Python toolchain fields went away): the artifacts,
LICENSE, licenses/dependency-notices.txt with its companions, UNSIGNED.txt,
release-manifest.json and SHA256SUMS.txt, every byte listed and nothing else present.
"""

from __future__ import annotations

import hashlib
import io
import json
import os
import re
import shutil
import subprocess
import tempfile
import tomllib
import zipfile
from collections.abc import Iterable, Mapping, Sequence
from dataclasses import dataclass
from datetime import UTC, datetime
from pathlib import Path, PurePosixPath

ROOT = Path(__file__).resolve().parents[2]
FORMAT_VERSION = 4
NOTICES_SOURCE = "dependency-notices.txt"
NOTICES_PATH = "licenses/dependency-notices.txt"
# The notice's companions: the Rust standard library's texts and the MPL-2.0 source.
STDLIB_COMPANIONS = (
    "licenses/RUST-STDLIB-COPYRIGHT",
    "licenses/RUST-STDLIB-COPYRIGHT-library.html",
    "licenses/RUST-STDLIB-LICENSE-APACHE",
    "licenses/RUST-STDLIB-LICENSE-MIT",
)
COVERED_COMPANIONS = (
    "licenses/COVERED-SOURCE.zip",
    "licenses/COVERED-SOURCE-MAP.json",
    "licenses/COVERED-SOURCE-README.md",
)
COMPANIONS = STDLIB_COMPANIONS + COVERED_COMPANIONS
QUALIFICATION_STATES = ("pending", "passed", "failed", "not_available")
TOOLCHAIN_KEYS = frozenset({"cargo", "rustc", "tauri_cli"})
_VERSION = re.compile(
    r"^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(?:-alpha\.([1-9][0-9]*))?$"
)
_SHA256 = re.compile(r"^[0-9a-f]{64}$")
_GIT_ID = re.compile(r"^[0-9a-f]{40}$")
_UTC = re.compile(r"^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z$")
_WINDOWS_RESERVED = {"CON", "PRN", "AUX", "NUL"} | {
    f"{p}{n}" for p in ("COM", "LPT") for n in range(1, 10)
}
ZIP_TIME = (1980, 1, 1, 0, 0, 0)


class ReleaseError(ValueError):
    """Release inputs or assembled bytes are not safe and coherent."""


# ---------------------------------------------------------------------------------------------
# Versions


@dataclass(frozen=True)
class Version:
    """The release version and channel every source declares."""

    version: str
    channel: str

    @property
    def windows_installer(self) -> str:
        """NSIS needs a numeric prerelease: X.Y.Z-alpha.N becomes X.Y.Z-N; X.Y.Z is unchanged."""
        matched = _VERSION.fullmatch(self.version)
        assert matched is not None
        core = ".".join(matched.group(index) for index in (1, 2, 3))
        return core if matched.group(4) is None else f"{core}-{matched.group(4)}"

    @property
    def tag(self) -> str:
        return f"v{self.version}"


def _lock_version(lock: Path, name: str) -> str:
    packages = tomllib.loads(lock.read_text(encoding="utf-8")).get("package", [])
    found = [item.get("version") for item in packages if item.get("name") == name]
    if len(found) != 1:
        raise ReleaseError(f"{lock.relative_to(ROOT)} has no single {name} package")
    return found[0]


def _declared_channel(root: Path, path: str, pattern: str) -> str:
    found = re.findall(pattern, (root / path).read_text(encoding="utf-8"), re.MULTILINE)
    if len(found) != 1:
        raise ReleaseError(f"{path} must declare RELEASE_CHANNEL exactly once")
    return found[0]


def version_sources(root: Path = ROOT) -> dict[str, str]:
    """Every place the release version is stamped, by name."""

    workspace = tomllib.loads((root / "Cargo.toml").read_text(encoding="utf-8"))
    host = tomllib.loads((root / "src-tauri/Cargo.toml").read_text(encoding="utf-8"))
    tauri = json.loads((root / "src-tauri/tauri.conf.json").read_text(encoding="utf-8"))
    config = re.findall(
        r'^  version: "([^"]*)"$',
        (root / "config/config.yaml").read_text(encoding="utf-8"),
        re.MULTILINE,
    )
    sources = {
        "Cargo.toml [workspace.package]": workspace["workspace"]["package"]["version"],
        "src-tauri/Cargo.toml": host["package"]["version"],
        "src-tauri/tauri.conf.json": tauri["version"],
        "config/config.yaml app.version": config[0] if len(config) == 1 else "",
        "src-tauri/Cargo.lock sylvia-gm": _lock_version(root / "src-tauri/Cargo.lock", "sylvia-gm"),
    }
    for crate in ("sylvia-owner", "sylvia-base", "sylvia-provider", "sylvia-app"):
        sources[f"Cargo.lock {crate}"] = _lock_version(root / "Cargo.lock", crate)
    return sources


def release_version(root: Path = ROOT) -> Version:
    """The one version and channel every source agrees on, or ReleaseError."""

    sources = version_sources(root)
    values = set(sources.values())
    if len(values) != 1:
        detail = ", ".join(f"{name}={value}" for name, value in sources.items())
        raise ReleaseError(f"Release version sources disagree: {detail}")
    version = values.pop()
    host_channel = _declared_channel(
        root, "src-tauri/src/lib.rs", r'^const RELEASE_CHANNEL: &str = "([a-z0-9]+)";'
    )
    owner_channel = _declared_channel(
        root,
        "crates/sylvia-owner/src/desktop_update/manifest.rs",
        r'^pub const RELEASE_CHANNEL: &str = "([a-z0-9]+)";',
    )
    if host_channel != owner_channel:
        raise ReleaseError("The desktop host and the owner declare different release channels")
    matched = _VERSION.fullmatch(version)
    if matched is None:
        raise ReleaseError(f"Release version {version!r} is not X.Y.Z or X.Y.Z-alpha.N")
    if matched.group(4) is not None and host_channel != "alpha":
        raise ReleaseError("A version's prerelease part must match the declared channel")
    return Version(version, host_channel)


# ---------------------------------------------------------------------------------------------
# Bytes and files


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1 << 20), b""):
            digest.update(chunk)
    return digest.hexdigest()


def sha256(raw: bytes) -> str:
    return hashlib.sha256(raw).hexdigest()


def canonical_json(value: object) -> bytes:
    return (
        json.dumps(value, ensure_ascii=False, sort_keys=True, separators=(",", ":")) + "\n"
    ).encode()


def checksums(directory: Path, names: Iterable[str]) -> bytes:
    """`<sha256>  <name>` lines in case-insensitive name order, LF endings."""
    lines = [f"{sha256_file(directory / name)}  {name}" for name in sorted(names, key=str.casefold)]
    return ("\n".join(lines) + "\n").encode()


def regular_file(path: Path, label: str) -> Path:
    """A real file at exactly this path: no link, no redirected parent."""
    try:
        resolved = path.resolve(strict=True)
    except OSError as error:
        raise ReleaseError(f"{label} cannot be read") from error
    if path.is_symlink() or resolved != Path(os.path.abspath(path)) or not resolved.is_file():
        raise ReleaseError(f"{label} is not a regular file at its own path")
    return resolved


def safe_leaf(name: str) -> str:
    """A file name every platform can hold."""
    if (
        not name
        or len(name) > 180
        or Path(name).name != name
        or any(character in name for character in '<>:"/\\|?*')
        or any(ord(character) < 32 for character in name)
        or name.endswith((" ", "."))
        or name.split(".", 1)[0].upper() in _WINDOWS_RESERVED
    ):
        raise ReleaseError(f"{name!r} is not a portable file name")
    return name


def safe_member(name: str) -> str:
    """A relative archive path with no way out of its folder."""
    path = PurePosixPath(name)
    if not name or "\\" in name or path.is_absolute() or ".." in path.parts or str(path) != name:
        raise ReleaseError(f"{name!r} is not a safe archive path")
    for part in path.parts:
        safe_leaf(part)
    return name


def write_zip(
    output: Path, members: Mapping[str, bytes], *, executable: Iterable[str] = ()
) -> None:
    """A deterministic ZIP: sorted names, fixed times, deflate level 9, no directories."""
    executable = set(executable)
    with zipfile.ZipFile(output, "x", zipfile.ZIP_DEFLATED, compresslevel=9) as archive:
        for name in sorted(members):
            info = zipfile.ZipInfo(safe_member(name), ZIP_TIME)
            info.compress_type = zipfile.ZIP_DEFLATED
            info.create_system = 3
            info.external_attr = (0o100755 if name in executable else 0o100644) << 16
            archive.writestr(info, members[name])


def read_zip(path: Path) -> dict[str, bytes]:
    """Every member, refusing duplicates, unsafe paths and CRC errors."""
    with zipfile.ZipFile(path) as archive:
        names = [info.filename for info in archive.infolist() if not info.is_dir()]
        if len(set(names)) != len(names):
            raise ReleaseError(f"{path.name} repeats a member")
        if archive.testzip() is not None:
            raise ReleaseError(f"{path.name} fails its CRC check")
        return {safe_member(name): archive.read(name) for name in names}


# ---------------------------------------------------------------------------------------------
# Source identity


def git(root: Path, *arguments: str) -> str:
    try:
        return subprocess.run(
            ["git", *arguments],
            cwd=root,
            check=True,
            capture_output=True,
            text=True,
            env={**os.environ, "GIT_OPTIONAL_LOCKS": "0"},
        ).stdout
    except (OSError, subprocess.CalledProcessError) as error:
        raise ReleaseError(f"git {arguments[0]} failed") from error


def require_clean_tree(root: Path) -> None:
    if git(root, "status", "--porcelain=v1", "--untracked-files=all").strip():
        raise ReleaseError("Release builds need a clean committed checkout")


def provenance(root: Path) -> dict[str, str]:
    stamp = git(root, "show", "-s", "--format=%cI", "HEAD").strip()
    utc = datetime.fromisoformat(stamp).astimezone(UTC).replace(microsecond=0)
    return {
        "source_commit": git(root, "rev-parse", "HEAD").strip(),
        "source_tree": git(root, "rev-parse", "HEAD^{tree}").strip(),
        "source_timestamp_utc": utc.isoformat().replace("+00:00", "Z"),
    }


def source_inputs(root: Path) -> dict[str, str]:
    """SHA-256 of every tracked file, which must equal what git stores (`* -text`)."""
    inputs = {}
    for relative in filter(None, git(root, "ls-files", "-z").split("\0")):
        inputs[relative] = sha256_file(regular_file(root / relative, relative))
    if not inputs:
        raise ReleaseError("The source has no tracked files")
    return inputs


def source_zip(root: Path, output: Path) -> dict[str, object]:
    """The covered-source archive of the whole repository at HEAD, from git's own bytes."""
    require_clean_tree(root)
    members: dict[str, bytes] = {}
    executable = []
    listing = git(root, "ls-tree", "-r", "-z", "HEAD")
    for row in filter(None, listing.split("\0")):
        meta, name = row.split("\t", 1)
        mode, kind, _object = meta.split()
        if kind != "blob" or mode not in ("100644", "100755"):
            raise ReleaseError(f"{name} is not a regular file in git")
        members[name] = (root / name).read_bytes()
        if mode == "100755":
            executable.append(name)
    write_zip(output, members, executable=executable)
    return {
        "entries": len(members),
        "sha256": sha256_file(output),
        "size_bytes": output.stat().st_size,
    }


# ---------------------------------------------------------------------------------------------
# The release layout


@dataclass(frozen=True)
class Platform:
    name: str
    format_id: str
    artifact_suffix: Mapping[str, str]
    required_kinds: frozenset[str]
    qualification_keys: frozenset[str]
    toolchain_keys: frozenset[str]
    disclosure: str
    bundled_notices: str | None = None
    executable_kinds: frozenset[str] = frozenset()

    def product(self, version: Version) -> dict[str, str]:
        product = {
            "architecture": "x86_64",
            "channel": version.channel,
            "name": "Sylvia GM",
            "platform": self.name,
            "version": version.version,
        }
        if self.name == "windows":
            product["windows_installer_version"] = version.windows_installer
        return product

    @property
    def signing(self) -> dict[str, str]:
        return {"disclosure": self.disclosure, "status": "unsigned"}


WINDOWS = Platform(
    name="windows",
    format_id="sylvia-gm-windows-release-manifest",
    artifact_suffix={"nsis-installer": ".exe", "portable-exe-zip": ".zip"},
    required_kinds=frozenset({"nsis-installer", "portable-exe-zip"}),
    qualification_keys=frozenset({"windows_10", "windows_11"}),
    toolchain_keys=TOOLCHAIN_KEYS,
    disclosure=(
        "This Sylvia GM Alpha prerelease is unsigned. Windows may show an unfamiliar-publisher "
        "warning. Verify the installer SHA-256 against release-manifest.json or SHA256SUMS.txt "
        "before running it."
    ),
)
LINUX = Platform(
    name="linux",
    format_id="sylvia-gm-linux-release-manifest",
    artifact_suffix={"appimage": ".appimage"},
    required_kinds=frozenset({"appimage"}),
    qualification_keys=frozenset({"ubuntu_22_04", "ubuntu_24_04"}),
    toolchain_keys=TOOLCHAIN_KEYS
    | {"appimage_tools_sha256", "appimage_tools_source", "build_system", "glibc"},
    disclosure=(
        "This Sylvia GM Alpha prerelease is unsigned. Verify the AppImage SHA-256 against "
        "release-manifest.json or SHA256SUMS.txt before running it."
    ),
    bundled_notices="licenses/LINUX-BUNDLED-LIBRARIES.txt",
    executable_kinds=frozenset({"appimage"}),
)
PLATFORMS = {"windows": WINDOWS, "linux": LINUX}


def notice_files(root: Path) -> dict[str, bytes]:
    """licenses/dependency-notices.txt and its companions, checked against each other."""
    files = {NOTICES_PATH: regular_file(root / NOTICES_SOURCE, NOTICES_SOURCE).read_bytes()}
    for name in COMPANIONS:
        files[name] = regular_file(root / name, name).read_bytes()
    check_notice_files(files)
    return files


def check_notice_files(files: Mapping[str, bytes]) -> None:
    """The notice claims the covered source, and the source archive matches its maps."""
    notices = files[NOTICES_PATH].decode("utf-8")
    if "licenses/COVERED-SOURCE.zip" not in notices or not notices.strip():
        raise ReleaseError("The dependency notices do not name the covered-source archive")
    source_map = json.loads(files["licenses/COVERED-SOURCE-MAP.json"])
    blob = files["licenses/COVERED-SOURCE.zip"]
    if source_map.get("archive") != {"size_bytes": len(blob), "sha256": sha256(blob)}:
        raise ReleaseError("COVERED-SOURCE.zip does not match COVERED-SOURCE-MAP.json")
    with zipfile.ZipFile(io.BytesIO(blob)) as archive:
        inner = json.loads(archive.read("SOURCE-MAP.json"))
        if archive.read("README.md") != files["licenses/COVERED-SOURCE-README.md"]:
            raise ReleaseError("COVERED-SOURCE.zip carries a different README")
        listed = {row["path"] for row in inner["source_files"]}
        if set(archive.namelist()) != listed | {"README.md", "SOURCE-MAP.json"}:
            raise ReleaseError("COVERED-SOURCE.zip holds files its map does not list")
        for row in inner["source_files"]:
            raw = archive.read(row["path"])
            if (len(raw), sha256(raw)) != (row["size_bytes"], row["sha256"]):
                raise ReleaseError(f"COVERED-SOURCE.zip {row['path']} does not match its map")
    outer = {
        key: value
        for key, value in source_map.items()
        if key not in ("archive", "recipient_readme")
    }
    if outer != inner:
        raise ReleaseError("COVERED-SOURCE-MAP.json and the archive's own map differ")


def _records(directory: Path, names: Iterable[str]) -> list[dict[str, object]]:
    return [
        {
            "path": name,
            "sha256": sha256_file(directory / name),
            "size_bytes": (directory / name).stat().st_size,
        }
        for name in names
    ]


def assemble_layout(
    *,
    output: Path,
    platform: Platform,
    version: Version,
    artifacts: Sequence[tuple[Path, str]],
    source: Mapping[str, str],
    toolchain: Mapping[str, str],
    qualification: Mapping[str, str],
    notices: Mapping[str, bytes],
    license_bytes: bytes,
    bundled_notices: bytes | None = None,
) -> dict[str, object]:
    """Write one canonical unsigned release folder atomically, then verify it."""
    if (bundled_notices is None) != (platform.bundled_notices is None):
        raise ReleaseError("Bundled library notices are required on Linux and refused on Windows")
    kinds = [kind for _path, kind in artifacts]
    if len(set(kinds)) != len(kinds) or set(kinds) != platform.required_kinds:
        raise ReleaseError(
            f"A {platform.name} release needs exactly: {sorted(platform.required_kinds)}"
        )
    if (
        set(toolchain) != platform.toolchain_keys
        or set(qualification) != platform.qualification_keys
    ):
        raise ReleaseError("Release toolchain or qualification fields are incomplete or unknown")
    if any(state not in QUALIFICATION_STATES for state in qualification.values()):
        raise ReleaseError("Release qualification state is invalid")
    check_notice_files(notices)
    output = output.resolve()
    safe_leaf(output.name)
    if output.exists():
        raise ReleaseError(f"{output} already exists")
    output.parent.mkdir(parents=True, exist_ok=True)
    staging = Path(tempfile.mkdtemp(prefix=f".{output.name}-", dir=output.parent))
    try:
        records = []
        for path, kind in sorted(artifacts, key=lambda item: item[0].name.casefold()):
            source_path = regular_file(path, f"{kind} artifact")
            name = safe_leaf(source_path.name)
            if source_path.suffix.casefold() != platform.artifact_suffix[kind]:
                raise ReleaseError(f"{name} does not have the extension of a {kind}")
            shutil.copyfile(source_path, staging / name)
            if kind in platform.executable_kinds:
                (staging / name).chmod(0o755)
            records.append(
                {
                    "kind": kind,
                    "name": name,
                    "sha256": sha256_file(staging / name),
                    "size_bytes": (staging / name).stat().st_size,
                }
            )
        (staging / "LICENSE").write_bytes(license_bytes)
        (staging / "licenses").mkdir()
        for name, raw in notices.items():
            (staging / name).write_bytes(raw)
        if bundled_notices is not None:
            (staging / str(platform.bundled_notices)).write_bytes(bundled_notices)
        (staging / "UNSIGNED.txt").write_text(
            platform.disclosure + "\n", encoding="utf-8", newline="\n"
        )
        manifest: dict[str, object] = {
            "artifacts": records,
            "dependency_notices": {
                **_records(staging, [NOTICES_PATH])[0],
                "companions": _records(staging, COMPANIONS),
            },
            "format_id": platform.format_id,
            "format_version": FORMAT_VERSION,
            "product": platform.product(version),
            "provenance": dict(source),
            "qualification": dict(sorted(qualification.items())),
            "signing": platform.signing,
            "toolchain": dict(sorted(toolchain.items())),
        }
        if platform.bundled_notices is not None:
            manifest["bundled_library_notices"] = _records(staging, [platform.bundled_notices])[0]
        (staging / "release-manifest.json").write_bytes(canonical_json(manifest))
        listed = layout_names(manifest, platform) - {"SHA256SUMS.txt"}
        (staging / "SHA256SUMS.txt").write_bytes(checksums(staging, listed))
        os.replace(staging, output)
    except Exception:
        shutil.rmtree(staging, ignore_errors=True)
        raise
    if verify_layout(output, platform, version) != manifest:
        raise ReleaseError("The assembled release did not verify")
    return manifest


def layout_names(manifest: Mapping[str, object], platform: Platform) -> set[str]:
    names = {
        "LICENSE",
        "SHA256SUMS.txt",
        "UNSIGNED.txt",
        "release-manifest.json",
        NOTICES_PATH,
        *COMPANIONS,
    }
    names |= {record["name"] for record in manifest["artifacts"]}  # type: ignore[index, union-attr]
    if platform.bundled_notices is not None:
        names.add(platform.bundled_notices)
    return names


def verify_layout(
    directory: Path, platform: Platform, version: Version | None = None
) -> dict[str, object]:
    """Check every declared byte, and that nothing undeclared is present."""
    directory = directory.resolve(strict=True)
    raw = (directory / "release-manifest.json").read_bytes()
    manifest = json.loads(raw)
    if raw != canonical_json(manifest):
        raise ReleaseError("release-manifest.json is not canonical")
    expected_keys = {
        "artifacts",
        "dependency_notices",
        "format_id",
        "format_version",
        "product",
        "provenance",
        "qualification",
        "signing",
        "toolchain",
    }
    if platform.bundled_notices is not None:
        expected_keys.add("bundled_library_notices")
    if set(manifest) != expected_keys:
        raise ReleaseError("release-manifest.json fields are incomplete or unknown")
    if manifest["format_id"] != platform.format_id or manifest["format_version"] != FORMAT_VERSION:
        raise ReleaseError(f"Not a format {FORMAT_VERSION} {platform.name} release")
    version = version or release_version()
    if manifest["product"] != platform.product(version):
        raise ReleaseError("The release's product record does not match this source's version")
    if manifest["signing"] != platform.signing:
        raise ReleaseError("The unsigned disclosure is not the expected text")
    source = manifest["provenance"]
    if (
        set(source) != {"source_commit", "source_tree", "source_timestamp_utc"}
        or not _GIT_ID.fullmatch(source["source_commit"])
        or not _GIT_ID.fullmatch(source["source_tree"])
        or not _UTC.fullmatch(source["source_timestamp_utc"])
    ):
        raise ReleaseError("The release's source identity is invalid")
    if (
        set(manifest["toolchain"]) != platform.toolchain_keys
        or set(manifest["qualification"]) != platform.qualification_keys
    ):
        raise ReleaseError("The release's toolchain or qualification fields are wrong")
    if any(state not in QUALIFICATION_STATES for state in manifest["qualification"].values()):
        raise ReleaseError("The release's qualification state is invalid")
    records = manifest["artifacts"]
    if [record["name"] for record in records] != sorted(
        (record["name"] for record in records), key=str.casefold
    ):
        raise ReleaseError("Artifact records are not sorted")
    if {record["kind"] for record in records} != platform.required_kinds or len(records) != len(
        platform.required_kinds
    ):
        raise ReleaseError(
            f"A {platform.name} release needs exactly: {sorted(platform.required_kinds)}"
        )
    declared = [
        *records,
        manifest["dependency_notices"],
        *manifest["dependency_notices"]["companions"],
    ]
    if platform.bundled_notices is not None:
        declared.append(manifest["bundled_library_notices"])
    for record in declared:
        name = record.get("name") or record.get("path")
        path = directory / name
        if path.is_symlink() or not path.is_file():
            raise ReleaseError(f"{name} is missing")
        if path.stat().st_size != record["size_bytes"] or sha256_file(path) != record["sha256"]:
            raise ReleaseError(f"{name} does not match the manifest")
        if "kind" in record and path.suffix.casefold() != platform.artifact_suffix.get(
            record["kind"]
        ):
            raise ReleaseError(f"{name} has the wrong extension for a {record['kind']}")
    if [row["path"] for row in manifest["dependency_notices"]["companions"]] != list(
        COMPANIONS
    ) or manifest["dependency_notices"]["path"] != NOTICES_PATH:
        raise ReleaseError("The notice records are not the expected files")
    check_notice_files(
        {name: (directory / name).read_bytes() for name in (NOTICES_PATH, *COMPANIONS)}
    )
    expected = layout_names(manifest, platform)
    actual = set()
    for path in directory.rglob("*"):
        if path.is_symlink() or (
            path.is_dir() and path.relative_to(directory).as_posix() != "licenses"
        ):
            raise ReleaseError(
                f"Undeclared folder or link: {path.relative_to(directory).as_posix()}"
            )
        if path.is_file():
            actual.add(path.relative_to(directory).as_posix())
    if actual != expected:
        raise ReleaseError(f"Layout files differ from the manifest: {sorted(actual ^ expected)}")
    if (directory / "UNSIGNED.txt").read_bytes() != (platform.disclosure + "\n").encode():
        raise ReleaseError("UNSIGNED.txt is not the disclosure")
    if (directory / "SHA256SUMS.txt").read_bytes() != checksums(
        directory, expected - {"SHA256SUMS.txt"}
    ):
        raise ReleaseError("SHA256SUMS.txt does not match the layout")
    for record in records:
        if (
            record["kind"] in platform.executable_kinds
            and os.name != "nt"
            and not os.access(directory / record["name"], os.X_OK)
        ):
            raise ReleaseError(f"{record['name']} is not executable")
    return manifest


# ---------------------------------------------------------------------------------------------
# Resources and the portable ZIP

PORTABLE_DESKTOP = "Sylvia GM.exe"
PORTABLE_OWNER = "sylvia-gm-owner.exe"
PORTABLE_MARKER = "sylvia-portable.json"
PORTABLE_MARKER_BYTES = b'{"version":1}\n'
PORTABLE_METADATA = ("ENTRY-HASHES.json", "BUILD-IDENTITY.json", "SOURCE-INPUTS.json")
LEGAL_FILES = ("LICENSE", "COPYRIGHT", "LICENSING-STATUS.md", "SYLVIA-ADDITIONAL-PERMISSIONS.md")
# Names a release never carries: a player's data, credentials or a build machine's state.
MUTABLE_NAMES = re.compile(
    r"^data/|(^|/)(isolated-data|\.env[^/]*|[^/]*\.sqlite3(-wal|-shm)?|[^/]*\.db|[^/]*\.jsonl|"
    r"credentials[^/]*|__pycache__|[^/]*\.pyc)(/|$)",
    re.IGNORECASE,
)
PORTABLE_README = b"""Sylvia GM portable for Windows 11

Extract the complete ZIP into a writable local folder, then open Sylvia GM.exe.
No installer is required. This build is unsigned; verify its release hashes.

Keep the program, the owner, the resources and licenses folders, the portable
marker and the notices together. The marker selects the adjacent isolated-data
folder for campaigns, settings, web view data and temporary files. The ZIP
contains no personal data or credentials.

Close Sylvia before moving or replacing it. Move the complete folder, including
isolated-data, to keep your campaigns. For an update, keep isolated-data and
replace only the supplied application files. Keep live data on a local disk.

Installed and portable copies use different data and may run side by side.
Opening the same data twice is refused; close the other copy first.

Provider credentials protected by Windows stay tied to the Windows user. On
another Windows account, enter them again.

ChatGPT account connections need a separately installed Codex runtime.
"""


# The owner's resources folder, which the beforeBuildCommand stages (git-ignored).
STAGED_RESOURCES = "owner-resources"
RESOURCES_MARKER = "sylvia-gm-resources.json"


def tauri_resources(root: Path, platform: str, *, include_staged: bool = True) -> dict[str, Path]:
    """Install-folder path -> source file for every resource the Tauri bundle maps.

    The staged owner resources exist only after a build, for the platform built last;
    `include_staged=False` leaves them out (the source checks)."""
    config = json.loads((root / "src-tauri/tauri.conf.json").read_text(encoding="utf-8"))
    resources = dict(config["bundle"]["resources"])
    if platform == "linux":
        overlay = json.loads((root / "src-tauri/tauri.linux.conf.json").read_text(encoding="utf-8"))
        for source, target in overlay.get("bundle", {}).get("resources", {}).items():
            if target is None:
                resources.pop(source, None)
            else:
                resources[source] = target
    files: dict[str, Path] = {}
    base = root / "src-tauri"
    for source, target in resources.items():
        path = Path(os.path.normpath(base / source))
        if source.rstrip("/") == STAGED_RESOURCES:
            if not include_staged:
                continue
            if not path.is_dir():
                raise ReleaseError(
                    "src-tauri/owner-resources is not staged (build_owner_sidecar.py)"
                )
        if not path.is_relative_to(root):
            raise ReleaseError(f"Resource {source} is outside the repository")
        if path.is_dir():
            for item in sorted(path.rglob("*")):
                if item.is_file():
                    files[f"{target.rstrip('/')}/{item.relative_to(path).as_posix()}"] = item
        else:
            files[target] = regular_file(path, f"resource {source}")
    for name in files:
        safe_member(name)
        if MUTABLE_NAMES.search(name):
            raise ReleaseError(f"Resource {name} looks like personal or build-machine data")
    return files


def portable_members(root: Path, *, desktop: Path, owner: Path) -> dict[str, bytes]:
    """The portable payload: the installed folder's files plus the marker and its README."""
    members = {
        PORTABLE_DESKTOP: regular_file(desktop, "desktop program").read_bytes(),
        PORTABLE_OWNER: regular_file(owner, "owner program").read_bytes(),
        PORTABLE_MARKER: PORTABLE_MARKER_BYTES,
        "README-PORTABLE.txt": PORTABLE_README,
    }
    for raw in (members[PORTABLE_DESKTOP], members[PORTABLE_OWNER]):
        if not raw.startswith(b"MZ"):
            raise ReleaseError("Portable programs must be Windows executables")
    for name, path in tauri_resources(root, "windows").items():
        if name in members:
            raise ReleaseError(f"Resource {name} collides with a portable file")
        members[name] = path.read_bytes()
    for name in LEGAL_FILES:
        members[name] = regular_file(root / name, name).read_bytes()
        if members.get(f"licenses/{name}") != members[name]:
            raise ReleaseError(f"licenses/{name} is missing or differs from {name}")
    return members


def assemble_portable(
    output: Path,
    *,
    members: Mapping[str, bytes],
    source: Mapping[str, str],
    toolchain: Mapping[str, str],
    inputs: Mapping[str, str],
) -> dict[str, object]:
    files = dict(members)
    files["SOURCE-INPUTS.json"] = canonical_json(dict(inputs))
    identity = {
        "format": 2,
        "product": "Sylvia GM",
        "entry_point": PORTABLE_DESKTOP,
        "portable_marker": PORTABLE_MARKER,
        "data_directory": "isolated-data",
        "mutable_data_packaged": False,
        "source": dict(source),
        "source_manifest_sha256": sha256(files["SOURCE-INPUTS.json"]),
        "source_inputs": len(inputs),
        "toolchain": dict(toolchain),
        "shipping_profile": "Cargo release profile",
        "desktop_sha256": sha256(files[PORTABLE_DESKTOP]),
        "owner_sha256": sha256(files[PORTABLE_OWNER]),
    }
    files["BUILD-IDENTITY.json"] = canonical_json(identity)
    files["ENTRY-HASHES.json"] = canonical_json(
        {name: {"bytes": len(raw), "sha256": sha256(raw)} for name, raw in sorted(files.items())}
    )
    write_zip(output, files)
    if verify_portable(output) != identity:
        raise ReleaseError("The portable ZIP did not verify")
    return identity


def verify_portable(path: Path) -> dict[str, object]:
    """Inventory, hashes, identity and marker of a portable ZIP; no personal data inside."""
    files = read_zip(path)
    entries = json.loads(files["ENTRY-HASHES.json"])
    if set(files) != set(entries) | {"ENTRY-HASHES.json"}:
        raise ReleaseError("The portable ZIP's files differ from ENTRY-HASHES.json")
    for name, record in entries.items():
        if record != {"bytes": len(files[name]), "sha256": sha256(files[name])}:
            raise ReleaseError(f"Portable {name} does not match ENTRY-HASHES.json")
    for name in files:
        top = name.split("/", 1)[0]
        allowed = {
            PORTABLE_DESKTOP,
            PORTABLE_OWNER,
            PORTABLE_MARKER,
            "README-PORTABLE.txt",
            *LEGAL_FILES,
            *PORTABLE_METADATA,
            "ENTRY-HASHES.json",
            "licenses",
            "resources",
        }
        if top not in allowed or MUTABLE_NAMES.search(name):
            raise ReleaseError(f"The portable ZIP carries an unexpected file: {name}")
    if files.get(PORTABLE_MARKER) != PORTABLE_MARKER_BYTES:
        raise ReleaseError("The portable marker is missing or changed")
    identity = json.loads(files["BUILD-IDENTITY.json"])
    if (
        identity["desktop_sha256"] != sha256(files[PORTABLE_DESKTOP])
        or identity["owner_sha256"] != sha256(files[PORTABLE_OWNER])
        or identity["source_manifest_sha256"] != sha256(files["SOURCE-INPUTS.json"])
    ):
        raise ReleaseError("The portable identity is stale")
    check_notice_files({name: files[name] for name in (NOTICES_PATH, *COMPANIONS)})
    return identity
