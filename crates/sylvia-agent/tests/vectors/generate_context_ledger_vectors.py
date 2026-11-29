"""Write context_ledger_vectors.json: `ContextLedger` itself (L4a).

Run from the repository root with the snapshot's interpreter, after `cargo build -p
sylvia-compare`:

    .venv/Scripts/python.exe -I crates/sylvia-agent/tests/vectors/generate_context_ledger_vectors.py

Each case is one call of a `ContextLedger` method that a real GM request made: the comparison
sessions recorded with the Python owner in forced ledger mode under `trace_ledger_functions.py`,
with each tool list (`rounds`, the default off the ledger routes; `stable`; `fixed`; `deferred`,
Sylvia's loader on the stand-in's route). A case holds the ledger as the call found it
(`{"__ledger__": fields}`), the call's arguments (the saved records it read as
`{"__history__": records}`), its result and the ledger's fields after it. Each call is made again
here on a ledger rebuilt from those fields, so the answers are Python's own. Subtrees larger than
512 bytes are stored once in `shared` (`generate_batch_vectors.interned`). The traced inputs are
kept exactly as recorded (a journal's chain is only valid unchanged, as for L3), and `uuid4` is
fixed for the records a call writes.

Then real `plan` calls (of each kind of ledger the sessions built: the first with no journal, the
first with one, and the last) are made again with what the stand-in's Chat Completions route
never has: the Claude Code, Claude API, Codex and Gemini transports with and without enforced
thinking, native deferral over the fixed catalog, a pending rebase (this epoch's and another's)
or thinking strip, a rewound or untagged canonical list, a moved epoch, the saved tip checked,
and a tail without campaign state (`variants`); and two traced requests of one ledger in order on
the Claude routes, the second with its tool set cut, its prefix revised or a strip pending
(`chained`). Last come inputs the sessions never build (`constructed`): an SRD turn's host
records, another adapter journaling first, a request that only changes the tools, unparseable
state, the contract or application data already in canonical history, a loader mechanic call,
and the constructor, `sent_tools`, `needs_definition`, the reset requests and `commit` at their
edges.

Reference tooling for the port; retired with the Python source.
"""

from __future__ import annotations

import json
import subprocess
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[3]
sys.path.insert(0, str(ROOT / "src"))
sys.path.insert(0, str(HERE))

import generate_ledger_journal_vectors as journal_vectors  # noqa: E402
import generate_ledger_state_vectors as state_vectors  # noqa: E402
from sylvia_gm.agent import _context_ledger as ledger  # noqa: E402

METHODS = ["plan", "commit", "sent_tools", "epoch_for", "needs_definition", "mechanic_tool"]
SESSIONS = ["ruleless-turn", "srd-mechanics-turn", "fail-retry", "reopen", "action-queue"]
TOOL_LISTS = ["rounds", "stable", "fixed", "deferred"]


def rebuilt(fields: dict[str, object]) -> object:
    core = fields["core_tools"]
    context = ledger.ContextLedger(
        session_id=fields["session_id"], context_owner=decode(fields["context_owner"]),
        transport=fields["transport"], one_tool_list=fields["one_tool_list"],
        fixed_tools=decode(fields["fixed_tools"]),
        core_tools=frozenset(core["__set__"]) if isinstance(core, dict) else None,
        deferral=fields["deferral"])
    context._tool_list = decode(fields["tool_list"])  # noqa: SLF001
    context.state = decode(fields["state"])
    context.prefix_sha256 = fields["prefix_sha256"]
    pending = fields["pending_reset"]
    context._pending_reset = tuple(pending) if pending is not None else None  # noqa: SLF001
    context._pending_strip = fields["pending_strip"]  # noqa: SLF001
    return context


def decode(value: object) -> object:
    if isinstance(value, dict) and set(value) == {"__ledger__"}:
        return rebuilt(value["__ledger__"])
    if isinstance(value, dict) and set(value) == {"__history__"}:
        records = decode(value["__history__"])
        return lambda: records
    if isinstance(value, dict) and set(value) == {"__frame__"}:
        fields = {key: decode(item) for key, item in value["__frame__"].items()}
        return ledger.WireFrame(**fields)
    if isinstance(value, dict) and set(value) not in ({"__tagged__"}, {"__set__"}, {"__journal__"}):
        return {key: decode(item) for key, item in value.items()}
    if isinstance(value, list):
        return [decode(item) for item in value]
    return journal_vectors.decode(value)


