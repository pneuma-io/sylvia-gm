"""Generate reference vectors for sylvia_app's character rules and initial character state:
`prepare_character_rules`/`verify_character_rules`, `materialize_initial_character_state`,
`verify_initial_character_state`, `initialize_campaign_character_state` and
`verify_placed_character`.

Run with the snapshot's own interpreter, from the repository root:

    .venv/Scripts/python.exe -I crates/sylvia-app/tests/vectors/generate_character_state_vectors.py

Inputs:
- SRD Lite's own player-character declaration (read by the Rust test from the package record)
  with the twelve bundled starters (`src/sylvia_gm/campaign/srd-starters.json`): each is
  materialized, verified, checked by its rules, initialized with real Plans' campaign state,
  verified as placed, and verified after tampering; then mutations of its authored inputs;
- a small synthetic declaration for edges SRD Lite does not reach (missing and null inputs,
  `rules` reads, parents, limits, arithmetic, rejections). One case is differences row 41
  (merge results in creation calculations);
- `direct` (SRD Lite's declaration on `test_srd_starting_grants`' own characters): Second Wind
  across Fighter levels, a Fighter later in a multiclass list, a non-fighter, an authored
  Second Wind and the Alert origin feat's initiative;
- `schema` (`validate_parameters` on SRD Lite's participant schema): choices outside the
  canonical bounds, duplicate proficiencies, repeatable and unsupported origin feats;
- `contract` (`test_character_rules`' own contracts): read-only rule results projected into
  creation and rechecked, and a false condition that skips its `rules` read;
- `prepared` (`prepare_character_rules`): one admitted program checking changing states with
  fresh table data (a caller's change to a result does not reach the next check), and an
  effectful program refused before it runs.
Outcomes are ["ok", value] or [class, message, code, diagnostics].
This script is reference tooling for the port and is retired with the Python source.
"""

from __future__ import annotations

import copy
import glob
import json
import random
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[4]
sys.path.insert(0, str(ROOT / "src"))
sys.path.insert(0, str(ROOT))

from sylvia_gm.application.bundled_packages import bundled_rift_participant_declaration  # noqa: E402
from sylvia_gm.application.character_rules import (  # noqa: E402
    campaign_character_state,
    prepare_character_rules,
    verify_character_rules,
)
from sylvia_gm.application.schema_admission import validate_parameters  # noqa: E402
from sylvia_gm.application.initial_character_state import (  # noqa: E402
    initialize_campaign_character_state,
    materialize_initial_character_state,
    verify_initial_character_state,
    verify_placed_character,
)
from sylvia_gm.domain.authority import thaw_json_value  # noqa: E402
from sylvia_gm.domain.package_library import ParticipantArtifactDeclaration, manifest_from_record  # noqa: E402
from tests.test_reusable_participants import _participant, _starting_state  # noqa: E402

OUTPUT = Path(__file__).with_name("character_state_vectors.json")
SRD = "rulesets/srd-lite/package-record.json"
STARTERS = "src/sylvia_gm/campaign/srd-starters.json"
rng = random.Random(20261123)
JUNK = [None, True, 0, 1, 2.5, -1, 99, "", "x", "fighter", [], ["x"], {}, {"k": 1}]


def outcome(call):
    try:
        value = call()
    except Exception as error:  # every class is behaviour
        diagnostics = getattr(error, "diagnostics", None) or ()
        return [type(error).__name__, str(error), getattr(error, "code", None),
                [item.as_payload() for item in diagnostics]]
    return ["ok", thaw_json_value(value)]


def leaves(value, path=()):
    yield path, value
    if isinstance(value, dict):
        for key, item in value.items():
            yield from leaves(item, (*path, key))
    elif isinstance(value, list):
        for index, item in enumerate(value):
            yield from leaves(item, (*path, index))


def apply(document, edits):
    document = copy.deepcopy(document)
    for op, path, value in edits:
        parent = document
        for part in path[:-1]:
            parent = parent[part]
        if op == "delete":
            del parent[path[-1]]
        else:
            parent[path[-1]] = copy.deepcopy(value)
    return document


def mutations(document, count):
    paths = [(path, value) for path, value in leaves(document) if path]
    found = []
    for _ in range(count):
        path, value = rng.choice(paths)
        if isinstance(value, dict) and value and rng.random() < 0.3:
            edits = [["delete", [*path, rng.choice(list(value))], None]]
        elif isinstance(value, list) and value and rng.random() < 0.2:
            edits = [["delete", [*path, len(value) - 1], None]]
        else:
            edits = [["set", list(path), rng.choice(JUNK)]]
        try:
            apply(document, edits)
        except (KeyError, IndexError, TypeError):
            continue
        found.append(edits)
    return found


