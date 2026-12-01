"""The release journeys (`tests/test_fc_*.py`) as owner sessions on the stand-in model.

Run with the snapshot's interpreter, from the repository root:

    .venv/Scripts/python.exe -B -I crates/sylvia-compare/fixtures/fc-journeys/generate.py

Each session starts a campaign as `_start_campaign` does, through the desktop's own commands: New
Campaign, the Interview answers, New Character in the Character Builder (the stand-in publishes
`_character_reply`'s Fighter through a `[call:publish_participant_artifact ...]` marker, its
arguments taken from the test itself), the participants, Ready to Begin and Begin. The journeys'
GM turns then script the same tool calls the tests' providers make, as `[call:...]` markers.

It also writes `srd-lite-inspection`, the bundled SRD Lite candidate's complete inspection
(`tests/test_package_inspector_runtime.py`), which no other session reads.

- `fc-campaign-progress-finish`, `fc-campaign-progress-continue`
  (`test_normal_two_act_campaign_completes_and_preserves_the_players_choice`): "The Long Way
  Round" through both acts, the ending refused before the escort, the act markers, the open-world
  ending and the player's choice. The choice turn's reply cannot be scripted (an ending choice
  admits no other input), so where the test's provider answers out of character, the stand-in's
  narration is refused after the ending; the choice is kept either way.

Python's combat journeys choose tools by the turn order, which follows initiative; initiative is
seeded from each action's random identity, so it differs between runs and a fixed sequence of
markers cannot follow it. `fc-campaign-journey` and `fc-party-combat` keep to what does not
depend on the order. The combat sessions play the fights with fixed identities instead: their
`env` sets SYLVIA_GM_FIXED_IDS, so check.sh runs Python's owner through
`fixtures/fixed-ids/owner.py` and the Rust owner built with `fixed-ids`, and each seed's
initiative order is known, so the markers follow it:

- `fc-combat-attack` and `fc-combat-dodge` (the `dodge` case): Dera Flint wins initiative in the
  first, the player in the second.
- `fc-combat-end-clears-dodge` (the `end-clears-dodge` case).
- `fc-party-turn-order` (`test_normal_party_combat_retains_all_actors_attacks_recovery_and_ending`
  without the early surge): the whole group fight through its stop and Second Wind.

Reference tooling only.
"""

from __future__ import annotations

import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[4]
sys.path.insert(0, str(ROOT / "src"))
sys.path.insert(0, str(ROOT))

from tests.test_fc_campaign_journey import SRD, _character_reply, _practice_scene  # noqa: E402
from tests.test_fc_campaign_progress import _read_act, _write  # noqa: E402

SESSIONS = ROOT / "crates" / "sylvia-compare" / "sessions"
SETTING = "pneuma.severed-lands"

# The stand-in sessions' common rules (`srd-mechanics-turn`'s): times, run identities, the
# protected credential, diagnostics, the client's own headers, and the dice.
RULES: dict[str, object] = {
    "ignore_keys": ["elapsed_ms", "quiet_ms", "rows/payload_hash", "activity_timing/revision"],
    "alias": [
        {"name": "inference", "pattern": "inference-[0-9a-f]{32}", "keys": ["message_id", "inference_id"]},
        {"name": "action", "pattern": "action-[0-9a-f]{32}", "keys": ["action_id", "message_id", "content"]},
        {"name": "provider-call", "pattern": "provider-[0-9a-f]{32}", "keys": ["idempotency_key"]},
        {"name": "provider-response", "pattern": "provider-response-[0-9a-f]{32}", "keys": ["provider_response_id"]},
        {"name": "interruption",
         "pattern": "^interruption-[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$",
         "keys": ["interruption_id", "redirect_interruption_id"]},
    ],
    "scrub": [{"pattern": "data: [A-Za-z0-9+/=]{40,}", "with": "data: <protected credential>"}],
    "volatile_files": ["^diagnostics/"],
    "ignore_headers_row_8": ["User-Agent", "Accept-Encoding", "Connection", "X-Stainless-*"],
    "header_name_case_row_40": True,
}


