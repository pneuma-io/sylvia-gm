"""Write loop_refusal_vectors.json: `CampaignSessionLoop` when its started hook refuses (#537).

Run from the repository root with the snapshot's interpreter:

    .venv/Scripts/python.exe -I crates/sylvia-agent/tests/vectors/generate_loop_refusal_vectors.py

The supervisor's lease tracking can refuse new work after the loop has admitted it: an update
reserving the owner (`update_in_progress`) or owner shutdown (`command_rejected`), as
`LocalAuthorityOwner.track_narration_attempt` and `track_provider_work` raise them. Python's
`CampaignSessionLoop` is run over a small owner that keeps the session's messages, answers the
loop's reads and logs every call with its answer. Each case starts one run at one of the four
sites (a narration turn, a Retry, Builder work and compaction) with a started hook that raises
the refusal. It records the owner calls, the lifecycle hook calls and what the run raised.
The activity clock is fixed, so the saved terminals' timing is the same on every run.
Reference tooling only; retired with the Python source.
"""

from __future__ import annotations

import contextlib
import dataclasses
import enum
import json
import sys
from collections.abc import Mapping
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[3]
sys.path.insert(0, str(ROOT / "src"))

from sylvia_gm.agent import _activity  # noqa: E402
from sylvia_gm.agent._session_loop import CampaignSessionLoop, SessionRunRequest  # noqa: E402
from sylvia_gm.domain.authority import (  # noqa: E402
    CampaignSnapshot,
    CanonicalEvent,
    CanonicalEventType,
    CanonicalReplay,
    EventVisibility,
    LifecycleState,
    NarrationInterruption,
    PackageLock,
    WriterRole,
)
from sylvia_gm.domain.errors import CommandRejected  # noqa: E402
from sylvia_gm.domain.session import (  # noqa: E402
    BUILDER_SKILLS,
    SessionContext,
    SessionMessage,
    SessionMessageKind,
    SessionRecord,
)

OUTPUT = HERE / "loop_refusal_vectors.json"

# A fixed activity clock: every saved `activity_timing` reads 0 ms.
_activity.AttemptProgress.__init__.__defaults__ = (lambda: 100.0,)

SESSION = "session-1"
CAMPAIGN = "campaign-1"


def plain(value: object) -> object:
    if isinstance(value, enum.Enum):
        return value.value
    if dataclasses.is_dataclass(value) and not isinstance(value, type):
        return {f.name: plain(getattr(value, f.name)) for f in dataclasses.fields(value)}
    if isinstance(value, Mapping):
        return {str(key): plain(item) for key, item in value.items()}
    if isinstance(value, (list, tuple)):
        return [plain(item) for item in value]
    if not isinstance(value, (str, bytes)) and hasattr(value, "__iter__"):
        return [plain(item) for item in value]
    return value


# The two refusals the supervisor raises, by site kind.
REFUSALS = {
    "update": {
        "narration": ("Update preparation blocks narration-work admission", "update_in_progress"),
        "provider": ("Update preparation blocks provider-work admission", "update_in_progress"),
    },
    "shutdown": {
        "narration": ("Owner shutdown blocks narration-work admission", "command_rejected"),
        "provider": ("Owner shutdown blocks provider-work admission", "command_rejected"),
    },
}

EVENT = CanonicalEvent(
    sequence=4, event_type=CanonicalEventType.TALK, turn_id="turn-0", action_id=None,
    safe_payload={"text": "Earlier."}, visibility=EventVisibility.PLAYER_SAFE,
)
NEW_EVENT = CanonicalEvent(
    sequence=5, event_type=CanonicalEventType.TALK, turn_id="turn-1", action_id=None,
    safe_payload={"text": "Committed."}, visibility=EventVisibility.PLAYER_SAFE,
)


