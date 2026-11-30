"""Party materialization situations the party vectors do not reach (lane 1 test audit, lane 2's
LANE1-5; `docs/rust-port/test-audit/lane-1.md`), beside `generate_party_vectors.py`, whose
storage, owner and payloads this reuses; its own cases and file stay as they are.

Run with the snapshot's own interpreter, from the repository root:

    .venv/Scripts/python.exe -I crates/sylvia-app/tests/vectors/generate_audit_party_runs.py

On top of the party vectors' storage root it saves (`saves`, each with its inputs and id):
- `tests/test_shipped_lite_choice_compatibility.py`'s Characters: the three shipped tier-one
  ancestry spell choices and every adapted source's tier-one choices, with those spells prepared;
- `tests/test_starting_advancement.py`'s and `test_starting_advancement_flow.py`'s base-level
  player and companion, authored against The Sparring Debt's own Ruleset and Setting.
Each case (`cases`) resolves a library selection and materializes the party, as those tests do:
the spell choices through Last Cart Through; the pairs through The Sparring Debt, as shipped and
with its advancement policy set to start at levels 1, 2, 4 and 20 (the flow test's edit,
revalidated by the selection's sources). A success records the participants, each state
value's namespace, key and SHA-256, the selected party and a SHA-256 of every saved Character
file afterwards (materializing changes no card). The generator asserts the tests' own
expectations first: the choices kept without substitution, and each entity's initial
advancement queue ordered from level 1 with hit points and resources unchanged.
This script is reference tooling for the port and is retired with the Python source.
"""

from __future__ import annotations

import copy
import hashlib
import json
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[3]
sys.path[:0] = [str(ROOT / "src"), str(ROOT), str(HERE)]

import generate_party_vectors as party  # noqa: E402
import generate_selection_vectors as sel  # noqa: E402
from sylvia_gm.application import bundled_campaign_plans as bcp  # noqa: E402
from sylvia_gm.application import bundled_packages as bundled  # noqa: E402
from sylvia_gm.application import campaign_library_selection as selection  # noqa: E402
from sylvia_gm.application.reusable_participants import save_reusable_participant  # noqa: E402
from sylvia_gm.domain.authority import PackageRole  # noqa: E402
from sylvia_gm.domain.campaign_plan import PackageBinding  # noqa: E402
from sylvia_gm.domain.package_library import canonical_json_bytes  # noqa: E402
from tests.test_reusable_participants import _participant, _starting_state  # noqa: E402
from tests.test_shipped_lite_choice_compatibility import ADAPTED_SOURCES, _adapted_grants  # noqa: E402

OUTPUT = HERE / "audit_party_runs.json"
NL = chr(10)
SRD = "sylvia.srd-lite.bg3"
LANDS = "pneuma.severed-lands"
SPARRING = "the-sparring-debt"
SHIPPED = [("tiefling_infernal", "tiefling", ["fire_bolt", "thaumaturgy"]),
           ("elf_high", "elf", ["fire_bolt"]),
           ("tiefling_chthonic", "tiefling", ["chill_touch", "thaumaturgy"])]


def card_digest(storage: Path) -> str:
    files = sorted(p for p in (storage / "participants").rglob("*") if p.is_file())
    listing = [[p.relative_to(storage).as_posix(), hashlib.sha256(p.read_bytes()).hexdigest()] for p in files]
    return hashlib.sha256(json.dumps(listing).encode()).hexdigest()


def advancement_update(target: int) -> dict:
    return {"starting_level": target, "maximum_level": target,
            "timing": f"This synthetic campaign starts at level {target} and stays there.",
            "allocation": "Whole-party starting preparation only; no earned advancement."}


