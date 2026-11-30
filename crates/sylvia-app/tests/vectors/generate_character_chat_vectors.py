"""Write character_chat_vectors.json: `application/character_chat.py` against its saved files.

Run from the repository root with the snapshot's interpreter:

    .venv/Scripts/python.exe -I crates/sylvia-app/tests/vectors/generate_character_chat_vectors.py

Each script runs its steps on a fresh storage root: cards saved with `save_character_profile`,
chats created, opened, listed and sent to, and files written, linked or removed to damage them.
The clock is fixed per step (`_now`), and each send's `generate` is scripted: a reply, a failure,
or a second send to the same chat from inside it (the busy slot). A step records its result or
what it raised (class, code, message, with the storage root written `<ROOT>`), the messages
`generate` was given, and every file left in `character-chats` byte for byte. `pure` holds direct
cases of `persona_prompt`, `clean_reply`, `_substitute` and `validate_model_choice`.

Reference tooling for the port; retired with the Python source.
"""

from __future__ import annotations

import copy
import hashlib
import json
import os
import shutil
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[4]
sys.path.insert(0, str(ROOT / "src"))

from sylvia_gm.application import character_chat as chat  # noqa: E402
from sylvia_gm.application.character_profiles import save_character_profile  # noqa: E402
from sylvia_gm.domain._content_schema_character_profile import EXAMPLE as V1  # noqa: E402
from sylvia_gm.domain._content_schema_character_profile_v2 import EXAMPLE as V2  # noqa: E402
from sylvia_gm.domain.errors import CommandRejected  # noqa: E402

OUTPUT = Path(__file__).with_name("character_chat_vectors.json")
BACKSLASH = chr(92)
CLOCK = {"now": "2026-11-30T00:00:00+00:00"}
chat._now = lambda: CLOCK["now"]  # noqa: SLF001

GREETING_V2 = {**copy.deepcopy(V2), "greetings": {
    "default": "  Hello {{user}}, I am <BOT>. {{ CHAR }} greets {{User}}.  ",
    "alternatives": [], "group_only": []}}
RICH_V2 = {**copy.deepcopy(V2),
           "identity": {"aliases": ["The Lantern", "Archivist"], "pronouns": "she/her"},
           "relationships": [
               {"id": "mentor", "name": "Elian", "relationship": "Former mentor.",
                "description": "Taught {{char}} to read old maps."},
               {"id": "rival", "name": " ", "relationship": "Rival of <user>."}],
           "portrayal": {"scenario": "Meets {{user}} at the archive.", "context": "  ",
                         "guidance": "Speak softly."},
           "dialogue_examples": [{"id": "a", "text": "Vela: Evidence first."},
                                 {"id": "b", "text": "  "}, {"id": "c", "text": "<BOT>: Quiet."}]}
NO_GREETING_V2 = {**copy.deepcopy(V2), "greetings": {"default": "   ", "alternatives": [],
                                                     "group_only": []}}
# `test_a_long_greeting_that_grows_with_the_name_still_reopens`: a greeting past the reply limit
# once the name is filled in, and one past even the stored limit.
LONG_V2 = {**copy.deepcopy(V2), "name": "V" * 160,
           "greetings": {"default": "{{char}} " * 200 + "x" * (65536 - 9 * 200)}}
EXTREME_V2 = {**LONG_V2, "greetings": {"default": "{{char}} " * 7000}}
CARDS = {"v1": V1, "v2": V2, "greeting": GREETING_V2, "rich": RICH_V2, "quiet": NO_GREETING_V2,
         "renamed": {**copy.deepcopy(V1), "name": "Ash"}, "long": LONG_V2, "extreme": EXTREME_V2}
ARGS = {"actor": "x"}


def source(name: str) -> str:
    return json.dumps(CARDS[name], ensure_ascii=False)


def mask(value, base: Path):
    if isinstance(value, str):
        real = str(base)
        for form in (real.replace(BACKSLASH, BACKSLASH * 2), real):
            value = value.replace(form, "<ROOT>")
        return value.replace(BACKSLASH * 2, "/").replace(BACKSLASH, "/")
    if isinstance(value, list):
        return [mask(item, base) for item in value]
    if isinstance(value, dict):
        return {key: mask(item, base) for key, item in value.items()}
    return value


def raised(error: BaseException) -> list:
    return ["error", type(error).__name__, getattr(error, "code", None), str(error)]


