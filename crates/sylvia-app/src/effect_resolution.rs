//! A committed action's effects, resolved into the component instances a page draws.
//!
//! The engine saves what happened (`result.effects`, effect events) and TD's frozen shot cues
//! (`result.shot_effects`). Here each event is looked up in the Ruleset's `ui/effects.json`:
//! the recipe's steps fan out over the event's targets, contacts and moves, each instance gets its
//! start time, palette, sizes and sound, and a label is kept only when the viewer's result card
//! already shows its value. A shot cue becomes the instances of the built-in shot look. The page
//! receives a flat list and holds no recipe logic (`docs/design/effects-system.md`, section 9).

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use sylvia_base::Json;
use sylvia_domain::effects_file::{
    step_starts, Component, EffectsFile, Filter, Palette, PaletteChoice, Recipe, Sound, SoundLayer, Step,
    StepAnchor, Style, Waveform, When,
};
use sylvia_engine::exec::effect_events::{
    AreaFacts, ContactCue, EffectEvent, EffectPath, EffectPresentation, Outcome, ParamValue, Point,
    TargetAnchor,
};

/// How long a tracer stays after it arrives, as shots have always faded.
const TRACER_FADE_MS: u32 = 90;
/// The colours of a recipe that names no palette.
const NEUTRAL: [&str; 3] = ["#FFFFFF", "#CBD5E1", "#64748B"];

/// An instance's three colours.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Colors {
    pub core: String,
    pub glow: String,
    pub edge: String,
}

impl Colors {
    fn of(palette: &Palette) -> Self {
        let text = |color: &sylvia_domain::effects_file::Color| color.as_str().to_ascii_uppercase();
        Colors { core: text(&palette.core), glow: text(&palette.glow), edge: text(&palette.edge) }
    }

    fn single(color: &str) -> Self {
        let color = color.to_ascii_uppercase();
        Colors { core: color.clone(), glow: color.clone(), edge: color }
    }
}

/// A sound an instance plays: synthesized layers, or a packaged file the page fetches.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum InstanceSound {
    Synthesized { layers: Vec<SoundLayer> },
    Packaged { file: String, volume: f64 },
}

impl InstanceSound {
    fn of(sound: &Sound) -> Self {
        match sound {
            Sound::Synthesized(layers) => InstanceSound::Synthesized { layers: layers.clone() },
            Sound::Packaged(packaged) => {
                InstanceSound::Packaged { file: packaged.file.clone(), volume: packaged.volume }
            }
        }
    }
}

/// One drawing of one component, at map points, from a start time after the action arrives.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EffectInstance {
    pub id: String,
    pub map_id: String,
    pub component: Component,
    pub style: Style,
    pub start_ms: u32,
    pub travel_ms: u32,
    pub duration_ms: u32,
    /// A projectile's or beam's route, a move's or segment's two ends, or the one point drawn at.
    pub points: Vec<Point>,
    /// The direction of travel at an impact on a path, as a map vector.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub heading: Option<Point>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub area: Option<AreaFacts>,
    pub palette: Colors,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub curve: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub arc: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub count: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stagger_ms: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outcome: Option<Outcome>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub intensity: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cue: Option<ContactCue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sound: Option<InstanceSound>,
    /// When the sound plays, from the instance's start: a projectile's or beam's arrival,
    /// otherwise its start.
    pub sound_ms: u32,
}

/// One committed action's effects as the panel projection carries them.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ActionEffects {
    pub action_id: String,
    pub revision: i64,
    pub unavailable: bool,
    pub effects: Vec<EffectInstance>,
    /// Why each effect that can't play can't, for the owner's diagnostics; never sent to the page.
    #[serde(skip)]
    pub problems: Vec<EffectProblem>,
}

/// Why one effect can't play. Only ids, the recipe's name and a fixed code: no card text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectProblem {
    /// The effect event's or shot cue's place in its list; `None` when the whole list is lost.
    pub index: Option<usize>,
    pub recipe: Option<String>,
    pub code: &'static str,
}