def encode(value: object) -> object:
    if isinstance(value, ledger.ContextLedger):
        context = value
        return {"__ledger__": {
            "session_id": context.session_id, "context_owner": encode(context.context_owner),
            "transport": context.transport, "one_tool_list": context.one_tool_list,
            "fixed_tools": encode(context.fixed_tools), "core_tools": state_vectors.encode(context.core_tools),
            "deferral": context.deferral, "tool_list": encode(context._tool_list),  # noqa: SLF001
            "state": encode(context.state), "prefix_sha256": context.prefix_sha256,
            "pending_reset": encode(context._pending_reset),  # noqa: SLF001
            "pending_strip": context._pending_strip}}  # noqa: SLF001
    if isinstance(value, ledger.WireFrame):
        return {"__frame__": {key: encode(item) for key, item in vars(value).items()}}
    if isinstance(value, dict):
        return {str(key): encode(item) for key, item in value.items()}
    if isinstance(value, (list, tuple)):
        return [encode(item) for item in value]
    return journal_vectors.encode(value)


def call(function: str, args: list[object], kwargs: dict[str, object]) -> dict[str, object]:
    method = function.split(".", 1)[1]
    case: dict[str, object] = {"function": function, "args": args, "kwargs": kwargs}
    saved_uuid = ledger.uuid
    ledger.uuid = journal_vectors.FixedUuid  # type: ignore[assignment]
    try:
        decoded = decode(args)
        context = decoded[0]
        try:
            result = getattr(context, method)(*decoded[1:], **decode(kwargs))
        except Exception as error:  # noqa: BLE001 - the class is the vector
            case["raised"] = {"class": type(error).__name__, "message": str(error)}
        else:
            case["result"] = encode(result)
        case["ledger_after"] = encode(context)
    finally:
        ledger.uuid = saved_uuid
    return case


def traced() -> list[dict[str, object]]:
    compare = ROOT / "target" / "debug" / ("sylvia-compare.exe" if sys.platform == "win32" else "sylvia-compare")
    python = Path(sys.executable).resolve()
    entries: list[dict[str, object]] = []
    with tempfile.TemporaryDirectory(prefix="context-ledger-") as folder:
        for tool_list in TOOL_LISTS:
            for session in SESSIONS:
                trace = Path(folder) / f"{session}-{tool_list}.jsonl"
                subprocess.run(
                    [str(compare), "record", "--session",
                     str(ROOT / f"crates/sylvia-compare/sessions/{session}.session.json"),
                     "--out", str(Path(folder) / f"{session}-{tool_list}"), "--owner", str(python),
                     "--arg", "-B", "--arg", str(HERE / "trace_ledger_functions.py"),
                     "--env", "SYLVIA_GM_CONTEXT_MODE=ledger", "--env", f"SYLVIA_GM_TOOL_LIST={tool_list}",
                     "--env", f"SYLVIA_LEDGER_TRACE={trace}",
                     "--env", "SYLVIA_LEDGER_TRACED=" + ",".join(f"ContextLedger.{m}" for m in METHODS)],
                    capture_output=True, cwd=ROOT)
                if trace.exists():
                    entries.extend(json.loads(line) for line in trace.read_text(encoding="utf-8").splitlines())
    seen: set[str] = set()
    cases = []
    for entry in entries:
        key = json.dumps([entry["function"], entry["args"], entry["kwargs"]], sort_keys=True)
        if key in seen:
            continue
        seen.add(key)
        cases.append(call(str(entry["function"]), entry["args"], entry["kwargs"]))
    return cases