def marker(suffix: str, arguments: dict[str, object] | str) -> str:
    text = arguments if isinstance(arguments, str) else json.dumps(arguments)
    return f"[call:{suffix} {text}]"


def turn_input(attempt: str, text: str, **changes: object) -> dict[str, object]:
    params: dict[str, object] = {
        "session_id": "${session_id}", "turn_id": "${turn_id}", "attempt_id": attempt, "message_id": attempt,
        "user_text": text, "ooc_text": None, "allow_public_web": False, "builder_start": False,
        "player_action_id": None, "automatic_response": False, "redirect_interruption_id": None,
        "campaign_ending_choice": None,
    }
    params.update(changes)
    return {"method": "submit_session_input", "timeout_s": 600, "params": params}


def start(prefix: str, plan_id: str, *, with_companion: bool = False) -> list[dict[str, object]]:
    """`_start_campaign(database, plan_id, with_companion=...)`: a new Player Character, and with a
    companion a second character, each built in the Character Builder."""
    companions: list[object] = ["${companion_id}"] if with_companion else []
    advance = []
    for revision, (step, value) in enumerate((
        ("ruleset", {"candidate_id": SRD}),
        ("setting", {"setting_id": SETTING}),
        ("plan", {"plan_id": plan_id}),
        ("name", {"display_name": "Combat journey"}),
    )):
        advance.append({"method": "advance_guided_campaign_draft", "expect_ok": True, "params": {
            "operation_id": f"{prefix}-{step}", "campaign_id": "${campaign_id}",
            "builder_session_id": "${interview_id}", "expected_construction_revision": revision,
            "current_step": step, "visible_answer": step, "answer": value}})
    character = _character_reply(level=2).tool_calls[0].arguments
    later = []
    for revision, (step, value) in enumerate((
        ("participants", {"archetype_id": "${archetype_id}", "companion_ids": companions}),
        ("boundaries_preferences", {"boundaries": "", "preferences": ""}),
        ("specific_requests", {"no_additional_requests": True, "requests": ""}),
    ), start=4):
        later.append({"method": "advance_guided_campaign_draft", "expect_ok": True, "params": {
            "operation_id": f"{prefix}-{step}", "campaign_id": "${campaign_id}",
            "builder_session_id": "${interview_id}", "expected_construction_revision": revision,
            "current_step": step, "visible_answer": step, "answer": value}})
    return [
        {"method": "save_provider_settings", "expect_ok": True, "params": {
            "provider_id": "standin", "preset_id": "custom", "display_name": "Stand-in",
            "base_url": "${standin_url}", "credential": "${standin_key}", "model_id": "${standin_model}",
            "model_name": "Stand-in Narrator", "context_window": 4000000, "configured_context_window": 1000000,
            "max_output_tokens": 4096, "transport": "chat_completions"}},
        {"method": "model_choices", "expect_ok": True,
         "save": {"provider_id": "/result/0/provider_id", "model_id": "/result/0/model_id"}},
        {"method": "create_guided_campaign_draft", "expect_ok": True, "params": {
            "operation_id": f"{prefix}-new", "display_name": "Combat journey",
            "provider_id": "${provider_id}", "model_id": "${model_id}"},
         "save": {"campaign_id": "/result/campaign_id", "interview_id": "/result/builder_session_id"}},
        *advance,
        {"method": "campaign_party_options", "expect_ok": True, "params": {
            "ruleset_selection": SRD, "setting_id": SETTING, "plan_id": plan_id}},
        {"method": "start_guided_creation_subflow", "expect_ok": True, "params": {
            "operation_id": f"{prefix}-character", "campaign_id": "${campaign_id}",
            "parent_session_id": "${interview_id}", "expected_construction_revision": 4,
            "purpose": "player_character", "visible_answer": "New Character"},
         "save": {"character_session_id": "/result/child_session_id"}},
        {"method": "submit_session_input", "timeout_s": 600, "params": {
            "session_id": "${character_session_id}", "attempt_id": f"{prefix}-build",
            "message_id": f"{prefix}-build",
            "user_text": "Save the level-2 Fighter. " + marker("publish_participant_artifact", character)},
         # The published character's identity, from its tool result, as the test reads it.
         "save": {"archetype_id": "/result/messages/0/content/result/id"}},
        *(companion_build(prefix) if with_companion else []),
        {"method": "campaign_party_options", "expect_ok": True, "params": {
            "ruleset_selection": SRD, "setting_id": SETTING, "plan_id": plan_id}},
        *later,
        {"method": "start_guided_campaign", "expect_ok": True, "timeout_s": 600, "params": {
            "operation_id": f"{prefix}-ready", "campaign_id": "${campaign_id}",
            "builder_session_id": "${interview_id}", "display_name": "Combat journey",
            "candidate_id": SRD, "setting_id": SETTING, "plan_id": plan_id,
            "player_character_id": "${archetype_id}", "companion_ids": companions, "premise": "",
            "construction_intent": {"boundaries": "", "preferences": "", "specific_requests": "",
                                    "contributions": {}}}},
        {"method": "finalize_campaign_construction", "expect_ok": True, "timeout_s": 600, "params": {
            "campaign_id": "${campaign_id}", "dm_provider_id": "${provider_id}", "dm_model_id": "${model_id}",
            "model_guidance_override": True},
         "save": {"session_id": "/result/handoff/dm_session_id", "turn_id": "/result/dm_turn_id"}},
    ]


