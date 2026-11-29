"""Export character chat's model-read persona prompt as character_chat_texts.json.

Run from the repository root with the snapshot's interpreter:

    .venv/Scripts/python.exe -I crates/sylvia-app/src/generate_character_chat_texts.py

Read back from `application/character_chat.py`, never retyped: `persona_prompt` called with a
character name and a user name written as two private-use markers (`name_marker`,
`user_marker`) and a card with no reference sections, so the result is the prompt's fixed
framing ending at `# Character reference: <name>` and its blank line. The Rust side fills the
markers in one pass and appends the card's reference.

Reference tooling for the port; retired with the Python source.
"""

from __future__ import annotations

import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "src"))

from sylvia_gm.application import character_chat  # noqa: E402

OUTPUT = Path(__file__).with_name("character_chat_texts.json")
NAME, USER = "", ""


def main() -> None:
    template = character_chat.persona_prompt({"name": NAME, "format_version": 1}, user_name=USER)
    assert template.endswith(f"# Character reference: {NAME}\n\n"), template[-80:]
    data = {"name_marker": NAME, "user_marker": USER, "persona_template": template}
    OUTPUT.write_bytes((json.dumps(data, indent=1, ensure_ascii=False) + "\n").encode("utf-8"))
    print(f"wrote {OUTPUT.name}")


if __name__ == "__main__":
    main()
