"""Python test audit (lane 4): the model facts table, whole.

Run with the snapshot's own interpreter, from the repository root:

    .venv/Scripts/python.exe -I crates/sylvia-provider/tests/vectors/generate_audit_model_facts_vectors.py

Writes `audit_model_facts_vectors.json`:

- `facts`: every row of `provider/_model_facts.py`'s `_MODEL_FACTS` (route, model id and every
  field but the catalogue, which `model_settings_vectors` compares through the built catalogue);
- `claude`: `claude_model_facts` for current, older, dated, prefixed and unknown Claude ids;
- `context_windows`: `_claude_runtime.documented_context_window` for exact ids and runtime aliases.

From `test_reasoning_effort.py::test_current_claude_preset_facts_cover_exact_models_and_runtime_aliases`
and the facts the other effort tests rely on, and from
`test_claude_runtime.py::test_the_documented_window_is_known_only_for_exact_names_and_aliases`.
Reference tooling only; retired with the Python source.
"""

from __future__ import annotations

import json
import sys
from dataclasses import fields
from pathlib import Path

ROOT = Path(__file__).resolve().parents[4]
sys.path.insert(0, str(ROOT / "src"))

from sylvia_gm.provider import _claude_runtime  # noqa: E402
from sylvia_gm.provider import _model_facts as facts  # noqa: E402

OUTPUT = Path(__file__).with_name("audit_model_facts_vectors.json")
FIELDS = [field.name for field in fields(facts.ModelFacts) if field.name != "catalog"]
CLAUDE_IDS = ["claude-fable-5-2", "claude-opus-5-5", "claude-sonnet-5-5", "claude-haiku-5-5", "claude-opus-4-8",
              "claude-opus-4-6", "claude-sonnet-4-5", "claude-opus-5-5-20261201", "anthropic/claude-opus-5-5",
              "claude-unknown", "opus", ""]
WINDOW_IDS = ["claude-fable-5-2", "claude-opus-5-5", "claude-sonnet-5-5", "claude-haiku-5-5", "fable", "opus",
              "sonnet", "haiku", "haiku[1m]", "claude-haiku-5-5[1m]", "claude-opus-4-8", "unknown",
              # `test_claude_runtime.py::test_the_documented_window_is_known_only_for_exact_names_and_aliases`.
              "sonnet[1m]", "claude-opus-5-5[1m]", "default", "Opus", "opus ", "claude-sonnet-4-5", "claude-opus-5",
              "claude-sonnet-5-5-20261001", "custom", "[1m]", "", None, 1_000_000]


def projection(row: facts.ModelFacts) -> dict:
    return {name: list(value) if isinstance(value, tuple) else value
            for name, value in ((name, getattr(row, name)) for name in FIELDS)}


def main() -> int:
    document = {
        "python": sys.version.split()[0],
        "facts": [{"route": route, "model_id": model_id, **projection(row)}
                  for (route, model_id), row in facts._MODEL_FACTS.items()],
        "claude": [{"model_id": model_id, **projection(facts.claude_model_facts(model_id))} for model_id in CLAUDE_IDS],
        "context_windows": [{"model_id": model_id, "window": _claude_runtime.documented_context_window(model_id)}
                            for model_id in WINDOW_IDS],
    }
    OUTPUT.write_text(json.dumps(document, ensure_ascii=True, indent=0) + "\n", encoding="utf-8", newline="\n")
    print(len(document["facts"]), "facts rows ->", OUTPUT)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
