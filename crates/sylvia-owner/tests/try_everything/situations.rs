//! The situations a character is tried in, each built once as a saved campaign (a fixture) by
//! Game Master calls through the owner, from the roles the package declares or the data file
//! names. A situation whose role is missing is a named skip.

use crate::characters::Character;
use crate::common::{
    answer_pending, close, fill, gm_call, open, package_value, state, values, GmCall, ALLY, CAMPAIGN, ENEMY,
    HERO, SESSION,
};
use crate::roles::Roles;
use serde_json::{json, Value as J};
use std::path::{Path, PathBuf};
use sylvia_agent::builder::ruleset_tests::prepare_campaign;
use sylvia_app::authority::campaign_creation::create_campaign;
use sylvia_app::authority::turns;
use sylvia_base::JsonMap;
use sylvia_domain::authority::WriterRole;
use sylvia_store::StoreHandle;

/// The situations of the check's design (F1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Situation {
    OutOfFight,
    OwnTurnNear,
    OwnTurnFar,
    EnemyTurn,
    AfterFight,
    AllyNear,
}

impl Situation {
    pub const ALL: [Situation; 6] = [
        Situation::OutOfFight,
        Situation::OwnTurnNear,
        Situation::OwnTurnFar,
        Situation::EnemyTurn,
        Situation::AfterFight,
        Situation::AllyNear,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Situation::OutOfFight => "out of a fight",
            Situation::OwnTurnNear => "own turn, enemy adjacent",
            Situation::OwnTurnFar => "own turn, enemy far",
            Situation::EnemyTurn => "enemy's turn",
            Situation::AfterFight => "after the fight",
            Situation::AllyNear => "own turn, ally present",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Situation::OutOfFight => "out_of_fight",
            Situation::OwnTurnNear => "own_turn_near",
            Situation::OwnTurnFar => "own_turn_far",
            Situation::EnemyTurn => "enemy_turn",
            Situation::AfterFight => "after_fight",
            Situation::AllyNear => "ally_near",
        }
    }

    /// A fight is going on.
    pub fn in_fight(self) -> bool {
        matches!(
            self,
            Situation::OwnTurnNear | Situation::OwnTurnFar | Situation::EnemyTurn | Situation::AllyNear
        )
    }

    /// The character's own turn is open, so a run ends with End turn.
    pub fn own_turn(self) -> bool {
        matches!(self, Situation::OwnTurnNear | Situation::OwnTurnFar | Situation::AllyNear)
    }

    fn needs_fight(self) -> bool {
        self != Situation::OutOfFight
    }
}

/// A built situation: the saved campaign, and where its creatures stand.
#[derive(Debug, Clone)]
pub struct Fixture {
    pub path: PathBuf,
    pub situation: Situation,
    pub ally: bool,
    pub enemy: bool,
    /// Positions by creature id, when there is a map.
    pub positions: JsonMap,
    /// The scene's point away from the enemy, for a move.
    pub away: Option<J>,
}

/// The active creature, read through the package's declared reference.
pub fn active_actor(roles: &Roles, state: &JsonMap) -> Option<J> {
    let reference = roles.declared.as_ref()?.get("active_actor")?;
    let namespace = reference["namespace"].as_str().unwrap_or(&roles.package);
    let key = reference["key"].as_str()?;
    if let Some(value) = state.get(&format!("{namespace}.{key}")) {
        return Some(value.clone());
    }
    let (root, rest) = key.split_once('.').map_or((key, None), |(root, rest)| (root, Some(rest)));
    let mut current = state.get(&format!("{namespace}.{root}"))?.clone();
    for step in rest.into_iter().flat_map(|rest| rest.split('.')) {
        current = current.get(step)?.clone();
    }
    Some(current)
}