impl EffectProblem {
    fn new(index: Option<usize>, recipe: Option<&str>, code: &'static str) -> Self {
        Self { index, recipe: recipe.map(str::to_owned), code }
    }
}

/// The owner's safe mechanics diagnostic for an effect that can't play.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EffectDiagnostic<'a> {
    pub kind: &'static str,
    pub privacy: &'static str,
    pub campaign_id: &'a str,
    pub action_id: &'a str,
    pub effect_index: Option<usize>,
    pub recipe: Option<&'a str>,
    pub problem_code: &'static str,
}

impl<'a> EffectDiagnostic<'a> {
    pub fn new(campaign_id: &'a str, action_id: &'a str, problem: &'a EffectProblem) -> Self {
        Self {
            kind: "effect_unavailable",
            privacy: "safe_metadata_only",
            campaign_id,
            action_id,
            effect_index: problem.index,
            recipe: problem.recipe.as_deref(),
            problem_code: problem.code,
        }
    }
}

/// The parts every instance of one step shares.
struct StepLook<'a> {
    step: &'a Step,
    map_id: &'a str,
    id: String,
    start_ms: u32,
    palette: Colors,
    size_scale: f64,
    sound: Option<InstanceSound>,
}

impl StepLook<'_> {
    fn instance(&self, number: usize, start_ms: u32, points: Vec<Point>) -> EffectInstance {
        let step = self.step;
        let travelling = matches!(step.component, Component::Projectile | Component::Beam);
        EffectInstance {
            id: format!("{}.{number}", self.id),
            map_id: self.map_id.to_owned(),
            component: step.component,
            style: step.style,
            start_ms,
            travel_ms: step.travel_ms(),
            duration_ms: step.duration_ms(),
            points,
            heading: None,
            area: None,
            palette: self.palette.clone(),
            color: step.color.as_ref().map(|color| color.as_str().to_ascii_uppercase()),
            size: step.size.map(|size| size * self.size_scale),
            width: step.width,
            curve: step.curve,
            arc: step.arc,
            count: step.count,
            stagger_ms: step.stagger_ms,
            label: None,
            outcome: None,
            intensity: None,
            cue: None,
            sound: self.sound.clone(),
            sound_ms: if travelling { step.key_ms() } else { 0 },
        }
    }
}

fn when_of(outcome: Outcome) -> When {
    match outcome {
        Outcome::Hit => When::Hit,
        Outcome::Critical => When::Critical,
        Outcome::Miss => When::Miss,
        Outcome::Failed => When::Failed,
        Outcome::Saved => When::Saved,
    }
}

fn when_of_cue(cue: ContactCue) -> When {
    match cue {
        ContactCue::Character => When::Character,
        ContactCue::Cover => When::Cover,
        ContactCue::Penetration => When::Penetration,
        ContactCue::Stop => When::Stop,
    }
}

fn plays_for(step: &Step, when: When) -> bool {
    step.when.is_empty() || step.when.contains(&when)
}

