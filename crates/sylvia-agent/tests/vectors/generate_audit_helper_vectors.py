"""Generate `audit_helper_vectors.json`: pure agent-layer helpers the Python test suite calls
directly, for the test-suite audit (lane 4).

Run with the snapshot's own interpreter, from the repository root:

    .venv/Scripts/python.exe -I crates/sylvia-agent/tests/vectors/generate_audit_helper_vectors.py

Each case names a helper, its arguments as JSON and what the frozen Python returned or raised.
The inputs are the tests' own (named in each group's comment) plus neighbours around them.
`audit_helper_vectors.rs` calls Rust's port of each helper with the same arguments. Reference
tooling only; retired with the Python source.
"""

from __future__ import annotations

import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[4]
sys.path.insert(0, str(ROOT / "src"))

import ast  # noqa: E402
import inspect  # noqa: E402
import shutil  # noqa: E402
import tempfile  # noqa: E402

from sylvia_gm.agent._provider_session import (  # noqa: E402
    _bounded_markdown_section,
    _bounded_reference_excerpt,
    _mechanics_narration_facts,
    _missing_required_arguments,
    _normalize_state_references,
    _validated_raw_response_blocks,
)
from sylvia_gm.agent._provider_turn_decisions import _looks_like_private_deliberation  # noqa: E402
from sylvia_gm.agent._stateless_mcp import (  # noqa: E402
    _campaign_file_updates,
    _fixed_campaign_file_schema,
    _validation_issues_from_payload,
)

OUTPUT = Path(__file__).with_name("audit_helper_vectors.json")


def raised(error: BaseException) -> dict:
    """What Python raised: its class and message, and a refusal's code and mechanics details."""
    found: dict = {"class": type(error).__name__, "message": str(error)}
    if hasattr(error, "code"):
        found["code"] = error.code  # type: ignore[attr-defined]
    if hasattr(error, "validation_issues"):
        found.update({
            "field_paths": list(error.field_paths),  # type: ignore[attr-defined]
            "validation_issues": [issue.as_payload() for issue in error.validation_issues],  # type: ignore[attr-defined]
            "state_changed": error.state_changed,  # type: ignore[attr-defined]
            "refusal_reasons": list(error.refusal_reasons),  # type: ignore[attr-defined]
        })
    return found


def run(function: str, call, arguments: dict, project=None) -> dict:  # type: ignore[no-untyped-def]
    try:
        result = call(**arguments)
    except Exception as error:  # noqa: BLE001 - vectors record whatever Python raises
        return {"function": function, "arguments": arguments, "raised": raised(error)}
    if project is not None:
        result = project(result)
    if isinstance(result, tuple):
        result = list(result)
    return {"function": function, "arguments": arguments, "result": result}


def deliberation_cases() -> list[dict]:
    # `test_alpha_f4_provider_session_adapter.py`: storytelling is not private deliberation (the
    # first sentence with one noun changed, for the public repository's privacy scan).
    texts = [
        "I think they know about the map now.\nI need to leave before the moon turns.",
        "Let me tell you how the Gray Fleet burned.\nI should have seen it coming.",
        "The Perception check succeeded with a total of 17. You spot a trapdoor.",
        "Je crois que le guet arrive. La porte reste ouverte.",
        # Neighbours: lines that do read as planning the reply.
        "The player wants me to describe the room.",
        "The user is asking for a roll.\nThe door opens.",
        "I should narrate the result now.",
        "Let me check the rules first.",
        "", "\n\n", "The player wants more.",
        "  THE PLAYER'S DECLARED ACTION is to run.", "The door creaks.\n\tthe declared player action stands.",
        "The user wants a map.", "the playerwants", "İ the player wants x", "The Player Wants\r\nmore",
    ]
    return [run("looks_like_private_deliberation", _looks_like_private_deliberation, {"text": text})
            for text in texts]