/// The participant whose decision it is: the active creature, or, when the package declares the
/// field that names it (`participant_control.actor_participant_field`), the participant that
/// field of the active creature's state names (a seat played by a participant, say).
pub fn active_participant(roles: &Roles, state: &JsonMap) -> Option<J> {
    let actor = active_actor(roles, state)?;
    let declared = roles.declared.as_ref()?;
    let Some(field) = declared["participant_control"]["actor_participant_field"].as_str() else {
        return Some(actor);
    };
    let reference = &declared["actor_entities"];
    let namespace = reference["namespace"].as_str().unwrap_or(&roles.package);
    let entities = package_value(state, namespace, reference["key"].as_str()?)?;
    // A creature no participant plays (a seat the host decides for) is its own participant.
    let played = actor.as_str().and_then(|id| entities.get(id)).map(|entity| &entity[field]);
    Some(played.filter(|participant| !participant.is_null()).cloned().unwrap_or(actor))
}

/// Whether some creature's turn is open for actions (the `turn_open` role).
pub fn turn_open(roles: &Roles, state: &JsonMap) -> Option<bool> {
    let rule = roles.get("turn_open")?;
    let value = package_value(state, &roles.package, rule["key"].as_str()?)?;
    Some(value.get(rule["field"].as_str()?) == Some(&rule["equals"]))
}

/// One role's tool call, with its parameters filled.
async fn role_call(
    store: &StoreHandle,
    sequence: &mut usize,
    roles: &Roles,
    call: &J,
    with: &JsonMap,
) -> GmCall {
    let tool = call["tool"].as_str().unwrap_or_default();
    gm_call(store, sequence, &roles.package, tool, &fill(&call["parameters"], with)).await
}

async fn need_call(
    store: &StoreHandle,
    sequence: &mut usize,
    roles: &Roles,
    role: &str,
    step: &str,
    with: &JsonMap,
) -> Result<(), String> {
    let call = roles.need(role, step)?.clone();
    match role_call(store, sequence, roles, &call, with).await {
        GmCall::Committed => Ok(()),
        GmCall::Refused(reason) => Err(format!("{step}: the {role} call was refused: {reason}")),
    }
}

/// Moves turns on, as the GM does, until `wanted` is active with its turn open.
pub async fn drive_to(
    store: &StoreHandle,
    sequence: &mut usize,
    roles: &Roles,
    group: bool,
    wanted: &str,
) -> Result<(), String> {
    let next = roles.need("next_turn", "moving to a creature's turn")?.clone();
    let calls = next[if group { "group" } else { "two" }].as_array().cloned().unwrap_or_default();
    for _ in 0..8 {
        let (_, now) = state(store).await;
        let active = active_actor(roles, &now);
        if active_participant(roles, &now) == Some(json!(wanted)) && turn_open(roles, &now) == Some(true) {
            return Ok(());
        }
        let with = values([("active", active.unwrap_or(J::Null))]);
        for call in &calls {
            if let GmCall::Refused(reason) = role_call(store, sequence, roles, call, &with).await {
                return Err(format!("moving to {wanted}'s turn: {} was refused: {reason}", call["tool"]));
            }
        }
    }
    Err(format!("{wanted} never got an open turn"))
}

fn scene(roles: &Roles, bodies: &[(&str, J, J)]) -> Result<J, String> {
    let scene = roles.need("scene", "a fight's map")?;
    let made: Vec<J> = bodies
        .iter()
        .map(|(id, position, kind)| {
            fill(
                &scene["body"],
                &values([("id", json!(id)), ("position", position.clone()), ("kind", kind.clone())]),
            )
        })
        .collect();
    Ok(json!([fill(&scene["scene"], &values([("bodies", J::Array(made))]))]))
}

