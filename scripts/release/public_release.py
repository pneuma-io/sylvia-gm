"""Stage the files of one GitHub release from the Windows and Linux release folders.

    python scripts/release/public_release.py stage --windows <folder> --linux <folder> \
        --dictation-supplement <DICTATION-CODEC-SOURCE.zip> --output <new folder>
    python scripts/release/public_release.py sums --output <folder>
    python scripts/release/public_release.py verify --output <folder>

Local staging only: nothing is uploaded, tagged or published. `stage` copies each artifact under
its public name (GitHub turns spaces into dots, so none has one), builds the notices ZIP and the
source ZIP from this checkout at the release commit, writes INSTALL.md, and starts
QUALIFICATION.md and PUBLIC-RELEASE.json with "[TO FILL" where only the qualification can say.
RELEASE-NOTES.md is written by hand. `sums` refuses while a text is missing or still has a
marker; then it refreshes PUBLIC-RELEASE.json's assets and writes SHA256SUMS.txt (every file but
the Linux set) and SHA256SUMS-linux.txt (the Linux set). `verify` checks the finished folder.
"""

from __future__ import annotations

import argparse
import json
import shutil
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import release_lib as lib  # noqa: E402

ROOT = lib.ROOT
DICTATION = "DICTATION-CODEC-SOURCE.zip"
# The FFmpeg 8.1.2 source supplement shipped unchanged since v0.3.0-alpha.2: the source of the
# swresample-6.dll and avutil-60.dll the Windows speech runtime loads (LGPL-2.1-or-later).
DICTATION_SHA256 = "21bd6c785f4f7f2bdf4167e8157d39c261fb5becd467ca701fe69e78b141807b"
MARKER = "[TO FILL"
TEXTS = ("RELEASE-NOTES.md", "INSTALL.md", "QUALIFICATION.md", "PUBLIC-RELEASE.json")


def public_names(version: lib.Version, windows: dict, linux: dict, commit: str) -> dict[str, str]:
    """Public name -> kind, for the files this release publishes."""
    v = version.version
    return {
        f"Sylvia-GM_{version.windows_installer}_x64-setup.exe": "installer",
        f"sylvia-gm-{v}-windows-x86_64-portable.zip": "portable",
        "release-manifest.json": "windows-manifest",
        "UNSIGNED.txt": "windows-unsigned",
        f"sylvia-gm-{v}-notices.zip": "notices",
        f"sylvia-gm-{v}-source-{commit[:7]}.zip": "source",
        DICTATION: "dictation",
        f"sylvia-gm-{v}-linux-x86_64.AppImage": "appimage",
        f"sylvia-gm-{v}-linux-release-manifest.json": "linux-manifest",
        f"sylvia-gm-{v}-linux-UNSIGNED.txt": "linux-unsigned",
        "LINUX-BUNDLED-LIBRARIES.txt": "linux-notices",
        **dict.fromkeys(TEXTS, "text"),
    }


LINUX_SET = {"appimage", "linux-manifest", "linux-unsigned", "linux-notices"}


def _copy(source: Path, target: Path) -> None:
    if target.exists():
        raise lib.ReleaseError(f"{target.name} already exists")
    shutil.copyfile(lib.regular_file(source, source.name), target)
    if lib.sha256_file(target) != lib.sha256_file(source):
        raise lib.ReleaseError(f"{target.name} changed while it was copied")


def install_text(version: lib.Version, names: dict[str, str]) -> str:
    by_kind = {kind: name for name, kind in names.items()}
    return f"""# Sylvia GM {version.version}

Sylvia GM {version.version} is an unsigned alpha prerelease for Windows x64 and x86_64 Linux.
Check each download against `SHA256SUMS.txt` (Windows files) or `SHA256SUMS-linux.txt`
(the Linux files) before running it.

## Windows

For an installed copy, run `{by_kind["installer"]}`. When an earlier Sylvia is installed, the
installer offers **Uninstall before installing**; your campaigns and settings are kept, because
the uninstaller's **Delete the application data** box is unticked by default.

For a portable copy, extract the whole `{by_kind["portable"]}` to a writable folder and open
`Sylvia GM.exe`. Keep the programs, the `resources` and `licenses` folders and the other files
together. Campaigns and settings live in the adjacent `isolated-data` folder. Close Sylvia
normally before moving or updating that folder.

## Linux

Download `{by_kind["appimage"]}`, make it executable (`chmod +x` on the file), then run it. It
needs glibc 2.35 or newer (Ubuntu 22.04, Debian 12, Fedora 36 or later) and FUSE 2 (`libfuse2`
on Ubuntu and Debian); without FUSE 2, run it with `--appimage-extract-and-run`.

## Existing campaigns

Before installing over an earlier alpha, close Sylvia normally and back up its complete data
folder. Existing campaigns open on the rules version they were created with.

## Notices and source

`{by_kind["notices"]}` holds Sylvia GM's licence and the third-party notices. The source of this
build is `{by_kind["source"]}`; `{DICTATION}` holds the source of the FFmpeg libraries the Windows
speech runtime uses.
"""