fn minus(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn distance(a: Point, b: Point) -> f64 {
    let [x, y, z] = minus(a, b);
    (x * x + y * y + z * z).sqrt()
}

/// A path's points in order, and how far along it (0 to 1) each one is.
fn route(path: &EffectPath) -> (Vec<Point>, Vec<f64>) {
    route_fractions(path.origin, path.contacts.iter().map(|contact| contact.point), path.destination)
}

fn route_fractions(
    origin: Point,
    contacts: impl Iterator<Item = Point>,
    destination: Point,
) -> (Vec<Point>, Vec<f64>) {
    let mut points = vec![origin];
    points.extend(contacts);
    points.push(destination);
    let mut travelled = vec![0.0];
    for pair in points.windows(2) {
        travelled.push(travelled.last().copied().unwrap_or(0.0) + distance(pair[0], pair[1]));
    }
    let total = travelled.last().copied().unwrap_or(0.0);
    let fractions = travelled.iter().map(|length| if total > 0.0 { length / total } else { 0.0 }).collect();
    (points, fractions)
}

/// A number or text as a card shows it: whole numbers without a decimal point.
fn shown(value: &Json) -> Option<String> {
    match value {
        Json::String(text) => Some(text.clone()),
        Json::Number(number) => number.as_f64().map(number_text),
        _ => None,
    }
}

fn number_text(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() < 1e15 {
        format!("{}", value as i64)
    } else {
        value.to_string()
    }
}

/// Every value the action's result card shows in its summary and details.
fn card_values(card: Option<&Json>) -> BTreeSet<String> {
    ["summary", "details"]
        .iter()
        .filter_map(|section| card.and_then(|card| card.get(*section)).and_then(Json::as_array))
        .flatten()
        .filter_map(|row| row.get("value").and_then(shown))
        .collect()
}

fn param_text(value: &ParamValue) -> String {
    match value {
        ParamValue::Text(text) => text.clone(),
        ParamValue::Number(number) => number_text(*number),
    }
}

fn colors(choice: Option<&PaletteChoice>, file: &EffectsFile, event: &EffectEvent) -> Colors {
    let named = |name: &str| file.palettes.get(name).map(Colors::of);
    let neutral = || Colors { core: NEUTRAL[0].into(), glow: NEUTRAL[1].into(), edge: NEUTRAL[2].into() };
    match choice {
        None => neutral(),
        Some(PaletteChoice::Inline(palette)) => Colors::of(palette),
        Some(PaletteChoice::Named(name)) => named(name).unwrap_or_else(neutral),
        Some(PaletteChoice::ByParam(choice)) => event
            .params
            .get(&choice.param)
            .and_then(|value| named(&param_text(value)))
            .or_else(|| named(&choice.default))
            .unwrap_or_else(neutral),
    }
}

/// The steps a recipe plays, with its palette, size scale and sound changes (from `use`).
fn recipe_parts<'f>(
    file: &'f EffectsFile,
    recipe: &'f Recipe,
) -> Option<(&'f [Step], Option<&'f PaletteChoice>, f64)> {
    match &recipe.base {
        None => Some((&recipe.steps, recipe.palette.as_ref(), 1.0)),
        Some(base) => {
            let original = file.recipes.get(base)?;
            let palette = recipe.palette.as_ref().or(original.palette.as_ref());
            Some((&original.steps, palette, recipe.size_scale.unwrap_or(1.0)))
        }
    }
}

/// One event's instances, or `None` when its recipe is not in the file.
fn resolve_event(
    file: &EffectsFile,
    event: &EffectEvent,
    index: usize,
    card: &BTreeSet<String>,
) -> Option<Vec<EffectInstance>> {
    let recipe = file.recipes.get(&event.recipe)?;
    let (steps, palette, size_scale) = recipe_parts(file, recipe)?;
    let palette = colors(palette, file, event);
    let path = event.path.as_ref().map(route);
    let mut instances = Vec::new();
    // The latest projectile or beam along the path: its start and travel time.
    let mut along_path: Option<(u32, u32)> = None;
    for (number, (step, start)) in steps.iter().zip(step_starts(steps)).enumerate() {
        let sound_name = step.sound.as_ref().map(|name| recipe.sounds.get(name).unwrap_or(name));
        let look = StepLook {
            step,
            map_id: &event.map_id,
            id: format!("{index}.{number}"),
            start_ms: event.delay_ms + start,
            palette: palette.clone(),
            size_scale,
            sound: sound_name.and_then(|name| file.sounds.get(name)).map(InstanceSound::of),
        };
        let found = step_instances(&look, event, path.as_ref(), along_path, card);
        if step.anchor == StepAnchor::Path
            && matches!(step.component, Component::Projectile | Component::Beam)
        {
            along_path = Some((look.start_ms, step.travel_ms()));
        }
        instances.extend(found);
    }
    Some(instances)
}