SYNTHETIC = {
    "kind": "player_character",
    "schema_id": "pneuma.synthetic.character.v1",
    "schema_sha256": "0" * 64,
    "schema": {"type": "object", "properties": {"name": {"type": "string"}}, "required": ["name"],
               "additionalProperties": False},
    "entity_state_schema": {
        "type": "object",
        "properties": {
            "base": {"type": "integer"},
            "bonus": {"type": ["integer", "null"]},
            "total": {"type": "integer"},
            "label": {"type": "string"},
            "flag": {"type": "boolean"},
            "nested": {"type": "object", "properties": {"value": {"type": "integer"}}},
            "blob": {"type": "string"},
            "ratio": {"type": "number"},
            "merged": {"type": ["integer", "null"]},
            "checked": {"type": ["integer", "null"]},
        },
        "required": ["base", "total"],
        "additionalProperties": False,
    },
    "initial_state_calculations": [
        {"set": {"field": "total", "value": "state.base + participant.level"}},
        {"set": {"field": "label", "value": "participant.name"}, "condition": "participant.level > 1"},
        {"set": {"field": "flag", "value": "state.bonus == null"}},
        {"set": {"field": "nested.value", "value": "state.base * 2"}},
        {"set": {"field": "checked", "value": "rules._double"}, "condition": "rules._double > 0"},
    ],
    "initial_state_validation": {
        "description": "Require a positive base and record its double.",
        "definitions": {"limits": {"max": 20}},
        "effects": [
            {"require": {"condition": "state.base > 0", "message": "Base must be positive."}},
            {"set": {"field": "_double", "value": "state.base * 2"}},
            {"table_lookup": {"table": "definitions.limits", "key": "'max'"}, "store_as": "_max"},
            {"require": {"condition": "state.base <= _max", "message": "Base exceeds the limit."}},
        ],
    },
}
SYNTHETIC_EDITS = {
    "plain": [],
    "missing_input": [["set", ["initial_state_calculations", 0, "set", "value"], "state.base + participant.missing"]],
    "deep_missing": [["set", ["initial_state_calculations", 0, "set", "value"], "participant.stats.str + 1"]],
    "null_input": [["set", ["initial_state_calculations", 0, "set", "value"], "participant.nothing == null"],
                   ["set", ["entity_state_schema", "properties", "total", "type"], "boolean"]],
    "divide": [["set", ["initial_state_calculations", 0, "set", "value"], "state.base / 0"]],
    "infinite": [["set", ["initial_state_calculations", 0, "set", "value"], "1e308 * 10"],
                 ["set", ["entity_state_schema", "properties", "total", "type"], "number"]],
    "type_error": [["set", ["initial_state_calculations", 0, "set", "value"], "participant.name + 1"]],
    "big": [["set", ["initial_state_calculations", 0, "set", "field"], "blob"],
            ["set", ["initial_state_calculations", 0, "set", "value"], "participant.long + participant.long"]],
    "parent_not_object": [["set", ["initial_state_calculations", 3, "set", "field"], "nested.value"]],
    "bad_expression": [["set", ["initial_state_calculations", 0, "set", "value"], "state.base +"]],
    "bad_root": [["set", ["initial_state_calculations", 0, "set", "value"], "definitions.limits"]],
    "rules_in_value": [["set", ["initial_state_calculations", 4], {"set": {"field": "checked", "value": "rules._double + rules._max"}}]],
    "rules_missing": [["set", ["initial_state_calculations", 4], {"set": {"field": "checked", "value": "rules._absent"}}]],
    "no_validation": [["set", ["initial_state_validation"], None]],
    "merge": [["set", ["initial_state_calculations", 4], {"set": {"field": "merged", "value": "merge(participant.stats, participant.extra).absent"}}]],
}
SYNTHETIC_INPUTS = [
    ({"name": "Ada", "level": 3, "stats": {"str": 12}, "extra": {"dex": 1}, "long": "x" * 140000}, {"base": 4}),
    ({"name": "Ada", "level": 1, "stats": {"str": 12}, "extra": {"dex": 1}, "long": "x"}, {"base": 4, "bonus": None}),
    ({"name": "Ada", "level": 2, "stats": {}, "extra": {}, "long": "x"}, {"base": 0}),
    ({"name": "Ada", "level": 2, "stats": {"str": 1}, "extra": {}, "long": "x"}, {"base": 40}),
    ({"name": "Ada", "level": 2, "stats": {"str": 1}, "extra": {}, "long": "x"}, {"base": 5, "nested": 3}),
    ({"name": "Ada", "level": 2}, {"base": 5, "total": 7}),
    ({"name": "Ada", "level": "two"}, {"base": 5}),
]