def stage(windows: Path, linux: Path, supplement: Path, output: Path) -> None:
    version = lib.release_version()
    win = lib.verify_layout(windows, lib.WINDOWS, version)
    lin = lib.verify_layout(linux, lib.LINUX, version)
    commit = win["provenance"]["source_commit"]
    if lin["provenance"] != win["provenance"]:
        raise lib.ReleaseError("The Windows and Linux builds come from different commits")
    lib.require_clean_tree(ROOT)
    if lib.git(ROOT, "rev-parse", "HEAD").strip() != commit:
        raise lib.ReleaseError("Check out the release commit before staging its source ZIP")
    if lib.sha256_file(supplement) != DICTATION_SHA256:
        raise lib.ReleaseError(f"{DICTATION} is not the pinned FFmpeg source supplement")
    names = public_names(version, win, lin, commit)
    by_kind = {kind: name for name, kind in names.items()}
    output.mkdir(parents=True, exist_ok=False)
    artifacts = {record["kind"]: windows / record["name"] for record in win["artifacts"]}
    _copy(artifacts["nsis-installer"], output / by_kind["installer"])
    _copy(artifacts["portable-exe-zip"], output / by_kind["portable"])
    _copy(windows / "release-manifest.json", output / by_kind["windows-manifest"])
    _copy(windows / "UNSIGNED.txt", output / by_kind["windows-unsigned"])
    _copy(supplement, output / DICTATION)
    _copy(linux / lin["artifacts"][0]["name"], output / by_kind["appimage"])
    _copy(linux / "release-manifest.json", output / by_kind["linux-manifest"])
    _copy(linux / "UNSIGNED.txt", output / by_kind["linux-unsigned"])
    _copy(linux / "licenses/LINUX-BUNDLED-LIBRARIES.txt", output / by_kind["linux-notices"])
    notices = {"LICENSE": (windows / "LICENSE").read_bytes()}
    for name in (lib.NOTICES_PATH, *lib.COMPANIONS):
        notices[name] = (windows / name).read_bytes()
    lib.write_zip(output / by_kind["notices"], notices)
    lib.source_zip(ROOT, output / by_kind["source"])
    (output / "INSTALL.md").write_text(install_text(version, names), encoding="utf-8", newline="\n")
    portable = lib.read_zip(output / by_kind["portable"])
    identity = json.loads(portable["BUILD-IDENTITY.json"])
    record = json.loads(
        (ROOT / "rulesets/srd-lite/package-record.json").read_text(encoding="utf-8")
    )
    facts = {
        "product": "Sylvia GM",
        "version": version.version,
        "tag": version.tag,
        "channel": version.channel,
        "publication": "public alpha prerelease (GitHub Pre-release)",
        "binary_source": commit,
        "binary_source_tree": win["provenance"]["source_tree"],
        "binary_ruleset_version": record["version"],
        "binary_ruleset_content_sha256": record["content_sha256"],
        "portable_desktop_sha256": identity["desktop_sha256"],
        "owner_sha256": identity["owner_sha256"],
        "appimage_sha256": lin["artifacts"][0]["sha256"],
        "qualification": MARKER + ": the installed and portable checks, and both Ubuntu checks]",
        "installer_filename_mapping": {
            "built": artifacts["nsis-installer"].name,
            "public": by_kind["installer"],
        },
        "appimage_filename_mapping": {
            "built": lin["artifacts"][0]["name"],
            "public": by_kind["appimage"],
        },
        "assets": [],
    }
    (output / "PUBLIC-RELEASE.json").write_text(
        json.dumps(facts, indent=2) + "\n", encoding="utf-8", newline="\n"
    )
    (output / "QUALIFICATION.md").write_text(
        f"# Sylvia GM {version.version} qualification\n\nExact binary source `{commit}` (tree "
        f"`{win['provenance']['source_tree']}`). The bundled Ruleset is SRD Lite "
        f"{record['version']}, content `{record['content_sha256']}`. The release payload checks "
        "(`scripts/release/check_release.py`) passed on both release folders when they were "
        f"built.\n\n{MARKER}: installed, portable and "
        "Ubuntu results, what was not checked]\n",
        encoding="utf-8",
        newline="\n",
    )
    print(f"staged {output}; write RELEASE-NOTES.md and fill the markers, then run sums")


