"""Write audit/<test file>.json: every GM turn a Python test file's own tests run, traced.

Run from the repository root with the snapshot's interpreter, naming test files under `tests/`:

    .venv/Scripts/python.exe -I crates/sylvia-agent/tests/vectors/generate_test_turn_vectors.py \
        --basetemp <folder> test_action_sequence_provider.py [...]

The Python test-suite audit: a Python test that checks the GM turn through
`ProviderSessionAdapter.for_turn` is proven against Rust by replaying the turns it ran. The
file's tests run here under pytest, in-process, with `trace_turn_phases.py` imported first, so
its `turn_events` pseudo-phase traces `ProviderSessionAdapter._turn_events` whole (every owner
call, `uuid4` draw, catalog, callback, provider request and chunk, event and ending), as
`generate_turn_vectors.py` records the comparison sessions' turns. A small plugin marks each
test's start and outcome, so each turn is filed under the test that ran it. The test's own
assertions still run: a turn is kept only from a test that passed.

The pytest base temp is replaced by `<tmp>` in the written values (no machine path is kept),
and times and durations are fixed by `generate_turn_vectors.write`. Reference tooling only;
retired with the Python source.
"""

from __future__ import annotations

import argparse
import copy
import dataclasses
import gzip
import inspect
import json
import os
import re
import shutil
import sys
import tempfile
import threading
from pathlib import Path
from types import SimpleNamespace

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[3]
sys.path.insert(0, str(ROOT))
sys.path.insert(0, str(ROOT / "src"))
sys.path.insert(0, str(HERE))

ARGS = argparse.ArgumentParser()
ARGS.add_argument("--basetemp", required=True)
ARGS.add_argument("-k", dest="select", help="pytest -k, while iterating on one test")
ARGS.add_argument("files", nargs="+")
OPTIONS = ARGS.parse_args()

TRACE = Path(tempfile.mkdtemp(prefix="test-turns-", dir=OPTIONS.basetemp)) / "trace.jsonl"
os.environ["SYLVIA_TURN_PHASES_TRACE"] = str(TRACE)
os.environ["SYLVIA_TURN_PHASES"] = "turn_events"
# Tests read only the TD fixtures committed in `tests/fixtures/`, never another candidate.
os.environ.pop("SYLVIA_TD_CANDIDATE", None)

import pytest  # noqa: E402

import trace_turn_phases as tracer  # noqa: E402  (wraps `_turn_events` on import)
from generate_turn_vectors import turns, write  # noqa: E402
from sylvia_gm.domain.authority import CanonicalReplay  # noqa: E402
from sylvia_gm.domain.errors import CommandRejected  # noqa: E402
from sylvia_gm.provider._base import Provider  # noqa: E402


def set_audit_context(self, context):  # type: ignore[no-untyped-def]
    """Every production GM provider takes its request's audit context (the context-fitting
    wrapper the owner gives it has `set_audit_context`), and Rust's always does. Python's base
    `Provider` has none, so a test's scripted provider would skip the context id and its owner
    reads; here it takes the context and keeps it, as production does."""
    self.audit_context = context


if not hasattr(Provider, "set_audit_context"):
    Provider.set_audit_context = set_audit_context  # type: ignore[attr-defined]