def schema_outcome(call):
    """`outcome` with the validation issues a schema refusal carries."""
    result = outcome(call)
    if result[0] == "ok":
        return result
    try:
        call()
    except Exception as error:  # the same refusal again, for its issues
        return [*result, [item.as_payload() for item in getattr(error, "validation_issues", ())]]


def srd_character(name, **changes):
    """`test_srd_starting_grants._complete`'s inputs: subclasses at level 3, a Champion's second
    fighting style at Fighter 7, and the authored state without the Ruleset-owned Second Wind."""
    participant = {**_participant(name), **changes}
    if participant.get("fighting_styles") is None:
        participant.pop("fighting_styles", None)
    participant["subclasses"] = {row["id"]: {"fighter": "champion", "rogue": "thief"}[row["id"]]
                                 for row in participant["classes"] if row["level"] >= 3}
    if any(row["id"] == "fighter" and row["level"] >= 7 for row in participant["classes"]):
        participant["fighting_styles"] = [*participant["fighting_styles"],
                                          {"source": "champion", "style": "great_weapon_fighting"}]
    authored = _starting_state()
    authored["resources"].pop("second_wind", None)
    authored["resource_maxima"].pop("second_wind", None)
    return participant, authored


def direct_inputs():
    inputs = []
    for level in (1, 4, 10, 20):
        inputs.append((f"fighter {level}", *srd_character(
            "Custom Fighter", level=level, classes=[{"id": "fighter", "level": level}])))
    inputs.append(("multiclass", *srd_character(
        "Multiclass Fighter", level=10, classes=[{"id": "rogue", "level": 6}, {"id": "fighter", "level": 4}])))
    inputs.append(("rogue", *srd_character("Custom Rogue", fighting_styles=None, classes=[{"id": "rogue", "level": 1}])))
    participant, authored = srd_character("Custom Fighter")
    authored["resources"]["second_wind"] = 1
    inputs.append(("authored second wind", participant, authored))
    for level in (1, 5, 20):
        inputs.append((f"alert {level}", *srd_character(
            "Synthetic Alert character", level=level, classes=[{"id": "fighter", "level": level}],
            origin_feats=["alert"])))
    return inputs


def creation_inputs():
    """Creation-time calculations from the rules tests (lane 1 test audit, P8), each with the value
    its test expects (`None` where creation must refuse): test_srd_equipment's armor class from worn
    gear, earned Fighting Styles and worn gear that is not carried; test_srd_martial_arts' Focus by
    Monk level; test_srd_wholeness_of_body's pool; test_srd_size_rank_contract's chosen size rank."""
    inputs = []
    for worn, bonus, expected in ((True, 0, 17), (True, 1, 18), (False, 0, 12)):
        participant = {**_participant("Armored Fighter"), "fighting_styles": [{"source": "fighter", "style": "defense"}]}
        authored = _starting_state()
        if worn:
            authored["worn_armor"]["magic_bonus"] = bonus
        else:
            authored["worn_armor"] = None
        inputs.append((f"armor worn={worn} bonus={bonus}", participant, authored, ("armor_class", expected)))
    for level, source in ((1, "fighter"), (7, "champion")):
        participant = _participant("Fighter")
        participant.update(level=level, classes=[{"id": "fighter", "level": level}])
        if level == 7:
            participant["subclasses"] = {"fighter": "champion"}
        else:
            participant.pop("fighting_styles")
        inputs.append((f"style missing at {level}", copy.deepcopy(participant), _starting_state(), None))
        participant.setdefault("fighting_styles", []).append({"source": source, "style": "defense"})
        inputs.append((f"style earned at {level}", participant, _starting_state(), ("armor_class", 17)))
    authored = _starting_state()
    authored["inventory"].remove("chain_mail")
    inputs.append(("worn gear not carried", _participant("Fighter"), authored, None))
    for level, expected in ((1, 0), (2, 2), (10, 10)):
        participant = _participant("Monk")
        participant.update(level=level, classes=[{"id": "monk", "level": level}], fighting_styles=[])
        if level >= 3:
            participant["subclasses"] = {"monk": "warrior_of_the_open_hand"}
        authored = _starting_state()
        authored.update(worn_armor=None, worn_shield=None)
        inputs.append((f"monk focus {level}", participant, authored, ("focus_point", expected)))
    for level, wisdom, expected in ((5, 16, 0), (6, 8, 1), (6, 16, 3)):
        participant = _participant("Open Hand Monk")
        participant.update(level=level, classes=[{"id": "monk", "level": level}], fighting_styles=[],
                           subclasses={"monk": "warrior_of_the_open_hand"})
        participant["abilities"]["wisdom"] = wisdom
        authored = _starting_state()
        authored.update(worn_armor=None, worn_shield=None)
        inputs.append((f"wholeness {level} wis {wisdom}", participant, authored, ("wholeness_of_body", expected)))
    for rank in (1, 2):
        inputs.append((f"size rank {rank}", {**_participant("Selected Size"), "size_rank": rank}, _starting_state(),
                       ("size_rank", rank)))
    return inputs


