"""Record `CampaignSessionLoop` calls a Python test makes, for the test-suite audit's loop vectors.

Imported by `generate_test_turn_vectors.py` after `trace_turn_phases.py`, with its `log` and
`plain`. Every `CampaignSessionLoop` a test builds is numbered (`loop`), and logs:

- `loop_call`: each call the loop makes on its owner, with its arguments and full result or
  what it raised. `agent_session_work` and `builder_session_work` are context managers: their
  row is written when the work is entered, with the context it yielded.
- `loop_hook`: each lifecycle hook the test gave it (`on_narration_started` and the rest), with
  its arguments (not `cancel`), and what it raised.
- `loop_start` / `loop_end`: each public method called on it, with its arguments, then its
  result or what it raised. A call made while another call on the same loop is running is a
  `probe` (a Stop, a steer, a progress read made from the provider or another thread).
- the provider timeline of a run: `provider_call` (the input's basis and history), each event
  the provider yielded (`provider_event`), the rejection the loop wrote back to an action
  (`provider_feedback`), each operation the provider made on its control (`control`: cancel,
  progress, steering), and its ending (`provider_return`, `provider_raise` with the error's
  class, message and fields, or `provider_closed` when the loop closed it). A Retry's narrator
  is logged the same way (`narrator_call`, `narrator_emit`), as is `run_builder`'s `persist`.
- `loop_uuid`: each `uuid4().hex` the loop's mechanics draw.

Reference tooling only; retired with the Python source.
"""

from __future__ import annotations

import dataclasses
import itertools
import threading
import uuid as uuid_module
from collections.abc import Callable

from sylvia_gm.agent import _activity, _session_loop, _stateless_mcp
from sylvia_gm.agent._session_loop import CampaignSessionLoop, ProviderControl, ProviderEventKind

LOG: Callable[[dict[str, object]], None]
PLAIN: Callable[..., object]
LOCAL = threading.local()
NUMBERS = itertools.count(1)
CALLS = itertools.count(1)
STATE_LOCK = threading.Lock()
#: For each loop, the number of its public calls now running.
RUNNING: dict[int, int] = {}
#: Public methods recorded; the run entry points get their provider timeline.
METHODS = ("run", "run_builder", "run_compaction", "retry", "steer", "stop", "stop_agent_session",
           "expire", "disconnect", "reconnect", "activity_progress", "builder_activity",
           "assert_idle", "context_status_hint", "provisional_session_projection")
HOOKS = ("on_narration_started", "on_narration_finished", "on_provider_work_started",
         "on_provider_work_finished")


def raised(error: BaseException) -> dict[str, object]:
    fields = {key: value for key, value in vars(error).items() if not key.startswith("_")}
    found = {"class": type(error).__name__, "message": str(error),
             "code": getattr(error, "code", None), "fields": PLAIN(fields)}
    # `raise error from loop_error`: the loop's terminal records the cause's reason.
    cause = error.__cause__
    if type(cause).__name__ == "AgentLoopError":
        found["cause_reason"] = getattr(cause, "reason", None)
    return found


#: While a provider holds the floor (the loop waits in its call or `next()`), its control and
#: progress (by `id`) map to its loop; so do the loops with a provider window open. Operations on
#: that control from any thread (the adapter's provider runtime) are the provider's own.
INSIDE: dict[int, int] = {}
INSIDE_LOOPS: dict[int, int] = {}


class Window:
    """The provider holds the floor for `loop`, on `control`."""

    def __init__(self, loop: int, control: object) -> None:
        self.loop = loop
        self.keys = [id(control), id(getattr(control, "progress", None))] if control else []

    def __enter__(self) -> None:
        with STATE_LOCK:
            for key in self.keys:
                INSIDE[key] = self.loop
            INSIDE_LOOPS[self.loop] = INSIDE_LOOPS.get(self.loop, 0) + 1

    def __exit__(self, *exc: object) -> None:
        with STATE_LOCK:
            for key in self.keys:
                INSIDE.pop(key, None)
            INSIDE_LOOPS[self.loop] -= 1


def in_provider() -> int | None:
    return getattr(LOCAL, "provider", None)