def excerpt_cases() -> list[dict]:
    # `test_bounded_reference_excerpt_does_not_leave_a_dangling_heading`,
    # `test_bounded_markdown_section_returns_only_the_named_section`.
    place = "# Place\n\nOverview paragraph.\n\n## Optional material\n\nFuture detail."
    sections = "# Place\n\nMetadata.\n\n## Overview\n\nImmediate texture.\n\n## Hooks\n\nPrivate lead."
    cases = [run("bounded_reference_excerpt", _bounded_reference_excerpt, {"value": value, "limit": limit})
             for value, limit in [(place, 38), (place, 10), (place, 1000), (place, 0), ("  short  ", 5),
                                  ("One.\n\nTwo.\n\nThree.", 11), ("No breaks at all here", 6),
                                  ("é\n\nü\n\nß", 3), ("# Only heading\n\n## Next", 15)]]
    cases += [run("bounded_markdown_section", _bounded_markdown_section,
                  {"value": value, "heading": heading, "limit": limit})
              for value, heading, limit in [(sections, "Overview", 100), (sections, "Hooks", 100),
                                            (sections, "overview", 100), (sections, "Missing", 100),
                                            (sections, "Overview", 5), (place, "Optional material", 8),
                                            ("## Overview\n\n### Sub\n\nText.\n\n## Next\n\nOther.", "Overview", 100)]]
    return cases


def block_cases() -> list[dict]:
    # `test_provider_dialogue_requires_explicit_spoken_words`,
    # `test_provider_spoken_words_normalize_without_rewriting_or_guessing`,
    # `test_saved_native_dialogue_keeps_legacy_text_on_resume_only`.
    lists = [
        [{"kind": "npc_dialogue", "speaker_id": "rowan", "text": 'Rowan studies the ground. "From the center."'}],
        [{"kind": "narration", "text": "Rowan studies the ground."},
         {"kind": "npc_utterance", "speaker_id": "anonymous",
          "spoken_words": 'From the center. I call it "home base".'},
         {"kind": "narration", "text": "He pauses."},
         {"kind": "npc_utterance", "speaker_id": "anonymous", "spoken_words": "Then the edge."}],
        [{"kind": "npc_dialogue", "speaker_id": "anonymous", "text": "Wait."}],
        [{"kind": "npc_dialogue", "speaker_id": "anonymous", "spoken_words": "Wait."}],
        [], "text", [{"kind": "narration"}], [{"kind": "mystery", "text": "x"}],
        [{"kind": "npc_utterance", "speaker_id": "", "spoken_words": "x"}],
        [{"kind": "npc_utterance", "speaker_id": "a", "spoken_words": "  "}],
        [{"kind": "narration", "text": "x", "extra": 1}],
    ]
    return [run("validated_raw_response_blocks", _validated_raw_response_blocks,
                {"value": value, "allow_legacy_dialogue_text": legacy})
            for value in lists for legacy in (False, True)]


def parameter_sets(node: ast.AST, namespace: dict) -> list[dict]:
    """The test's `pytest.mark.parametrize` combinations (names to values), or one empty set."""
    sets: list[dict] = [{}]
    for decorator in getattr(node, "decorator_list", []):
        if not (isinstance(decorator, ast.Call) and getattr(decorator.func, "attr", None) == "parametrize"):
            continue
        names = eval(compile(ast.Expression(decorator.args[0]), "<names>", "eval"), namespace)  # noqa: S307
        names = [name.strip() for name in (names.split(",") if isinstance(names, str) else names)]
        values = eval(compile(ast.Expression(decorator.args[1]), "<values>", "eval"), namespace)  # noqa: S307
        combos = []
        for value in values:
            value = getattr(value, "values", value)  # a `pytest.param`
            row = dict(zip(names, value if len(names) > 1 else (value,), strict=True))
            combos += [{**existing, **row} for existing in sets]
        sets = combos
    return sets


