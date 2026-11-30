"""Python test audit (lane 4): ChatGPT catalogue facts beyond lane 5's `chatgpt_vectors` facts cases.

Run with the snapshot's own interpreter, from the repository root:

    .venv/Scripts/python.exe -I crates/sylvia-provider/tests/vectors/generate_audit_chatgpt_facts_vectors.py

Reuses lane 5's `generate_chatgpt_vectors.py` runner (`run_facts`, its fixed clock) without changing
it, over the catalogues of `test_chatgpt_model_defaults.py`: the runtime's own catalogue shape
(`max_context_window`, a private identity and instructions), and the stale or invalid figures
`test_invalid_or_stale_runtime_catalog_does_not_guess_context` checks. Writes
`audit_chatgpt_facts_vectors.json`. Reference tooling only; retired with the Python source.
"""

from __future__ import annotations

import json
import shutil
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))

import generate_chatgpt_vectors as lane5  # noqa: E402

OUTPUT = Path(__file__).with_name("audit_chatgpt_facts_vectors.json")
TWO_DAYS_OLD = "2026-11-21T09:30:00.123456+00:00"


def runtime_catalog(*, fetched=lane5.FIXED_NOW, window=272000, percent=95) -> str:
    """`test_chatgpt_model_defaults.account_with_catalog`'s catalogue."""
    return json.dumps({
        "fetched_at": fetched, "client_version": "0.155.0", "identity": "private-identity-sentinel",
        "models": [
            {"slug": "gpt-6-sol", "context_window": window, "max_context_window": 1050000,
             "effective_context_window_percent": percent, "model_messages": "private-instruction-sentinel"},
            {"slug": "not-advertised", "context_window": 999999, "effective_context_window_percent": 100},
        ],
    })


CASES = [
    {"name": "audit-runtime-catalog", "content": runtime_catalog(), "ids": ["gpt-6-sol"]},
    {"name": "audit-two-days-old", "content": runtime_catalog(fetched=TWO_DAYS_OLD), "ids": ["gpt-6-sol"]},
    *({"name": f"audit-{label}", "content": runtime_catalog(**change), "ids": ["gpt-6-sol"]}
      for label, change in (("window-true", {"window": True}), ("window-zero", {"window": 0}),
                            ("percent-none", {"percent": None}), ("percent-101", {"percent": 101}),
                            ("percent-text", {"percent": "95"}))),
]


def main() -> int:
    base = Path(tempfile.mkdtemp(prefix="sylvia-audit-chatgpt-facts-"))
    try:
        facts = [lane5.run_facts(case, base) for case in CASES]
    finally:
        shutil.rmtree(base, ignore_errors=True)
    text = json.dumps({"now": lane5.FIXED_NOW, "facts": facts}, ensure_ascii=True, indent=1) + "\n"
    assert "sentinel" not in "".join(json.dumps(case["facts"]) for case in facts)
    OUTPUT.write_text(text, encoding="utf-8", newline="\n")
    for case in facts:
        print(case["name"], case["facts"])
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