#: Owner reads Python's turn makes only when the owner has them (`getattr(owner, name, None)`),
#: with the answer a production owner gives when it has nothing to say. Every production owner
#: has these methods, and Rust's owner always does; a test's stand-in owner may lack one, and
#: Python then takes the path that answer gives. During a traced turn such a read is answered
#: with that value and logged as an ordinary call (`stand_in`), so Rust makes the same read.
#: Each value is the one Python's fallback is equivalent to:
STAND_IN_ANSWERS: dict[str, object] = {
    # `_provider_session`: `declared = reader(campaign_id) if ... callable(reader) else None`.
    "model_context_owner": None,
    # `_messages`: `player_actions = reader(campaign_id) if ... callable(reader) else ()`.
    "player_action_context": [],
    # `_messages`: `guide = guide_reader(campaign_id) if ... callable(guide_reader) else None`.
    "ruleset_gm_operating_guide": None,
    # `_saved_action_sequence_results`: results are extended only `if callable(reader)`.
    "action_sequence_response_results": [],
    # `_turn_events`: `actor_reader(...) if callable(actor_reader) else None`.
    "actor_decision_request": None,
    # `_provider_turn_phases`: `pending_reader(...) if callable(pending_reader) else None`, and the
    # decision boundary read only `if callable(boundary_reader)` (left `None`).
    "campaign_preparation_boundary": None,
    "model_decision_boundary": None,
    # The Full Audit and mechanics diagnostic recorders are called only `if callable(...)`; a
    # production owner records and answers `None`, which the turn ignores.
    "record_admin_full_audit": None,
    "record_mechanics_diagnostic": None,
    # `_attach_native_continuation`: `native = read_native(...) if callable(read_native) else None`.
    "provider_continuation": None,
    # `_stateless_mcp` (listing): `accepted_plan = reader(...) if callable(reader) else None`, and
    # a `CommandRejected` from the reader also gives `None`: the stand-in refuses.
    "accepted_campaign_plan": CommandRejected("Campaign plan is unavailable"),
    # `_provider_session` (saved records): `saved = reader(...).messages if callable(reader)
    # else None`, and an exception also gives `None`: the stand-in raises, as an unknown session.
    "session_context": KeyError("stand-in owner has no saved session"),
    # `_provider_session` (knowledge): without the reader, `{"secrets": plan.get("secrets", []),
    # "private_setting_references": []}` from the caller's `plan`.
    "campaign_knowledge_catalog": lambda local: {
        "secrets": local["plan"].get("secrets", []), "private_setting_references": []},
    # `_messages`: without the frozen reader, `player_actions` stays what the caller holds.
    "player_action_response_context": lambda local: list(local["player_actions"]),
    # `_canonical_player_narration`: without the reader, no narration (`()`); an empty replay.
    "canonical_replay": CanonicalReplay(canonical=(), provisional=(), high_water=0),
}

_plain = tracer.plain


def plain(value, depth=0):  # type: ignore[no-untyped-def]
    """The tracer's `plain`, with a test's `SimpleNamespace` records written as their fields, as
    a dataclass is (the tracer's own recursion comes back here)."""
    if isinstance(value, SimpleNamespace) and depth <= 60:
        return {"__class__": "SimpleNamespace",
                **{key: plain(item, depth + 1) for key, item in vars(value).items()}}
    if inspect.isfunction(value) or inspect.ismethod(value) or inspect.isbuiltin(value):
        # A function an owner answer carries (a materialized mechanic): its name, no address.
        return {"__callable__": value.__qualname__}
    return _plain(value, depth)


tracer.plain = plain

_log = tracer.log


def log(entry):  # type: ignore[no-untyped-def]
    """The tracer's `log`, with a failed provider stream's error fields (`retry_after`, the
    continuation): the tracer logs the failure inside its `except`, where `sys.exc_info()` holds
    the error. A turn's start carries its adapter instance and its control's class; a catalog
    or callback row the turn's control was cancelled during says so (`cancelled`)."""
    event = entry.get("event")
    if event == "turn_start":
        entry = {**entry, "adapter_instance": getattr(TURN_CAMPAIGN, "adapter", None),
                 "control_class": getattr(TURN_CAMPAIGN, "control", None),
                 "events_replaced": getattr(TURN_CAMPAIGN, "replaced", False),
                 "internals_replaced": replaced_internals() + list(getattr(TURN_CAMPAIGN, "instance", [])),
                 "releases_recorded": True}
    if event in {"catalog", "callback"} and getattr(TURN_CAMPAIGN, "cancelled", False):
        entry = {**entry, "cancelled": True}
        TURN_CAMPAIGN.cancelled = False
    if entry.get("event") == "provider_chunk_error":
        error = sys.exc_info()[1]
        if error is not None:
            entry = {**entry, "fields": plain(dict(vars(error)))}
    _log(entry)


tracer.log = log

import trace_session_loops as loops  # noqa: E402
from sylvia_gm.agent import _stateless_mcp as _mechanics  # noqa: E402

# The mechanics' identities (a listing's discovery id, an action's ids) come from the turn's own
# identities in Rust when a GM turn runs them, so inside a turn they are the turn's seeded,
# logged draws; the loop and direct-call wrappers below log the others.
_mechanics.uuid = tracer.Uuids()  # type: ignore[assignment]
loops.install(log, plain, None)

import trace_direct_calls as direct  # noqa: E402
from sylvia_gm.agent import _stateless_mcp  # noqa: E402