#: Each loop's running top-level call: the caller of owner calls made on another thread for it
#: (the adapter's callbacks on the provider runtime's thread).
TOP_LEVEL: dict[int, int] = {}


def caller(loop: int | None = None) -> int | None:
    """The loop call this thread is running (its owner calls are that call's own), or the loop's
    running top-level call."""
    stack = getattr(LOCAL, "calls", None)
    if stack:
        return stack[-1]
    with STATE_LOCK:
        return TOP_LEVEL.get(loop) if loop is not None else None


def window_open(loop: int) -> bool:
    with STATE_LOCK:
        return INSIDE_LOOPS.get(loop, 0) > 0


class Entered:
    """An owner's work context manager: logged when entered, with the context it yields."""

    def __init__(self, target: object, loop: int, name: str, args: list[object],
                 kwargs: dict[str, object]) -> None:
        self.target, self.loop, self.name, self.args, self.kwargs = target, loop, name, args, kwargs

    def __enter__(self) -> object:
        try:
            value = self.target.__enter__()  # type: ignore[attr-defined]
        except BaseException as error:
            LOG({"event": "loop_call", "loop": self.loop, "actor": caller(self.loop), "name": self.name,
                 "args": PLAIN(self.args), "kwargs": PLAIN(self.kwargs), "raised": raised(error)})
            raise
        LOG({"event": "loop_call", "loop": self.loop, "actor": caller(self.loop), "name": self.name,
             "args": PLAIN(self.args), "kwargs": PLAIN(self.kwargs), "result": PLAIN(value)})
        return value

    def __exit__(self, *exc: object) -> object:
        return self.target.__exit__(*exc)  # type: ignore[attr-defined]


class RetryStream:
    """The owner's narration stream for a Retry, as the loop's narrator uses it."""

    def __init__(self, inner: object, steps: list[dict[str, object]]) -> None:
        self.inner, self.steps = inner, steps

    def emit(self, channel: object, token: str, *, response_blocks: object = None) -> None:
        step: dict[str, object] = {"step": "emit", "channel": PLAIN(channel), "token": token,
                                   "response_blocks": PLAIN(response_blocks)}
        self.steps.append(step)
        try:
            self.inner.emit(channel, token, response_blocks=response_blocks)  # type: ignore[attr-defined]
        except BaseException as error:
            step["raised"] = raised(error)
            raise

    def __getattr__(self, name: str) -> object:
        return getattr(self.inner, name)


def retry_callbacks(kwargs: dict[str, object], steps: list[dict[str, object]]) -> dict[str, object]:
    """`manual_retry`'s callbacks into the loop, each step logged in `steps`: the admission
    (`on_attempt_started`), the narrator with its input, each emission on the owner's stream,
    and how the narrator ended."""
    kwargs = dict(kwargs)
    admit = kwargs.get("on_attempt_started")
    narrator = kwargs.get("narrator")
    if callable(admit):
        def admitted() -> object:
            step: dict[str, object] = {"step": "admit"}
            steps.append(step)
            try:
                return admit()
            except BaseException as error:
                step["raised"] = raised(error)
                raise
        kwargs["on_attempt_started"] = admitted
    if callable(narrator):
        def narrated(retry_input: object, stream: object) -> object:
            steps.append({"step": "narrate", "input": PLAIN(retry_input)})
            try:
                narrator(retry_input, RetryStream(stream, steps))
            except BaseException as error:
                steps.append({"step": "narrated", "raised": raised(error)})
                raise
            steps.append({"step": "narrated"})
            return None
        kwargs["narrator"] = narrated
    return kwargs


#: For each loop, the number of `cancel` handles it has given its owner.
HANDLES: dict[int, int] = {}


def owner_calls() -> list[dict[str, object]]:
    """This thread's owner calls in progress, innermost last."""
    stack = getattr(LOCAL, "owner_calls", None)
    if stack is None:
        stack = LOCAL.owner_calls = []
    return stack


class Handle:
    """A numbered `cancel` that still names its control (`__self__`), as the bound method the
    loop gives does: a test's owner may read it."""

    def __init__(self, invoked: Callable[[], object], callback: Callable[[], object]) -> None:
        self._invoked = invoked
        self.__self__ = getattr(callback, "__self__", None)

    def __call__(self) -> object:
        return self._invoked()