def literal_calls(test_file: str, tests: list[str], function: str, helper, name: str,  # type: ignore[no-untyped-def]
                  project=None) -> list[dict]:
    """Every call the named tests make to `function` whose arguments can be evaluated in the test
    module's namespace (its constants, and each `parametrize` value in turn), run on `helper`
    with those arguments bound to its parameter names: the tests' exact inputs. A call whose
    arguments use the test's own local variables is skipped."""
    import importlib
    sys.path.insert(0, str(ROOT))
    module = importlib.import_module(f"tests.{Path(test_file).stem}")
    tree = ast.parse((ROOT / "tests" / test_file).read_text(encoding="utf-8"))
    signature = inspect.signature(helper)
    cases, seen = [], set()
    for node in ast.walk(tree):
        if not (isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef)) and node.name in tests):
            continue
        for combo in parameter_sets(node, vars(module)):
            namespace = {**vars(module), **combo}
            for call in ast.walk(node):
                if not (isinstance(call, ast.Call)
                        and (getattr(call.func, "id", None) or getattr(call.func, "attr", None)) == function):
                    continue
                try:
                    args = [eval(compile(ast.Expression(arg), "<arg>", "eval"), namespace) for arg in call.args]  # noqa: S307
                    kwargs = {keyword.arg: eval(compile(ast.Expression(keyword.value), "<arg>", "eval"), namespace)  # noqa: S307
                              for keyword in call.keywords}
                except NameError:
                    continue
                bound = dict(signature.bind(*args, **kwargs).arguments)
                key = json.dumps(bound, sort_keys=True, default=repr)
                if key not in seen:
                    seen.add(key)
                    cases.append(run(name, helper, bound, project))
    assert cases, f"no evaluable {function} call in {tests}"
    return cases


ADAPTER_TESTS = "test_alpha_f4_provider_session_adapter.py"


def adapter_literal_cases() -> list[dict]:
    return (
        literal_calls(ADAPTER_TESTS, [
            "test_attack_narration_facts_preserve_the_exact_committed_mechanic",
            "test_combat_narration_facts_preserve_player_facing_initiative_order",
            "test_d20_narration_facts_preserve_roll_modifier_total_and_outcome",
            "test_attack_narration_facts_include_authoritative_current_actor",
        ], "_mechanics_narration_facts", _mechanics_narration_facts, "mechanics_narration_facts")
        + literal_calls(ADAPTER_TESTS, ["test_missing_model_tool_arguments_are_detected_for_explicit_rejection"],
                        "_missing_required_arguments", _missing_required_arguments, "missing_required_arguments")
        + literal_calls(ADAPTER_TESTS, [
            "test_exact_participant_id_fills_its_matching_optional_state_reference",
            "test_state_reference_is_not_guessed_from_a_nonparticipant_parameter",
        ], "_normalize_state_references", _normalize_state_references, "normalize_state_references")
    )


LIMITS_TESTS = "test_character_limits.py"
OPTIONS = {"operations": ["record_memory", "record_entity", "update_scene", "update_plan_progress"]}


def limits_cases() -> list[dict]:
    issues = lambda found: [issue.as_payload() for issue in found]  # noqa: E731
    raw = {"path": "state_change_summary", "kind": "string_too_long", "maximum": 1000, "actual_length": 1007}
    return (
        literal_calls(LIMITS_TESTS, [
            "test_summary_limit_counts_unicode_codepoints_and_keeps_valid_text",
            "test_oversized_summary_reports_bound_and_length_without_echoing_value",
            "test_oversized_fact_is_rejected_before_any_updates_are_returned",
        ], "_campaign_file_updates", _campaign_file_updates, "campaign_file_updates", list)
        # `test_oversized_summary_reports_bound_and_length_without_echoing_value` (its value is a
        # local variable there).
        + [run("campaign_file_updates", _campaign_file_updates, {"arguments": {
            "state_change": "changed", "state_change_summary": "PRIVATE" + "🦊" * 1000,
            "scenes": [{"summary": "A valid new scene."}]}, "options": OPTIONS}, list)]
        # `test_length_correction_survives_mcp_return_path`: the issue, and unsafe lengths dropped.
        + [run("validation_issues_from_payload", _validation_issues_from_payload, {"value": value}, issues)
           for value in ([raw], *([{**raw, "actual_length": unsafe}] for unsafe in (-1, True, "PRIVATE", 0, 1.5)))]
    )


