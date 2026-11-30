"""Vectors for `application/reference_text.py` and the owner's Markdown section helpers, on
`tests/test_reference_text.py`'s own inputs.

Run with the snapshot's own interpreter, from the repository root:

    .venv/Scripts/python.exe -I -B crates/sylvia-app/tests/vectors/generate_reference_text_vectors.py

- `pages`: a source paged with `text_excerpt` from offset 0 to its end, each page by its
  character count, SHA-256, `truncated` and `next_offset` (Unicode continuation, the JSON escaping
  budget, and an ASCII control);
- `excerpts`: single `text_excerpt` calls, invalid offsets and budgets included, by their outcome
  or refusal;
- `searches`: `matching_text_excerpts` (a term late in a long source, an absent term);
- `markdown`: `_markdown_sections` and `_markdown_section_references` on a nested document and on
  one with 1,000 headings.

A source is a recipe (`parts`: each text repeated its count, in order), so the record stays
small. It writes `reference_text_vectors.json`; `tests/reference_text_vectors.rs` and a unit
test in `authority/knowledge.rs` replay it. Reference tooling only.
"""

from __future__ import annotations

import hashlib
import json
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[3] / "src"))

from sylvia_gm.application.authority import (  # noqa: E402
    _markdown_section_references,
    _markdown_sections,
)
from sylvia_gm.application.reference_text import matching_text_excerpts, text_excerpt  # noqa: E402


def source(recipe: dict[str, object]) -> str:
    return "".join(str(text) * int(count) for text, count in recipe["parts"])  # type: ignore[attr-defined]


def digest(text: str) -> str:
    return hashlib.sha256(text.encode("utf-8")).hexdigest()


def failure(error: Exception) -> dict[str, object]:
    return {"error": type(error).__name__, "code": getattr(error, "code", None), "message": str(error)}


def page(excerpt: dict[str, object]) -> dict[str, object]:
    content = str(excerpt["content"])
    return {"chars": len(content), "sha256": digest(content), "truncated": excerpt["truncated"],
            "next_offset": excerpt["next_offset"], "selection": excerpt.get("selection")}


PAGED = [
    ("unicode", {"parts": [["é🙂Ж", 12000]]}, 30000),
    ("escapes", {"parts": [['\x01\n\\"', 16000]]}, None),
    ("ascii", {"parts": [["plain words ", 9000]]}, 65536),
]

EMOJI = {"parts": [["🙂", 1]]}
EXCERPTS = [
    ("negative offset", EMOJI, -1, 65536),
    ("offset past the end", EMOJI, 99, 65536),
    ("offset at the end", EMOJI, 1, 65536),
    ("zero budget", EMOJI, 0, 0),
    ("budget over the limit", EMOJI, 0, 65537),
    ("budget below one character", EMOJI, 0, 1),
    ("budget of exactly one character", EMOJI, 0, 4),
    ("a cut character dropped", {"parts": [["aé b", 1]]}, 1, 2),
]

LATE = {"parts": [["padding ", 25000], ["Monk Focus Points ", 1], ["tail ", 10000]]}
SEARCHES = [
    ("a late phrase", LATE, "Monk Focus Points", 2),
    ("an absent term", LATE, "absent-unicorn", 8),
]

NESTED = "# Root\nIntro\n## One\nBody\n### Nested\nChild\n## Two\nLast"
CROWDED = "\n".join(f"## Heading {i}\nBody" for i in range(1000))


def main() -> None:
    pages = []
    for name, recipe, budget in PAGED:
        text, offset, steps = source(recipe), 0, []
        while True:
            excerpt = text_excerpt(text, offset) if budget is None else text_excerpt(text, offset, maximum_bytes=budget)
            steps.append({"offset": offset, **page(excerpt)})
            if excerpt["next_offset"] is None:
                break
            offset = int(excerpt["next_offset"])  # type: ignore[arg-type]
        pages.append({"name": name, "source": recipe, "maximum_bytes": budget, "pages": steps})
    excerpts = []
    for name, recipe, offset, budget in EXCERPTS:
        try:
            outcome: dict[str, object] = {"ok": page(text_excerpt(source(recipe), offset, maximum_bytes=budget))}
        except Exception as error:  # noqa: BLE001 - the failure is the recorded behaviour
            outcome = failure(error)
        excerpts.append({"name": name, "source": recipe, "offset": offset, "maximum_bytes": budget, "outcome": outcome})
    searches = []
    for name, recipe, query, limit in SEARCHES:
        found = [[offset, len(part), digest(part)] for offset, part in matching_text_excerpts(source(recipe), query, limit)]
        searches.append({"name": name, "source": recipe, "query": query, "limit": limit, "excerpts": found})
    documents = {"nested": NESTED, "crowded": CROWDED}
    markdown: dict[str, object] = {
        "documents": documents,
        "nested_sections": [list(item) for item in _markdown_sections(NESTED)],
    }
    references_cases = []
    for document, private in (("nested", False), ("crowded", False), ("crowded", True)):
        references, total = _markdown_section_references(documents[document], path="lore/source.md",
                                                         document_private=private)
        references_cases.append({"document": document, "document_private": private,
                                 "references": json.loads(json.dumps(references)), "total": total})
    markdown["references"] = references_cases
    record = {"python": sys.version.split()[0], "pages": pages, "excerpts": excerpts, "searches": searches,
              "markdown": markdown}
    (HERE / "reference_text_vectors.json").write_bytes((json.dumps(record, indent=1, ensure_ascii=True) + "\n").encode())


if __name__ == "__main__":
    main()