def handle(callback: Callable[[], object], loop: int) -> Callable[[], object]:
    """A `cancel` the loop gives its owner, numbered in the order given: the owner's call that
    invokes it lists it (`callbacks`), so Rust's owner invokes the same one there."""
    with STATE_LOCK:
        number = HANDLES[loop] = HANDLES.get(loop, 0) + 1

    def invoked() -> object:
        stack = owner_calls()
        if stack and "inner" in stack[-1]:
            # Inside `manual_retry`, in order among its steps.
            stack[-1]["inner"].append({"step": "callback", "handle": number})  # type: ignore[union-attr]
        elif stack:
            stack[-1].setdefault("callbacks", []).append(number)  # type: ignore[union-attr]
        else:
            LOG({"event": "owner_callback", "loop": loop, "handle": number})
        return callback()
    return Handle(invoked, callback)


class LoopOwner:
    """The loop's owner: every call it makes is logged under its loop number."""

    def __init__(self, target: object, loop: int) -> None:
        object.__setattr__(self, "_target", target)
        object.__setattr__(self, "_loop", loop)

    def __getattr__(self, name: str) -> object:
        target = object.__getattribute__(self, "_target")
        loop = object.__getattribute__(self, "_loop")
        value = getattr(target, name)
        if not callable(value):
            return value

        def call(*args: object, **kwargs: object) -> object:
            # Callables (a `cancel`, the Retry's narrator and admission) are not logged.
            shown_args = [item for item in args if not callable(item)]
            shown_kwargs = {key: item for key, item in kwargs.items() if not callable(item)}
            extra: dict[str, object] = {}
            if name == "manual_retry":
                inner: list[dict[str, object]] = []
                extra["inner"] = inner
                kwargs = retry_callbacks(kwargs, inner)
            if name == "unresolved_session_interruption":
                # Logged by the context's session and message count, as the Rust owner gives it.
                context = args[0]
                shown_args = [context.session.session_id, len(context.messages)]
            kwargs = {key: handle(item, loop) if key == "cancel" and callable(item) else item
                      for key, item in kwargs.items()}
            # Written before the call: the owner may change them in place.
            plain_args, plain_kwargs = PLAIN(shown_args), PLAIN(shown_kwargs)
            stack = owner_calls()
            stack.append(extra)
            deferred = None
            if name == "manual_retry":
                # It narrates through the loop, whose own owner calls come inside it: its row
                # is logged when it starts, its answer and steps when it ends.
                deferred = next(CALLS)
                LOG({"event": "loop_call", "loop": loop, "actor": caller(loop), "name": name, "deferred": deferred,
                     "args": plain_args, "kwargs": plain_kwargs})
            try:
                result = value(*args, **kwargs)
            except BaseException as error:
                if deferred is not None:
                    LOG({"event": "loop_call_end", "loop": loop, "deferred": deferred,
                         "raised": raised(error), **extra})
                else:
                    LOG({"event": "loop_call", "loop": loop, "actor": caller(loop), "name": name,
                         "args": plain_args, "kwargs": plain_kwargs,
                         "raised": raised(error), **extra})
                raise
            finally:
                stack.pop()
            if deferred is not None:
                LOG({"event": "loop_call_end", "loop": loop, "deferred": deferred,
                     "result": PLAIN(result), **extra})
                return result
            if hasattr(result, "__enter__") and hasattr(result, "__exit__"):
                return Entered(result, loop, name, shown_args, shown_kwargs)
            LOG({"event": "loop_call", "loop": loop, "actor": caller(loop), "name": name, "args": plain_args,
                 "kwargs": plain_kwargs, "result": PLAIN(result), **extra})
            return result
        return call

    def __hash__(self) -> int:
        return hash(object.__getattribute__(self, "_target"))

    def __eq__(self, other: object) -> bool:
        return object.__getattribute__(self, "_target") is other or self is other