fn target_end(target: &TargetAnchor) -> Point {
    match (target.outcome, target.miss_point) {
        (Outcome::Miss, Some(point)) => point,
        _ => target.point,
    }
}

fn step_instances(
    look: &StepLook<'_>,
    event: &EffectEvent,
    path: Option<&(Vec<Point>, Vec<f64>)>,
    along_path: Option<(u32, u32)>,
    card: &BTreeSet<String>,
) -> Vec<EffectInstance> {
    let step = look.step;
    let travelling = matches!(step.component, Component::Projectile | Component::Beam);
    let source = event.source.as_ref().map(|source| source.point);
    let start = look.start_ms;
    let from_source =
        |end: Point| if travelling { source.map(|source| vec![source, end]) } else { Some(vec![end]) };
    let mut instances = Vec::new();
    match step.anchor {
        StepAnchor::Targets => {
            let label = step
                .label
                .as_ref()
                .and_then(|name| event.params.get(name))
                .map(param_text)
                .filter(|text| card.contains(text));
            for (number, target) in event.targets.iter().enumerate() {
                if !plays_for(step, when_of(target.outcome)) {
                    continue;
                }
                let Some(points) = from_source(target_end(target)) else { continue };
                let mut instance = look.instance(number, start, points);
                instance.outcome = Some(target.outcome);
                instance.intensity = target.intensity;
                if step.component == Component::TokenCue {
                    instance.label = label.clone();
                }
                instances.push(instance);
            }
        }
        StepAnchor::Source => instances.extend(source.map(|source| look.instance(0, start, vec![source]))),
        StepAnchor::Point => {
            instances.extend(event.point.and_then(from_source).map(|points| look.instance(0, start, points)));
        }
        StepAnchor::Aim => {
            instances
                .extend(event.aim_point.and_then(from_source).map(|points| look.instance(0, start, points)));
        }
        StepAnchor::Area => {
            if let Some(area) = &event.area {
                let mut instance = look.instance(0, start, Vec::new());
                instance.area = Some(area.clone());
                instances.push(instance);
            }
        }
        StepAnchor::Segment => {
            if let Some(segment) = &event.segment {
                instances.push(look.instance(0, start, vec![segment.from, segment.to]));
            }
        }
        StepAnchor::Moves => {
            for (number, moved) in event.moves.iter().enumerate() {
                instances.push(look.instance(number, start, vec![moved.from, moved.to]));
            }
        }
        StepAnchor::Path => {
            if let Some((points, _)) = path {
                instances.push(look.instance(0, start, points.clone()));
            }
        }
        StepAnchor::PathOrigin => {
            if let Some((points, _)) = path {
                let mut instance = look.instance(0, start, vec![points[0]]);
                instance.heading = Some(minus(points[1], points[0]));
                instances.push(instance);
            }
        }
        StepAnchor::PathContacts => {
            let Some(((points, fractions), event_path)) = path.zip(event.path.as_ref()) else {
                return instances;
            };
            if event_path.miss {
                return instances;
            }
            for (number, contact) in event_path.contacts.iter().enumerate() {
                if !plays_for(step, when_of_cue(contact.cue)) {
                    continue;
                }
                // Each contact plays when the projectile along the path reaches it.
                let at = match along_path {
                    Some((path_start, travel)) => {
                        path_start
                            + (f64::from(travel) * fractions[number + 1]).round() as u32
                            + step.delay_ms
                    }
                    None => start,
                };
                let mut instance = look.instance(number, at, vec![contact.point]);
                instance.heading = Some(minus(contact.point, points[number]));
                instance.cue = Some(contact.cue);
                instances.push(instance);
            }
        }
    }
    instances
}