def busy() -> bool:
    """A traced GM turn or a session-loop call is running: its calls are its own."""
    with loops.STATE_LOCK:
        running = any(loops.RUNNING.values())
    return bool(tracer.ACTIVE["value"]) or running


direct.install(tracer, log, plain, busy, lambda adapter: adapter_instance(adapter))


class DirectUuids:
    """`uuid.uuid4()` for the mechanics: logged during a direct call."""

    def __init__(self, source: object) -> None:
        self.source = source

    def __getattr__(self, name: str) -> object:
        return getattr(self.source, name)

    def uuid4(self):  # type: ignore[no-untyped-def]
        value = self.source.uuid4()  # type: ignore[attr-defined]
        number = direct.direct()
        if number is not None:
            log({"event": "direct_uuid", "direct": number, "hex": value.hex})
        return value


_stateless_mcp.uuid = DirectUuids(_stateless_mcp.uuid)  # type: ignore[assignment]

#: The environment the adapter reads when it is built (the context mode and the tool list),
#: recorded with its arguments so Rust's adapter is built in the same one.
ADAPTER_ENV = ("SYLVIA_GM_CONTEXT_MODE", "SYLVIA_GM_TOOL_LIST")
_adapter_init = tracer._provider_session.ProviderSessionAdapter.__init__


def adapter_init(self, owner, provider, **kwargs):  # type: ignore[no-untyped-def]
    _adapter_init(self, owner, provider, **kwargs)
    self._trace_adapter["__env__"] = {  # noqa: SLF001
        name: os.environ[name] for name in ADAPTER_ENV if name in os.environ}


tracer._provider_session.ProviderSessionAdapter.__init__ = adapter_init

#: The fields the audit adds to a turn's start row, kept on its case.
AUDIT_TURN_FIELDS = ("adapter_instance", "control_class", "releases_recorded", "events_replaced",
                     "internals_replaced",
                     "owner_lacks")

#: The rows of a direct call's case.
DIRECT_ROWS = {"direct_start", "direct_call", "direct_uuid", "direct_end", "messages_start",
               "messages_end"}

#: The rows a loop case holds; a turn case keeps only the turn tracer's own.
LOOP_ROWS = {"loop_new", "loop_call", "loop_hook", "loop_start", "loop_end", "loop_uuid",
             "provider_call", "provider_event", "provider_feedback", "provider_return",
             "provider_raise", "provider_closed", "control", "narrator_call", "narrator_emit",
             "persist", "owner_callback", "provider_callback", "loop_call_end"}

_traced_getattr = tracer.Traced.__getattr__


def stand_in_getattr(self, name):  # type: ignore[no-untyped-def]
    target = object.__getattribute__(self, "_target")
    if tracer.ACTIVE["value"] and name in STAND_IN_ANSWERS and not hasattr(target, name):
        def answered(*args, **kwargs):  # type: ignore[no-untyped-def]
            answer = STAND_IN_ANSWERS[name]
            if callable(answer):
                # Computed from the caller's locals, as Python's fallback there is.
                answer = answer(sys._getframe(1).f_locals)  # noqa: SLF001
            if isinstance(answer, BaseException):
                tracer.log({"event": "call", "name": name, "args": tracer.plain(list(args)),
                            "kwargs": tracer.plain(kwargs), "raised": tracer.refusal_fields(answer),
                            "stand_in": True})
                raise answer
            tracer.log({"event": "call", "name": name, "args": tracer.plain(list(args)),
                        "kwargs": tracer.plain(kwargs), "result": tracer.plain(answer),
                        "stand_in": True})
            return answer
        return answered
    return _traced_getattr(self, name)


tracer.Traced.__getattr__ = stand_in_getattr  # type: ignore[method-assign]


def forwarded_setattr(self, name, value):  # type: ignore[no-untyped-def]
    """A test that replaces a method on the adapter's owner (`adapter._owner.x = ...`) replaces it
    on the owner, so its calls are logged like the owner's own."""
    setattr(object.__getattribute__(self, "_target"), name, value)


tracer.Traced.__setattr__ = forwarded_setattr  # type: ignore[method-assign]

_native_route = tracer._provider_session.ProviderSessionAdapter._claude_native_route


