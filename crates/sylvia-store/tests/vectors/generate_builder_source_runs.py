"""Builder source ingestion through Python: `builder_source_ingestion.ingest_builder_sources`
and `rollback_builder_source_batch`.

Run with the snapshot's own interpreter, from the repository root:

    .venv/Scripts/python.exe -B crates/sylvia-store/tests/vectors/generate_builder_source_runs.py

It writes the source files each case selects into `builder_sources/files/` (small text files and
PDFs generated here with `pypdf`, so every file is ours to commit), then runs each case on a
fresh workspace and records its answer or refusal and the workspace tree it leaves
(`builder_source_runs.json`).

A PDF's extracted text is the one declared difference (differences row NEXT): for an accepted
PDF the record keeps everything but the text (`char_count` and the workspace file's bytes are
left out), so the Rust test compares which PDFs are accepted and refused, and why, and the rest
of each answer exactly.

Cases: text sources (each extension, UTF-8, empty, binary, unsupported types), the file count,
byte and character limits, duplicate paths and content, a directory, a missing file, links,
a given and a derived batch identity, a replay, a replay reused differently, a rollback and a
replay rollback; PDFs: plain, with headers, two columns, ligatures, no text layer, no pages, 513
pages, encrypted with an empty and with a real user password, malformed (not a PDF, a header
only, truncated, a broken trailer), nested beyond the parsing limit, a Flate stream inflating
past 75 MB and text beyond the character limit. Reference tooling only.
"""

from __future__ import annotations

import hashlib
import io
import json
import shutil
import sys
import tempfile
import zlib
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPOSITORY = HERE.parents[3]
sys.path.insert(0, str(REPOSITORY / "src"))

from pypdf import PdfWriter  # noqa: E402
from pypdf.generic import (  # noqa: E402
    ArrayObject,
    DecodedStreamObject,
    DictionaryObject,
    NameObject,
    NumberObject,
)

from sylvia_gm.infrastructure import builder_source_ingestion as ingestion  # noqa: E402

OUT = HERE / "builder_sources"
FILES = OUT / "files"


def font(writer: PdfWriter, differences: list[object] | None = None) -> object:
    entries = {
        NameObject("/Type"): NameObject("/Font"),
        NameObject("/Subtype"): NameObject("/Type1"),
        NameObject("/BaseFont"): NameObject("/Helvetica"),
    }
    if differences:
        entries[NameObject("/Encoding")] = DictionaryObject({
            NameObject("/Type"): NameObject("/Encoding"),
            NameObject("/BaseEncoding"): NameObject("/WinAnsiEncoding"),
            NameObject("/Differences"): ArrayObject(differences),
        })
    else:
        entries[NameObject("/Encoding")] = NameObject("/WinAnsiEncoding")
    return writer._add_object(DictionaryObject(entries))


def pdf(pages: list[bytes], *, differences: list[object] | None = None, compress: bool = False,
        user_password: str | None = None) -> bytes:
    """A PDF whose pages draw `pages`' content streams with Helvetica as `/F1`."""
    writer = PdfWriter()
    reference = font(writer, differences)
    for content in pages:
        page = writer.add_blank_page(612, 792)
        page[NameObject("/Resources")] = DictionaryObject({
            NameObject("/Font"): DictionaryObject({NameObject("/F1"): reference}),
        })
        stream = DecodedStreamObject()
        stream.set_data(content)
        if compress:
            stream = stream.flate_encode()
        page[NameObject("/Contents")] = writer._add_object(stream)
    if user_password is not None:
        writer.encrypt(user_password=user_password, owner_password="owner-secret", algorithm="RC4-128")
    output = io.BytesIO()
    writer.write(output)
    return output.getvalue()


def lines(*rows: tuple[float, float, str]) -> bytes:
    body = [b"BT /F1 11 Tf"]
    for x, y, text in rows:
        escaped = text.replace("\\", "\\\\").replace("(", "\\(").replace(")", "\\)")
        body.append(f"1 0 0 1 {x} {y} Tm ({escaped}) Tj".encode("latin-1"))
    body.append(b"ET")
    return b"\n".join(body)


def paragraph(x: float, top: float, text: str, width: int = 60) -> list[tuple[float, float, str]]:
    words, rows, current = text.split(), [], ""
    for word in words:
        if len(current) + len(word) + 1 > width:
            rows.append(current)
            current = word
        else:
            current = f"{current} {word}".strip()
    rows.append(current)
    return [(x, top - 14 * index, row) for index, row in enumerate(rows)]