def companion_build(prefix: str) -> list[dict[str, object]]:
    """The companion's New Character: `_character_reply("Journey Companion", level=2)`."""
    companion = _character_reply("Journey Companion", level=2).tool_calls[0].arguments
    return [
        {"method": "start_guided_creation_subflow", "expect_ok": True, "params": {
            "operation_id": f"{prefix}-companion", "campaign_id": "${campaign_id}",
            "parent_session_id": "${interview_id}", "expected_construction_revision": 4,
            "purpose": "companion", "visible_answer": "New Companion"},
         "save": {"companion_session_id": "/result/child_session_id"}},
        {"method": "submit_session_input", "timeout_s": 600, "params": {
            "session_id": "${companion_session_id}", "attempt_id": f"{prefix}-build-companion",
            "message_id": f"{prefix}-build-companion",
            "user_text": "Save the level-2 companion. " + marker("publish_participant_artifact", companion)},
         "save": {"companion_id": "/result/messages/0/content/result/id"}},
    ]


def reads() -> list[dict[str, object]]:
    return [
        {"method": "session_history_page", "params": {"session_id": "${session_id}", "before_sequence": None,
                                                      "limit": 50}},
        {"method": "display_snapshot", "params": {"campaign_id": "${campaign_id}"}},
    ]