def fixed_schema_cases() -> list[dict]:
    """`test_gm_fixed_tool_list.py`'s `test_fixed_narrative_schema_survives_exhausted_secrets_and_plan_choices`:
    the fixed Campaign File schema before and after the choices run out, and neighbours."""
    before = {"operations": ["record_memory", "record_entity", "update_scene", "reveal_secret",
                             "update_plan_progress"],
              "scene_act_ids": ["first-act"], "plan_item_ids": ["first-act"], "eligible_secret_ids": ["secret-one"]}
    after = {"operations": ["record_memory", "record_entity", "update_scene"],
             "scene_act_ids": [], "plan_item_ids": [], "eligible_secret_ids": []}
    return [run("fixed_campaign_file_schema", _fixed_campaign_file_schema, {"options": options})
            for options in (before, after, {}, {"operations": ["record_memory"]},
                            {"operations": ["unknown_operation"]})]


def exposure_cases() -> list[dict]:
    """`test_gm_tool_exposure.py`'s exposure checks, recorded while it runs: each
    `ExposureContext.exposed` call with the context's inputs, and each `exposure_conditions` and
    `scoped_spell_choices` call."""
    from sylvia_gm.agent import _tool_exposure

    context_class = _tool_exposure.ExposureContext
    original_init = context_class.__init__

    def init(self, state, *, castable_spell_ids, asked_spell_ids):  # type: ignore[no-untyped-def]
        self._audit_inputs = {"state": plain(state), "castable_spell_ids": sorted(castable_spell_ids),
                              "asked_spell_ids": sorted(asked_spell_ids)}
        original_init(self, state, castable_spell_ids=castable_spell_ids, asked_spell_ids=asked_spell_ids)

    context_class.__init__ = init
    try:
        tests = ["test_gm_tool_exposure.py"]
        exposed = recorded_calls(context_class, "exposed", tests,
                                 lambda self, schema: {**self._audit_inputs, "schema": plain(schema)},
                                 lambda result: result)
    finally:
        context_class.__init__ = original_init
    conditions = recorded_calls(_tool_exposure, "exposure_conditions", ["test_gm_tool_exposure.py"],
                                lambda schema: {"schema": plain(schema)}, plain)
    scoped = recorded_calls(
        _tool_exposure, "scoped_spell_choices", ["test_gm_tool_exposure.py"],
        lambda enum, *, castable_spell_ids, scope, aliases: plain({
            "enum": list(enum),
            "castable_spell_ids": None if castable_spell_ids is None else sorted(castable_spell_ids),
            "scope": scope, "aliases": aliases}),
        plain)
    return exposed + conditions + scoped


def builder_message_cases() -> list[dict]:
    """`test_saved_builder_sessions.py`'s `test_streamed_tool_result_keeps_call_from_an_earlier_batch`,
    and the same batch without an earlier call history."""
    from sylvia_gm.agent._builder_session import _streamed_builder_messages

    def project(found):  # type: ignore[no-untyped-def]
        return [[message.message_id, message.kind.value, json.loads(json.dumps(message.content, default=list))]
                for message in found]

    history = [
        {"role": "assistant", "tool_calls": [
            {"id": "first", "function": {"name": "read_file", "arguments": '{"path":"a"}'}},
            {"id": "second", "function": {"name": "read_file", "arguments": '{"path":"b"}'}}]},
        {"role": "tool", "tool_call_id": "first", "content": '{"success":false}'},
        {"role": "tool", "tool_call_id": "second", "content": '{"success":false}'},
    ]
    return [run("streamed_builder_messages", _streamed_builder_messages,
                {"message_id": "turn", "visible": visible, "history_offset": offset, "call_history": calls}, project)
            for visible, offset, calls in ((history[2:], 2, history), (history, 0, history),
                                           (history[1:], 1, history))]


