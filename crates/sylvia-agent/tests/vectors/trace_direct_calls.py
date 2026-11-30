"""Record the agent-layer calls a Python test makes directly, for the test-suite audit.

Imported by `generate_test_turn_vectors.py` after `trace_turn_phases.py` and
`trace_session_loops.py`. A call made outside any traced GM turn and any session-loop call is
recorded as one `direct` case:

- the MCP mechanics' entry points (`StatelessMcpMechanics.list_tools`, `execute_action`,
  `commit_campaign_file`, `search_knowledge`, `read_reference`) and the queue tools'
  `call_action_sequence_tool`: `direct_start` (the method and its bound arguments), every call
  made on the owner (`direct_call`), each `uuid4().hex` drawn (`direct_uuid`), and `direct_end`
  (the answer, or what it raised);
- the GM request assembly (`ProviderSessionAdapter._messages`): `messages_start` (the adapter's
  arguments and environment, its model and the provider input), every owner read (`call`, through
  the turn tracer's owner proxy) and input callback (`callback`), and `messages_end` (the
  messages and their ledger tags, or what it raised).

Reference tooling only; retired with the Python source.
"""

from __future__ import annotations

import functools
import inspect
import itertools
import threading
from collections.abc import Callable

from sylvia_gm.agent import _provider_session, _stateless_mcp
from sylvia_gm.agent._stateless_mcp import StatelessMcpMechanics

LOG: Callable[[dict[str, object]], None]
PLAIN: Callable[..., object]
#: The generator's adapter numbering (`adapter_instance`).
INSTANCE: Callable[[object], int]
LOCAL = threading.local()
NUMBERS = itertools.count(1)
MCP_METHODS = ("list_tools", "execute_action", "commit_campaign_file", "search_knowledge",
               "read_reference")


def raised(error: BaseException) -> dict[str, object]:
    found: dict[str, object] = {"class": type(error).__name__, "message": str(error),
                                "code": getattr(error, "code", None)}
    if hasattr(error, "validation_issues"):
        found.update({
            "field_paths": list(error.field_paths),  # type: ignore[attr-defined]
            "validation_issues": [issue.as_payload() for issue in error.validation_issues],  # type: ignore[attr-defined]
            "state_changed": error.state_changed,  # type: ignore[attr-defined]
            "refusal_reasons": list(error.refusal_reasons),  # type: ignore[attr-defined]
        })
    return found


def direct() -> int | None:
    return getattr(LOCAL, "direct", None)


class DirectOwner:
    """The mechanics' owner during a direct call: every call logged."""

    def __init__(self, target: object, number: int) -> None:
        object.__setattr__(self, "_target", target)
        object.__setattr__(self, "_number", number)

    def __getattr__(self, name: str) -> object:
        target = object.__getattribute__(self, "_target")
        number = object.__getattribute__(self, "_number")
        value = getattr(target, name)
        if not callable(value):
            return value

        def call(*args: object, **kwargs: object) -> object:
            shown_args = [item for item in args if not callable(item)]
            shown_kwargs = {key: item for key, item in kwargs.items() if not callable(item)}
            try:
                result = value(*args, **kwargs)
            except BaseException as error:
                LOG({"event": "direct_call", "direct": number, "name": name,
                     "args": PLAIN(shown_args), "kwargs": PLAIN(shown_kwargs),
                     "raised": raised(error)})
                raise
            LOG({"event": "direct_call", "direct": number, "name": name,
                 "args": PLAIN(shown_args), "kwargs": PLAIN(shown_kwargs), "result": PLAIN(result)})
            return result
        return call


def eligible(busy: Callable[[], bool]) -> bool:
    """Outside a traced turn, a session-loop call and another direct call."""
    return direct() is None and not busy()


def recorded_method(name: str, busy: Callable[[], bool]) -> None:
    original = getattr(StatelessMcpMechanics, name)
    signature = inspect.signature(original)

    @functools.wraps(original)
    def recorded(self, *args, **kwargs):  # type: ignore[no-untyped-def]
        if not eligible(busy):
            return original(self, *args, **kwargs)
        number = next(NUMBERS)
        bound = signature.bind(self, *args, **kwargs)
        bound.apply_defaults()
        arguments = {key: value for key, value in bound.arguments.items() if key != "self"}
        owner = self._owner  # noqa: SLF001
        LOG({"event": "direct_start", "direct": number, "method": name,
             "arguments": PLAIN(arguments), "owner_lacks": owner_lacks(owner)})
        self._owner = DirectOwner(owner, number)  # noqa: SLF001
        LOCAL.direct = number
        try:
            result = original(self, *args, **kwargs)
        except BaseException as error:
            LOG({"event": "direct_end", "direct": number, "raised": raised(error)})
            raise
        finally:
            self._owner = owner  # noqa: SLF001
            LOCAL.direct = None
        LOG({"event": "direct_end", "direct": number, "result": PLAIN(result)})
        return result

    setattr(StatelessMcpMechanics, name, recorded)