def progress(choice: str) -> dict[str, object]:
    """`test_normal_two_act_campaign_completes_and_preserves_the_players_choice`."""
    steps = start("progress", "the-long-way-round")
    rescue = (
        "Dev and Oss are safe beyond the wayhouse; Ina's escape is confirmed. The crew has "
        "the medicine and marker kit. Oss needs a litter. Keth accepted the iron settlement "
        "and withdrew. On safe ground the crew chooses the ridge route with the rescued cargo."
    )
    closing = (
        "The escort reaches the clinic with Dev, Oss and the medicine. The Guild receives "
        "the wagon-loss report and pays the earned fee; the clinic arranges shelter and care. "
        "Keth's settled bargain remains true. The crew thanks the player and the journey ends."
    )
    plays = [
        [_read_act(2), _write("The escort has not happened yet.", resolved=("ending:adventure-settled",)),
         _write("The rescue and escort still need to be played.", act=1)],
        [_read_act(1), _write(rescue, resolved=("objective-1", "act-1"), act=1)],
        [_read_act(2), _write("The escort enters the ridge road with Oss on his litter.", act=2)],
        [_write("The escort is still on the road.", resolved=("ending:adventure-settled",)),
         _write("The clinic has not yet received the crew.", act=2)],
        [_read_act(2), _write(closing, resolved=("objective-2", "act-2", "ending:adventure-settled"), act=2)],
    ]
    for number, calls in enumerate(plays, start=1):
        text = "Continue the selected scene. " + " ".join(marker(suffix, arguments) for suffix, arguments in calls)
        steps.append(turn_input(f"progress-message-{number}", text))
        steps.append({"method": "campaign_index", "expect_ok": True, "save": {"turn_id": "/result/0/turn_id"}})
        steps.extend(reads())
    # The ending button sends only the choice ("Ending choices require an idle GM ending without
    # other input"), so no marker can script the reply: the stand-in's ordinary narration is
    # refused after the ending, as either owner must refuse it, and the choice is kept.
    steps.append(turn_input("progress-message-6", "", campaign_ending_choice={
        "ending_id": "adventure-settled", "choice": choice}))
    steps.extend(reads())
    steps.append({"method": "shutdown"})
    return {
        "name": f"fc-campaign-progress-{choice}",
        "description": ("test_fc_campaign_progress on the stand-in model: The Long Way Round started through the "
                        "Interview and the Character Builder, both acts played with the test's own reads and "
                        f"Campaign File writes, the premature ending refused, and the ending's `{choice}` choice."),
        "standin": True,
        "summarise_tables": ["^package_", "^packages$"],
        "steps": steps,
        "rules": RULES,
    }


DERA = {
    "creature_id": "dera-flint", "name": "Dera Flint",
    "source": "The Sparring Debt: Dera Flint's authored sparring statistics.",
    "armor_class": 13, "hit_points": 10, "speed": 30, "initiative_modifier": 1, "size_rank": 2,
}


def journey() -> dict[str, object]:
    """`test_normal_sparring_debt_can_admit_its_opponent_and_start_combat`, up to the opponent's
    admission: Dera Flint prepared from her authored statistics through the GM's own tool, then the
    Campaign File settled. The encounter start is left out: initiative is seeded from each action's
    random identity, so the order, the phase and the order of the saved rows differ between two
    runs of the Python owner."""
    steps = start("journey", "the-sparring-debt")
    text = "I accept Dera's friendly bout. Bring her to the practice ring. "
    calls = [
        marker("prepare_srd_creature", DERA),
        marker("update_campaign_file", {
            "state_change": "unchanged", "state_change_summary": "No narrative state changes.",
            "revised_player_facing_response": [{"kind": "narration",
                                                "text": "Dera Flint steps into the practice ring."}]}),
    ]
    steps.append(turn_input("journey-combat", text + " ".join(calls)))
    steps.append({"method": "snapshot", "params": {"campaign_id": "${campaign_id}"}})
    steps.append({"method": "player_projection_page", "params": {"campaign_id": "${campaign_id}",
                                                                 "after_sequence": 0, "load_id": None}})
    steps.extend(reads())
    steps.append({"method": "shutdown"})
    return {
        "name": "fc-campaign-journey",
        "description": ("test_fc_campaign_journey on the stand-in model: The Sparring Debt started through the "
                        "Interview and the Character Builder, then the GM prepares Dera Flint from her authored "
                        "statistics through its own tool and settles the Campaign File. The encounter start is "
                        "left out: initiative follows random action identities, so two Python runs differ."),
        "standin": True,
        "summarise_tables": ["^package_", "^packages$"],
        "steps": steps,
        "rules": RULES,
    }