def creation_expected(completed, check):
    field, value = check
    if field in ("focus_point", "wholeness_of_body"):
        return (completed["resources"].get(field, 0) == value
                and completed["resource_maxima"].get(field, 0) == value)
    return completed.get(field, value if field == "size_rank" else None) == value


def schema_inputs():
    inputs = [("valid", _participant("Custom Fighter"))]
    for label, change in [("level 21", {"level": 21}), ("no classes", {"classes": []}),
                          ("21 classes", {"classes": [{"id": "fighter", "level": 1}] * 21}),
                          ("class level 21", {"classes": [{"id": "fighter", "level": 21}]})]:
        inputs.append((label, {**_participant("Custom Fighter"), **change}))
    for field, value in [("skill_proficiencies", "perception"), ("tool_proficiencies", "smiths_tools"),
                         ("weapon_proficiencies", "martial_weapons"), ("weapon_masteries", "longsword"),
                         ("saving_throw_proficiencies", "strength")]:
        inputs.append((f"duplicate {field}", {**_participant("Synthetic duplicate grant"), field: [value, value]}))
    inputs.append(("repeatable feat", {**_participant("Synthetic repeatable feat"), "origin_feats": ["skilled", "skilled"]}))
    for label, feats in [("no feat", None), ("empty feats", []), ("unknown feat", ["not_an_srd_origin_feat"])]:
        participant = _participant("Synthetic unknown feat")
        if feats is None:
            participant.pop("origin_feats")
        else:
            participant["origin_feats"] = feats
        inputs.append((label, participant))
    return inputs


def rank_program():
    return {
        "description": "Choose a rank no greater than the declared maximum.",
        "definitions": {"limits": {"rank": {"maximum": 3}}},
        "effects": [
            {"table_lookup": {"table": "definitions.limits", "key": "'rank'", "required": True}, "store_as": "_limit"},
            {"require": {"condition": "participant.rank <= _limit.maximum",
                         "error": "Choose a rank at or below the maximum."}},
        ],
    }


def contract_specs():
    projected = rank_program()
    projected["effects"].append({"set": {"field": "_charge", "value": "participant.rank * 2"}})
    base = {"kind": "player_character", "schema_id": "pneuma.rules.character.v1", "schema_sha256": "0" * 64,
            "schema": {"type": "object"}}
    return [
        ("projected", {**base, "entity_state_schema": {
            "type": "object", "properties": {"charge": {"type": "integer"}}, "required": ["charge"],
            "additionalProperties": False},
            "initial_state_calculations": [{"set": {"field": "charge", "value": "rules._charge"}}],
            "initial_state_validation": projected}, [({"rank": 3}, {}), ({"rank": 4}, {})]),
        ("false condition", {**base, "entity_state_schema": {
            "type": "object", "properties": {"charge": {"type": "integer"}, "optional": {"type": "integer"}},
            "required": ["charge"], "additionalProperties": False},
            "initial_state_calculations": [
                {"condition": "false", "set": {"field": "optional", "value": "rules._missing"}},
                {"set": {"field": "charge", "value": "6"}}],
            "initial_state_validation": {
                "description": "Validate after the ordinary charge calculation.", "definitions": {},
                "effects": [{"require": {"condition": "state.charge == 6", "error": "Charge required."}}]}},
         [({}, {})]),
        # test_ruleset_expression_collections: a condition guards an optional choice before indexing
        # (lane 1 test audit, from lane 2).
        ("guarded index", {**base, "entity_state_schema": {
            "type": "object", "properties": {"bonus": {"type": "integer"}}, "required": ["bonus"],
            "additionalProperties": False},
            "initial_state_calculations": [
                {"set": {"field": "bonus", "value": "0"}},
                {"condition": "len(participant.choices) > 1",
                 "set": {"field": "bonus", "value": "participant.choices[1].rank"}}],
            "initial_state_validation": None},
         [({"choices": []}, {}), ({"choices": [{"rank": 3}]}, {}),
          ({"choices": [{"rank": 3}, {"rank": 7}]}, {})]),
    ]