def chat_record(value) -> dict:
    return {"chat_id": value.chat_id, "artifact_id": value.artifact_id,
            "content_sha256": value.content_sha256, "character_name": value.character_name,
            "character_summary": value.character_summary, "user_name": value.user_name,
            "provider_id": value.provider_id, "model_id": value.model_id,
            "created_at": value.created_at, "updated_at": value.updated_at,
            "messages": [[m.sequence, m.role, m.text, m.operation] for m in value.messages]}


def files(storage: Path) -> list:
    folder = storage / "character-chats"
    if not folder.is_dir():
        return []
    found = []
    for path in sorted(folder.iterdir(), key=lambda path: path.name):
        if path.is_file() and not path.is_symlink():
            found.append([path.name, path.read_bytes().decode("utf-8", "surrogateescape")])
        else:
            found.append([path.name, None])
    return found


def run_step(base: Path, step: dict, refs: dict) -> dict:
    storage = base / "storage"
    CLOCK["now"] = step.get("now", CLOCK["now"])
    op = step["op"]
    record: dict = {}
    try:
        if op == "save_card":
            profile = save_character_profile(storage, operation_id=step["operation_id"],
                                             source=source(step["card"]).encode("utf-8"))
            refs["cards"].append([profile.artifact_id, profile.content_sha256])
            record["outcome"] = ["ok", profile.artifact_id]
        elif op == "create":
            artifact, digest = refs["cards"][step["card"]] if "card" in step else (
                step["artifact_id"], step["sha"])
            created = chat.create_chat(
                storage, operation_id=step["operation_id"], artifact_id=artifact,
                expected_content_sha256=step.get("sha", digest), provider_id="standin",
                model_id="standin/narrator", user_name=step.get("user_name"))
            if created.chat_id not in refs["chats"]:
                refs["chats"].append(created.chat_id)
            record["outcome"] = ["ok", chat_record(created)]
        elif op == "open":
            chat_id = refs["chats"][step["chat"]] if "chat" in step else step["chat_id"]
            record["outcome"] = ["ok", chat.chat_projection(storage, chat.load_chat(storage, chat_id))]
        elif op == "catalog":
            record["outcome"] = ["ok", chat.chat_catalog(storage)]
        elif op == "send":
            chat_id = refs["chats"][step["chat"]] if "chat" in step else step["chat_id"]
            given = []

            def generate(current, _profile, messages):
                given.append(messages)
                plan = step["generate"]
                if "fail" in plan:
                    raise CommandRejected(plan["fail"], code="character_chat_timeout")
                if "nested" in plan:
                    chat.send_message(storage, chat_id=chat_id, operation_id="nested", text="Again",
                                      expected_message_count=len(current.messages),
                                      generate=lambda *_: "unused")
                return plan["reply"]

            sent = chat.send_message(
                storage, chat_id=chat_id, operation_id=step["operation_id"],
                text=step.get("text"), expected_message_count=step.get("count"), generate=generate)
            record["outcome"] = ["ok", chat_record(sent)]
            record["given"] = given
        elif op == "write":
            path = base / step["path"]
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(step["text"].encode("utf-8"))
        elif op == "mkdir":
            (base / step["path"]).mkdir(parents=True, exist_ok=True)
        elif op == "remove":
            path = base / step["path"]
            shutil.rmtree(path) if path.is_dir() else path.unlink()
        elif op == "remove_card":
            shutil.rmtree(storage / "character-profiles" / refs["cards"][step["card"]][0])
        elif op == "fill":
            folder = storage / "character-chats"
            folder.mkdir(parents=True, exist_ok=True)
            for index in range(step["count"]):
                (folder / f"character-chat-fill-{index:03d}.json").write_bytes(b"{}")
        elif op == "write_chat":
            chat_id = refs["chats"][step["chat"]]
            path = storage / "character-chats" / f"{chat_id}.json"
            # Each change starts from the chat as it was first saved.
            original = refs.setdefault("originals", {}).setdefault(chat_id, path.read_bytes().decode("utf-8"))
            value = json.loads(original)
            for key, item in step.get("set", {}).items():
                target = value
                parts = key.split("/")
                for part in parts[:-1]:
                    target = target[int(part)] if isinstance(target, list) else target[part]
                last = parts[-1]
                if item == "<delete>":
                    del target[last]
                elif isinstance(target, list):
                    target[int(last)] = item
                else:
                    target[last] = item
            if "messages_of" in step:
                value["messages"] = [{"sequence": index + 1, "role": "user" if index % 2 else "character",
                                      "text": "x"} for index in range(step["messages_of"])]
            path.write_bytes(json.dumps(value, ensure_ascii=False, indent=1).encode("utf-8"))
        else:
            raise AssertionError(op)
    except Exception as error:  # noqa: BLE001 - the class is the vector
        record["outcome"] = raised(error)
    record["files"] = files(storage)
    return mask(record, base)