def native_route(ledger, frame, bridge, persistent):  # type: ignore[no-untyped-def]
    """Claude Code's provider hands the route what the CLI's session file held: logged in the
    stream's order (`native_collected`), as the replay's provider hands Rust's route the same."""
    route = _native_route(ledger, frame, bridge, persistent)
    original = route.on_collected
    if original is None:
        return route

    async def collected(result):  # type: ignore[no-untyped-def]
        log({"event": "native_collected", "result": plain(result)})
        await original(result)

    return dataclasses.replace(route, on_collected=collected)


tracer._provider_session.ProviderSessionAdapter._claude_native_route = staticmethod(native_route)

#: The queue services `action_sequence_model_tools(owner)` checks for. Every production owner has
#: them; Python then reads the campaign's snapshot to see whether it has rules, and Rust always
#: does. A test's stand-in owner without them makes Python skip that read. Here Python makes the
#: same (side-effect-free) read through the logged owner, so Rust's read has its answer: a
#: snapshot without package entries leaves Rust without queue tools too, and one with entries
#: would show in the replayed requests.
QUEUE_SERVICES = ("action_sequence", "campaign_panels", "_compose_action_sequence_from_agent",
                  "_execute_action_sequence_from_agent")
_queue_tools = tracer._provider_turn_phases.action_sequence_model_tools
TURN_CAMPAIGN = threading.local()


def queue_tools(owner):  # type: ignore[no-untyped-def]
    tools = _queue_tools(owner)
    campaign_id = getattr(TURN_CAMPAIGN, "value", None)
    if not tools and tracer.ACTIVE["value"] and campaign_id is not None and not all(
            callable(getattr(owner, name, None)) for name in QUEUE_SERVICES):
        try:
            owner.snapshot(campaign_id)
        except Exception:  # noqa: BLE001 - the read is logged with what it raised
            pass
    return tools


tracer._provider_turn_phases.action_sequence_model_tools = queue_tools
_turn_events = tracer._provider_session.ProviderSessionAdapter._turn_events


def turn_events(self, provider_input, *, turn_id):  # type: ignore[no-untyped-def]
    TURN_CAMPAIGN.value = provider_input.session.campaign_id
    TURN_CAMPAIGN.adapter = adapter_instance(self)
    TURN_CAMPAIGN.control = type(provider_input.control).__name__
    # A test that replaced the adapter's `_events` runs its own events, not the adapter's turn.
    TURN_CAMPAIGN.replaced = "_events" in vars(self)
    # Any other adapter method the test replaced on this instance (not on the class).
    TURN_CAMPAIGN.instance = sorted(
        f"adapter.{name}" for name, value in vars(self).items()
        if name != "_events" and callable(value) and callable(getattr(type(self), name, None)))
    TURN_CAMPAIGN.watched = provider_input.control
    # A cancel marks only a catalog or callback row of this turn; one made by an earlier
    # turn's consumer (a Stop after its last event) is not this turn's.
    TURN_CAMPAIGN.cancelled = False
    # A depth: a test may start a turn while an earlier one is suspended, and the inner turn's
    # end must not hide the outer turn's release.
    TURN_CAMPAIGN.in_turn = getattr(TURN_CAMPAIGN, "in_turn", 0) + 1
    try:
        yield from _turn_events(self, provider_input, turn_id=turn_id)
    finally:
        TURN_CAMPAIGN.in_turn -= 1
        if not TURN_CAMPAIGN.in_turn:
            TURN_CAMPAIGN.value = None
            TURN_CAMPAIGN.watched = None
            TURN_CAMPAIGN.cancelled = False


#: Each adapter a test builds, numbered: the replay runs all of one adapter's turns and direct
#: calls on one Rust adapter, as its caches (alias changes, ledgers) carry between them.
ADAPTERS: dict[int, int] = {}


def adapter_instance(adapter: object) -> int:
    return ADAPTERS.setdefault(id(adapter), len(ADAPTERS) + 1)


tracer._provider_session.ProviderSessionAdapter._turn_events = turn_events

def watched_cancel(self):  # type: ignore[no-untyped-def]
    """A cancel of the traced turn's own control (from a test's catalog supplier or callback)."""
    if getattr(TURN_CAMPAIGN, "watched", None) is self and not self.cancelled:
        TURN_CAMPAIGN.cancelled = True
    return _original_cancel(self)


from sylvia_gm.agent._session_loop import ProviderControl as _ProviderControl  # noqa: E402

_release_soon = tracer._provider_session.release_provider_idle_soon