GUARD = {
    "creature_id": "training-guard", "name": "Training Guard",
    "source": "Agreed practice: AC13, HP60, spear +3, 1d6+1. "
              "The veteran has Multiattack: two Practice spear attacks as one action.",
    "armor_class": 13, "hit_points": 60, "speed": 30, "initiative_modifier": 1, "size_rank": 2,
    "strength_save": 2, "dexterity_save": 1, "multiattack": [{"attack": "Practice spear", "count": 2}],
}


def party() -> dict[str, object]:
    """`test_normal_party_combat_retains_all_actors_attacks_recovery_and_ending`, up to the group
    encounter: the party built (a Player Character and a companion), then the veteran guard
    prepared with its Multiattack and the Campaign File settled. The turn-by-turn fight follows
    initiative, which differs between two runs of the Python owner."""
    steps = start("party", "the-long-way-round", with_companion=True)
    text = "Before setting off, we agree to practice with a veteran guard. "
    calls = [
        marker("prepare_srd_creature", GUARD),
        marker("update_campaign_file", {
            "state_change": "unchanged", "state_change_summary": "No narrative state changes.",
            "revised_player_facing_response": [{"kind": "narration",
                                                "text": "The veteran guard agrees to a practice bout."}]}),
    ]
    steps.append(turn_input("party-practice", text + " ".join(calls)))
    steps.append({"method": "snapshot", "params": {"campaign_id": "${campaign_id}"}})
    steps.extend(reads())
    steps.append({"method": "shutdown"})
    return {
        "name": "fc-party-combat",
        "description": ("test_fc_party_combat on the stand-in model: The Long Way Round started with a Player "
                        "Character and a companion, each built in the Character Builder, then the GM prepares the "
                        "veteran training guard with its Multiattack and settles the Campaign File. The group "
                        "fight is left out: it follows initiative, which differs between two Python runs."),
        "standin": True,
        "summarise_tables": ["^package_", "^packages$"],
        "steps": steps,
        "rules": RULES,
    }


#: The fixed-identity seed of each combat session (see `fixtures/fixed-ids/owner.py`). Each one is
#: chosen for the initiative order its session plays; with another seed the order may differ.
COMBAT_SEEDS = {
    "fc-combat-attack": "fc-combat-1",
    "fc-combat-dodge": "fc-combat-2",
    "fc-combat-end-clears-dodge": "fc-combat-2",
    "fc-party-turn-order": "fc-party-1",
}

SETTLE = marker("update_campaign_file", {
    "state_change": "unchanged", "state_change_summary": "No narrative state changes.",
    "revised_player_facing_response": [{"kind": "narration", "text": "The encounter-start attempt is complete."}]})


def player_id() -> dict[str, object]:
    """The Player Character's participant identity, which the combat markers name."""
    return {"method": "snapshot", "params": {"campaign_id": "${campaign_id}"},
            "save": {"player_id": "/result/participants/0/participant_id"}}


def sparring(name: str, calls: list[str], description: str) -> dict[str, object]:
    """`test_normal_sparring_debt_can_admit_its_opponent_and_start_combat` with fixed identities:
    `_CombatProvider`'s calls, in the order its choices take under the seed's initiative."""
    steps = start("sparring", "the-sparring-debt")
    steps.append(player_id())
    start_combat = marker("start_combat_encounter_entities", {
        "first_actor": "${player_id}", "second_actor": "dera-flint",
        "first_surprised": False, "second_surprised": False, "tie_winner": "first",
        "combat_scenes": [_practice_scene({"${player_id}": [0, 0, 0], "dera-flint": [5, 0, 0]})]})
    text = ("I accept Dera's friendly bout. Start combat and roll initiative. "
            "On my first turn Dodge, then stop for my next decision. ")
    steps.append(turn_input("journey-combat", text + " ".join(
        [marker("prepare_srd_creature", DERA), start_combat, *calls, SETTLE])))
    steps.append({"method": "snapshot", "params": {"campaign_id": "${campaign_id}"}})
    steps.append({"method": "player_projection_page", "params": {"campaign_id": "${campaign_id}",
                                                                 "after_sequence": 0, "load_id": None}})
    steps.extend(reads())
    steps.append({"method": "shutdown"})
    return {
        "name": name,
        "description": description,
        "standin": True,
        "env": {"SYLVIA_GM_FIXED_IDS": COMBAT_SEEDS[name]},
        "summarise_tables": ["^package_", "^packages$"],
        "steps": steps,
        "rules": RULES,
    }