class Owner:
    """Keeps one session's messages, answers the loop's reads and logs each call."""

    def __init__(self, role: WriterRole, messages: tuple[SessionMessage, ...] = (),
                 retryable: NarrationInterruption | None = None) -> None:
        skill = sorted(BUILDER_SKILLS)[0] if role is WriterRole.BUILDER else None
        self.session = SessionRecord(session_id=SESSION, campaign_id=CAMPAIGN, role=role,
                                     provider_id="provider-1", model_id="model-1",
                                     selected_skill=skill)
        self.messages = list(messages)
        self.retryable = retryable
        self.calls: list[dict[str, object]] = []

    def log(self, name: str, args: list[object], result: object) -> object:
        self.calls.append({"event": "call", "name": name, "args": plain(args), "kwargs": {},
                           "result": plain(result)})
        return result

    def context(self) -> SessionContext:
        return SessionContext(session=self.session, messages=tuple(self.messages))

    def interruption(self, attempt_id: str) -> NarrationInterruption:
        return NarrationInterruption(
            campaign_id=CAMPAIGN, interruption_id=f"interruption-{attempt_id}", turn_id="turn-1",
            last_action_id=None, failed_attempt_id=attempt_id, retryable=True,
        )

    @contextlib.contextmanager
    def agent_session_work(self, session_id: str):  # type: ignore[no-untyped-def]
        yield self.log("agent_session_work", [session_id], self.context())

    @contextlib.contextmanager
    def builder_session_work(self, session_id: str):  # type: ignore[no-untyped-def]
        yield self.log("builder_session_work", [session_id], self.context())

    def session_context(self, session_id: str) -> SessionContext:
        return self.log("session_context", [session_id], self.context())  # type: ignore[return-value]

    def snapshot(self, campaign_id: str) -> CampaignSnapshot:
        snapshot = CampaignSnapshot(
            campaign_id=CAMPAIGN, display_name="Campaign", lifecycle=LifecycleState.ACTIVE,
            writer=WriterRole.DM, revision=3, package_lock=PackageLock(()), state={},
            participants=(), actions=(), events=(EVENT,), mutations=(), consequences=(),
        )
        return self.log("snapshot", [campaign_id], snapshot)  # type: ignore[return-value]

    def unresolved_session_interruption(self, context: SessionContext) -> object:
        # Logged by its session and message count: the context itself was just answered.
        return self.log("unresolved_session_interruption",
                        [context.session.session_id, len(context.messages)], None)

    def append_agent_message(self, *, session_id: str, message_id: str,
                             kind: SessionMessageKind, content: object) -> SessionMessage:
        message = SessionMessage(session_id=session_id, sequence=len(self.messages) + 1,
                                 message_id=message_id, kind=kind, content=content)
        self.messages.append(message)
        return self.log("append_agent_message", [session_id, message_id, kind, content],
                        message)  # type: ignore[return-value]

    def start_narration_attempt(self, *, campaign_id: str, attempt_id: str, turn_id: str,
                                cancel: object, last_action_id: str | None,
                                interruption_id: str | None) -> None:
        assert callable(cancel)
        self.log("start_narration_attempt",
                 [campaign_id, attempt_id, turn_id, last_action_id, interruption_id], None)

    def interrupt_narration(self, campaign_id: str, attempt_id: str) -> NarrationInterruption:
        return self.log("interrupt_narration", [campaign_id, attempt_id],
                        self.interruption(attempt_id))  # type: ignore[return-value]

    def finish_private_provider_attempt(self, session_id: str, attempt_id: str, *,
                                        completed: bool) -> None:
        self.log("finish_private_provider_attempt", [session_id, attempt_id, completed], None)

    def canonical_replay(self, campaign_id: str, *, acknowledged_sequence: int) -> CanonicalReplay:
        replay = CanonicalReplay(canonical=(NEW_EVENT,), provisional=(), high_water=5)
        return self.log("canonical_replay", [campaign_id, acknowledged_sequence],
                        replay)  # type: ignore[return-value]

    def append_session_canonical_references(self, session_id: str, events: object) -> list[object]:
        return self.log("append_session_canonical_references", [session_id, events], [])  # type: ignore[return-value]

    def narration_interruption(self, campaign_id: str, interruption_id: str) -> NarrationInterruption:
        found = self.interruption("attempt-0")
        assert found.interruption_id == interruption_id
        return self.log("narration_interruption", [campaign_id, interruption_id],
                        found)  # type: ignore[return-value]

    def manual_retry(self, *, campaign_id: str, interruption_id: str, retry_id: str,
                     narrator: object, cancel: object, on_attempt_started: object) -> object:
        # The real owner starts the Retry's attempt, then calls the loop's admission; its
        # refusal ends the Retry before the narrator runs.
        assert callable(narrator) and callable(cancel)
        self.log("manual_retry", [campaign_id, interruption_id, retry_id], None)
        on_attempt_started()  # type: ignore[operator]
        raise AssertionError("the started hook refuses")

    def retryable_interruption(self, campaign_id: str, *, failed_attempt_id: str) -> object:
        return self.log("retryable_interruption", [campaign_id, failed_attempt_id],
                        self.retryable)


