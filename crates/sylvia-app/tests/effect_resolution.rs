//! Saved effect events and frozen shot cues, resolved into the instances a page draws.

use serde_json::json;
use sylvia_app::effect_resolution::{
    resolve_action_effects, ActionEffects, ActionResultParts, EffectDiagnostic, EffectProblem,
};
use sylvia_base::Json;
use sylvia_domain::effects_file::{parse_effects_file, EffectsFile};
use sylvia_domain::package_library::canonical_json_bytes;

fn file() -> EffectsFile {
    let file = json!({
        "format": 1,
        "palettes": {
            "fire": {"core": "#FFF3D1", "glow": "#FF8A2A", "edge": "#C2410C"},
            "acid": {"core": "#F4FFD6", "glow": "#9BE15D", "edge": "#4D7C0F"}
        },
        "sounds": {
            "whoosh": {"layers": [{"waveform": "noise", "frequency": 2000, "duration_ms": 300, "volume": 0.4}]},
            "hiss": {"layers": [{"waveform": "noise", "frequency": 4000, "duration_ms": 250, "volume": 0.3}]}
        },
        "recipes": {
            "fire_bolt": {"palette": {"param": "damage_type", "default": "fire"}, "steps": [
                {"component": "projectile", "anchor": "targets", "style": "orb", "size": 1.2, "travel_ms": 380, "sound": "whoosh"},
                {"component": "impact", "anchor": "targets", "style": "flare", "size": 4, "when": ["hit", "critical"]},
                {"component": "token_cue", "anchor": "targets", "style": "damage", "label": "damage_dealt", "when": ["hit", "critical"]}
            ]},
            "acid_splash": {"use": "fire_bolt", "palette": "acid", "size_scale": 0.5, "sounds": {"whoosh": "hiss"}},
            "round": {"steps": [
                {"component": "projectile", "anchor": "path", "style": "tracer", "travel_ms": 100},
                {"component": "impact", "anchor": "path_contacts", "style": "ricochet", "start": "with_previous", "when": ["cover"]}
            ]}
        }
    });
    parse_effects_file(&canonical_json_bytes(&file)).unwrap()
}

fn event(recipe: &str) -> Json {
    json!({
        "recipe": recipe, "map_id": "map", "delay_ms": 0,
        "source": {"id": "mage", "point": [0.0, 0.0, 0.0]},
        "targets": [
            {"id": "goblin", "point": [10.0, 0.0, 0.0], "outcome": "hit", "miss_point": null},
            {"id": "orc", "point": [0.0, 10.0, 0.0], "outcome": "miss", "miss_point": [1.0, 11.0, 0.0]}
        ],
        "point": null, "area": null, "path": null,
        "params": {"damage_dealt": 22, "damage_type": "acid"}
    })
}

fn resolve(effects: Json, card: Option<Json>) -> Option<ActionEffects> {
    let file = file();
    let parts = ActionResultParts { effects: Some(&effects), shot_effects: None, result_card: card.as_ref() };
    resolve_action_effects("action-1", 7, parts, Some(&file))
}

fn presentation(events: Vec<Json>) -> Json {
    json!({"version": 1, "events": events, "unavailable": false})
}

fn instances(resolved: &ActionEffects) -> Json {
    serde_json::to_value(&resolved.effects).unwrap()
}

#[test]
fn a_recipe_fans_out_over_its_targets() {
    let card = json!({"version": 1, "summary": [{"label": "Damage", "value": 22}], "details": []});
    let resolved = resolve(presentation(vec![event("fire_bolt")]), Some(card)).unwrap();
    assert!(!resolved.unavailable);
    let all = instances(&resolved);
    let summary: Vec<(String, String, u64)> = all
        .as_array()
        .unwrap()
        .iter()
        .map(|item| {
            (
                item["id"].as_str().unwrap().into(),
                item["style"].as_str().unwrap().into(),
                item["start_ms"].as_u64().unwrap(),
            )
        })
        .collect();
    let expected =
        [("0.0.0", "orb", 0), ("0.0.1", "orb", 0), ("0.1.0", "flare", 380), ("0.2.0", "damage", 380)];
    assert_eq!(summary, expected.map(|(id, style, start)| (id.to_owned(), style.to_owned(), start)));
    // The miss ends at its miss point; the damage type chose the acid palette; the orb's sound
    // plays when it arrives; the label is a value the card shows.
    assert_eq!(all[1]["points"], json!([[0.0, 0.0, 0.0], [1.0, 11.0, 0.0]]));
    assert_eq!(all[0]["palette"]["glow"], "#9BE15D");
    assert_eq!(all[0]["sound_ms"], 380);
    assert_eq!(all[0]["sound"]["layers"][0]["frequency"], 2000.0);
    assert_eq!(all[3]["label"], "22");
    assert_eq!(all[3]["outcome"], "hit");
}

