"""Write or check the third-party notices and the covered-source supplement Sylvia GM ships.

    python scripts/release/build_notices.py write   # rewrite the committed files below
    python scripts/release/build_notices.py check   # exit 1 if a rewrite would change them

Written from the locked Rust dependency graphs and the committed texts in licenses/third-party:

- dependency-notices.txt: every third-party crate linked into the desktop host and the owner
  (Windows x86_64 and Linux x86_64), each with its own licence files; the code the Rust port
  translated from other projects (docs/rust-port/third-party-ports.md); the native libraries the
  Windows speech runtime loads; and the Microsoft WebView2 loader.
- licenses/COVERED-SOURCE.zip, COVERED-SOURCE-MAP.json and COVERED-SOURCE-README.md: the
  published source of every MPL-2.0 crate in those graphs, as crates.io serves it.

Needs cargo and the crate sources (`cargo fetch` in the repository and in src-tauri). Python
standard library only. The output does not depend on the machine: paths never appear in it.
"""

from __future__ import annotations

import argparse
import hashlib
import io
import json
import re
import subprocess
import sys
import textwrap
import zipfile
from dataclasses import dataclass, field
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
NOTICES = ROOT / "dependency-notices.txt"
THIRD_PARTY = ROOT / "licenses/third-party"
COVERED_ZIP = ROOT / "licenses/COVERED-SOURCE.zip"
COVERED_MAP = ROOT / "licenses/COVERED-SOURCE-MAP.json"
COVERED_README = ROOT / "licenses/COVERED-SOURCE-README.md"

# The shipped programs: (platform, target triple, manifest, package, features).
SHIPPED = (
    ("windows", "x86_64-pc-windows-msvc", "Cargo.toml", "sylvia-owner", ("dictation",)),
    ("linux", "x86_64-unknown-linux-gnu", "Cargo.toml", "sylvia-owner", ()),
    ("windows", "x86_64-pc-windows-msvc", "src-tauri/Cargo.toml", "sylvia-gm", ()),
    ("linux", "x86_64-unknown-linux-gnu", "src-tauri/Cargo.toml", "sylvia-gm", ()),
)
LICENCE_FILE = re.compile(r"^(licen[cs]e|copying|copyright|notice|unlicense)", re.IGNORECASE)
# Crates that compile C sources they carry: the licence of that vendored code, inside the crate.
VENDORED = {
    "libz-sys": ("src/zlib/LICENSE",),
    "onig_sys": ("oniguruma/COPYING",),
    "ring": ("third_party/fiat/LICENSE",),
}
COPYLEFT_SOURCE = "MPL-2.0"
RULE = "=" * 72


class NoticeError(RuntimeError):
    """The notices cannot be written completely from what is on this machine."""


@dataclass
class Crate:
    name: str
    version: str
    licence: str
    repository: str
    folder: Path
    platforms: set[str] = field(default_factory=set)

    @property
    def key(self) -> str:
        return f"{self.name} {self.version}"


def _cargo(arguments: list[str], manifest: str) -> str:
    command = ["cargo", *arguments, "--manifest-path", str(ROOT / manifest)]
    try:
        return subprocess.run(
            command, check=True, capture_output=True, text=True, encoding="utf-8"
        ).stdout
    except (OSError, subprocess.CalledProcessError) as error:
        detail = getattr(error, "stderr", "") or str(error)
        raise NoticeError(f"cargo {arguments[0]} failed: {detail.strip()}") from error


def shipped_crates() -> list[Crate]:
    """Third-party crates linked into the shipped programs: their normal dependency graphs
    without build, dev or proc-macro dependencies. Proc-macros run only while compiling, and
    cargo resolves their dependencies for the build machine, so including them would make the
    list depend on where it was written."""

    packages: dict[tuple[str, str], dict] = {}
    for manifest in sorted({row[2] for row in SHIPPED}):
        metadata = json.loads(
            _cargo(["metadata", "--format-version", "1", "--locked", "--all-features"], manifest)
        )
        for package in metadata["packages"]:
            packages[(package["name"], package["version"])] = package
    crates: dict[tuple[str, str], Crate] = {}
    for platform, target, manifest, package, features in SHIPPED:
        arguments = [
            "tree",
            "--locked",
            "-e",
            "normal,no-proc-macro",
            "--target",
            target,
            "-p",
            package,
        ]
        arguments += ["--prefix", "none", "--format", "{p}"]
        if features:
            arguments += ["--features", ",".join(features)]
        for line in _cargo(arguments, manifest).splitlines():
            words = line.split()
            if len(words) < 2 or not words[1].startswith("v"):
                continue
            name, version = words[0], words[1][1:]
            record = packages.get((name, version))
            if record is None:
                raise NoticeError(f"{name} {version} is not in cargo metadata")
            if record["source"] is None:
                continue  # Sylvia GM's own crates: covered by LICENSE.
            crate = crates.get((name, version))
            if crate is None:
                crate = Crate(
                    name=name,
                    version=version,
                    licence=record.get("license") or "",
                    repository=record.get("repository") or "",
                    folder=Path(record["manifest_path"]).parent,
                )
                crates[(name, version)] = crate
            crate.platforms.add(platform)
    return sorted(crates.values(), key=lambda crate: (crate.name, _version_key(crate.version)))