def prepared_cases():
    aliased = {
        "description": "Check every state using fresh local table data.",
        "definitions": {"lists": {"seed": [0]}},
        "effects": [
            {"table_lookup": {"table": "definitions.lists", "key": "'seed'", "required": True}, "store_as": "_items"},
            {"list_push": {"list": "_items", "value": "state.charge"}},
            {"require": {"condition": "state.charge <= participant.rank", "error": "Charge exceeds rank."}},
            {"set": {"field": "_charge", "value": "state.charge * 2"}},
        ],
    }
    effectful = rank_program()
    effectful["effects"].append({"set": {"field": "state.charge", "value": "99"}})
    cases = []
    for name, program, states in [("aliased tables", aliased, [{"charge": 1}, {"charge": 2}, {"charge": 1}, {"charge": 4}]),
                                  ("effectful", effectful, [{"charge": 1}])]:
        before = copy.deepcopy(program)
        prepared = outcome(lambda: prepare_character_rules({"rank": 3}, program) and None)
        checks = []
        if prepared[0] == "ok":
            check = prepare_character_rules({"rank": 3}, program)
            for state in states:
                checks.append(outcome(lambda: check(state)))
                try:
                    # A caller's change to a returned list must not reach the next check.
                    check(state)["_items"].append(99)
                except Exception:  # a refused state returns nothing to change
                    pass
        assert program == before
        cases.append({"set": "prepared", "name": name, "participant": {"rank": 3}, "program": program,
                      "states": states, "prepare": prepared, "checks": checks})
    return cases


def declaration_of(spec):
    return ParticipantArtifactDeclaration(
        kind=spec["kind"], schema_id=spec["schema_id"], schema_sha256=spec["schema_sha256"], schema=spec["schema"],
        entity_state_schema=spec["entity_state_schema"],
        initial_state_calculations=tuple(spec["initial_state_calculations"]),
        initial_state_validation=spec["initial_state_validation"])


def run_set(declaration, participant, authored, campaign_states, extra=True):
    schema = thaw_json_value(declaration.entity_state_schema)
    calculations = [thaw_json_value(item) for item in declaration.initial_state_calculations]
    validation = thaw_json_value(declaration.initial_state_validation)
    result = {"materialize": outcome(lambda: materialize_initial_character_state(
        participant, authored, entity_state_schema=schema, initial_state_calculations=calculations,
        initial_state_validation=validation))}
    if not extra or result["materialize"][0] != "ok":
        return result
    complete = result["materialize"][1]
    result["verify"] = outcome(lambda: verify_initial_character_state(
        participant, complete, entity_state_schema=schema, initial_state_calculations=calculations,
        initial_state_validation=validation))
    result["rules"] = outcome(lambda: verify_character_rules(participant, complete, validation))
    result["initialize"] = [outcome(lambda: initialize_campaign_character_state(
        participant, complete, declaration, campaign_state)) for campaign_state in campaign_states]
    placed = {**complete, "token_id": "token-1", "position": [1, 2]}
    result["placed"] = outcome(lambda: verify_placed_character(participant, placed, declaration))
    tampered = []
    for field in [item["set"]["field"] for item in calculations[:3]]:
        top = field.split(".")[0]
        if top in complete:
            changed = copy.deepcopy(complete)
            changed[top] = 999 if not isinstance(changed[top], int) or changed[top] != 999 else 998
            tampered.append(["set", top, outcome(lambda: verify_initial_character_state(
                participant, changed, entity_state_schema=schema, initial_state_calculations=calculations,
                initial_state_validation=validation))])
            removed = {key: value for key, value in complete.items() if key != top}
            tampered.append(["delete", top, outcome(lambda: verify_initial_character_state(
                participant, removed, entity_state_schema=schema, initial_state_calculations=calculations,
                initial_state_validation=validation))])
    result["tampered"] = tampered
    return result