/// A shot cue's sound, as the engine saved it.
#[derive(Debug, Deserialize)]
struct ShotSound {
    waveform: Waveform,
    frequency: f64,
    end_frequency: f64,
    duration_ms: f64,
    volume: f64,
}

impl ShotSound {
    /// One layer, with noise swept through a band-pass filter as shots have always sounded.
    fn sound(&self) -> InstanceSound {
        InstanceSound::Synthesized {
            layers: vec![SoundLayer {
                waveform: self.waveform,
                frequency: self.frequency,
                end_frequency: Some(self.end_frequency),
                duration_ms: self.duration_ms.round() as u32,
                volume: self.volume,
                attack_ms: None,
                filter: (self.waveform == Waveform::Noise).then_some(Filter::Bandpass),
            }],
        }
    }
}

#[derive(Debug, Deserialize)]
struct ShotCueStyle {
    color: String,
    sound: Option<ShotSound>,
}

#[derive(Debug, Deserialize)]
struct ShotStyle {
    color: String,
    width: f64,
    travel_ms: f64,
    impact_ms: f64,
    fire_sound: Option<ShotSound>,
    cues: BTreeMap<String, ShotCueStyle>,
}

#[derive(Debug, Deserialize)]
struct ShotContact {
    point: Point,
    cue: ContactCue,
}

/// One frozen shot cue (`result.shot_effects.shots`).
#[derive(Debug, Deserialize)]
struct ShotCue {
    map_id: String,
    origin: Point,
    destination: Point,
    delay_ms: f64,
    miss: bool,
    contacts: Vec<ShotContact>,
    style: ShotStyle,
}

fn cue_name(cue: ContactCue) -> &'static str {
    match cue {
        ContactCue::Character => "character",
        ContactCue::Cover => "cover",
        ContactCue::Penetration => "penetration",
        ContactCue::Stop => "stop",
    }
}

/// The built-in shot look: a muzzle flash, a tracer along the path, and an impact at each
/// contact as the tracer reaches it, in the cue's own colours, width and timing.
fn shot_instances(cue: &ShotCue, index: usize) -> Vec<EffectInstance> {
    let style = &cue.style;
    let (points, fractions) =
        route_fractions(cue.origin, cue.contacts.iter().map(|contact| contact.point), cue.destination);
    let (start, travel, impact) =
        (cue.delay_ms.round() as u32, style.travel_ms.round() as u32, style.impact_ms.round() as u32);
    let base =
        |id: &str, component: Component, style_name: Style, at: u32, points: Vec<Point>| EffectInstance {
            id: format!("s{index}.{id}"),
            map_id: cue.map_id.clone(),
            component,
            style: style_name,
            start_ms: at,
            travel_ms: travel,
            duration_ms: impact,
            points,
            heading: None,
            area: None,
            palette: Colors::single(&style.color),
            color: None,
            size: None,
            width: Some(style.width),
            curve: None,
            arc: None,
            count: None,
            stagger_ms: None,
            label: None,
            outcome: None,
            intensity: None,
            cue: None,
            sound: None,
            sound_ms: 0,
        };
    let mut muzzle = base("0", Component::Impact, Style::Muzzle, start, vec![cue.origin]);
    muzzle.heading = Some(minus(points[1], points[0]));
    muzzle.duration_ms = travel + impact;
    muzzle.sound = style.fire_sound.as_ref().map(ShotSound::sound);
    let mut tracer = base("1", Component::Projectile, Style::Tracer, start, points.clone());
    tracer.duration_ms = TRACER_FADE_MS;
    let mut instances = vec![muzzle, tracer];
    if cue.miss {
        return instances;
    }
    for (number, contact) in cue.contacts.iter().enumerate() {
        let fraction = fractions[number + 1];
        let look = match contact.cue {
            ContactCue::Cover => Style::Ricochet,
            ContactCue::Stop => Style::Stop,
            ContactCue::Penetration => Style::Spall,
            ContactCue::Character => Style::Tick,
        };
        let at = start + (f64::from(travel) * fraction).round() as u32;
        let mut instance = base(&format!("{}", number + 2), Component::Impact, look, at, vec![contact.point]);
        instance.heading = Some(minus(contact.point, points[number]));
        instance.cue = Some(contact.cue);
        if let Some(cue_style) = style.cues.get(cue_name(contact.cue)) {
            instance.palette = Colors::single(&cue_style.color);
            instance.sound = cue_style.sound.as_ref().map(ShotSound::sound);
        }
        instances.push(instance);
    }
    instances
}