LOREM = ("The relay station hums beneath the ridge while the operator logs each signal. Static rolls in "
         "from the north, and the lantern above the door flickers whenever a message arrives. Nobody "
         "remembers who built the tower, but everyone knows the rules: answer every call, write every "
         "word down, and never switch off the beacon before dawn.")


def raw_pdf(page_extra: bytes = b"", content: bytes = b"BT /F1 12 Tf 72 700 Td (Nested arrays follow.) Tj ET",
            stream_extra: bytes = b"", resources: bool = True, extra_objects: tuple[bytes, ...] = ()) -> bytes:
    """A one-page PDF written by hand with a correct cross-reference table; `page_extra` is
    added to the page dictionary as it is, `stream_extra` to the content stream's; `resources`
    gives the page its font, and `extra_objects` are written after the others, unreferenced."""
    objects = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] "
        + (b"/Resources << /Font << /F1 4 0 R >> >> " if resources else b"")
        + b"/Contents 5 0 R " + page_extra + b">>",
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
        b"<< /Length " + str(len(content)).encode() + b" " + stream_extra + b">>\nstream\n" + content + b"\nendstream",
        *extra_objects,
    ]
    out = bytearray(b"%PDF-1.7\n")
    offsets = []
    for number, body in enumerate(objects, start=1):
        offsets.append(len(out))
        out += f"{number} 0 obj\n".encode() + body + b"\nendobj\n"
    xref = len(out)
    out += f"xref\n0 {len(objects) + 1}\n0000000000 65535 f \n".encode()
    for offset in offsets:
        out += f"{offset:010d} 00000 n \n".encode()
    out += f"trailer\n<< /Size {len(objects) + 1} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n".encode()
    return bytes(out)


def nested(depth: int) -> bytes:
    return raw_pdf(b"/Deep " + b"[" * depth + b"1" + b"]" * depth + b" ")