class Events:
    """A provider's event stream as the loop consumes it."""

    def __init__(self, inner: object, loop: int, control: object) -> None:
        self.inner = iter(inner)  # type: ignore[call-overload]
        self.loop = loop
        self.control = control
        self.finished = False
        self.last_action: object = None

    def __iter__(self) -> Events:
        return self

    def __next__(self) -> object:
        if self.last_action is not None:
            feedback = self.last_action.action_feedback  # type: ignore[attr-defined]
            LOG({"event": "provider_feedback", "loop": self.loop,
                 "rejection": PLAIN(feedback.rejection) if feedback is not None else None})
            self.last_action = None
        LOCAL.provider = self.loop
        try:
            with Window(self.loop, self.control):
                event = next(self.inner)
        except StopIteration:
            self.finished = True
            LOG({"event": "provider_return", "loop": self.loop})
            raise
        except BaseException as error:
            self.finished = True
            LOG({"event": "provider_raise", "loop": self.loop, **raised(error)})
            raise
        finally:
            LOCAL.provider = None
        LOG({"event": "provider_event", "loop": self.loop, "value": PLAIN(event)})
        if getattr(event, "kind", None) is ProviderEventKind.ACTION:
            self.last_action = event
        return event

    def close(self) -> None:
        if not self.finished:
            self.finished = True
            LOG({"event": "provider_closed", "loop": self.loop})
        close = getattr(self.inner, "close", None)
        if callable(close):
            close()


CALLBACKS = ("catalog_supplier", "knowledge_searcher", "reference_reader", "narrative_writer")
#: The mechanics method each callback calls (`_session_loop`'s lambdas): a test may replace it on
#: the loop's own mechanics (`monkeypatch.setattr(loop._mechanics, ...)`).
CALLBACK_METHODS = {"catalog_supplier": "list_tools", "knowledge_searcher": "search_knowledge",
                    "reference_reader": "read_reference", "narrative_writer": "commit_campaign_file"}
#: Each loop by its number, for its mechanics.
LOOP_OBJECTS: dict[int, object] = {}


def recorded_callbacks(provider_input: object, loop: int) -> object:
    """The input with the loop's callbacks logged (`provider_callback`) as the provider calls
    them: their owner calls are the loop's own, so Rust's replayed provider makes them too."""

    def wrapped(name: str, function: Callable[..., object]) -> Callable[..., object]:
        def call(*arguments: object) -> object:
            # The test's own stand-in for the mechanics method: Rust's loop has the real one, so
            # the replay hands its provider Python's answer instead (`replaced`).
            mechanics = getattr(LOOP_OBJECTS.get(loop), "_mechanics", None)
            replaced = {"replaced": True} if CALLBACK_METHODS[name] in vars(mechanics or object()) else {}
            try:
                result = function(*arguments)
            except BaseException as error:
                LOG({"event": "provider_callback", "loop": loop, "name": name,
                     "arguments": PLAIN(list(arguments)), "raised": raised(error), **replaced})
                raise
            LOG({"event": "provider_callback", "loop": loop, "name": name,
                 "arguments": PLAIN(list(arguments)), "result": PLAIN(result), **replaced})
            return result
        return call

    changes = {name: wrapped(name, getattr(provider_input, name)) for name in CALLBACKS
               if getattr(provider_input, name, None) is not None}
    return dataclasses.replace(provider_input, **changes) if changes else provider_input


def provider_recorder(provider: Callable[[object], object], loop: int) -> Callable[[object], object]:
    def recorded(provider_input: object) -> object:
        provider_input = recorded_callbacks(provider_input, loop)
        history = getattr(provider_input, "history", None)
        LOG({"event": "provider_call", "loop": loop,
             "basis_message_id": getattr(provider_input, "basis_message_id", None),
             "recovery_kind": getattr(provider_input, "recovery_kind", None),
             "history": [message.message_id for message in getattr(history, "messages", ())]})
        LOCAL.provider = loop
        control = getattr(provider_input, "control", None)
        try:
            with Window(loop, control):
                inner = provider(provider_input)
        except BaseException as error:
            LOG({"event": "provider_raise", "loop": loop, **raised(error)})
            raise
        finally:
            LOCAL.provider = None
        return Events(inner, loop, control)
    return recorded