#[test]
fn a_label_shows_only_a_value_the_card_shows() {
    let resolved = resolve(presentation(vec![event("fire_bolt")]), None).unwrap();
    assert!(instances(&resolved).as_array().unwrap().iter().all(|item| item.get("label").is_none()));
    let card = json!({"version": 1, "summary": [{"label": "Damage", "value": "hidden"}], "details": []});
    let resolved = resolve(presentation(vec![event("fire_bolt")]), Some(card)).unwrap();
    assert!(instances(&resolved).as_array().unwrap().iter().all(|item| item.get("label").is_none()));
}

#[test]
fn a_hidden_label_drops_only_the_label() {
    // The owner-side rule is the only gate: a viewer whose card doesn't show the damage gets the
    // same instances with no label, and nothing else about the event changes.
    let card = json!({"version": 1, "summary": [{"label": "Damage", "value": 22}], "details": []});
    let shown = instances(&resolve(presentation(vec![event("fire_bolt")]), Some(card)).unwrap());
    let hidden = instances(&resolve(presentation(vec![event("fire_bolt")]), None).unwrap());
    let mut without_label = shown.clone();
    let mut dropped = 0;
    for item in without_label.as_array_mut().unwrap() {
        dropped += usize::from(item.as_object_mut().unwrap().remove("label").is_some());
    }
    assert_eq!(dropped, 1, "{shown}");
    assert_eq!(without_label, hidden);
}

#[test]
fn an_effect_that_cannot_play_is_logged_with_its_ids() {
    let resolved = resolve(presentation(vec![event("fire_bolt"), event("nope")]), None).unwrap();
    assert_eq!(
        resolved.problems,
        [EffectProblem { index: Some(1), recipe: Some("nope".into()), code: "effect_recipe_unknown" }]
    );
    let diagnostic =
        serde_json::to_value(EffectDiagnostic::new("campaign-1", "action-1", &resolved.problems[0])).unwrap();
    assert_eq!(
        diagnostic,
        json!({
            "kind": "effect_unavailable", "privacy": "safe_metadata_only", "campaign_id": "campaign-1",
            "action_id": "action-1", "effect_index": 1, "recipe": "nope", "problem_code": "effect_recipe_unknown"
        })
    );
    // The page never sees the problems.
    assert!(serde_json::to_value(&resolved).unwrap().get("problems").is_none());

    let codes = |parts: ActionResultParts<'_>, file: Option<&EffectsFile>| -> Vec<&'static str> {
        resolve_action_effects("action-1", 7, parts, file)
            .unwrap()
            .problems
            .iter()
            .map(|problem| problem.code)
            .collect()
    };
    let events = presentation(vec![event("fire_bolt")]);
    assert_eq!(
        codes(ActionResultParts { effects: Some(&events), ..Default::default() }, None),
        ["effects_file_unreadable"]
    );
    let lost = json!({"version": 1, "events": [], "unavailable": true});
    assert_eq!(
        codes(ActionResultParts { effects: Some(&lost), ..Default::default() }, None),
        ["effect_not_projected"]
    );
    let bad = json!({"version": 1, "events": "bad", "unavailable": false});
    assert_eq!(
        codes(ActionResultParts { effects: Some(&bad), ..Default::default() }, None),
        ["effects_unreadable"]
    );
    // A shot cue that can't be read is logged but tells the player nothing: no unavailable flag,
    // nothing to draw.
    let shots = json!({"shots": [{"map_id": 3}], "unavailable": false});
    let resolved = resolve_action_effects(
        "action-1",
        7,
        ActionResultParts { shot_effects: Some(&shots), ..Default::default() },
        None,
    )
    .unwrap();
    assert!(!resolved.unavailable && resolved.effects.is_empty());
    assert_eq!(
        resolved.problems,
        [EffectProblem { index: Some(0), recipe: None, code: "shot_cue_unreadable" }]
    );
}

#[test]
fn a_copy_changes_only_its_palette_sizes_and_sounds() {
    let resolved = resolve(presentation(vec![event("acid_splash")]), None).unwrap();
    let all = instances(&resolved);
    assert_eq!(all[0]["palette"]["core"], "#F4FFD6");
    assert_eq!(all[0]["size"], 0.6);
    assert_eq!(all[0]["sound"]["layers"][0]["frequency"], 4000.0);
}