def plain(value: object, depth: int = 0) -> object:
    """A JSON-safe copy, as the turn tracer's `plain`: dataclasses as dicts with their class,
    enums as values, frozen JSON as JSON."""
    import dataclasses
    import enum
    from collections.abc import Mapping
    if isinstance(value, enum.Enum):
        return value.value
    if dataclasses.is_dataclass(value) and not isinstance(value, type):
        return {"__class__": type(value).__name__,
                **{f.name: plain(getattr(value, f.name), depth + 1) for f in dataclasses.fields(value)}}
    if isinstance(value, Mapping) or callable(getattr(value, "items", None)):
        return {str(k): plain(v, depth + 1) for k, v in value.items()}
    if isinstance(value, (list, tuple)):
        return [plain(item, depth + 1) for item in value]
    if value is None or isinstance(value, (str, bool, int, float)):
        return value
    if hasattr(value, "__iter__"):
        return [plain(item, depth + 1) for item in value]
    if type(value).__name__ == "SimpleNamespace":
        # A test's stand-in record or participant: its attributes.
        return plain(vars(value), depth + 1)
    return {"__repr__": repr(value)}


def recorded_calls(module, name: str, tests: list[str], arguments, project) -> list[dict]:  # type: ignore[no-untyped-def]
    """Run the named tests (pytest node ids under `tests/`) with `module.name` wrapped: each call
    becomes a case of `arguments(*args, **kwargs)` and `project(result)`, or what it raised.
    Duplicates are kept once."""
    import pytest

    original = getattr(module, name)
    cases, seen = [], set()

    def wrapper(*args, **kwargs):  # type: ignore[no-untyped-def]
        recorded = arguments(*args, **kwargs)
        key = json.dumps(recorded, sort_keys=True)
        try:
            result = original(*args, **kwargs)
        except Exception as error:  # noqa: BLE001 - the case records it
            if key not in seen:
                seen.add(key)
                cases.append({"function": name.lstrip("_"), "arguments": recorded, "raised": raised(error)})
            raise
        if key not in seen:
            seen.add(key)
            cases.append({"function": name.lstrip("_"), "arguments": recorded, "result": project(result)})
        return result

    # Test modules already imported hold their own reference (`from ... import name`).
    holders = [module, *(held for held in list(sys.modules.values())
                         if held is not None and held is not module and getattr(held, name, None) is original)]
    for held in holders:
        setattr(held, name, wrapper)
    try:
        shutil.rmtree(GUARD_BASETEMP, ignore_errors=True)
        code = pytest.main(["-q", "-p", "no:cacheprovider", "--basetemp", str(GUARD_BASETEMP),
                            *(str(ROOT / "tests" / test) for test in tests)])
        assert code == 0, f"the tests failed ({code})"
    finally:
        for held in holders:
            setattr(held, name, original)
        shutil.rmtree(GUARD_BASETEMP, ignore_errors=True)
    assert cases, f"no {name} call in {tests}"
    return cases


def speaker_label_cases() -> list[dict]:
    """`_project_response_blocks` as the speaker-label tests call it: the blocks, the snapshot's
    participants and continuity, the party roles; the settled text and the projected blocks."""
    from sylvia_gm.agent import _provider_session

    def arguments(blocks, snapshot, *, party_roles=None):  # type: ignore[no-untyped-def]
        return plain({"blocks": list(blocks), "participants": list(getattr(snapshot, "participants", ())),
                      "continuity": getattr(snapshot, "continuity", None),
                      "party_roles": None if party_roles is None else dict(party_roles)})

    adapter = "test_alpha_f4_provider_session_adapter.py::"
    return recorded_calls(_provider_session, "_project_response_blocks", [
        adapter + "test_dialogue_uses_party_control_not_character_schema_kind",
        adapter + "test_dialogue_prefers_persisted_companion_role_to_conflicting_character_data",
        adapter + "test_provider_spoken_words_normalize_without_rewriting_or_guessing",
        "test_npc_speaker_names.py",
    ], arguments, lambda result: plain([result[0], list(result[1])]))