def release_soon(provider):  # type: ignore[no-untyped-def]
    """A turn that ends unnarrated asks its provider to release what it keeps (once): logged
    while the turn is open, its consumer's close included."""
    if getattr(TURN_CAMPAIGN, "in_turn", False):
        log({"event": "provider_release"})
    return _release_soon(provider)


tracer._provider_session.release_provider_idle_soon = release_soon

_original_cancel = _ProviderControl.cancel
_ProviderControl.cancel = watched_cancel  # type: ignore[method-assign]


class Marker:
    """Marks each test's start in the trace (at its setup, so turns a fixture plays count as the
    first test's that sets it up, a module-scoped fixture's included), then its outcome; removes
    each test's own `tmp_path` once it has torn down (the audit's recording runs keep no test
    data). Folders a module- or session-scoped fixture made stay until the file ends, as later
    tests use them."""

    def __init__(self, basetemp: Path) -> None:
        self.basetemp = basetemp

    @pytest.hookimpl(hookwrapper=True)
    def pytest_runtest_setup(self, item):  # type: ignore[no-untyped-def]
        REPLACED.clear()
        tracer.log({"event": "test_start", "nodeid": item.nodeid})
        yield

    @pytest.hookimpl(hookwrapper=True)
    def pytest_runtest_teardown(self, item):  # type: ignore[no-untyped-def]
        own = getattr(item, "funcargs", {}).get("tmp_path")
        yield
        if own is not None and Path(own).is_dir():
            shutil.rmtree(own, ignore_errors=True)

    def pytest_runtest_logreport(self, report):  # type: ignore[no-untyped-def]
        if report.when == "call" or (report.when == "setup" and report.outcome != "passed"):
            tracer.log({"event": "test_end", "nodeid": report.nodeid, "outcome": report.outcome})


def loop_cases(rows: list[dict[str, object]]) -> list[dict[str, object]]:
    """Each loop a test built, with its rows in order."""
    found: dict[int, dict[str, object]] = {}
    for row in rows:
        if row["event"] == "loop_new":
            found[row["loop"]] = {"loop": row["loop"], "hooks": row["hooks"], "rows": []}
        elif row["event"] in LOOP_ROWS and row.get("loop") in found:
            found[row["loop"]]["rows"].append(row)  # type: ignore[union-attr]
    return [case for case in found.values() if case["rows"]]


def direct_cases(rows: list[dict[str, object]]) -> list[dict[str, object]]:
    """Each direct call a test made, with its rows; a request assembly's owner reads, identities
    and callbacks are the turn tracer's own rows inside it."""
    found: list[dict[str, object]] = []
    current: dict[str, object] | None = None
    for row in rows:
        event = row["event"]
        if event in {"direct_start", "messages_start"}:
            current = {"kind": "messages" if event == "messages_start" else "mcp",
                       "direct": row["direct"], "start": row, "rows": []}
        elif current is not None and event in {"direct_end", "messages_end"} \
                and row["direct"] == current["direct"]:
            current["end"] = row
            found.append(current)
            current = None
        elif current is not None and (row.get("direct") == current["direct"]
                                      or (current["kind"] == "messages"
                                          and event in {"call", "uuid", "callback"})):
            current["rows"].append(row)  # type: ignore[union-attr]
    return found


def unnest(rows: list[dict[str, object]]) -> tuple[list[dict[str, object]], int]:
    """Each turn's rows as one block, the blocks in the order the turns started.

    A test may start a turn while an earlier one is suspended at a `yield` (the Retry-restore
    tests): the earlier turn's rows stop at the later one's start, and its `turn_end` (the
    `GeneratorExit` of its close) arrives after the later turn ends. A row belongs to the
    innermost turn open when it was logged. A turn still open when its test ends (closed later,
    by the garbage collector) has no end to compare: it is left out, and counted."""
    out: list[object] = []
    stack: list[list[dict[str, object]]] = []
    closed: list[dict[str, object]] | None = None
    for row in rows:
        if row["event"] == "turn_start":
            block = [row]
            out.append(block)
            stack.append(block)
            closed = None
        elif (row["event"] == "provider_release" and closed is not None
              and not any(item["event"] == "provider_release" for item in closed)):
            # Older traces: the turn's own generator was closed after the wrapper logged its
            # end. (The wrapper now closes it first, so a turn's release comes before its end.)
            closed.append(row)
        elif stack:
            stack[-1].append(row)
            closed = stack.pop() if row["event"] == "turn_end" else None
        else:
            out.append(row)
            closed = None
    unfinished = [id(block) for block in stack]
    flat: list[dict[str, object]] = []
    for item in out:
        if isinstance(item, list) and id(item) in unfinished:
            continue
        flat.extend(item if isinstance(item, list) else [item])
    return flat, len(unfinished)