#: The owner methods Python's agent probes with `getattr` (a test's stand-in owner may lack
#: them; the shipped owner has every one).
PROBED_OWNER_METHODS = (
    "accepted_campaign_plan", "action_sequence_response_results", "actor_decision_request",
    "append_agent_message", "campaign_knowledge_catalog", "campaign_preparation_boundary",
    "canonical_replay", "current_package_lock", "model_context_owner", "player_action_context",
    "player_action_response_context", "provider_continuation", "record_admin_full_audit",
    "record_mechanics_diagnostic", "ruleset_gm_operating_guide", "session_context",
)


#: The tracers' own wrappers around an owner (each keeps it as `_target`).
TRACER_WRAPPERS = {"Traced", "DirectOwner", "LoopOwner"}


def owner_lacks(owner: object) -> list[str]:
    """The probed methods the test's own owner has no callable for: the tracers' wrappers are
    looked through, as their lookups depend on whether a traced call is running."""
    while type(owner).__name__ in TRACER_WRAPPERS:
        owner = object.__getattribute__(owner, "_target")
    return [name for name in PROBED_OWNER_METHODS if not callable(getattr(owner, name, None))]


def recorded_sequence_tool(busy: Callable[[], bool]) -> None:
    original = _stateless_mcp.call_action_sequence_tool

    @functools.wraps(original)
    def recorded(owner, **kwargs):  # type: ignore[no-untyped-def]
        if not eligible(busy):
            return original(owner, **kwargs)
        number = next(NUMBERS)
        LOG({"event": "direct_start", "direct": number, "method": "call_action_sequence_tool",
             "arguments": PLAIN(kwargs), "owner_lacks": owner_lacks(owner)})
        LOCAL.direct = number
        try:
            result = original(DirectOwner(owner, number), **kwargs)
        except BaseException as error:
            LOG({"event": "direct_end", "direct": number, "raised": raised(error)})
            raise
        finally:
            LOCAL.direct = None
        LOG({"event": "direct_end", "direct": number, "result": PLAIN(result)})
        return result

    _stateless_mcp.call_action_sequence_tool = recorded
    # Modules that imported the function by name call it through their own reference.
    for module in (_provider_session,):
        if getattr(module, "call_action_sequence_tool", None) is original:
            module.call_action_sequence_tool = recorded  # type: ignore[attr-defined]


def recorded_saved_results(tracer: object, busy: Callable[[], bool]) -> None:
    """`_saved_action_sequence_results(provider_input, owner)` called directly by a test."""
    original = _provider_session._saved_action_sequence_results  # noqa: SLF001

    @functools.wraps(original)
    def recorded(provider_input, owner=None):  # type: ignore[no-untyped-def]
        if tracer.ACTIVE["value"] or not eligible(busy):  # type: ignore[attr-defined]
            return original(provider_input, owner)
        number = next(NUMBERS)
        LOG({"event": "direct_start", "direct": number,
             "method": "saved_action_sequence_results",
             "arguments": {"input": tracer.dump_input(provider_input),  # type: ignore[attr-defined]
                           "has_owner": owner is not None},
             "owner_lacks": [] if owner is None else owner_lacks(owner)})
        LOCAL.direct = number
        try:
            result = original(provider_input, None if owner is None else DirectOwner(owner, number))
        except BaseException as error:
            LOG({"event": "direct_end", "direct": number, "raised": raised(error)})
            raise
        finally:
            LOCAL.direct = None
        LOG({"event": "direct_end", "direct": number, "result": PLAIN(result)})
        return result

    _provider_session._saved_action_sequence_results = recorded  # noqa: SLF001


#: Adapter helpers a test may call directly, each replayed on Rust's equivalent.
ADAPTER_METHODS = ("_attach_native_continuation", "_legacy_adopted_history",
                   "_current_campaign_context_payload", "_provider_tools")