def scripts() -> dict:
    t = lambda n: f"2026-11-30T00:00:{n:02d}+00:00"  # noqa: E731
    long = "word " * 1600  # 8,000 characters
    return {
        "basic": [
            {"op": "catalog"},
            {"op": "save_card", "operation_id": "card-a", "card": "greeting"},
            {"op": "catalog"},
            {"op": "create", "operation_id": "start-1", "card": 0, "user_name": "  Mara  ", "now": t(1)},
            {"op": "create", "operation_id": "start-1", "card": 0, "now": t(2)},
            {"op": "save_card", "operation_id": "card-b", "card": "v1"},
            {"op": "create", "operation_id": "start-1", "card": 1},
            {"op": "open", "chat": 0},
            {"op": "send", "chat": 0, "operation_id": "m1", "text": "  Hi there  ", "count": 1,
             "generate": {"reply": "  Vela: Hello, {{user}}.\u0000  "}, "now": t(3)},
            {"op": "send", "chat": 0, "operation_id": "m1", "text": "Hi there", "count": 1,
             "generate": {"reply": "never"}},
            {"op": "send", "chat": 0, "operation_id": "m2", "text": "Again", "count": 1, "generate": {"reply": "x"}},
            {"op": "send", "chat": 0, "operation_id": "m2", "text": "", "count": 3, "generate": {"reply": "x"}},
            {"op": "send", "chat": 0, "operation_id": "m2", "text": "   ", "count": 3, "generate": {"reply": "x"}},
            {"op": "send", "chat": 0, "operation_id": "m2", "text": "y" * 8001, "count": 3, "generate": {"reply": "x"}},
            {"op": "send", "chat": 0, "operation_id": "m2", "text": "a\u0000b", "count": 3, "generate": {"reply": "x"}},
            {"op": "send", "chat": 0, "operation_id": "m2", "text": 5, "count": 3, "generate": {"reply": "x"}},
            {"op": "send", "chat": 0, "operation_id": "m2", "text": "ok", "count": True, "generate": {"reply": "x"}},
            {"op": "send", "chat": 0, "operation_id": "m2", "text": "ok", "count": 3.0, "generate": {"reply": "x"}},
            {"op": "send", "chat": 0, "operation_id": "m2", "text": "ok", "generate": {"reply": "x"}},
            {"op": "send", "chat": 0, "operation_id": "", "text": "ok", "count": 3, "generate": {"reply": "x"}},
            {"op": "send", "chat": 0, "operation_id": "o" * 201, "text": "ok", "count": 3, "generate": {"reply": "x"}},
            {"op": "send", "chat": 0, "operation_id": "m2", "text": "ok", "count": 3, "generate": {"reply": " \n "}},
            {"op": "send", "chat": 0, "operation_id": "m2", "text": "ok", "count": 3, "generate": {"reply": "Vela:"}},
            {"op": "send", "chat": 0, "operation_id": "m2", "text": "ok", "count": 3,
             "generate": {"reply": "r" * 65537}},
            {"op": "send", "chat": 0, "operation_id": "m2", "text": "ok", "count": 3,
             "generate": {"fail": "The character took too long to reply. Try sending again"}},
            {"op": "send", "chat": 0, "operation_id": "m2", "text": "ok", "count": 3, "generate": {"nested": True}},
            {"op": "send", "chat": 0, "operation_id": "m3", "text": "And {{char}}?", "count": 3,
             "generate": {"reply": "VELA: Here.  Still here."}, "now": t(4)},
            {"op": "send", "chat": 0, "operation_id": "m4", "text": "Longest — ça va ?", "count": 5,
             "generate": {"reply": "r" * 65536}, "now": t(5)},
            {"op": "send", "chat_id": "character-chat-" + "0" * 24, "operation_id": "m9", "text": "ok", "count": 0,
             "generate": {"reply": "x"}},
            {"op": "send", "chat_id": "nope", "operation_id": "m9", "text": "ok", "count": 0, "generate": {"reply": "x"}},
            {"op": "catalog"},
            {"op": "open", "chat": 0},
        ],
        "history": [
            {"op": "save_card", "operation_id": "card-a", "card": "v1"},
            {"op": "create", "operation_id": "start-2", "card": 0, "now": t(1)},
            *[{"op": "send", "chat": 0, "operation_id": f"long-{index}", "text": long, "count": 2 * index,
               "generate": {"reply": "z" * 9000}, "now": t(2 + index)} for index in range(4)],
            {"op": "save_card", "operation_id": "card-g", "card": "greeting"},
            {"op": "create", "operation_id": "start-3", "card": 1, "now": t(9)},
            {"op": "send", "chat": 1, "operation_id": "first", "text": "Hi", "count": 1, "generate": {"reply": "Hello."}},
            *[{"op": "send", "chat": 1, "operation_id": f"big-{index}", "text": long,
               "count": 3 + 2 * index, "generate": {"reply": "q" * 9000}} for index in range(3)],
            {"op": "catalog"},
        ],
        "create_refusals": [
            {"op": "save_card", "operation_id": "card-a", "card": "rich"},
            {"op": "create", "operation_id": "", "card": 0},
            {"op": "create", "operation_id": "s" * 201, "card": 0},
            {"op": "create", "operation_id": "s" * 200, "card": 0, "user_name": ""},
            {"op": "create", "operation_id": "u1", "card": 0, "user_name": "   "},
            {"op": "create", "operation_id": "u1", "card": 0, "user_name": "n" * 61},
            {"op": "create", "operation_id": "u1", "card": 0, "user_name": " " + "n" * 60 + " "},
            {"op": "create", "operation_id": "u1", "card": 0, "user_name": "a\u0001b"},
            {"op": "create", "operation_id": "u1", "card": 0, "user_name": "a\tb"},
            {"op": "create", "operation_id": "u2", "artifact_id": "character-profile-bad", "sha": "0" * 64},
            {"op": "create", "operation_id": "u2", "card": 0, "sha": "0" * 64},
            {"op": "fill", "count": 255},
            {"op": "create", "operation_id": "u3", "card": 0, "now": t(5)},
            {"op": "create", "operation_id": "u4", "card": 0},
            {"op": "catalog"},
        ],
        "card_lifecycle": [
            {"op": "save_card", "operation_id": "card-a", "card": "quiet"},
            {"op": "create", "operation_id": "start-4", "card": 0, "user_name": "Ren", "now": t(1)},
            {"op": "remove_card", "card": 0},
            {"op": "open", "chat": 0},
            {"op": "send", "chat": 0, "operation_id": "m1", "text": "Hello?", "count": 0, "generate": {"reply": "x"}},
            {"op": "catalog"},
            {"op": "save_card", "operation_id": "card-again", "card": "quiet"},
            {"op": "open", "chat": 0},
            {"op": "send", "chat": 0, "operation_id": "m1", "text": "Hello?", "count": 0,
             "generate": {"reply": "Hello, Ren."}, "now": t(2)},
            {"op": "write_chat", "chat": 0, "messages_of": 999},
            {"op": "send", "chat": 0, "operation_id": "m2", "text": "More", "count": 999, "generate": {"reply": "x"}},
            {"op": "write_chat", "chat": 0, "messages_of": 998},
            {"op": "send", "chat": 0, "operation_id": "m2", "text": "More", "count": 998,
             "generate": {"reply": "Last."}, "now": t(3)},
        ],
        # `test_unsaveable_text_is_refused_or_cleaned_so_every_chat_reopens` and the long greetings.
        "unsaveable": [
            {"op": "save_card", "operation_id": "card-a", "card": "v2"},
            {"op": "create", "operation_id": "plain", "card": 0, "now": t(1)},
            {"op": "send", "chat": 0, "operation_id": "bad", "text": "Hi\u0000there", "count": 1,
             "generate": {"reply": "x"}},
            {"op": "send", "chat": 0, "operation_id": "ok", "text": "Hello", "count": 1,
             "generate": {"reply": "Fine\u0000 thanks"}, "now": t(2)},
            {"op": "open", "chat": 0},
            {"op": "save_card", "operation_id": "card-long", "card": "long"},
            {"op": "create", "operation_id": "long", "card": 1, "now": t(3)},
            {"op": "open", "chat": 1},
            {"op": "catalog"},
            {"op": "save_card", "operation_id": "card-extreme", "card": "extreme"},
            {"op": "create", "operation_id": "extreme", "card": 2, "now": t(4)},
            {"op": "catalog"},
        ],
        "damaged": [
            {"op": "save_card", "operation_id": "card-a", "card": "greeting"},
            {"op": "create", "operation_id": "d1", "card": 0, "now": t(1)},
            {"op": "create", "operation_id": "d2", "card": 0, "now": t(2)},
            *[step for change in [
                {"format_version": True}, {"format_version": 1.0}, {"format_version": 2}, {"format_id": "x"},
                {"extra": 1}, {"user_name": "<delete>"}, {"chat_id": "character-chat-zz"},
                {"character/artifact_id": "bad"}, {"character/content_sha256": "A" * 64}, {"character/extra": 1},
                {"character/name": "n" * 161}, {"character/name": "é" * 160}, {"character/name": " "}, {"character/summary": ""},
                {"character/summary": "s" * 501}, {"messages/0/sequence": True}, {"messages/0/sequence": 1.0},
                {"messages/0/sequence": 2}, {"messages/0/role": "narrator"}, {"messages/0/role": ["user"]},
                {"messages/0/operation": "x"}, {"messages/0/operation": None}, {"messages/0/text": "a\u0000"},
                {"messages/0/extra": 1}, {"user_name": "n" * 61}, {"provider_id": " "}, {"created_at": 5},
            ] for step in (
                {"op": "write_chat", "chat": 1, "set": change},
                {"op": "open", "chat": 1},
                {"op": "catalog"},
            )],
            {"op": "write", "path": "storage/character-chats/character-chat-" + "1" * 24 + ".json", "text": "{"},
            {"op": "write", "path": "storage/character-chats/character-chat-" + "2" * 24 + ".json",
             "text": "﻿{}"},
            {"op": "write", "path": "storage/character-chats/character-chat-" + "3" * 24 + ".json", "text": "[]"},
            {"op": "write", "path": "storage/character-chats/character-chat-notes.json", "text": "{}"},
            {"op": "mkdir", "path": "storage/character-chats/character-chat-" + "4" * 24 + ".json"},
            {"op": "catalog"},
            {"op": "open", "chat_id": "character-chat-" + "1" * 24},
            {"op": "open", "chat_id": "character-chat-" + "4" * 24},
            {"op": "remove", "path": "storage/character-chats"},
            {"op": "write", "path": "storage/character-chats", "text": "not a folder"},
            {"op": "catalog"},
            {"op": "open", "chat_id": "character-chat-" + "1" * 24},
            {"op": "create", "operation_id": "d3", "card": 0},
        ],
    }