def speaker_block_cases() -> list[dict]:
    """`test_npc_speaker_names.py`'s block validations: a speaker name must be one short line,
    and narration and OOC blocks refuse one."""
    return literal_calls("test_npc_speaker_names.py", [
        "test_speaker_name_must_be_one_short_line",
        "test_ooc_and_narration_blocks_still_refuse_a_speaker_name",
    ], "_validated_raw_response_blocks", _validated_raw_response_blocks, "validated_raw_response_blocks")


#: Test files whose Builder turns run the loop guard (each guard's calls are recorded).
GUARD_FILES = ["test_builder_tool_budget.py", "test_builder_reference_batch.py",
               "test_builder_source_navigation.py"]
#: Where pytest's temporary folders go while the guard is recorded (deleted afterwards).
GUARD_BASETEMP = Path(tempfile.gettempdir()) / "sylvia-audit-guard-basetemp"


def guard_cases() -> list[dict]:
    """Every `_BuilderLoopGuard` the Builder test files build: its `finish_tool` and
    `finish_round` calls in order, each with what it raised (`AgentLoopError`'s reason) or
    nothing. One case per guard that saw a call; `audit_helper_vectors.rs` replays each on a new
    Rust `BuilderLoopGuard`."""
    import pytest

    from sylvia_gm.agent import _runner

    guards: dict[int, list[dict]] = {}
    depth: dict[int, int] = {}
    order: list[int] = []
    current_test = {"name": None}
    plain = lambda value: json.loads(json.dumps(value, default=repr))  # noqa: E731

    def recorded(name):  # type: ignore[no-untyped-def]
        original = getattr(_runner._BuilderLoopGuard, name)

        def wrapper(self, *args):  # type: ignore[no-untyped-def]
            # Only the runner's own calls: `finish_tool` calls itself for each page of a
            # `read_many`, and those inner calls are part of the outer one.
            if depth.get(id(self), 0):
                return original(self, *args)
            if id(self) not in guards:
                guards[id(self)] = []
                order.append(id(self))
                guards[id(self)].append({"test": current_test["name"]})
            op = {"op": name, "args": plain(list(args))}
            depth[id(self)] = 1
            try:
                original(self, *args)
            except _runner.AgentLoopError as error:
                op["raised"] = error.reason
                guards[id(self)].append(op)
                raise
            finally:
                depth[id(self)] = 0
            guards[id(self)].append(op)
        return wrapper

    class Names:
        @pytest.hookimpl(hookwrapper=True)
        def pytest_runtest_setup(self, item):  # type: ignore[no-untyped-def]
            current_test["name"] = item.nodeid
            yield

    saved = {name: getattr(_runner._BuilderLoopGuard, name) for name in ("finish_tool", "finish_round")}
    for name in saved:
        setattr(_runner._BuilderLoopGuard, name, recorded(name))
    try:
        shutil.rmtree(GUARD_BASETEMP, ignore_errors=True)
        code = pytest.main(["-q", "-p", "no:cacheprovider", "--basetemp", str(GUARD_BASETEMP),
                            *(str(ROOT / "tests" / name) for name in GUARD_FILES)], plugins=[Names()])
        assert code == 0, f"the Builder tests failed ({code})"
    finally:
        for name, original in saved.items():
            setattr(_runner._BuilderLoopGuard, name, original)
        shutil.rmtree(GUARD_BASETEMP, ignore_errors=True)
    cases = []
    for key in order:
        test, *ops = guards[key]
        if ops:
            cases.append({"function": "builder_loop_guard", "arguments": {"test": test["test"], "ops": ops},
                          "result": None})
    return cases


def main() -> int:
    cases = (deliberation_cases() + excerpt_cases() + block_cases() + adapter_literal_cases()
             + limits_cases() + fixed_schema_cases() + exposure_cases() + builder_message_cases()
             + speaker_block_cases()
             + speaker_label_cases() + guard_cases())
    OUTPUT.write_text(json.dumps({"cases": cases}, indent=1, ensure_ascii=True) + "\n",
                      encoding="utf-8", newline="\n")
    print(f"{len(cases)} cases -> {OUTPUT}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