#[test]
fn contacts_play_as_the_projectile_reaches_them() {
    let mut round = event("round");
    round["path"] = json!({
        "origin": [0.0, 0.0, 0.0],
        "contacts": [{"point": [3.0, 0.0, 0.0], "cue": "cover"}, {"point": [8.0, 0.0, 0.0], "cue": "character"}],
        "destination": [10.0, 0.0, 0.0],
        "miss": false
    });
    round["delay_ms"] = json!(500);
    let resolved = resolve(presentation(vec![round.clone()]), None).unwrap();
    let all = instances(&resolved);
    assert_eq!(all.as_array().unwrap().len(), 2, "{all}");
    assert_eq!(all[0]["points"].as_array().unwrap().len(), 4);
    assert_eq!(all[1]["style"], "ricochet");
    assert_eq!(all[1]["start_ms"], 530);
    assert_eq!(all[1]["cue"], "cover");
    assert_eq!(all[1]["heading"], json!([3.0, 0.0, 0.0]));
    round["path"]["miss"] = json!(true);
    let resolved = resolve(presentation(vec![round]), None).unwrap();
    assert_eq!(resolved.effects.len(), 1);
}

#[test]
fn an_unknown_recipe_marks_the_action_unavailable() {
    let resolved = resolve(presentation(vec![event("nope"), event("fire_bolt")]), None).unwrap();
    assert!(resolved.unavailable);
    assert_eq!(resolved.effects.len(), 4);
    let parts = ActionResultParts {
        effects: Some(&json!({"version": 1, "events": "bad", "unavailable": false})),
        ..Default::default()
    };
    assert!(resolve_action_effects("action-1", 7, parts, None).unwrap().unavailable);
}

#[test]
fn nothing_to_show_is_no_record() {
    // A step about something hidden saves no event: the page gets the same as with no step.
    assert_eq!(resolve(presentation(Vec::new()), None), None);
    assert_eq!(resolve_action_effects("action-1", 7, ActionResultParts::default(), Some(&file())), None);
    let unavailable = json!({"version": 1, "events": [], "unavailable": true});
    assert!(resolve(unavailable, None).unwrap().unavailable);
}

fn shot(miss: bool) -> Json {
    let sound = json!({"waveform": "noise", "frequency": 900, "end_frequency": 200, "duration_ms": 80, "volume": 0.5});
    let cue = |color: &str| json!({"color": color, "sound": null});
    json!({
        "map_id": "map", "origin": [0.0, 0.0, 1.0], "destination": [20.0, 0.0, 1.0], "delay_ms": 120, "miss": miss,
        "contacts": [{"point": [5.0, 0.0, 1.0], "cue": "cover"}, {"point": [20.0, 0.0, 1.0], "cue": "character"}],
        "style": {
            "color": "#F2C14E", "width": 2, "travel_ms": 80, "impact_ms": 150, "fire_sound": sound,
            "cues": {"character": cue("#FF4D4D"), "cover": cue("#8D99AE"), "penetration": cue("#FFFFFF"), "stop": cue("#FFFFFF")}
        }
    })
}

#[test]
fn a_frozen_shot_plays_the_built_in_look() {
    let shots = json!({"shots": [shot(false)], "unavailable": true});
    let parts = ActionResultParts { shot_effects: Some(&shots), ..Default::default() };
    let resolved = resolve_action_effects("action-1", 7, parts, None).unwrap();
    // The saved flag can't tell a hidden shot from an invalid one, so it is never shown.
    assert!(!resolved.unavailable);
    let all = instances(&resolved);
    let looks: Vec<(&str, &str, u64)> = all
        .as_array()
        .unwrap()
        .iter()
        .map(|item| {
            (
                item["component"].as_str().unwrap(),
                item["style"].as_str().unwrap(),
                item["start_ms"].as_u64().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        looks,
        [
            ("impact", "muzzle", 120),
            ("projectile", "tracer", 120),
            ("impact", "ricochet", 140),
            ("impact", "tick", 200)
        ]
    );
    assert_eq!(all[0]["duration_ms"], 230);
    assert_eq!(all[0]["sound"]["layers"][0]["filter"], "bandpass");
    assert_eq!(all[1]["duration_ms"], 90);
    assert_eq!(all[2]["palette"]["core"], "#8D99AE");
    assert_eq!(all[3]["palette"]["core"], "#FF4D4D");
    assert_eq!(all[3]["width"], 2.0);

    let shots = json!({"shots": [shot(true)], "unavailable": false});
    let parts = ActionResultParts { shot_effects: Some(&shots), ..Default::default() };
    assert_eq!(resolve_action_effects("action-1", 7, parts, None).unwrap().effects.len(), 2);
}