def variants(cases: list[dict[str, object]]) -> list[dict[str, object]]:
    """Real `plan` calls made again with what the stand-in's route never has: the Claude routes
    (thinking floor, continue record, Claude Code's native records), native deferral, a pending
    rebase or thinking strip, a rewound or untagged canonical list, a moved epoch, and the saved
    tip not checked."""
    plans = [case for case in cases if case["function"] == "ContextLedger.plan" and "raised" not in case]
    # A few real requests: the first and a later one of each kind of ledger the sessions built.
    # Of each kind of ledger: its first call with no journal yet, its first with one, and its
    # last (later rounds end on tool results).
    chosen: list[dict[str, object]] = []
    by_kind: dict[str, list[dict[str, object]]] = {}
    for case in plans:
        fields = case["args"][0]["__ledger__"]
        kind = json.dumps([fields["one_tool_list"], fields["deferral"], fields["fixed_tools"] is not None])
        by_kind.setdefault(kind, []).append(case)
    for group in by_kind.values():
        picks = [next((c for c in group if c["args"][0]["__ledger__"]["state"] is None), None),
                 next((c for c in group if c["args"][0]["__ledger__"]["state"] is not None), None), group[-1]]
        for pick in picks:
            if pick is not None and all(pick is not other for other in chosen):
                chosen.append(pick)
    found: list[dict[str, object]] = []

    def again(case: dict[str, object], change) -> None:  # noqa: ANN001
        args, kwargs = json.loads(json.dumps(case["args"])), json.loads(json.dumps(case["kwargs"]))
        change(args, kwargs)
        found.append(call("ContextLedger.plan", args, kwargs))

    def epoch_of(case: dict[str, object]) -> str:
        context = rebuilt(case["args"][0]["__ledger__"])
        return context.epoch_for(case["kwargs"]["request_context_id"], decode(case["args"][1]))

    for case in chosen:
        fields = case["args"][0]["__ledger__"]

        def route(transport: str, thinking: bool):  # noqa: ANN202
            def change(args, kwargs):  # noqa: ANN001, ANN202
                args[0]["__ledger__"]["transport"] = transport
                kwargs["thinking_enforced"] = thinking
            return change

        for transport in ("anthropic_messages", "claude_code", "codex_app_server", "gemini_generate_content"):
            again(case, route(transport, True))
        again(case, route("anthropic_messages", False))
        epoch = epoch_of(case)
        if fields["state"] is not None:
            def strip(args, kwargs, epoch=epoch):  # noqa: ANN001, ANN202
                args[0]["__ledger__"]["transport"] = "anthropic_messages"
                args[0]["__ledger__"]["pending_strip"] = epoch
            again(case, strip)

            def rebase(args, kwargs, epoch=epoch):  # noqa: ANN001, ANN202
                args[0]["__ledger__"]["pending_reset"] = ["journal_rebased", epoch]
            again(case, rebase)

            def rebase_elsewhere(args, kwargs):  # noqa: ANN001, ANN202
                args[0]["__ledger__"]["pending_reset"] = ["journal_rebased", "another-epoch"]
            again(case, rebase_elsewhere)

            def moved(args, kwargs):  # noqa: ANN001, ANN202
                kwargs["request_context_id"] = "another-request-context"
            again(case, moved)

            def checked(args, kwargs):  # noqa: ANN001, ANN202
                # The traced requests never check the saved tip.
                kwargs["check_saved_tip"] = not kwargs.get("check_saved_tip", True)
            again(case, checked)

            journaled = {entry.get("k") for entry in fields["state"]["__journal__"]["entries"]}

            def rewound(args, kwargs, journaled=journaled):  # noqa: ANN001, ANN202
                # The first journaled player message is gone from canonical history: a rewind.
                for index, message in enumerate(args[1]):
                    tags = message.get("__tagged__", {}).get("tags", {}) if isinstance(message, dict) else {}
                    key = str(tags.get("_ledger_key", ""))
                    if key.startswith("user:") and key in journaled:
                        del args[1][index]
                        return
            again(case, rewound)

        # Without a campaign state message, the journal's tail is the conversation's: cut after a
        # tool result on Claude Code, or after an assistant turn on the Claude API, and a sealed
        # continue record closes it.
        def role_of(message: object) -> object:
            inner = message.get("__tagged__", {}).get("message", message) if isinstance(message, dict) else {}
            return inner.get("role")

        def tags_of(message: object) -> dict[str, object]:
            return message.get("__tagged__", {}).get("tags", {}) if isinstance(message, dict) else {}

        for transport, cut_role in (("claude_code", "tool"), ("anthropic_messages", "assistant")):
            cuts = [index for index, message in enumerate(case["args"][1]) if role_of(message) == cut_role]
            if not cuts:
                continue

            def bare(args, kwargs, transport=transport, cut=cuts[-1]):  # noqa: ANN001, ANN202
                args[0]["__ledger__"]["transport"] = transport
                args[1] = [message for index, message in enumerate(args[1])
                           if tags_of(message).get("_stable_instruction")
                           or (index <= cut and "_active_record_ids" not in tags_of(message))]
            again(case, bare)

        def untagged(args, kwargs):  # noqa: ANN001, ANN202
            first = args[1][0]
            if isinstance(first, dict) and "__tagged__" in first:
                first["__tagged__"]["tags"] = {}
        again(case, untagged)
        if fields["fixed_tools"] is not None:
            names = sorted({json_tool_name(tool) for tool in fields["fixed_tools"]})

            def native(args, kwargs, names=names):  # noqa: ANN001, ANN202
                args[0]["__ledger__"]["core_tools"] = {"__set__": names[: max(1, len(names) // 3)]}
                args[0]["__ledger__"]["deferral"] = "native"
                args[0]["__ledger__"]["transport"] = "anthropic_messages"
                args[0]["__ledger__"]["tool_list"] = None
            again(case, native)
    found += chained(plans)
    return found


def chained(plans: list[dict[str, object]]) -> list[dict[str, object]]:
    """Two traced requests of one ledger, in order, made on a Claude route: the first is planned
    and committed, and the second is planned on that ledger as it was, with its tool set cut,
    its system prefix revised, or a thinking strip pending. Every replayed thinking block is
    bound to what came before, a Messages request never ends on an assistant turn, and Claude
    Code's own records for the first request are unknown to the second."""
    by_ledger: dict[str, list[dict[str, object]]] = {}
    for case in plans:
        fields = case["args"][0]["__ledger__"]
        key = json.dumps([fields["session_id"], fields["one_tool_list"], fields["deferral"],
                          fields["fixed_tools"] is not None, fields["transport"]])
        by_ledger.setdefault(key, []).append(case)
    pairs: list[tuple[dict[str, object], dict[str, object]]] = []
    for group in by_ledger.values():
        steps = [(first, second) for first, second in zip(group, group[1:], strict=False)
                 if len(second["args"][1]) > len(first["args"][1])]
        for pair in steps[:1] + steps[-1:]:
            if all(pair is not other for other in pairs):
                pairs.append(pair)
    found: list[dict[str, object]] = []
    for first_case, second_case in pairs:
        for transport, changes in (("anthropic_messages", ("same", "tools", "prefix", "strip")),
                                   ("claude_code", ("same",))):
            args, kwargs = json.loads(json.dumps(first_case["args"])), json.loads(json.dumps(first_case["kwargs"]))
            args[0]["__ledger__"]["transport"] = transport
            kwargs["thinking_enforced"] = True
            context = rebuilt(args[0]["__ledger__"])
            saved_uuid = ledger.uuid
            ledger.uuid = journal_vectors.FixedUuid  # type: ignore[assignment]
            try:
                first = context.plan(decode(args[1]), **decode(kwargs))
                context.commit(first)
            finally:
                ledger.uuid = saved_uuid
            for change in changes:
                args, kwargs = json.loads(json.dumps(second_case["args"])), json.loads(json.dumps(second_case["kwargs"]))
                kwargs["thinking_enforced"] = True
                saved = decode(kwargs["history_records"])() if "history_records" in kwargs else []
                kwargs["history_records"] = {"__history__": encode([*saved, *([first.record] if first.record else [])])}
                args[0] = encode(context)
                if change == "tools" and kwargs.get("tools"):
                    kwargs["tools"] = kwargs["tools"][:-1]
                elif change == "prefix":
                    head = args[1][0]
                    message = head["__tagged__"]["message"] if "__tagged__" in head else head
                    message["content"] = str(message.get("content", "")) + " (revised)"
                elif change == "strip":
                    args[0]["__ledger__"]["pending_strip"] = context.epoch_for(
                        kwargs["request_context_id"], decode(args[1]))
                found.append(call("ContextLedger.plan", args, kwargs))
    return found


def advance(context: object, canonical: list[object], kwargs: dict[str, object]) -> object:
    """Plan and commit one request on `context`, as an acknowledged request is; its record."""
    saved_uuid = ledger.uuid
    ledger.uuid = journal_vectors.FixedUuid  # type: ignore[assignment]
    try:
        frame = context.plan(decode(canonical), **decode(kwargs))
        context.commit(frame)
    finally:
        ledger.uuid = saved_uuid
    return frame.record


def inner(message: object) -> dict[str, object]:
    return message.get("__tagged__", {}).get("message", message) if isinstance(message, dict) else {}


def tags_of(message: object) -> dict[str, object]:
    return message.get("__tagged__", {}).get("tags", {}) if isinstance(message, dict) else {}


def with_entities(canonical: list[object]) -> list[object] | None:
    """`canonical` with campaign state that carries two entities and a Ruleset namespace."""
    canonical = json.loads(json.dumps(canonical))
    for message in canonical:
        content = str(inner(message).get("content") or "")
        if not content.startswith(ledger.STATE_LABEL + " "):
            continue
        head, _, body = content.partition("\n")
        try:
            state = json.loads(body)
        except ValueError:
            return None
        campaign = state.setdefault("campaign_state", {})
        if not isinstance(campaign, dict):
            return None
        campaign["ruleset_owned_values"] = {"variant.entities": {"entity-1": {"hp": 7}, "entity-2": {"hp": 3}},
                                            "variant.state": {"round": 2}}
        inner(message)["content"] = head + "\n" + json.dumps(state, sort_keys=True)
        return canonical
    return None


def facts_record(facts: list[object]) -> dict[str, object]:
    return {"role": "system", "content": ledger._FACTS_HEADER + json.dumps(facts) + "\nNarrate these facts."}  # noqa: SLF001


FACT_ONE = {"kind": "check", "outcome": "success", "current_entities": {"entity-1": {"hp": 7}, "entity-2": {"hp": 2}}}
FACT_TWO = {"kind": "damage", "outcome": "hit", "current_entities": {"entity-2": {"hp": 3}}}
TRANSITION = {"role": "system", "content": ledger.TRANSITION_LABEL + " (application-owned result):\n" + json.dumps({
    "current_entities": {"entity-1": {"hp": 7}},
    "result": {"context": {"_actor_id": "entity-1", "actor": {"hp": 7}, "_completed_actor_id": "entity-2",
                           "completed_actor": {"hp": 9}, "_lasting_state_id": "state", "lasting_state": {"round": 2},
                           "_time_stop_state_id": "state", "time_stop_state": {"round": 1}}, "rows": [1]}})}
EVENT = {"role": "system", "content": "SYLVIA_GM_LIFECYCLE_EVENT (application event): the scene moved on."}
CONTROL = {"role": "system", "content": ledger._withdrawn("SYLVIA_PLAYER_CONTROL_RESULTS")}  # noqa: SLF001
FILES = {"role": "system", "content": "SYLVIA_GM_RELEVANT_CHARACTER_FILES (application-owned data):\nnone yet"}
EXTRA_TOOL = {"type": "function", "function": {"name": "variant_tool", "description": "A tool offered later.",
                                               "parameters": {"type": "object", "properties": {}}}}


def constructed(cases: list[dict[str, object]]) -> list[dict[str, object]]:
    """Inputs the comparison sessions never build, each made from a traced request: host records
    an SRD fight writes (narration facts that grow within a turn, an engine transition result,
    records that leave canonical assembly, a repeated event), another adapter journaling first,
    a request that only changes the tools, unparseable campaign state, a canonical list that
    already holds the contract or carries application data or a loader mechanic call; and the
    constructor, `sent_tools`, `needs_definition`, the reset requests and `commit` at their
    edges."""
    plans = [case for case in cases if case["function"] == "ContextLedger.plan" and "raised" not in case]
    found: list[dict[str, object]] = []

    def record_call(context: object, canonical: list[object], kwargs: dict[str, object]) -> None:
        found.append(call("ContextLedger.plan", [encode(context), canonical], kwargs))

    by_kind: dict[str, dict[str, object]] = {}
    for case in plans:
        fields = case["args"][0]["__ledger__"]
        kind = json.dumps([fields["one_tool_list"], fields["deferral"], fields["fixed_tools"] is not None])
        if fields["state"] is not None and with_entities(case["args"][1]) is not None:
            by_kind.setdefault(kind, case)
    for case in by_kind.values():
        fields = case["args"][0]["__ledger__"]
        base = with_entities(case["args"][1])
        kwargs = json.loads(json.dumps(case["kwargs"]))
        history = decode(kwargs.pop("history_records"))() if "history_records" in kwargs else []

        def at(records: list[object], kwargs: dict[str, object] = kwargs) -> dict[str, object]:
            return {**kwargs, "history_records": {"__history__": encode(records)}}

        # An SRD turn's host records, then the next round's (facts grown, records withdrawn), an
        # assistant reply, and the next player message.
        steps = [
            [*base, facts_record([FACT_ONE]), TRANSITION, CONTROL, FILES, EVENT, EVENT],
            [*base, facts_record([FACT_ONE, FACT_TWO]), TRANSITION, EVENT],
            [*base, {"role": "assistant", "content": "The scene moves on."}, facts_record([FACT_ONE, FACT_TWO]),
             TRANSITION, EVENT],
            [*base, {"role": "assistant", "content": "The scene moves on."},
             {"__tagged__": {"message": {"role": "user", "content": "I look around."},
                             "tags": {"_ledger_key": "user:variant-message-4"}}},
             facts_record([FACT_ONE, FACT_TWO]), TRANSITION, EVENT],
        ]
        context = rebuilt(fields)
        records = list(history)
        for index, canonical in enumerate(steps):
            record_call(context, canonical, at(records))
            saved = advance(context, canonical, at(records))
            records += [saved] if saved else []
            if index == 0:
                # Another adapter for this session journals the next request first.
                other = rebuilt(encode(context)["__ledger__"])
                other_record = advance(other, steps[1], at(records))
                for check in (True, False):
                    record_call(context, steps[1], {**at([*records, *([other_record] if other_record else [])]),
                                                    "check_saved_tip": check})

        # Only the tools change: the Claude API without one tool list (the tool set), and Chat
        # Completions with one tool list (a tool added).
        for transport, change in (("anthropic_messages", "cut"), ("chat_completions", "added")):
            if ((change == "cut") == bool(fields["one_tool_list"]) or not kwargs.get("tools")
                    or (change == "added" and fields["fixed_tools"] is not None)):
                continue
            context = rebuilt({**fields, "transport": transport})
            plain = {**kwargs, "thinking_enforced": True}
            saved = advance(context, case["args"][1], at(history, plain))
            changed = dict(plain, tools=plain["tools"][:-1] if change == "cut" else [*plain["tools"], EXTRA_TOOL])
            record_call(context, case["args"][1], at([*history, *([saved] if saved else [])], changed))

        # Campaign state that does not parse, sent once while unchanged.
        unparsed = json.loads(json.dumps(case["args"][1]))
        for message in unparsed:
            if str(inner(message).get("content") or "").startswith(ledger.STATE_LABEL + " "):
                inner(message)["content"] = ledger.STATE_LABEL + " (application-owned data):\nnot json"
        context = rebuilt(fields)
        saved = advance(context, unparsed, at(history))
        record_call(context, unparsed, at([*history, *([saved] if saved else [])]))

        # The contract already in canonical history, and application data on a stable message.
        lead = 0
        while lead < len(case["args"][1]) and tags_of(case["args"][1][lead]).get("_stable_instruction"):
            lead += 1
        contract = {"role": "system", "content": ledger.ledger_contract(rebuilt(fields).seal)}
        contracted = json.loads(json.dumps(case["args"][1]))
        contracted.insert(lead, {"__tagged__": {"message": contract, "tags": {"_stable_instruction": True}}})
        found.append(call("ContextLedger.plan", [case["args"][0], contracted], case["kwargs"]))
        carried = json.loads(json.dumps(case["args"][1]))
        inner(carried[0])["_application_data"] = {"variant": True}
        inner(carried[0])["_fresh_application_data"] = {"variant": True}
        found.append(call("ContextLedger.plan", [case["args"][0], carried], case["kwargs"]))

    # Loader: a mechanic the model called, as it sees it (on a route whose catalog has one).
    for case in plans:
        fields = case["args"][0]["__ledger__"]
        if fields["deferral"] != "loader" or fields["fixed_tools"] is None:
            continue
        core = set(fields["core_tools"]["__set__"]) if isinstance(fields["core_tools"], dict) else set()
        mechanics = sorted(json_tool_name(tool) for tool in fields["fixed_tools"]
                           if json_tool_name(tool) not in core and json_tool_name(tool) != "call_mechanic")
        if not mechanics:
            continue
        called = json.loads(json.dumps(case["args"][1]))
        called += [{"role": "assistant", "content": None, "tool_calls": [{
                       "id": "variant-call-1", "type": "function",
                       "function": {"name": mechanics[0], "arguments": "{}"}}]},
                   {"role": "tool", "tool_call_id": "variant-call-1", "content": "{\"ok\": true}"}]
        found.append(call("ContextLedger.plan", [case["args"][0], called], case["kwargs"]))
        break
    found += edges(cases)
    return found


def edges(cases: list[dict[str, object]]) -> list[dict[str, object]]:
    """The constructor, `sent_tools`, `needs_definition`, the reset requests and `commit` at
    their edges."""
    found: list[dict[str, object]] = []
    fixed = next(case["args"][0]["__ledger__"]["fixed_tools"] for case in cases
                 if case["args"] and case["args"][0]["__ledger__"]["fixed_tools"] is not None)
    names = sorted(json_tool_name(tool) for tool in fixed)
    for one_tool_list, fixed_tools, core, deferral in (
            (False, None, names[:1], None), (False, fixed, names[:1], ""), (False, fixed, names[:1], "loader"),
            (False, fixed, None, "loader"), (True, None, None, None), (False, None, None, "native")):
        kwargs = {"session_id": "variant-session", "context_owner": {"owner_id": "variant-owner"},
                  "transport": "chat_completions", "one_tool_list": one_tool_list, "fixed_tools": fixed_tools,
                  "core_tools": {"__set__": core} if core is not None else None, "deferral": deferral}
        made = ledger.ContextLedger(**{**decode({k: v for k, v in kwargs.items() if k != "core_tools"}),
                                       "core_tools": frozenset(core) if core is not None else None})
        found.append({"function": "ContextLedger.__init__", "args": [], "kwargs": kwargs, "result": None,
                      "ledger_after": encode(made)})
    seen_one = next(case["args"][0] for case in cases if case["args"]
                    and case["args"][0]["__ledger__"]["one_tool_list"]
                    and case["args"][0]["__ledger__"]["fixed_tools"] is None)
    for offered in (None, []):
        empty = json.loads(json.dumps(seen_one))
        empty["__ledger__"]["tool_list"] = []
        found.append(call("ContextLedger.sent_tools", [empty, offered], {"history_records": {"__history__": []}}))
    for case in cases:
        if case["function"] != "ContextLedger.commit":
            continue
        after = case["ledger_after"]
        state = after["__ledger__"]["state"]
        if after["__ledger__"]["deferral"] == "loader" and state is not None:
            for entry in state["__journal__"]["entries"]:
                if entry.get("c") == ledger.TOOL_CHANGE_CLASS and entry.get("f"):
                    unread = [name for name in entry.get("n", []) if name not in entry["f"]]
                    for name in [entry["f"][0], *unread[:1]]:
                        found.append(call("ContextLedger.needs_definition", [after, name], {}))
                    break
    commits = [case for case in cases if case["function"] == "ContextLedger.commit"]
    for case in commits[:3]:
        args = json.loads(json.dumps(case["args"]))
        args[0]["__ledger__"]["pending_reset"] = ["journal_rebased", "variant-epoch"]
        args[0]["__ledger__"]["pending_strip"] = "variant-epoch"
        found.append(call("ContextLedger.commit", args, case["kwargs"]))
    held = next(case["ledger_after"] for case in commits if case["ledger_after"]["__ledger__"]["state"] is not None)
    emptied = json.loads(json.dumps(held))
    emptied["__ledger__"]["state"]["__journal__"]["entries"] = []
    fresh = json.loads(json.dumps(held))
    fresh["__ledger__"]["state"] = None
    for method in ("request_rebase", "request_thinking_strip"):
        for context in (held, emptied, fresh):
            found.append(call(f"ContextLedger.{method}", [context], {}))
    return found


def json_tool_name(tool: dict[str, object]) -> str:
    function = tool.get("function")
    return str((function if isinstance(function, dict) else tool).get("name", ""))


def main() -> None:
    from generate_batch_vectors import interned

    cases = traced()
    cases += variants(cases)
    cases += constructed(cases)
    # Each request carries the whole canonical list, its saved records and the ledger's state:
    # every subtree larger than 512 bytes is stored once in `shared`, as the turn vectors are (a
    # request's journal and records recur, nearly whole, in every later request).
    shared: dict[str, object] = {}
    written = [interned(case, shared, 512) for case in cases]
    vectors = {"record_id": journal_vectors.RECORD_ID.hex, "shared": shared, "cases": written}
    out = HERE / "context_ledger_vectors.json"
    out.write_bytes((json.dumps(vectors, ensure_ascii=False, separators=(",", ":")) + "\n").encode("utf-8"))
    counts: dict[str, int] = {}
    for case in cases:
        counts[str(case["function"])] = counts.get(str(case["function"]), 0) + 1
    print("traced", counts, len(out.read_bytes()), "bytes", file=sys.stderr)


if __name__ == "__main__":
    main()