/// Builds `situation` for `hero` (and `ally`) as a saved campaign in `directory`.
pub async fn build(
    directory: &Path,
    tag: &str,
    archive: &[u8],
    roles: &Roles,
    hero: Option<&Character>,
    ally: Option<&Character>,
    situation: Situation,
) -> Result<Fixture, String> {
    if situation.needs_fight() && hero.is_none() {
        return Err(format!("{} skipped: no character to fight", situation.name()));
    }
    if situation == Situation::AllyNear && ally.is_none() {
        return Err(format!("{} skipped: no second character to be the ally", situation.name()));
    }
    // Play that starts without a fight (a match, say) when the package has a start_play role
    // and no fight: its own turn, another's turn and its end are this package's situations.
    let play = roles.get("start_fight").is_none() && roles.get("start_play").is_some();
    if situation.needs_fight() {
        // Every role the situation needs, named before any work, so a skip says all of them.
        let mut needed = if play {
            vec!["start_play"]
        } else {
            vec!["prepare_enemy", "record_hostility", "begin_turn", "next_turn", "turn_open", "scene"]
        };
        if play {
            if situation == Situation::OwnTurnFar {
                // Near and far need a map to place the opponent on.
                needed.push("scene");
            }
        } else {
            needed.push(if situation == Situation::AllyNear { "start_group_fight" } else { "start_fight" });
        }
        if situation == Situation::AfterFight && !play {
            needed.push("end_fight");
        }
        let missing: Vec<&str> = needed.iter().copied().filter(|role| roles.get(role).is_none()).collect();
        if !missing.is_empty() {
            return Err(format!(
                "{} skipped: no {} role (declared or in {})",
                situation.name(),
                missing.join(", no "),
                crate::roles::DATA_FILE
            ));
        }
        if roles.declared.as_ref().and_then(|declared| declared.get("active_actor")).is_none() {
            return Err(format!("{} skipped: the package declares no active creature", situation.name()));
        }
    }
    let ally = if situation == Situation::AllyNear { ally } else { None };
    let mut participants = Vec::new();
    let mut entities = JsonMap::new();
    for (id, character) in [(HERO, hero), (ALLY, ally)] {
        if let Some(character) = character {
            participants.push(character.participant(id));
            // A participant with no state of its own (a player at a table) adds no creature.
            if character.state.as_object().is_none_or(|state| !state.is_empty()) {
                entities.insert(id.to_owned(), character.state.clone());
            }
        }
    }
    let mut scenario = JsonMap::new();
    scenario.insert("participants".into(), J::Array(participants));
    scenario.insert("initial_state".into(), json!([]));
    if !entities.is_empty() {
        let key =
            roles.declared.as_ref().and_then(|declared| declared["actor_entities"]["key"].as_str()).ok_or(
                "characters skipped: the package declares no place for creatures' state (actor_entities)",
            )?;
        scenario.insert("initial_state".into(), json!([{"key": key, "value": entities}]));
    }
    let path = directory.join(format!("{tag}.sqlite3"));
    let (store, thread) = open(&path).await;
    let result = async {
        let mut create = prepare_campaign(&store, archive, &scenario)
            .await
            .map_err(|error| format!("the campaign couldn't be prepared: {error:?}"))?;
        create.campaign_id = Some(CAMPAIGN.into());
        create_campaign(&store, &create)
            .await
            .map_err(|error| format!("the campaign was refused: {error:?}"))?;
        turns::create_agent_session(
            &store,
            CAMPAIGN,
            WriterRole::Dm,
            "ruleset-test",
            "ruleset-test/scripted",
            Some(SESSION),
            None,
            None,
        )
        .await
        .map_err(|error| format!("the session was refused: {error:?}"))?;
        let mut fixture = Fixture {
            path: path.clone(),
            situation,
            ally: ally.is_some(),
            enemy: false,
            positions: JsonMap::new(),
            away: None,
        };
        if !situation.needs_fight() {
            return Ok(fixture);
        }
        let mut sequence = 0;
        if play {
            need_call(
                &store,
                &mut sequence,
                roles,
                "start_play",
                "starting play",
                &values([("actor", json!(HERO))]),
            )
            .await?;
            let wanted = match situation {
                Situation::EnemyTurn => Wanted::Other,
                Situation::AfterFight => Wanted::Over,
                _ => Wanted::Hero,
            };
            play_to(&store, roles, &fixture, wanted).await?;
            fixture.enemy = true;
            return Ok(fixture);
        }
        let enemy_role = roles.need("prepare_enemy", "an enemy")?.clone();
        need_call(
            &store,
            &mut sequence,
            roles,
            "prepare_enemy",
            "preparing the enemy",
            &values([("enemy", json!(ENEMY))]),
        )
        .await?;
        let layout = roles.need("scene", "a fight's map")?.clone();
        let enemy_at =
            if situation == Situation::OwnTurnFar { layout["far"].clone() } else { layout["near"].clone() };
        let mut bodies = vec![
            (HERO, json!([0, 0, 0]), layout["body_kind"].clone()),
            (ENEMY, enemy_at, enemy_role["body_kind"].clone()),
        ];
        if ally.is_some() {
            bodies.push((ALLY, layout["ally"].clone(), layout["body_kind"].clone()));
        }
        for (id, position, _) in &bodies {
            fixture.positions.insert((*id).to_owned(), position.clone());
        }
        fixture.away = Some(layout["away"].clone());
        fixture.enemy = true;
        let scenes = scene(roles, &bodies)?;
        if ally.is_some() {
            let with = values([("combatants", json!([HERO, ALLY, ENEMY])), ("scenes", scenes)]);
            need_call(&store, &mut sequence, roles, "start_group_fight", "starting the fight", &with).await?;
        } else {
            let with = values([("actor", json!(HERO)), ("enemy", json!(ENEMY)), ("scenes", scenes)]);
            need_call(&store, &mut sequence, roles, "start_fight", "starting the fight", &with).await?;
        }
        // As the GM records it in play: the two sides are enemies (a Reaction needs it).
        let mut pairs = vec![(ENEMY, HERO), (HERO, ENEMY)];
        if ally.is_some() {
            pairs.extend([(ENEMY, ALLY), (ALLY, ENEMY)]);
        }
        for (from, to) in pairs {
            let with = values([("from", json!(from)), ("to", json!(to))]);
            need_call(
                &store,
                &mut sequence,
                roles,
                "record_hostility",
                "recording the two sides as enemies",
                &with,
            )
            .await?;
        }
        need_call(&store, &mut sequence, roles, "begin_turn", "opening the first turn", &JsonMap::new())
            .await?;
        let wanted = if situation == Situation::EnemyTurn { ENEMY } else { HERO };
        drive_to(&store, &mut sequence, roles, ally.is_some(), wanted).await?;
        if situation == Situation::AfterFight {
            need_call(&store, &mut sequence, roles, "end_fight", "ending the fight", &JsonMap::new()).await?;
        }
        Ok::<Fixture, String>(fixture)
    }
    .await;
    close(store, thread).await;
    if result.is_err() {
        let _ = std::fs::remove_file(&path);
    }
    result
}