def main() -> None:
    sel.clear_caches()
    archives = {
        "cart": sel.Archive(bcp.bundled_plan("last-cart-through").package_snapshot),
        "debt": sel.Archive(bcp.bundled_plan("a-debt-in-iron").package_snapshot),
        "retained": sel.Archive(bcp.bundled_plan("the-rift-awakening").package_snapshot),
        "current": sel.Archive(bundled.bundled_rift_archive()),
        "riichi": sel.Archive((ROOT / sel.RIICHI).read_bytes()),
    }
    names = ["cart", "debt", "retained", "current", "riichi"]
    saves, cases = [], []
    with tempfile.TemporaryDirectory() as scratch:
        storage = Path(scratch) / "storage"
        storage.mkdir()
        roots = (Path(scratch), Path(scratch).resolve())
        party.setup(storage, archives)

        def resolved(plan_id, candidate_id, setting_id):
            sel.clear_caches()
            owner = sel.Owner(archives, names, None)
            return owner, selection.resolve_campaign_library_selection(
                owner, storage, candidate_id=candidate_id, setting_id=setting_id, plan_id=plan_id)

        def save(archive, setting, operation_id, role, participant, entity_state, summary, profile):
            lock = archives[archive].lock
            primary = next(entry for entry in lock.entries if entry.role is PackageRole.PRIMARY)
            declaration = next(item for item in archives[archive].declarations[
                (primary.package_id, primary.version, primary.sha256)] if item.kind == "player_character")
            item = save_reusable_participant(
                storage, operation_id=operation_id, role=role, summary=summary, authored_profile=profile,
                participant=participant, entity_state=entity_state, package=primary, declaration=declaration,
                campaign_setting=PackageBinding(*setting))
            saves.append({"archive": archive, "setting": list(setting), "operation_id": operation_id, "role": role,
                          "summary": summary, "profile": profile, "participant": participant,
                          "entity_state": entity_state, "artifact_id": item.artifact_id})
            return item

        def materialize(plan_id, candidate_id, player, companions, target=None):
            owner, chosen = resolved(plan_id, candidate_id, LANDS)
            update = None
            if target is not None:
                update = advancement_update(target)
                payload = json.loads(canonical_json_bytes(chosen.plan.plan.payload))
                policy = next(item["value"]["advancement"] for item in payload["initial_state"]["mechanics"]
                              if item["namespace"] == SRD and item["key"] == "state")
                policy.update(update)
                checked = chosen.sources.validate(payload, chosen.plan.plan.readable_markdown)
                from dataclasses import replace
                chosen = replace(chosen, plan=replace(chosen.plan, plan=checked))
            participants, state, chosen_party = selection.materialize_library_party(
                owner, chosen, operation_id="audit-party", player_character_id=player,
                companion_ids=tuple(companions))
            outcome = ["ok", {"participants": [party.participant_payload(p) for p in participants],
                              "state": party.state_payload(state), "selected_party": party.thaw(chosen_party)}]
            cases.append({"plan_id": plan_id, "candidate_id": candidate_id, "setting_id": LANDS,
                          "player": player, "companions": list(companions), "advancement": update,
                          "outcome": outcome, "cards_sha256": card_digest(storage)})
            return participants, state

        # Shipped and adapted tier-one spell choices, through Last Cart Through.
        cart_setting = bcp.bundled_plan("last-cart-through").plan.payload["bindings"]["campaign_setting"]
        cart_binding = (cart_setting["id"], cart_setting["version"], cart_setting["content_sha256"])
        choices = SHIPPED + [(source, _adapted_grants(source, 1)[0]["species"], _adapted_grants(source, 1)[1])
                             for source in ADAPTED_SOURCES]
        chosen = []
        for source, species, spells in choices:
            data = _participant("Preserved choice " + source)
            data.update(species=species, spellcasting_grants=[{"source": source, "ability": "intelligence",
                                                               "spells": spells}])
            authored = _starting_state()
            authored["prepared_spells"] = spells
            saved = save("cart", cart_binding, "preserved-" + source + "-" + str(len(saves)), "player_character",
                         data, authored, "Shipped choice compatibility",
                         "Synthetic QA character exercising the unchanged shipped " + source + " policy.")
            chosen.append((saved, source, spells))

        # Base-level pairs on The Sparring Debt, with its own Ruleset and Setting.
        _, sparring = resolved(SPARRING, SRD, LANDS)
        primary = next(entry for entry in sparring.candidate.package_lock.entries if entry.role is PackageRole.PRIMARY)
        archive = next(name for name in names if any(
            entry.role is PackageRole.PRIMARY and entry.sha256 == primary.sha256 for entry in archives[name].lock.entries))
        binding = (sparring.sources.setting.package_id, sparring.sources.setting.version,
                   sparring.sources.setting.content_sha256)
        pair = [save(archive, binding, role, role, _participant(role), _starting_state(), "A synthetic fighter.",
                     "A voluntary exhibition fighter.") for role in ("player_character", "companion")]
        flow = [save(archive, binding, f"card-{i}", "player_character" if i == 0 else "companion",
                     _participant(f"Base fighter {i}"), _starting_state(max_hp=11),
                     "A synthetic base-level fighter.", "A harbor fighter preparing for an exhibition.")
                for i in range(2)]
        # Every Character is saved before any party is materialized (the Rust test's order).
        for saved, source, spells in chosen:
            participants, state = materialize("last-cart-through", "cand-cart", saved.artifact_id, [])
            grant = participants[0].data["spellcasting_grants"][0]
            assert list(grant["spells"]) == spells and grant["source"] == source and state
        for cards, target in [(pair, None), *((flow, target) for target in (1, 2, 4, 20))]:
            participants, state = materialize(SPARRING, SRD, cards[0].artifact_id, [cards[1].artifact_id], target)
            entities = next(row.value for row in state if row.key == "entities")
            top = 2 if target is None else target
            for participant, original in zip(participants, cards, strict=True):
                assert participant.data["level"] == original.participant["level"] == 1
                entity = entities[participant.participant_id]
                queue = [{"from_level": level - 1, "target_level": level, "intent": "level_up_srd_character"}
                         for level in range(2, top + 1)]
                assert list(entity.get("initial_advancement_queue", [])) == queue, (target, entity)
                assert entity["hp"] == original.entity_state["hp"]
                assert entity["resources"] == original.entity_state["resources"]
                assert entity.get("advancement_awards") is None and entity.get("experience_points") is None
    sel.clear_caches()
    vectors = {"python": ".".join(sys.version.split()[0].split(".")[:2]), "riichi": sel.RIICHI,
               "saves": saves, "cases": cases}
    OUTPUT.write_text(json.dumps(vectors, ensure_ascii=True, separators=(",", ":")) + NL, encoding="utf-8",
                      newline=NL)
    for case in cases:
        print(case["plan_id"], case["player"][-10:], case["advancement"] and case["advancement"]["starting_level"],
              len(case["outcome"][1]["participants"]))


if __name__ == "__main__":
    main()