def split(rows: list[dict[str, object]]) -> tuple[list[dict[str, object]], list[dict[str, object]], list[dict[str, object]]]:
    """Each passing test's turns and loops, in order, named by test."""
    found: list[dict[str, object]] = []
    loops_found: list[dict[str, object]] = []
    direct_found: list[dict[str, object]] = []
    current: list[dict[str, object]] = []
    for row in rows:
        if row["event"] == "test_start":
            current = []
        elif row["event"] == "test_end":
            turn_rows, unfinished = unnest([item for item in current
                                            if item["event"] not in LOOP_ROWS and item["event"] not in DIRECT_ROWS])
            if unfinished:
                print(f"LEFT OUT ({unfinished} turn(s) not ended in the test):", row["nodeid"], file=sys.stderr)
            cases = turns(turn_rows) if turn_rows else []
            # `turns` keeps the turn's own fields; the audit's are copied from its start row.
            starts = [item for item in turn_rows if item["event"] == "turn_start"]
            for case, start in zip(cases, starts, strict=True):
                for key in AUDIT_TURN_FIELDS:
                    if key in start:
                        case[key] = start[key]
            loop_found = loop_cases(current)
            calls_found = direct_cases(current)
            # A direct call on an adapter whose turns ran earlier in this test.
            for case in calls_found:
                start = case.get("start")
                instance = start.get("adapter_instance") if isinstance(start, dict) else None
                if instance is None:
                    continue
                at = next((index for index, item in enumerate(current) if item is start), None)
                case["after_turns"] = at is not None and any(
                    item["event"] == "turn_start" and item.get("adapter_instance") == instance
                    for item in current[:at])
            for kind, group in (("turn", cases), ("loop", loop_found), ("direct", calls_found)):
                for index, case in enumerate(group):
                    case["test"] = row["nodeid"]
                    case["outcome"] = row["outcome"]
                    case["scenario"] = f"{row['nodeid']} {kind} #{index}"
            if row["outcome"] == "passed":
                found.extend(cases)
                loops_found.extend(loop_found)
                direct_found.extend(calls_found)
            else:
                print("NOT PASSED:", row["nodeid"], row["outcome"], file=sys.stderr)
            current = []
        else:
            current.append(row)
    return found, loops_found, direct_found


#: Terms from private campaign material that must never be published, written reversed so that
#: this public file does not itself carry them (the project's pre-commit privacy scan holds the
#: list and its rules). A case carrying one of the first three, in any case, is left out and
#: reported. The last also occurs in shipped public campaigns and rulesets, so a case carrying
#: only that one is kept and reported: the pre-commit scan clears each such hit by its public
#: source, or blocks the commit.
PRIVATE = re.compile("|".join(re.escape(term[::-1]) for term in (
    "neris", "merah", "nonac/secnerefer")), re.IGNORECASE)
SOURCE_CLEARED = re.compile(re.escape("tluav"[::-1]), re.IGNORECASE)


def publishable(found: list[dict[str, object]]) -> list[dict[str, object]]:
    kept = []
    for case in found:
        text = json.dumps(case, ensure_ascii=False)
        if PRIVATE.search(text):
            print("LEFT OUT (private term):", case["scenario"], file=sys.stderr)
            continue
        if SOURCE_CLEARED.search(text):
            print("KEPT FOR THE SCAN (a term cleared only by its public source):", case["scenario"],
                  file=sys.stderr)
        kept.append(case)
    return kept


def store(name: str, found: list[dict[str, object]], target: Path) -> list[dict[str, object]]:
    """`found` written as `audit/<name>.gz`, its machine paths and times replaced."""
    found = publishable(found)
    if not found:
        (HERE / "audit" / f"{name}.gz").unlink(missing_ok=True)
        return found
    text = json.dumps(found, ensure_ascii=False)
    for spelling in {str(target), target.as_posix(), str(target).replace("\\", "\\\\")}:
        text = text.replace(spelling, "<tmp>")
    found = json.loads(text)
    written = HERE / "audit" / name
    found = write(f"audit/{name}", found)
    # Stored gzipped, with no time or name in the header, so a rerun is byte-identical.
    (written.parent / f"{name}.gz").write_bytes(
        gzip.compress(written.read_bytes(), compresslevel=9, mtime=0))
    written.unlink()
    return found


