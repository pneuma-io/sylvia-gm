"""Export `html.unescape`'s tables from the snapshot's Python into `html_entities.json`.

Run with the snapshot's own interpreter, from the repository root:

    .venv/Scripts/python.exe -I crates/sylvia-agent/src/builder/tools/generate_html_entities.py

`html5` is `html.entities.html5` (every HTML5 named reference, with and without its `;`),
`invalid_charrefs` is `html._invalid_charrefs` and `invalid_codepoints` is
`html._invalid_codepoints`, so `web_search`'s `unescape` reads exactly Python's tables. Two runs
give identical bytes. Reference tooling only.
"""

from __future__ import annotations

import html
import json
import sys
from html.entities import html5
from pathlib import Path

OUT = Path(__file__).resolve().parent / "html_entities.json"


def main() -> None:
    record = {
        "python": ".".join(map(str, sys.version_info[:2])),
        "html5": dict(sorted(html5.items())),
        "invalid_charrefs": {str(number): text for number, text in sorted(html._invalid_charrefs.items())},
        "invalid_codepoints": sorted(html._invalid_codepoints),
    }
    OUT.write_bytes((json.dumps(record, indent=0, ensure_ascii=True) + "\n").encode("utf-8"))


if __name__ == "__main__":
    main()