def _public_files(output: Path) -> dict[str, str]:
    version = lib.release_version()
    facts = json.loads((output / "PUBLIC-RELEASE.json").read_text(encoding="utf-8"))
    names = public_names(version, {}, {}, facts["binary_source"])
    present = {path.name for path in output.iterdir() if path.is_file()} - {
        "SHA256SUMS.txt",
        "SHA256SUMS-linux.txt",
    }
    if present != set(names):
        raise lib.ReleaseError(f"Files differ from the release set: {sorted(present ^ set(names))}")
    return names


def sums(output: Path) -> None:
    missing = [text for text in TEXTS if not (output / text).is_file()]
    if missing:
        raise lib.ReleaseError(f"Write {', '.join(missing)} first")
    names = _public_files(output)
    for text in TEXTS:
        if MARKER.encode() in (output / text).read_bytes():
            raise lib.ReleaseError(f"{text} still has a {MARKER} marker")
    facts = json.loads((output / "PUBLIC-RELEASE.json").read_text(encoding="utf-8"))
    facts["assets"] = [
        {
            "name": name,
            "size_bytes": (output / name).stat().st_size,
            "sha256": lib.sha256_file(output / name),
        }
        for name in sorted(names, key=str.casefold)
        if name != "PUBLIC-RELEASE.json"
    ]
    (output / "PUBLIC-RELEASE.json").write_text(
        json.dumps(facts, indent=2) + "\n", encoding="utf-8", newline="\n"
    )
    linux = [name for name, kind in names.items() if kind in LINUX_SET and kind != "linux-notices"]
    linux.append("LINUX-BUNDLED-LIBRARIES.txt")
    windows = [name for name in names if name not in linux]
    (output / "SHA256SUMS.txt").write_bytes(lib.checksums(output, windows))
    (output / "SHA256SUMS-linux.txt").write_bytes(lib.checksums(output, linux))
    print(
        f"wrote PUBLIC-RELEASE.json assets, SHA256SUMS.txt ({len(windows)}) and "
        f"SHA256SUMS-linux.txt ({len(linux)})"
    )
    verify(output)


def verify(output: Path) -> None:
    names = _public_files(output)
    facts = json.loads((output / "PUBLIC-RELEASE.json").read_text(encoding="utf-8"))
    assets = {row["name"]: row for row in facts["assets"]}
    if set(assets) != set(names) - {"PUBLIC-RELEASE.json"}:
        raise lib.ReleaseError("PUBLIC-RELEASE.json's assets are not the release's files")
    for name, row in assets.items():
        if (row["size_bytes"], row["sha256"]) != (
            (output / name).stat().st_size,
            lib.sha256_file(output / name),
        ):
            raise lib.ReleaseError(f"{name} does not match PUBLIC-RELEASE.json")
    linux = {name for name, kind in names.items() if kind in LINUX_SET}
    if (output / "SHA256SUMS.txt").read_bytes() != lib.checksums(output, set(names) - linux) or (
        output / "SHA256SUMS-linux.txt"
    ).read_bytes() != lib.checksums(output, linux):
        raise lib.ReleaseError("The SHA256SUMS files do not match")
    version = lib.release_version()
    if facts["version"] != version.version or facts["tag"] != version.tag or " " in "".join(names):
        raise lib.ReleaseError("The release's version, tag or file names are wrong")
    print(f"verified {len(names)} files of {version.tag}")


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    parser.add_argument("action", choices=("stage", "sums", "verify"))
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--windows", type=Path)
    parser.add_argument("--linux", type=Path)
    parser.add_argument("--dictation-supplement", type=Path)
    arguments = parser.parse_args(argv)
    try:
        if arguments.action == "stage":
            if not (arguments.windows and arguments.linux and arguments.dictation_supplement):
                parser.error("stage needs --windows, --linux and --dictation-supplement")
            stage(
                arguments.windows.resolve(),
                arguments.linux.resolve(),
                arguments.dictation_supplement,
                arguments.output.resolve(),
            )
        elif arguments.action == "sums":
            sums(arguments.output.resolve())
        else:
            verify(arguments.output.resolve())
    except lib.ReleaseError as error:
        print(f"public release: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