class Stream:
    """A Retry narrator's stream: each emission logged."""

    def __init__(self, inner: object, loop: int) -> None:
        self.inner, self.loop = inner, loop

    def emit(self, channel: object, token: str, *, response_blocks: object = None) -> None:
        LOG({"event": "narrator_emit", "loop": self.loop, "channel": PLAIN(channel),
             "token": token, "response_blocks": PLAIN(response_blocks)})
        self.inner.emit(channel, token, response_blocks=response_blocks)  # type: ignore[attr-defined]

    def __getattr__(self, name: str) -> object:
        return getattr(self.inner, name)


def narrator_recorder(narrator: Callable[..., object], loop: int) -> Callable[..., object]:
    def recorded(retry_input: object, stream: object) -> object:
        LOG({"event": "narrator_call", "loop": loop, "input": PLAIN(retry_input)})
        LOCAL.provider = loop
        try:
            narrator(retry_input, Stream(stream, loop))
        except BaseException as error:
            LOG({"event": "provider_raise", "loop": loop, **raised(error)})
            raise
        finally:
            LOCAL.provider = None
        LOG({"event": "provider_return", "loop": loop})
        return None
    return recorded


def persist_recorder(persist: Callable[[], object], loop: int) -> Callable[[], object]:
    def recorded() -> object:
        try:
            result = persist()
        except BaseException as error:
            LOG({"event": "persist", "loop": loop, "raised": raised(error)})
            raise
        if result is not None:
            result = tuple(result)
        LOG({"event": "persist", "loop": loop, "result": PLAIN(result)})
        return result
    return recorded


def hook_recorder(name: str, hook: Callable[..., object], loop: int) -> Callable[..., object]:
    def recorded(*args: object) -> object:
        shown = list(args[:2])
        try:
            result = hook(*args)
        except BaseException as error:
            LOG({"event": "loop_hook", "loop": loop, "name": name, "args": PLAIN(shown),
                 "raised": raised(error)})
            raise
        LOG({"event": "loop_hook", "loop": loop, "name": name, "args": PLAIN(shown)})
        return result
    return recorded


def arguments(method: str, args: tuple[object, ...], kwargs: dict[str, object],
              loop: int) -> tuple[tuple[object, ...], dict[str, object], dict[str, object]]:
    """The call's arguments with its callables recorded, and what is logged of them."""
    args, kwargs = list(args), dict(kwargs)
    shown: dict[str, object] = {}
    if method in {"run", "run_builder", "run_compaction"}:
        index = 2 if method == "run_compaction" else 1
        args[index] = provider_recorder(args[index], loop)  # type: ignore[arg-type]
        if method == "run_builder":
            persist = args[2] if len(args) > 2 else kwargs.pop("persist")
            args = args[:2] + [persist_recorder(persist, loop)]  # type: ignore[arg-type]
        shown["args"] = [PLAIN(value) for position, value in enumerate(args)
                         if position < index]
    elif method == "retry":
        shown["args"] = PLAIN(args)
        if kwargs.get("provider_factory") is not None:
            factory = kwargs["provider_factory"]
            kwargs["provider_factory"] = lambda turn_id: provider_recorder(
                factory(turn_id), loop)  # type: ignore[operator]
        kwargs["narrator"] = narrator_recorder(kwargs["narrator"], loop)  # type: ignore[arg-type]
        control = kwargs.get("control")
        cancel = kwargs.get("cancel")
        shown["kwargs"] = {
            "retry_id": kwargs.get("retry_id"), "interruption_id": kwargs.get("interruption_id"),
            "has_provider_factory": kwargs.get("provider_factory") is not None,
            "has_control": control is not None,
            # The one `cancel` the tests pass is their control's own.
            "cancel_is_control": control is not None and cancel == control.cancel,
        }
        return tuple(args), kwargs, shown
    else:
        shown["args"] = PLAIN(args)
    shown["kwargs"] = PLAIN({key: value for key, value in kwargs.items() if not callable(value)})
    return tuple(args), kwargs, shown