def recorded_adapter_method(tracer: object, busy: Callable[[], bool], name: str) -> None:
    """A direct call of an adapter helper: its arguments (a provider input as the turn tracer
    dumps it), owner reads (`call`), identities and result."""
    original = getattr(_provider_session.ProviderSessionAdapter, name)
    signature = inspect.signature(original)

    @functools.wraps(original)
    def recorded(self, *args, **kwargs):  # type: ignore[no-untyped-def]
        if tracer.ACTIVE["value"] or not eligible(busy):  # type: ignore[attr-defined]
            return original(self, *args, **kwargs)
        number = next(NUMBERS)
        bound = signature.bind(self, *args, **kwargs)
        bound.apply_defaults()
        arguments = {}
        for key, value in bound.arguments.items():
            if key == "self":
                continue
            if key == "provider_input":
                arguments[key] = tracer.dump_input(value)  # type: ignore[attr-defined]
            else:
                arguments[key] = PLAIN(value)
        LOG({"event": "messages_start", "direct": number, "method": name,
             "adapter_instance": INSTANCE(self),
             "adapter": getattr(self, "_trace_adapter", None),
             "model": PLAIN(getattr(self._provider, "model_info", None)),  # noqa: SLF001
             "arguments": arguments})
        LOCAL.direct = number
        tracer.ACTIVE["value"] = True  # type: ignore[attr-defined]
        try:
            result = original(self, *args, **kwargs)
        except BaseException as error:
            tracer.ACTIVE["value"] = False  # type: ignore[attr-defined]
            LOG({"event": "messages_end", "direct": number, "raised": raised(error)})
            raise
        finally:
            tracer.ACTIVE["value"] = False  # type: ignore[attr-defined]
            LOCAL.direct = None
        LOG({"event": "messages_end", "direct": number, "result": PLAIN(result)})
        return result

    setattr(_provider_session.ProviderSessionAdapter, name, recorded)


def recorded_messages(tracer: object, busy: Callable[[], bool], environment: Callable[[], object]) -> None:
    original = _provider_session.ProviderSessionAdapter._messages  # noqa: SLF001

    @functools.wraps(original)
    def recorded(self, provider_input, *args, **kwargs):  # type: ignore[no-untyped-def]
        if tracer.ACTIVE["value"] or not eligible(busy):  # type: ignore[attr-defined]
            return original(self, provider_input, *args, **kwargs)
        number = next(NUMBERS)
        provider = self._provider  # noqa: SLF001
        provider_input = tracer.logged_callbacks(provider_input)  # type: ignore[attr-defined]
        LOG({"event": "messages_start", "direct": number,
             "adapter_instance": INSTANCE(self),
             "adapter": getattr(self, "_trace_adapter", None),
             "model": PLAIN(getattr(provider, "model_info", None)),
             "input": tracer.dump_input(provider_input),  # type: ignore[attr-defined]
             "extra": PLAIN({"args": list(args), "kwargs": kwargs})})
        LOCAL.direct = number
        tracer.ACTIVE["value"] = True  # type: ignore[attr-defined]
        try:
            messages = original(self, provider_input, *args, **kwargs)
        except BaseException as error:
            tracer.ACTIVE["value"] = False  # type: ignore[attr-defined]
            LOG({"event": "messages_end", "direct": number, "raised": raised(error)})
            raise
        finally:
            tracer.ACTIVE["value"] = False  # type: ignore[attr-defined]
            LOCAL.direct = None
        LOG({"event": "messages_end", "direct": number, "messages": PLAIN(messages),
             "tags": tracer.tags(messages)})  # type: ignore[attr-defined]
        return messages

    _provider_session.ProviderSessionAdapter._messages = recorded  # noqa: SLF001
    _ = environment


def install(tracer: object, log: Callable[[dict[str, object]], None], plain: Callable[..., object],
            busy: Callable[[], bool], instance: Callable[[object], int]) -> None:
    global LOG, PLAIN, INSTANCE
    LOG, PLAIN, INSTANCE = log, plain, instance
    for name in MCP_METHODS:
        recorded_method(name, busy)
    recorded_sequence_tool(busy)
    recorded_messages(tracer, busy, lambda: None)
    recorded_saved_results(tracer, busy)
    for name in ADAPTER_METHODS:
        recorded_adapter_method(tracer, busy, name)