/// Prints the active participant's state when `TRY_EVERYTHING_TRACE_PLAY` is set (diagnosis only).
fn trace_play(state: &JsonMap, roles: &Roles) {
    if std::env::var("TRY_EVERYTHING_TRACE_PLAY").is_ok() {
        let actor = active_actor(roles, state);
        println!("  play trace: active {actor:?} participant {:?}", active_participant(roles, state));
        for (key, value) in state.iter().filter(|(key, _)| key.starts_with(&roles.package)) {
            let text = value.to_string();
            println!("  play trace: {key} = {}", &text[..text.len().min(4000)]);
        }
    }
}

/// Where play is driven to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Wanted {
    /// The character is asked to decide.
    Hero,
    /// Another participant is.
    Other,
    /// Nobody is: play has ended.
    Over,
}

/// How many decisions play may take to reach a wanted point.
const PLAY_DECISIONS: usize = 4000;

/// Plays on until `wanted`: each participant the host decides for makes its first offered
/// choice, as the host would dispatch it; the character makes the first choice its own controls
/// offer, through that control's tool. Play has ended when nobody is asked: no
/// participant waits for the host, and the character has nothing lit.
async fn play_to(
    store: &StoreHandle,
    roles: &Roles,
    fixture: &Fixture,
    wanted: Wanted,
) -> Result<(), String> {
    let mut spent = [std::time::Duration::ZERO; 4];
    let mut counts = [0usize; 4];
    let started = std::time::Instant::now();
    let report = |spent: &[std::time::Duration; 4], counts: &[usize; 4]| {
        if std::env::var("TRY_EVERYTHING_TRACE_PLAY").is_ok() {
            println!(
                "  play timing to {wanted:?}: {:.1} s; state {:?} x{}, seat {:?} x{}, offers {:?} x{}, moves {:?} x{}",
                started.elapsed().as_secs_f64(), spent[0], counts[0], spent[1], counts[1], spent[2], counts[2], spent[3], counts[3]
            );
        }
    };
    for decision in 0..PLAY_DECISIONS {
        if decision % 50 == 49 {
            report(&spent, &counts);
        }
        let clock = std::time::Instant::now();
        let (_, now) = state(store).await;
        spent[0] += clock.elapsed();
        counts[0] += 1;
        let active = active_participant(roles, &now).filter(|active| !active.is_null());
        let hero = active == Some(json!(HERO));
        if matches!((wanted, hero, active.is_some()), (Wanted::Hero, true, _) | (Wanted::Other, false, true))
        {
            report(&spent, &counts);
        }
        match wanted {
            Wanted::Hero if hero => return Ok(()),
            Wanted::Other if active.is_some() && !hero => return Ok(()),
            _ => {}
        }
        let clock = std::time::Instant::now();
        let decided = crate::common::seat_decision(store).await?;
        spent[1] += clock.elapsed();
        counts[1] += 1;
        if decided {
            continue;
        }
        if !hero {
            if wanted == Wanted::Over {
                report(&spent, &counts);
                return Ok(());
            }
            return Err(format!(
                "play stopped after {decision} decisions: nobody the host or the player decides for is asked"
            ));
        }
        let clock = std::time::Instant::now();
        let offered = crate::offers::offers(store, roles, fixture).await;
        spent[2] += clock.elapsed();
        counts[2] += 1;
        let Some(offer) = offered.offers.iter().find(|offer| offer.lit) else {
            if wanted == Wanted::Over {
                report(&spent, &counts);
                return Ok(());
            }
            let controls: Vec<String> = offered
                .surfaces
                .iter()
                .flat_map(|surface| surface["actions"].as_array().cloned().unwrap_or_default())
                .map(|action| {
                    format!("{} available {} {}", action["id"], action["available"], action["reason"])
                })
                .collect();
            trace_play(&now, roles);
            return Err(format!(
                "play stopped after {decision} decisions: the character is asked and nothing is lit ({} offers; controls: {}; not built: {})",
                offered.offers.len(),
                controls.join(", "),
                offered.not_built.join("; ")
            ));
        };
        // Set-up only: the control's tool with the control's selection, as one owner call. The
        // queue the cases use reads the whole history on each step, so a long play-through
        // through it would cost minutes per hundred decisions without checking anything more.
        let clock = std::time::Instant::now();
        let mut sequence = 5000 + decision;
        let tool = offer.intent.as_deref().unwrap_or_default();
        let called = gm_call(store, &mut sequence, &roles.package, tool, &offer.parameters()).await;
        spent[3] += clock.elapsed();
        counts[3] += 1;
        if let GmCall::Refused(reason) = called {
            return Err(format!(
                "play stopped after {decision} decisions: the character's first offer ({}) didn't commit: {reason}",
                offer.label
            ));
        }
        answer_pending(store, &format!("play-{decision}")).await?;
    }
    Err(format!("play didn't reach {wanted:?} in {PLAY_DECISIONS} decisions"))
}