def make_files() -> dict[str, bytes]:
    files: dict[str, bytes] = {
        "notes.txt": b"Signal notes: the beacon stays lit until dawn.\n",
        "guide.md": "# Relay guide\n\nKeep the lantern lit. — The keeper\n".encode(),
        "data.json": b'{"tower": "relay", "height": 40}\n',
        "list.yaml": b"towers:\n  - relay\n  - beacon\n",
        "alt.yml": b"name: alternate\n",
        "table.csv": b"name,height\nrelay,40\n",
        "UPPER.TXT": b"An upper-case extension.\n",
        "copy-of-notes.txt": b"Signal notes: the beacon stays lit until dawn.\n",
        "empty.txt": b"   \n\t\n",
        "latin.txt": "café".encode("latin-1"),
        "image.png": b"\x89PNG\r\n\x1a\n" + b"\x00" * 16,
        "noext": b"no extension\n",
        "plain.pdf": pdf([lines(*paragraph(72, 700, LOREM))]),
        "headers.pdf": pdf([lines((72, 750, "Signal Manual"), (500, 750, f"Page {n}"), *paragraph(72, 700, LOREM))
                            for n in range(1, 4)]),
        "columns.pdf": pdf([lines(*[row for pair in zip(paragraph(72, 700, LOREM, 38),
                                                         paragraph(330, 700, "Second column. " + LOREM, 38))
                                    for row in pair])]),
        "ligatures.pdf": pdf([b"BT /F1 12 Tf 72 700 Td (The \001nal \002ag on the o\001ce \001le.) Tj ET"],
                             differences=[NumberObject(1), NameObject("/fi"), NameObject("/fl")]),
        "no-text.pdf": pdf([b"0 0 0 RG 72 72 200 200 re S"]),
        "many-pages.pdf": pdf([lines((72, 700, f"Page {n}")) for n in range(513)], compress=True),
        "empty-password.pdf": pdf([lines((72, 700, "Locked with an empty password."))], user_password=""),
        "real-password.pdf": pdf([lines((72, 700, "Locked with a real password."))], user_password="secret"),
        "not-a.pdf": b"This is not a PDF at all.\n",
        "header-only.pdf": b"%PDF-1.7\n",
        "nested-98.pdf": nested(98),
        "nested-99.pdf": nested(99),
        "nested-600.pdf": nested(600),
        "declared-length.pdf": raw_pdf().replace(b"/Length 52", b"/Length 80000000"),
        "declared-length-unused.pdf": raw_pdf(extra_objects=(
            b"<< /Length 80000000 >>\nstream\nBT /F1 12 Tf 72 700 Td (Never read.) Tj ET\nendstream",)),
        "wrong-length.pdf": raw_pdf().replace(b"/Length 52", b"/Length 60"),
        # Objects no reader can parse, the same length so the cross-reference table still holds.
        "unreadable-contents.pdf": raw_pdf().replace(b"<< /Length 52 >>\nstream\n", b"@" * 24),
        "unreadable-unused.pdf": raw_pdf(extra_objects=(b"@@@@ not an object @@@@",)),
    }
    plain = files["plain.pdf"]
    files["truncated.pdf"] = plain[: len(plain) // 2]
    files["broken-trailer.pdf"] = plain.replace(b"trailer", b"trailor")
    # Text, then spaces inflating past `pypdf`'s limit (75,000,000 bytes): its text extraction
    # reads the page's contents only when the page has resources, and only streams it reads count.
    flood = zlib.compress(b"BT /F1 12 Tf 72 700 Td (Text before the flood.) Tj ET" + b" " * 80_000_000, 9)
    flate = b"/Filter /FlateDecode "
    files["flate-bomb.pdf"] = raw_pdf(content=flood, stream_extra=flate)
    files["flate-bomb-no-resources.pdf"] = raw_pdf(content=flood, stream_extra=flate, resources=False)
    unused = b"<< /Length " + str(len(flood)).encode() + b" " + flate + b">>\nstream\n" + flood + b"\nendstream"
    files["flate-bomb-unused.pdf"] = raw_pdf(extra_objects=(unused,))
    files["too-much-text.pdf"] = pdf([lines(*[(72, 700, "x" * 1000)] * 2100)], compress=True)
    return files


# Files too large to commit, made the same way at test time: each is `count` copies of `text`.
GENERATED: dict[str, dict[str, object]] = {
    "huge.txt": {"text": "a", "count": 32 * 1024 * 1024 + 1},
    "many-chars-1.txt": {"text": "\u00e9", "count": 1_100_000},
    "many-chars-2.txt": {"text": "\u00e8", "count": 1_100_000},
}


CASES: list[dict[str, object]] = [
    {"name": "every text type", "files": ["notes.txt", "guide.md", "data.json", "list.yaml", "alt.yml", "table.csv"]},
    {"name": "upper-case extension", "files": ["UPPER.TXT"]},
    {"name": "given batch identity", "files": ["notes.txt"], "batch_id": "batch-given"},
    {"name": "replay", "files": ["notes.txt"], "batch_id": "batch-replay", "repeat": True},
    {"name": "replay reused differently", "files": ["notes.txt"], "batch_id": "batch-reused", "then": ["guide.md"]},
    {"name": "rollback", "files": ["notes.txt"], "rollback": True},
    {"name": "replay rollback", "files": ["notes.txt"], "batch_id": "batch-kept", "repeat": True, "rollback": True},
    {"name": "no files", "files": []},
    {"name": "nine files", "files": ["notes.txt"] * 9},
    {"name": "duplicate path", "files": ["notes.txt", "notes.txt"]},
    {"name": "duplicate content", "files": ["notes.txt", "copy-of-notes.txt"]},
    {"name": "empty text", "files": ["empty.txt"]},
    {"name": "not UTF-8", "files": ["latin.txt"]},
    {"name": "unsupported type", "files": ["image.png"]},
    {"name": "no extension", "files": ["noext"]},
    {"name": "a directory", "files": ["<directory>"]},
    {"name": "a missing file", "files": ["<missing>"]},
    {"name": "byte limit", "files": ["huge.txt"]},
    {"name": "character limit", "files": ["many-chars-1.txt", "many-chars-2.txt"]},
    {"name": "plain PDF", "files": ["plain.pdf"]},
    {"name": "PDF with headers", "files": ["headers.pdf"]},
    {"name": "PDF in two columns", "files": ["columns.pdf"]},
    {"name": "PDF with ligatures", "files": ["ligatures.pdf"]},
    {"name": "PDF and text together", "files": ["plain.pdf", "notes.txt"]},
    {"name": "PDF with no text layer", "files": ["no-text.pdf"]},
    {"name": "PDF with 513 pages", "files": ["many-pages.pdf"]},
    {"name": "PDF with an empty user password", "files": ["empty-password.pdf"]},
    {"name": "PDF with a real user password", "files": ["real-password.pdf"]},
    {"name": "not a PDF", "files": ["not-a.pdf"]},
    {"name": "PDF header only", "files": ["header-only.pdf"]},
    {"name": "truncated PDF", "files": ["truncated.pdf"]},
    {"name": "PDF with a broken trailer", "files": ["broken-trailer.pdf"]},
    {"name": "PDF nested 98 deep", "files": ["nested-98.pdf"]},
    {"name": "PDF nested 99 deep", "files": ["nested-99.pdf"]},
    {"name": "PDF nested 600 deep", "files": ["nested-600.pdf"]},
    {"name": "PDF declaring a stream past the limit", "files": ["declared-length.pdf"]},
    {"name": "PDF with an unused stream declaring past the limit", "files": ["declared-length-unused.pdf"]},
    {"name": "PDF with a wrong stream length", "files": ["wrong-length.pdf"]},
    {"name": "PDF whose contents cannot be read", "files": ["unreadable-contents.pdf"]},
    {"name": "PDF with an unused object that cannot be read", "files": ["unreadable-unused.pdf"]},
    {"name": "PDF inflating past the limit", "files": ["flate-bomb.pdf"]},
    {"name": "PDF inflating past the limit on a page without resources", "files": ["flate-bomb-no-resources.pdf"]},
    {"name": "PDF with an unused stream inflating past the limit", "files": ["flate-bomb-unused.pdf"]},
    {"name": "PDF beyond the character limit", "files": ["too-much-text.pdf"]},
]


def tree(workspace: Path, *, pdf_text: set[str]) -> dict[str, str | None]:
    """Each path under the workspace: a file's SHA-256 (None for a PDF's text), or "dir"."""
    found: dict[str, str | None] = {}
    if not workspace.exists():
        return found
    for path in sorted(workspace.rglob("*")):
        relative = path.relative_to(workspace).as_posix()
        if path.is_dir():
            found[relative] = "dir"
        else:
            found[relative] = None if path.stem in pdf_text else hashlib.sha256(path.read_bytes()).hexdigest()
    return found


def projection(batch: ingestion.IngestedBuilderSourceBatch, workspace: Path) -> dict[str, object]:
    sources = []
    for source in batch.sources:
        item = source.safe_projection()
        if source.media_type == "application/pdf":
            item["char_count"] = None
        sources.append(item)
    return {"sources": sources, "batch_path": batch.batch_path.relative_to(workspace.resolve()).as_posix(),
            "created": batch.created}


def failure(error: Exception) -> dict[str, object]:
    return {"error": type(error).__name__, "code": getattr(error, "code", None), "message": str(error)}


def run(case: dict[str, object], scratch: Path, generated: Path) -> dict[str, object]:
    workspace = scratch / "workspace"
    selected = []
    for name in case["files"]:  # type: ignore[union-attr]
        if name == "<directory>":
            (scratch / "a-folder.txt").mkdir(exist_ok=True)
            selected.append(scratch / "a-folder.txt")
        elif name == "<missing>":
            selected.append(scratch / "missing.txt")
        elif name in GENERATED:
            selected.append(generated / str(name))
        else:
            selected.append(FILES / str(name))
    steps = []
    batch = None
    pdf_text: set[str] = set()

    def attempt(paths: list[Path]) -> None:
        nonlocal batch
        try:
            batch = ingestion.ingest_builder_sources(workspace, paths, batch_id=case.get("batch_id"))  # type: ignore[arg-type]
            pdf_text.update(source.source_id for source in batch.sources if source.media_type == "application/pdf")
            steps.append({"ok": projection(batch, workspace)})
        except Exception as error:  # noqa: BLE001 - the failure is the recorded behaviour
            steps.append(failure(error))

    attempt(selected)
    if case.get("repeat"):
        attempt(selected)
    if case.get("then"):
        attempt([FILES / str(name) for name in case["then"]])  # type: ignore[union-attr]
    if case.get("rollback") and batch is not None:
        try:
            ingestion.rollback_builder_source_batch(batch)
            steps.append({"ok": "rolled back"})
        except Exception as error:  # noqa: BLE001
            steps.append(failure(error))
    return {"steps": steps, "tree": tree(workspace, pdf_text=pdf_text)}


def main() -> None:
    if FILES.exists():
        shutil.rmtree(FILES)
    FILES.mkdir(parents=True)
    files = make_files()
    for name, data in files.items():
        (FILES / name).write_bytes(data)
    runs = []
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as made:
        generated = Path(made)
        for name, recipe in GENERATED.items():
            (generated / name).write_bytes(str(recipe["text"]).encode("utf-8") * int(recipe["count"]))  # type: ignore[call-overload]
        for case in CASES:
            with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as scratch:
                runs.append({"case": case, **run(case, Path(scratch), generated)})
    record = {"python": sys.version.split()[0], "files": {name: hashlib.sha256(data).hexdigest()
                                                          for name, data in sorted(files.items())},
              "generated": GENERATED, "runs": runs}
    (OUT / "builder_source_runs.json").write_bytes((json.dumps(record, indent=1, ensure_ascii=True) + "\n").encode())


if __name__ == "__main__":
    main()