def _version_key(version: str) -> tuple:
    return tuple(int(part) if part.isdigit() else part for part in re.split(r"[.+-]", version))


def _text(raw: bytes, label: str) -> str:
    try:
        text = raw.decode("utf-8-sig")
    except UnicodeDecodeError:
        text = raw.decode("cp1252")  # Intel's licence files
    text = text.replace("\r\n", "\n").replace("\r", "\n").rstrip() + "\n"
    if not text.strip():
        raise NoticeError(f"{label} is empty")
    return text


def _fallbacks() -> dict[str, dict]:
    return json.loads((THIRD_PARTY / "crate-licences.json").read_text(encoding="utf-8"))["crates"]


def licence_files(crate: Crate, fallbacks: dict[str, dict]) -> list[tuple[str, str]]:
    """(name, text) of each licence file the crate carries, or its recorded upstream copy."""

    files = sorted(
        (
            path
            for path in crate.folder.iterdir()
            if path.is_file() and LICENCE_FILE.match(path.name)
        ),
        key=lambda path: path.name.casefold(),
    )
    found = [(path.name, _text(path.read_bytes(), f"{crate.key} {path.name}")) for path in files]
    for relative in VENDORED.get(crate.name, ()):
        path = crate.folder / relative
        if not path.is_file():
            raise NoticeError(f"{crate.key} lacks its vendored licence {relative}")
        found.append((relative, _text(path.read_bytes(), f"{crate.key} {relative}")))
    if found:
        return found
    entry = fallbacks.get(crate.name)
    if entry is None or entry.get("version") != crate.version:
        raise NoticeError(
            f"{crate.key} ({crate.licence}) carries no licence file; add its upstream licence to "
            "licenses/third-party/crates and crate-licences.json"
        )
    result = []
    for relative in entry["files"]:
        path = THIRD_PARTY / "crates" / relative
        result.append(
            (
                f"{Path(relative).name} (upstream, {entry['source']})",
                _text(path.read_bytes(), relative),
            )
        )
    return result


def _section(title: str) -> str:
    return f"{RULE}\n{title}\n{RULE}\n"


def render_notices(crates: list[Crate]) -> str:
    fallbacks = _fallbacks()
    extras = json.loads((THIRD_PARTY / "components.json").read_text(encoding="utf-8"))
    texts: dict[str, int] = {}
    bodies: list[tuple[int, str, list[str]]] = []
    table = []
    for crate in crates:
        refs = []
        for name, text in licence_files(crate, fallbacks):
            digest = hashlib.sha256(text.encode()).hexdigest()
            if digest not in texts:
                texts[digest] = len(bodies) + 1
                bodies.append((texts[digest], text, []))
            number = texts[digest]
            bodies[number - 1][2].append(f"{crate.key} ({name})")
            refs.append(f"T{number}")
        platforms = ", ".join(sorted(crate.platforms))
        table.append(
            f"{crate.key} | {crate.licence or 'no licence field'} | {platforms} | {' '.join(refs)}"
        )

    out = io.StringIO()
    out.write("Sylvia GM: third-party notices\n\n")
    out.write(
        "Sylvia GM's own terms are in LICENSE. This file covers the third-party software in the\n"
        "desktop program and the owner program that Sylvia GM ships for Windows x86_64 and "
        "Linux\n"
        "x86_64. A Linux AppImage also carries libraries copied from the system it was built on;\n"
        "LINUX-BUNDLED-LIBRARIES.txt beside it lists them with their own notices. The Rust "
        "standard\n"
        "library's notices are in the licenses folder (RUST-STDLIB-*), and the source of the\n"
        "MPL-2.0 crates is in licenses/COVERED-SOURCE.zip.\n\n"
        "Parts:\n"
        f"  1. Rust crates ({len(crates)} crates, {len(bodies)} distinct licence texts)\n"
        f"  2. Other components ({len(extras['components'])} entries): code translated from other\n"
        "     projects, the native libraries the Windows speech runtime loads, and the Microsoft\n"
        "     WebView2 loader\n\n"
    )
    out.write(_section("1. Rust crates"))
    out.write(
        "\nEach crate: name and version | licence as the crate declares it | "
        "platforms it ships on |\n"
        "the licence texts below that it carries (T<n>). Each distinct text is printed once.\n\n"
    )
    out.write("\n".join(table) + "\n\n")
    for number, text, users in bodies:
        out.write(_section(f"T{number}"))
        out.write(
            textwrap.fill(
                "Carried by: " + "; ".join(users),
                width=96,
                break_on_hyphens=False,
                break_long_words=False,
            )
            + "\n\n"
        )
        out.write(text + "\n")
    out.write(_section("2. Other components"))
    out.write("\n")
    for component in extras["components"]:
        heading = f"{component['name']} {component['version']} | {component['licence']}"
        out.write(_section(heading))
        out.write(component["about"].rstrip() + "\n\n")
        for relative in component["files"]:
            raw = (ROOT / relative).read_bytes()
            out.write(f"--- {Path(relative).name} ---\n")
            out.write(_text(raw, relative) + "\n")
    return out.getvalue()