def traced_method(method: str) -> Callable[..., object]:
    original = getattr(CampaignSessionLoop, method)

    def traced(self, *args, **kwargs):  # type: ignore[no-untyped-def]
        loop = getattr(self, "_trace_loop", None)
        if loop is None:
            return original(self, *args, **kwargs)
        with STATE_LOCK:
            probe = RUNNING.get(loop, 0) > 0
            RUNNING[loop] = RUNNING.get(loop, 0) + 1
        call = next(CALLS)
        args, kwargs, shown = arguments(method, args, kwargs, loop)
        LOG({"event": "loop_start", "loop": loop, "call": call, "method": method,
             "probe": probe, "in_provider": probe and window_open(loop), **shown})
        saved = in_provider()
        LOCAL.provider = None
        stack = getattr(LOCAL, "calls", None)
        if stack is None:
            stack = LOCAL.calls = []
        stack.append(call)
        if not probe:
            with STATE_LOCK:
                TOP_LEVEL[loop] = call
        try:
            result = original(self, *args, **kwargs)
        except BaseException as error:
            LOG({"event": "loop_end", "loop": loop, "call": call, "raised": raised(error)})
            raise
        finally:
            stack.pop()
            if not probe:
                with STATE_LOCK:
                    TOP_LEVEL.pop(loop, None)
            LOCAL.provider = saved
            with STATE_LOCK:
                RUNNING[loop] -= 1
        LOG({"event": "loop_end", "loop": loop, "call": call, "result": PLAIN(result)})
        return result
    return traced


def control_recorder(owner: type, name: str) -> None:
    original = getattr(owner, name)

    def recorded(self, *args, **kwargs):  # type: ignore[no-untyped-def]
        with STATE_LOCK:
            loop = INSIDE.get(id(self))
        result = original(self, *args, **kwargs)
        if loop is not None:
            # The loop call this thread runs (a probe's Stop on its own thread), else `None`.
            stack = getattr(LOCAL, "calls", None)
            LOG({"event": "control", "loop": loop, "target": owner.__name__, "op": name,
                 "args": PLAIN(list(args)), "kwargs": PLAIN(kwargs), "result": PLAIN(result),
                 "by": stack[-1] if stack and isinstance(stack[-1], int) else None})
        return result
    setattr(owner, name, recorded)


class LoopUuids:
    """`uuid.uuid4()` for the loop's mechanics: logged while a loop call runs."""

    def __init__(self, source: object) -> None:
        self.source = source

    def __getattr__(self, name: str) -> object:
        return getattr(uuid_module, name)

    def uuid4(self) -> uuid_module.UUID:
        value = self.source.uuid4()  # type: ignore[attr-defined]
        with STATE_LOCK:
            running = [loop for loop, count in RUNNING.items() if count]
            inside = any(INSIDE_LOOPS.get(loop, 0) for loop in running)
        if running and not inside:
            LOG({"event": "loop_uuid", "loop": running[-1], "hex": value.hex})
        return value


def install(log: Callable[[dict[str, object]], None], plain: Callable[..., object],
            uuids: object) -> None:
    global LOG, PLAIN
    LOG, PLAIN = log, plain
    original_init = CampaignSessionLoop.__init__

    def traced_init(self, owner, **hooks):  # type: ignore[no-untyped-def]
        loop = next(NUMBERS)
        hooks = {name: hook_recorder(name, hook, loop) if hook is not None else None
                 for name, hook in hooks.items()}
        LOG({"event": "loop_new", "loop": loop,
             "hooks": sorted(name for name, hook in hooks.items() if hook is not None)})
        original_init(self, LoopOwner(owner, loop), **hooks)
        self._trace_loop = loop
        LOOP_OBJECTS[loop] = self

    CampaignSessionLoop.__init__ = traced_init  # type: ignore[method-assign]
    for method in METHODS:
        setattr(CampaignSessionLoop, method, traced_method(method))
    for name in ("cancel", "set_status_hint", "take_steering", "take_steering_or_close",
                 "wait_for_steering"):
        control_recorder(ProviderControl, name)
    for name in ("update", "observe", "expect_correction"):
        control_recorder(_activity.AttemptProgress, name)
    _stateless_mcp.uuid = LoopUuids(_stateless_mcp.uuid)  # type: ignore[assignment]
    _ = (_session_loop, uuids)