def pure() -> dict:
    profiles = {name: CARDS[name] for name in ("v1", "v2", "greeting", "rich", "quiet", "renamed")}
    persona = [{"profile": profile, "user_name": user, "prompt": chat.persona_prompt(profile, user_name=user)}
               for profile in profiles.values() for user in ("You", "Mara {{char}}")]
    clean = [[text, name, chat.clean_reply(text, character_name=name)] for text, name in [
        ("Vela: hi", "Vela"), ("vela:hi", "Vela"), ("  VELA:   hi  ", "Vela"), ("Velan: hi", "Vela"),
        ("Straße: x", "STRASSE"), ("STRASSE: x", "Straße"), ("a\u0000b", "Vela"), ("Vela:", "Vela"), ("", "Vela"),
        ("Ash: Ash: twice", "Ash")]]
    substitute = [[text, chat._substitute(text, character="Vela", user="Mara")]  # noqa: SLF001
                  for text in ["{{char}} and {{user}}", "{{ Char }} <bot> <USER> <User>", "{{chars}} {{ user}}",
                               "{{\tchar\n}}", "<BOT><BOT>", "{char} <char>", "no macros", "{{uſer}}"]]
    choices = [{"provider_id": "a", "model_id": "m"}, {"provider_id": "b", "model_id": "n", "extra": 1},
               {"provider_id": 1, "model_id": "m"}]
    models = []
    for provider_id, model_id in [("a", "m"), ("b", "n"), ("a", "n"), ("1", "m"), ("c", "z")]:
        try:
            models.append([provider_id, model_id, ["ok", list(chat.validate_model_choice(choices, provider_id, model_id))]])
        except Exception as error:  # noqa: BLE001
            models.append([provider_id, model_id, raised(error)])
    return {"persona": persona, "clean": clean, "substitute": substitute, "choices": choices, "models": models}


def main() -> None:
    results = {}
    for name, steps in scripts().items():
        with tempfile.TemporaryDirectory(prefix="character-chat-") as folder:
            base = Path(folder)
            CLOCK["now"] = "2026-11-30T00:00:00+00:00"
            refs = {"cards": [], "chats": []}
            results[name] = [{"step": step, **run_step(base, step, refs)} for step in steps]
    data = {"cards": {name: source(name) for name in CARDS}, "scripts": results, "pure": pure()}
    text = json.dumps(data, ensure_ascii=False, indent=1) + "\n"
    OUTPUT.write_bytes(text.encode("utf-8"))
    print(f"wrote {OUTPUT.name}: {sum(len(steps) for steps in results.values())} steps, {len(text)} bytes")


if __name__ == "__main__":
    main()