def main() -> None:
    srd = manifest_from_record(json.loads((ROOT / SRD).read_text(encoding="utf-8")), format_version=4)
    declaration = next(item for item in srd.participant_artifacts if item.kind == "player_character")
    campaign_states = []
    for path in sorted(glob.glob(str(ROOT / "campaign-plans/*/plan.json"))):
        plan = json.loads(Path(path).read_text(encoding="utf-8"))
        if (plan["bindings"].get("ruleset") or {}).get("id") == srd.package_id:
            state = campaign_character_state(plan, srd.package_id)
            if state not in campaign_states:
                campaign_states.append(state)
    campaign_states = campaign_states[:3] + [{}]
    starters = json.loads((ROOT / STARTERS).read_text(encoding="utf-8"))
    cases = []
    for row in starters:
        document = {"participant": row["participant"], "entity_state": row["entity_state"]}
        cases.append({"set": "srd", "starter": row["id"], "edits": [],
                      **run_set(declaration, row["participant"], row["entity_state"], campaign_states)})
        for edits in mutations(document, 22):
            varied = apply(document, edits)
            cases.append({"set": "srd", "starter": row["id"], "edits": edits,
                          **run_set(declaration, varied["participant"], varied["entity_state"], [], extra=False)})
    for name, edits in SYNTHETIC_EDITS.items():
        spec = apply(SYNTHETIC, edits)
        synthetic = declaration_of(spec)
        for index, (participant, authored) in enumerate(SYNTHETIC_INPUTS):
            case = {"set": "synthetic", "variant": name, "input": index,
                    **run_set(synthetic, participant, authored, [{"advancement": {"x": 1}}, {}])}
            if name == "merge":
                case["row"] = "NEXT"
            cases.append(case)
    # The bundled Rift declaration is SRD Lite's own player-character declaration.
    assert bundled_rift_participant_declaration() == declaration
    for label, participant, authored in direct_inputs():
        cases.append({"set": "direct", "label": label, "participant": participant, "authored": authored,
                      **run_set(declaration, participant, authored, campaign_states)})
    for label, participant, authored, check in creation_inputs():
        result = run_set(declaration, participant, authored, campaign_states)
        if check is None:
            assert result["materialize"][0] != "ok", (label, result["materialize"])
        else:
            assert result["materialize"][0] == "ok", (label, result["materialize"])
            assert creation_expected(result["materialize"][1], check), (label, check)
        cases.append({"set": "direct", "label": label, "participant": participant, "authored": authored, **result})
    schema = thaw_json_value(declaration.schema)
    for label, participant in schema_inputs():
        cases.append({"set": "schema", "label": label, "participant": participant,
                      "outcome": schema_outcome(lambda: validate_parameters(participant, schema))})
    for name, spec, inputs in contract_specs():
        for index, (participant, authored) in enumerate(inputs):
            result = run_set(declaration_of(spec), participant, authored, [{}])
            if name == "guarded index":
                expected = 7 if len(participant["choices"]) > 1 else 0
                assert result["materialize"] == ["ok", {"bonus": expected}], result["materialize"]
            cases.append({"set": "contract", "name": name, "spec": spec, "participant": participant,
                          "authored": authored, **result})
    cases.extend(prepared_cases())
    vectors = {"python": ".".join(sys.version.split()[0].split(".")[:2]), "srd": SRD, "starters": STARTERS,
               "campaign_states": campaign_states, "synthetic": SYNTHETIC, "synthetic_edits": SYNTHETIC_EDITS,
               "synthetic_inputs": [[participant, authored] for participant, authored in SYNTHETIC_INPUTS],
               "cases": cases}
    text = json.dumps(vectors, ensure_ascii=True, separators=(",", ":")) + chr(10)
    OUTPUT.write_text(text, encoding="utf-8", newline=chr(10))
    kinds = {}
    for case in cases:
        for key in ("materialize", "verify", "rules", "placed", "outcome", "prepare"):
            if key in case:
                result = case[key]
                label = key + ": " + ("ok" if result[0] == "ok" else f"{result[0]} {result[2]}")
                kinds[label] = kinds.get(label, 0) + 1
    print(len(cases), "cases,", len(text), "bytes")
    for key in sorted(kinds):
        print(" ", kinds[key], ascii(key))


if __name__ == "__main__":
    main()
