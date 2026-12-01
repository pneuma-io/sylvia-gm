"""Self-tests for the release tools: each check refuses what it exists to refuse.

    python scripts/release/test_release_tools.py

Standard library only. They build small layouts and ZIPs in a temporary folder from this
checkout's real notices; no cargo build is needed.
"""

from __future__ import annotations

import json
import shutil
import sys
import tempfile
import unittest
import zipfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import release_lib as lib  # noqa: E402

VERSION = lib.Version("0.4.2", "alpha")
SOURCE = {
    "source_commit": "a" * 40,
    "source_tree": "b" * 40,
    "source_timestamp_utc": "2026-12-01T00:00:00Z",
}
TOOLS = {"cargo": "cargo 1.100.0", "rustc": "rustc 1.100.0", "tauri_cli": "tauri-cli 2.11.0"}


class Layouts(unittest.TestCase):
    def setUp(self) -> None:
        self.work = Path(tempfile.mkdtemp())
        self.notices = lib.notice_files(lib.ROOT)
        self.installer = self.work / "Sylvia GM_0.4.2_x64-setup.exe"
        self.installer.write_bytes(b"MZ installer")
        self.portable = self.work / "sylvia-gm-0.4.2-windows-x86_64-portable.zip"
        self.portable.write_bytes(b"PK portable")

    def tearDown(self) -> None:
        shutil.rmtree(self.work, ignore_errors=True)

    def windows(self, name: str = "release", **changes: object) -> Path:
        arguments = {
            "output": self.work / name,
            "platform": lib.WINDOWS,
            "version": VERSION,
            "artifacts": [(self.installer, "nsis-installer"), (self.portable, "portable-exe-zip")],
            "source": SOURCE,
            "toolchain": TOOLS,
            "qualification": {"windows_10": "pending", "windows_11": "pending"},
            "notices": self.notices,
            "license_bytes": b"licence\n",
        }
        arguments.update(changes)
        lib.assemble_layout(**arguments)  # type: ignore[arg-type]
        return self.work / name

    def test_a_built_layout_verifies_and_lists_every_byte(self) -> None:
        folder = self.windows()
        manifest = lib.verify_layout(folder, lib.WINDOWS, VERSION)
        self.assertEqual(manifest["format_version"], 4)
        self.assertEqual(manifest["product"]["windows_installer_version"], "0.4.2")
        sums = (folder / "SHA256SUMS.txt").read_text().splitlines()
        self.assertEqual(len(sums), 2 + 1 + len(lib.COMPANIONS) + 3)

    def test_an_added_changed_or_missing_file_fails(self) -> None:
        for damage in ("add", "change", "remove", "notice"):
            folder = self.windows(damage)
            if damage == "add":
                (folder / "extra.txt").write_text("x")
            elif damage == "change":
                (folder / self.installer.name).write_bytes(b"MZ other")
            elif damage == "remove":
                (folder / "licenses/RUST-STDLIB-LICENSE-MIT").unlink()
            else:
                (folder / lib.NOTICES_PATH).write_bytes(b"other notices")
            with self.assertRaises(lib.ReleaseError, msg=damage):
                lib.verify_layout(folder, lib.WINDOWS, VERSION)

    def test_a_windows_layout_is_not_a_linux_one_and_needs_both_artifacts(self) -> None:
        folder = self.windows()
        with self.assertRaises(lib.ReleaseError):
            lib.verify_layout(folder, lib.LINUX, VERSION)
        with self.assertRaises(lib.ReleaseError):
            self.windows("one", artifacts=[(self.installer, "nsis-installer")])
        with self.assertRaises(lib.ReleaseError):
            self.windows("bundled", bundled_notices=b"x")
        with self.assertRaises(lib.ReleaseError):
            lib.verify_layout(folder, lib.WINDOWS, lib.Version("0.4.3", "alpha"))

    def test_covered_source_must_match_its_maps(self) -> None:
        damaged = dict(self.notices)
        damaged["licenses/COVERED-SOURCE-README.md"] = b"other readme"
        with self.assertRaises(lib.ReleaseError):
            lib.check_notice_files(damaged)
        damaged = dict(self.notices)
        damaged[lib.NOTICES_PATH] = b"notices without the source claim"
        with self.assertRaises(lib.ReleaseError):
            lib.check_notice_files(damaged)


