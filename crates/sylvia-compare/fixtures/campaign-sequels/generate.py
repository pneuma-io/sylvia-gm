"""Three saved adventures for the `campaign-sequels` owner session, made by Python's own library.

Run with the snapshot's interpreter, from the repository root:

    .venv/Scripts/python.exe -B -I crates/sylvia-compare/fixtures/campaign-sequels/generate.py <python-source-root>

Each is the bundled "A Debt in Iron" Plan with its own exact package snapshot, saved through
`save_reusable_campaign_plan` with `validate_plan_snapshot` as the validator, as Builder's save
does. Only the starting party changes, to reach the preview's two party refusals on a campaign
played from the bundled Plan (fixed Player Character `tavin-bell`, no required companions):

- `different-hero`: a fixed Player Character, the Setting's `characters/open-adventurer.md`;
- `new-companion`: the same Player Character, with `open-adventurer` as a required companion;
- `next-debt`: the same party and no secrets, so it can be appended (the bundled Plan itself is
  refused, since its secrets would repeat the campaign's retained private facts).

`library/` holds the saved folders as the owner reads them under its data folder
(`campaign-plans/<artifact id>/`), less each folder's `setting.sylvia-gm-package`: that is the
bundled Plan's own snapshot byte for byte (checked here), so the session seeds it from
`campaign-plans/a-debt-in-iron/` instead. Reference tooling only.
"""

from __future__ import annotations

import copy
import json
import shutil
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
SOURCE = Path(sys.argv[1]).resolve()
sys.path.insert(0, str(SOURCE / "src"))

from sylvia_gm.application.plan_snapshot import validate_plan_snapshot  # noqa: E402
from sylvia_gm.application.reusable_plans import save_reusable_campaign_plan  # noqa: E402

BUNDLED = SOURCE / "campaign-plans" / "a-debt-in-iron"
OTHER = {"id": "open-adventurer", "path": "characters/open-adventurer.md"}


def main() -> None:
    snapshot = (BUNDLED / "setting.sylvia-gm-package").read_bytes()
    plan = json.loads((BUNDLED / "plan.json").read_text(encoding="utf-8"))
    markdown = (BUNDLED / "plan.md").read_text(encoding="utf-8")
    variants = {
        "different-hero": ("A Debt in Iron, another hero",
                           {"player_character": {"mode": "fixed", "character": OTHER}}),
        "new-companion": ("A Debt in Iron, with a companion", {"required_companions": [OTHER]}),
        "next-debt": ("The Next Debt", {}),
    }
    library = HERE / "library"
    shutil.rmtree(library, ignore_errors=True)
    with tempfile.TemporaryDirectory() as work:
        root = Path(work)
        for name, (title, party) in variants.items():
            payload = copy.deepcopy(plan)
            payload.update(id=f"a-debt-in-iron-{name}", title=title)
            payload["starting_party"] = {**payload["starting_party"], **party}
            if name == "next-debt":
                payload["secrets"] = []
            saved = save_reusable_campaign_plan(
                root,
                operation_id=f"save-{name}",
                source_payload=payload,
                source_markdown=markdown.replace("A Debt in Iron", title, 1),
                validate_plan=lambda value, text: validate_plan_snapshot(snapshot, value, text),
                package_snapshot=snapshot,
            )
            print(name, saved.artifact_id)
        shutil.copytree(root / "campaign-plans", library)
    for copied in library.glob("*/setting.sylvia-gm-package"):
        assert copied.read_bytes() == snapshot, copied
        copied.unlink()
    for path in sorted(library.rglob("*")):
        if path.is_file():
            print(path.relative_to(HERE).as_posix(), path.stat().st_size)


if __name__ == "__main__":
    main()