ATTACK = marker("resolve_adjudicated_creature_attack", {
    "target": "${player_id}", "attack_name": "Practice staff", "attack_modifier": 3,
    "damage_expression": "d4", "damage_modifier": 1, "damage_type": "bludgeoning",
    "advantage": False, "disadvantage": False,
    "attack_mode": "melee", "attack_distance": 5, "normal_range": 5, "long_range": 5,
    "actor_can_see_target": True, "target_can_see_actor": True,
    "target_is_charmer": False, "fear_source_in_sight": False})
DODGE = marker("take_dodge_action", {"actor": "${player_id}", "actor_state": "${player_id}"})
STOP = marker("end_combat_encounter", {"end_reason": "fighting_stopped"})


def party_attack(actor: str) -> str:
    return marker("resolve_combat_attack", {
        "actor": actor, "target": "training-guard", "attack_sequence": "primary",
        "use_graze_on_miss": False, "weapon": "spear", "attack_mode": "melee",
        "attack_ability": "strength", "wielding_two_handed": False, "mounted": False,
        "circumstantial_modifier": 0, "advantage": False, "disadvantage": False,
        "actor_can_see_target": True, "target_can_see_actor": True,
        "target_is_charmer": False, "fear_source_in_sight": False, "attack_distance": 5})


GUARD_ATTACK = marker("resolve_adjudicated_creature_attack", {
    "target": "${player_id}", "attack_name": "Practice spear", "attack_modifier": 3,
    "use_multiattack": True,
    "damage_expression": "d6", "damage_modifier": 1, "damage_type": "piercing",
    "advantage": False, "disadvantage": False,
    "attack_mode": "melee", "attack_distance": 5, "normal_range": 5, "long_range": 5,
    "actor_can_see_target": True, "target_can_see_actor": True,
    "target_is_charmer": False, "fear_source_in_sight": False})

#: `_PartyCombatProvider(surge_before_attack=False)`'s choices in the seed's order: the Player
#: Character and the guard (initiative 16 each, the Player Character first), then the companion
#: (8). The guard moves around the Player Character between its two Multiattack attacks, and the
#: companion follows it into reach.
PARTY_CALLS = [
    marker("move_srd_scene_creature", {"actor_state": "${player_id}", "destination": [5, -5, 0], "mode": "walk"}),
    party_attack("${player_id}"),
    marker("use_srd_action_surge", {"actor": "${player_id}"}),
    party_attack("${player_id}"),
    marker("end_combat_turn", {}),
    GUARD_ATTACK,
    marker("move_srd_scene_creature", {"actor_state": "training-guard", "destination": [10, -5, 0], "mode": "walk"}),
    GUARD_ATTACK,
    marker("move_srd_scene_creature", {"actor_state": "${companion_participant_id}", "destination": [10, -10, 0],
                                       "mode": "walk"}),
    party_attack("${companion_participant_id}"),
    marker("end_combat_encounter", {"end_reason": "fighting_stopped"}),
    marker("use_srd_second_wind", {"actor": "${player_id}"}),
]