class Hooks:
    """The four lifecycle hooks; the started one named by `refusing` raises the refusal."""

    def __init__(self, refusing: str, refusal: tuple[str, str]) -> None:
        self.refusing = refusing
        self.refusal = refusal
        self.calls: list[list[object]] = []

    def started(self, name: str):  # type: ignore[no-untyped-def]
        def hook(campaign_id: str, attempt_id: str, cancel: object) -> None:
            assert callable(cancel)
            self.calls.append([name, campaign_id, attempt_id])
            if name == self.refusing:
                message, code = self.refusal
                raise CommandRejected(message, code=code)
        return hook

    def finished(self, name: str):  # type: ignore[no-untyped-def]
        def hook(campaign_id: str, attempt_id: str) -> None:
            self.calls.append([name, campaign_id, attempt_id])
        return hook

    def loop(self, owner: Owner) -> CampaignSessionLoop:
        return CampaignSessionLoop(
            owner,  # type: ignore[arg-type]
            on_narration_started=self.started("narration_started"),
            on_narration_finished=self.finished("narration_finished"),
            on_provider_work_started=self.started("provider_work_started"),
            on_provider_work_finished=self.finished("provider_work_finished"),
        )


def provider(_provider_input):  # type: ignore[no-untyped-def]
    raise AssertionError("the started hook refuses before the provider runs")


def narrator(_retry_input, _stream):  # type: ignore[no-untyped-def]
    raise AssertionError("the started hook refuses before the narrator runs")


def persist():  # type: ignore[no-untyped-def]
    raise AssertionError("refused Builder work persists nothing")


EARLIER = (
    SessionMessage(session_id=SESSION, sequence=1, message_id="message-0",
                   kind=SessionMessageKind.USER,
                   content={"text": "Open the door", "canonical_start_sequence": 3,
                            "input_id": "attempt-0", "attempt_id": "attempt-0",
                            "turn_id": "turn-1", "input_kind": "user"}),
    SessionMessage(session_id=SESSION, sequence=2, message_id="terminal-attempt-0",
                   kind=SessionMessageKind.EVIDENCE,
                   content={"kind": "session_attempt_terminal", "input_id": "attempt-0",
                            "attempt_id": "attempt-0", "message_id": "message-0",
                            "turn_id": "turn-1", "status": "interrupted",
                            "failure_category": "provider_unavailable", "activity_timing": {},
                            "recovery_kind": "uncommitted_player_action",
                            "committed_action_id": None, "retryable": True}),
)


def run_case(site: str, refusal_name: str) -> dict[str, object]:
    kind = "narration" if site in {"narration", "retry", "retry_no_interruption"} else "provider"
    refusal = REFUSALS[refusal_name][kind]
    refusing = "narration_started" if kind == "narration" else "provider_work_started"
    hooks = Hooks(refusing, refusal)
    request = SessionRunRequest(session_id=SESSION, turn_id="turn-1", attempt_id="attempt-1",
                                message_id="message-1", user_text="Look around")
    if site == "narration":
        owner = Owner(WriterRole.DM)
        call = lambda: hooks.loop(owner).run(request, provider)  # noqa: E731
    elif site in {"retry", "retry_no_interruption"}:
        retryable = None if site == "retry_no_interruption" else NarrationInterruption(
            campaign_id=CAMPAIGN, interruption_id="interruption-retry-1", turn_id="turn-1",
            last_action_id=None, failed_attempt_id="retry-1", retryable=True,
        )
        owner = Owner(WriterRole.DM, EARLIER, retryable)
        call = lambda: hooks.loop(owner).retry(  # noqa: E731
            SESSION, retry_id="retry-1", narrator=narrator,
            interruption_id="interruption-attempt-0",
        )
    elif site == "builder":
        owner = Owner(WriterRole.BUILDER)
        call = lambda: hooks.loop(owner).run_builder(request, provider, persist)  # noqa: E731
    elif site == "compaction":
        owner = Owner(WriterRole.DM)
        call = lambda: hooks.loop(owner).run_compaction(SESSION, "compact-1", provider)  # noqa: E731
    else:
        raise AssertionError(site)
    try:
        result = call()
    except CommandRejected as error:
        raised = {"class": type(error).__name__, "message": str(error), "code": error.code}
    else:
        raise AssertionError(f"{site} completed: {result!r}")
    return {"name": f"{site}_{refusal_name}", "site": site, "refusal": refusal_name,
            "refusing_hook": refusing, "refusal_message": refusal[0], "refusal_code": refusal[1],
            "calls": owner.calls, "hooks": hooks.calls, "raised": raised}


def main() -> None:
    cases = [run_case(site, refusal)
             for site in ["narration", "retry", "retry_no_interruption", "builder", "compaction"]
             for refusal in ["update", "shutdown"]]
    text = json.dumps({"cases": cases}, ensure_ascii=False, indent=1, allow_nan=False) + "\n"
    OUTPUT.write_bytes(text.encode("utf-8"))
    print(len(cases), "cases")
    for case in cases:
        print(" ", case["name"], "|", [call["name"] for call in case["calls"]], "|",
              case["hooks"], "|", case["raised"]["code"])


if __name__ == "__main__":
    main()