def covered_source(crates: list[Crate]) -> tuple[bytes, bytes, bytes]:
    """COVERED-SOURCE.zip, its map and its README: each MPL-2.0 crate's published archive."""

    selected = [crate for crate in crates if COPYLEFT_SOURCE in crate.licence]
    readme = (THIRD_PARTY / "COVERED-SOURCE-README.md").read_bytes()
    records = []
    members: dict[str, bytes] = {"README.md": readme}
    for crate in selected:
        registry = crate.folder.parent.parent.parent  # <cargo home>/registry/src/<index>/<crate>
        archive = registry / "cache" / crate.folder.parent.name / f"{crate.folder.name}.crate"
        if not archive.is_file():
            raise NoticeError(
                f"{crate.key}: {archive.name} is not in the cargo cache (cargo fetch)"
            )
        raw = archive.read_bytes()
        name = f"crates/{crate.folder.name}.crate"
        members[name] = raw
        records.append(
            {
                "path": name,
                "crate": crate.name,
                "version": crate.version,
                "licence": crate.licence,
                "platforms": sorted(crate.platforms),
                "repository": crate.repository,
                "size_bytes": len(raw),
                "sha256": hashlib.sha256(raw).hexdigest(),
            }
        )
    source_map = {"format": 2, "source_files": records}
    members["SOURCE-MAP.json"] = _json_bytes(source_map)
    # Stored, not deflated: the crate archives are gzip already, and DEFLATE output depends on
    # the zlib build (CPython 3.14's zlib-ng differs from 3.12's), so the committed bytes must not.
    archive = io.BytesIO()
    with zipfile.ZipFile(archive, "w", zipfile.ZIP_STORED) as output:
        for name in sorted(members):
            info = zipfile.ZipInfo(name, (1980, 1, 1, 0, 0, 0))
            info.compress_type = zipfile.ZIP_STORED
            info.create_system = 3  # the same on every build machine (Python records its own OS)
            info.external_attr = 0o100644 << 16
            output.writestr(info, members[name])
    blob = archive.getvalue()
    outer = {
        **source_map,
        "archive": {"size_bytes": len(blob), "sha256": hashlib.sha256(blob).hexdigest()},
        "recipient_readme": "COVERED-SOURCE-README.md",
    }
    return blob, _json_bytes(outer), readme


def _json_bytes(value: object) -> bytes:
    return (json.dumps(value, indent=2, ensure_ascii=False) + "\n").encode("utf-8")


def outputs() -> dict[Path, bytes]:
    crates = shipped_crates()
    blob, source_map, readme = covered_source(crates)
    return {
        NOTICES: render_notices(crates).encode("utf-8"),
        COVERED_ZIP: blob,
        COVERED_MAP: source_map,
        COVERED_README: readme,
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    parser.add_argument("action", choices=("write", "check"))
    arguments = parser.parse_args(argv)
    try:
        expected = outputs()
    except NoticeError as error:
        print(f"notices: {error}", file=sys.stderr)
        return 2
    stale = [
        path for path, raw in expected.items() if not path.is_file() or path.read_bytes() != raw
    ]
    if arguments.action == "write":
        for path in stale:
            path.write_bytes(expected[path])
        for path in expected:
            print(
                f"{'wrote' if path in stale else 'unchanged'} {path.relative_to(ROOT).as_posix()}"
            )
        return 0
    for path in stale:
        print(
            f"notices: {path.relative_to(ROOT).as_posix()} is out of date (build_notices.py write)"
        )
    return 1 if stale else 0


if __name__ == "__main__":
    raise SystemExit(main())