/// The parts of an action's result that effects read.
#[derive(Debug, Clone, Copy, Default)]
pub struct ActionResultParts<'a> {
    /// The saved effect events (`result.effects`).
    pub effects: Option<&'a Json>,
    /// TD's frozen shot cues (`result.shot_effects`).
    pub shot_effects: Option<&'a Json>,
    /// The result card as the viewer receives it (`result.result_card`).
    pub result_card: Option<&'a Json>,
}

/// One committed action's effects, or `None` when it has nothing to show. A recipe the file
/// lacks, or an event that can't be read, marks the action's effects unavailable; a frozen shot
/// cue never does, since its saved flag can't tell a hidden shot from an invalid one.
pub fn resolve_action_effects(
    action_id: &str,
    revision: i64,
    result: ActionResultParts<'_>,
    file: Option<&EffectsFile>,
) -> Option<ActionEffects> {
    let events = result.effects.filter(|value| value.is_object());
    let shots = result.shot_effects.filter(|value| value.is_object());
    if events.is_none() && shots.is_none() {
        return None;
    }
    let mut resolved = ActionEffects {
        action_id: action_id.to_owned(),
        revision,
        unavailable: false,
        effects: Vec::new(),
        problems: Vec::new(),
    };
    if let Some(events) = events {
        match serde_json::from_value::<EffectPresentation>(events.clone()) {
            Ok(presentation) => {
                if presentation.unavailable {
                    resolved.unavailable = true;
                    resolved.problems.push(EffectProblem::new(None, None, "effect_not_projected"));
                }
                let card = card_values(result.result_card);
                for (index, event) in presentation.events.iter().enumerate() {
                    match file.and_then(|file| resolve_event(file, event, index, &card)) {
                        Some(instances) => resolved.effects.extend(instances),
                        None => {
                            resolved.unavailable = true;
                            let code = if file.is_some() {
                                "effect_recipe_unknown"
                            } else {
                                "effects_file_unreadable"
                            };
                            resolved.problems.push(EffectProblem::new(
                                Some(index),
                                Some(&event.recipe),
                                code,
                            ));
                        }
                    }
                }
            }
            Err(_) => {
                resolved.unavailable = true;
                resolved.problems.push(EffectProblem::new(None, None, "effects_unreadable"));
            }
        }
    }
    if shots.and_then(|shots| shots.get("unavailable")).and_then(Json::as_bool) == Some(true) {
        // The saved flag marks a shot hidden from this viewer or one that failed to project; the
        // record can't say which, so the code says both.
        resolved.problems.push(EffectProblem::new(None, None, "shot_cue_hidden_or_invalid"));
    }
    let cues = shots.and_then(|shots| shots.get("shots")).and_then(Json::as_array).into_iter().flatten();
    for (index, cue) in cues.enumerate() {
        match serde_json::from_value::<ShotCue>(cue.clone()) {
            Ok(cue) => resolved.effects.extend(shot_instances(&cue, index)),
            Err(_) => resolved.problems.push(EffectProblem::new(Some(index), None, "shot_cue_unreadable")),
        }
    }
    // Nothing to draw, report or log is no record at all, so a step about something hidden can't
    // be told from no step. The page gets only records that draw something or are unavailable.
    (resolved.unavailable || !resolved.effects.is_empty() || !resolved.problems.is_empty())
        .then_some(resolved)
}