def party_order(calls: list[str]) -> dict[str, object]:
    """`test_normal_party_combat_retains_all_actors_attacks_recovery_and_ending` with fixed
    identities: the group encounter started for the Player Character, the companion and the
    veteran guard, then `_PartyProvider`'s calls in the order the seed's initiative gives."""
    steps = start("party", "the-long-way-round", with_companion=True)
    steps.append({"method": "snapshot", "params": {"campaign_id": "${campaign_id}"},
                  # Participants are listed by identity; under this seed the companion's sorts first.
                  "save": {"companion_participant_id": "/result/participants/0/participant_id",
                           "player_id": "/result/participants/1/participant_id"}})
    start_group = marker("start_group_combat_encounter", {
        "combatants": ["${player_id}", "${companion_participant_id}", "training-guard"],
        "combat_scenes": [_practice_scene({"${player_id}": [0, 0, 0], "${companion_participant_id}": [5, 5, 0],
                                           "training-guard": [5, 0, 0]})]})
    text = "Before setting off, we agree to practice with a veteran guard. "
    steps.append(turn_input("party-practice", text + " ".join(
        [marker("prepare_srd_creature", GUARD), start_group, *calls, SETTLE])))
    steps.append({"method": "snapshot", "params": {"campaign_id": "${campaign_id}"}})
    steps.extend(reads())
    steps.append({"method": "shutdown"})
    return {
        "name": "fc-party-turn-order",
        "description": ("test_fc_party_combat with fixed identities: The Long Way Round started with a Player "
                        "Character and a companion, the veteran guard prepared, and the group encounter "
                        "played in its initiative order."),
        "standin": True,
        "env": {"SYLVIA_GM_FIXED_IDS": COMBAT_SEEDS["fc-party-turn-order"]},
        "summarise_tables": ["^package_", "^packages$"],
        "steps": steps,
        "rules": RULES,
    }


def combat_sessions() -> list[dict[str, object]]:
    return [
        sparring("fc-combat-attack", [ATTACK, DODGE], (
            "test_fc_campaign_journey's `dodge` case with fixed identities, where Dera Flint wins "
            "initiative: The Sparring Debt started through the Interview and the Character Builder, Dera "
            "prepared, the encounter started, Dera's practice-staff attack (the owner then finishes her "
            "turn and begins the player's), the player's Dodge, and the Campaign File settled.")),
        sparring("fc-combat-dodge", [DODGE], (
            "test_fc_campaign_journey's `dodge` case with fixed identities, where the player wins "
            "initiative: Dera prepared, the encounter started, the player's Dodge, and the Campaign File "
            "settled.")),
        sparring("fc-combat-end-clears-dodge", [DODGE, STOP], (
            "test_fc_campaign_journey's `end-clears-dodge` case with fixed identities: the player's Dodge, "
            "then the agreed stop ends the encounter and clears it, and the Campaign File settled.")),
        party_order(PARTY_CALLS),
    ]


def srd_inspection() -> dict[str, object]:
    """`tests/test_package_inspector_runtime.py`: the bundled SRD Lite candidate's complete inspection
    (`package-reads` inspects only the Riichi candidates)."""
    return {
        "name": "srd-lite-inspection",
        "description": ("The bundled SRD Lite candidate's complete inspection on a fresh profile "
                        "(test_package_inspector_runtime): the candidates listed, SRD Lite inspected, shut down."),
        "summarise_tables": ["^package_", "^packages$"],
        "steps": [
            {"method": "package_candidates", "expect_ok": True, "save": {"srd": "/result/1/candidate_id"}},
            {"method": "inspect_package_candidate", "expect_ok": True, "params": {"candidate_id": "${srd}"}},
            {"method": "shutdown"},
        ],
        "rules": {"ignore_keys": ["diagnostic_id"], "volatile_files": ["^diagnostics/"]},
    }


def write(session: dict[str, object]) -> None:
    path = SESSIONS / f"{session['name']}.session.json"
    path.write_bytes((json.dumps(session, indent=2, ensure_ascii=False) + "\n").encode("utf-8"))


def main() -> None:
    for choice in ("finish", "continue"):
        write(progress(choice))
    write(journey())
    write(party())
    write(srd_inspection())
    for session in combat_sessions():
        write(session)


if __name__ == "__main__":
    main()