class Portables(unittest.TestCase):
    def setUp(self) -> None:
        self.work = Path(tempfile.mkdtemp())
        self.members = {
            lib.PORTABLE_DESKTOP: b"MZ desktop",
            lib.PORTABLE_OWNER: b"MZ owner",
            lib.PORTABLE_MARKER: lib.PORTABLE_MARKER_BYTES,
            "README-PORTABLE.txt": lib.PORTABLE_README,
            "resources/config/config.yaml": b"app: {}\n",
            **dict(lib.notice_files(lib.ROOT).items()),
        }

    def tearDown(self) -> None:
        shutil.rmtree(self.work, ignore_errors=True)

    def build(self, name: str, members: dict[str, bytes]) -> Path:
        path = self.work / name
        lib.assemble_portable(
            path, members=members, source=SOURCE, toolchain=TOOLS, inputs={"LICENSE": "0" * 64}
        )
        return path

    def test_the_recipe_is_deterministic(self) -> None:
        first, second = self.build("a.zip", self.members), self.build("b.zip", self.members)
        self.assertEqual(first.read_bytes(), second.read_bytes())

    def test_personal_data_and_undeclared_files_are_refused(self) -> None:
        for name in (
            "isolated-data/authority.sqlite3",
            "resources/campaign.sqlite3",
            "notes.txt",
            ".env",
        ):
            with self.assertRaises(lib.ReleaseError, msg=name):
                self.build(name.replace("/", "_") + ".zip", {**self.members, name: b"x"})

    def test_a_stale_member_or_marker_fails(self) -> None:
        good = self.build("good.zip", self.members)
        files = lib.read_zip(good)
        for damage in ("owner", "marker"):
            changed = dict(files)
            if damage == "owner":
                changed[lib.PORTABLE_OWNER] = b"MZ other owner"
            else:
                changed[lib.PORTABLE_MARKER] = b'{"version":2}\n'
            path = self.work / f"{damage}.zip"
            lib.write_zip(path, changed)
            with self.assertRaises(lib.ReleaseError, msg=damage):
                lib.verify_portable(path)


class Archives(unittest.TestCase):
    def test_unsafe_member_names_are_refused(self) -> None:
        for name in ("../x", "/abs", "a\\b", "con.txt", "a/./b", ""):
            with self.assertRaises(lib.ReleaseError, msg=name):
                lib.safe_member(name)

    def test_zips_keep_fixed_times_and_modes(self) -> None:
        with tempfile.TemporaryDirectory() as work:
            path = Path(work) / "x.zip"
            lib.write_zip(path, {"b": b"2", "a/run": b"1"}, executable=["a/run"])
            with zipfile.ZipFile(path) as archive:
                infos = archive.infolist()
            self.assertEqual([info.filename for info in infos], ["a/run", "b"])
            self.assertEqual({info.date_time for info in infos}, {lib.ZIP_TIME})
            self.assertEqual(infos[0].external_attr >> 16, 0o100755)


class Versions(unittest.TestCase):
    def test_this_checkout_agrees_with_itself(self) -> None:
        version = lib.release_version()
        self.assertEqual(version.channel, "alpha")
        self.assertEqual(version.tag, f"v{version.version}")

    def test_installer_versions(self) -> None:
        self.assertEqual(lib.Version("0.4.2", "alpha").windows_installer, "0.4.2")
        self.assertEqual(lib.Version("0.4.0-alpha.3", "alpha").windows_installer, "0.4.0-3")

    def test_a_disagreeing_stamp_is_refused(self) -> None:
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            for name in (
                "Cargo.toml",
                "Cargo.lock",
                "config/config.yaml",
                "src-tauri/Cargo.toml",
                "src-tauri/Cargo.lock",
                "src-tauri/tauri.conf.json",
            ):
                (root / name).parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(lib.ROOT / name, root / name)
            config = json.loads((root / "src-tauri/tauri.conf.json").read_text(encoding="utf-8"))
            config["version"] = "9.9.9"
            (root / "src-tauri/tauri.conf.json").write_text(json.dumps(config), encoding="utf-8")
            with self.assertRaises(lib.ReleaseError):
                lib.release_version(root)


if __name__ == "__main__":
    unittest.main()