#: The agent's own functions a test may replace: the callables of these classes and modules,
#: as they are once the tracers are installed (`snapshot_internals`).
INTERNALS: dict[str, tuple[object, str, object]] = {}
#: The modules' constant tables (upper-case dicts, sets and lists) by content: a test may change
#: an entry (`monkeypatch.setitem`), as one pins a route's default tool list.
TABLES: dict[str, tuple[object, str, object]] = {}


def snapshot_internals() -> None:
    from sylvia_gm.agent import (
        _context_ledger, _provider_session, _provider_turn_phases, _session_loop, _working_context,
    )
    holders = {
        "CampaignSessionLoop": _session_loop.CampaignSessionLoop,
        "_session_loop": _session_loop,
        "WorkingContextProvider": _working_context.WorkingContextProvider,
        "ContextLedger": _context_ledger.ContextLedger,
        "ProviderSessionAdapter": _provider_session.ProviderSessionAdapter,
        "_provider_turn_phases": _provider_turn_phases,
        "_provider_session": _provider_session,
        "_working_context": _working_context,
        "_context_ledger": _context_ledger,
    }
    for label, holder in holders.items():
        for name, value in list(vars(holder).items()):
            if callable(value) and not isinstance(value, type) and not name.startswith("__"):
                INTERNALS[f"{label}.{name}"] = (holder, name, value)
            elif name.isupper() and isinstance(value, (dict, set, frozenset, list, tuple)):
                TABLES[f"{label}.{name}"] = (holder, name, copy.deepcopy(value))


#: `replaced_internals()` for the running test, worked out at its first turn (a test patches the
#: agent's classes and modules before its turns; comparing the tables at every turn is slow).
REPLACED: dict[str, list[str]] = {}


def replaced_internals() -> list[str]:
    """The snapshot's functions that are no longer what they were (a test replaced them)."""
    if "value" not in REPLACED:
        REPLACED["value"] = sorted(
            [label for label, (holder, name, value) in INTERNALS.items()
             if vars(holder).get(name) is not value]
            + [label for label, (holder, name, value) in TABLES.items()
               if vars(holder).get(name) != value])
    return list(REPLACED["value"])


def main() -> None:
    snapshot_internals()
    basetemp = Path(OPTIONS.basetemp).resolve()
    for name in OPTIONS.files:
        TRACE.write_text("", encoding="utf-8")
        target = basetemp / Path(name).stem
        arguments = [str(ROOT / "tests" / name), "-q", "-p", "no:cacheprovider",
                     f"--basetemp={target}"]
        if OPTIONS.select:
            arguments += ["-k", OPTIONS.select]
        code = pytest.main(arguments, plugins=[Marker(target)])
        print(name, "pytest exit", code, file=sys.stderr)
        rows = [json.loads(line) for line in TRACE.read_text(encoding="utf-8").splitlines()]
        TRACE.write_text("", encoding="utf-8")
        shutil.rmtree(target, ignore_errors=True)
        found, loops_found, direct_found = split(rows)
        (HERE / "audit").mkdir(exist_ok=True)
        stem = Path(name).stem
        for suffix, cases in (("json", found), ("loops.json", loops_found),
                              ("direct.json", direct_found)):
            leftover = HERE / "audit" / f"{stem}.{suffix}.gz"
            if not cases:
                leftover.unlink(missing_ok=True)
                print(name, "has no", suffix, "cases", file=sys.stderr)
                continue
            for case in store(f"{stem}.{suffix}", cases, target):
                if suffix == "json":
                    kinds = [event["value"]["kind"] for event in case["events"]
                             if event["event"] == "phase_event"]
                elif suffix == "loops.json":
                    kinds = [row["method"] for row in case["rows"] if row["event"] == "loop_start"]
                else:
                    kinds = [case["start"].get("method", "_messages")]
                print(" ", case["scenario"], "|", case.get("raised", {}).get("code") or "ok",
                      "|", kinds)


if __name__ == "__main__":
    try:
        main()
    finally:
        shutil.rmtree(TRACE.parent, ignore_errors=True)
