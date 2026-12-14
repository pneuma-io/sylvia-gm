//! A Ruleset's effect looks: `ui/effects.json`, its packaged sounds and their sources.
//!
//! The engine saves what an action did as effect events; this file says how each one looks.
//! [`check_effect_files`] runs where the archive is admitted: it reads the file into typed
//! records, checks that every name it uses resolves and that every recipe fits in four seconds,
//! and checks each packaged sound file against its entry in `ui/sounds/sources.json`. A bad file
//! refuses the package with the file and the field named. The design is
//! `docs/design/effects-system.md`, section 8.

use crate::error::{DomainError, DomainResult, RulesetDiagnostic};
use crate::package_library::{parse_canonical_json_bytes, JsonShapeLimits};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use sylvia_base::Json;

pub const EFFECTS_PATH: &str = "ui/effects.json";
pub const SOUND_SOURCES_PATH: &str = "ui/sounds/sources.json";
pub const SOUNDS_DIRECTORY: &str = "ui/sounds/";
pub const PROPS_DIRECTORY: &str = "ui/props/";
pub const EFFECTS_BYTE_LIMIT: usize = 64 * 1024;
pub const SOUND_FILE_BYTE_LIMIT: usize = 256 * 1024;
pub const SOUND_FILES_BYTE_LIMIT: usize = 4 * 1024 * 1024;
/// The longest a packaged sound plays, and the longest a recipe runs from start to last fade.
pub const EFFECT_MS_LIMIT: u32 = 4000;

const PALETTE_LIMIT: usize = 64;
const SOUND_LIMIT: usize = 64;
const RECIPE_LIMIT: usize = 512;
const LASTING_LIMIT: usize = 128;
const STEP_LIMIT: usize = 16;
const STATE_LIMIT: usize = 16;
const LAYER_LIMIT: usize = 4;
const TEXT_LIMIT: usize = 500;

/// The byte limit of a package file this module checks, or `None` for any other file.
pub fn effect_file_byte_limit(path: &str) -> Option<usize> {
    if path == EFFECTS_PATH || path == SOUND_SOURCES_PATH {
        Some(EFFECTS_BYTE_LIMIT)
    } else if path.starts_with(SOUNDS_DIRECTORY) {
        Some(SOUND_FILE_BYTE_LIMIT)
    } else if path.starts_with(PROPS_DIRECTORY) {
        Some(EFFECTS_BYTE_LIMIT)
    } else {
        None
    }
}

/// Recipe, palette, sound, lasting and state names: 1 to 64 of `a-z`, `0-9`, `_`, `.` and `-`,
/// the rule the engine applies to a `play_effect` step's recipe.
pub fn valid_effect_name(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"_.-".contains(&byte))
}

/// An event param name: 1 to 64 of `a-z`, `0-9` and `_`.
fn valid_key(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

/// A `#RRGGBB` colour.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub struct Color(String);

impl TryFrom<String> for Color {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        let hex = text.strip_prefix('#').unwrap_or_default();
        if hex.len() == 6 && hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            Ok(Color(text))
        } else {
            Err(format!("colour '{text}' is not #RRGGBB"))
        }
    }
}

impl Color {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// An effect's three colours: its bright centre, its glow and its outline.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Palette {
    pub core: Color,
    pub glow: Color,
    pub edge: Color,
}

/// Chooses a palette by an event param's value, such as its damage type.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParamPalette {
    pub param: String,
    pub default: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PaletteChoice {
    Named(String),
    ByParam(ParamPalette),
    Inline(Palette),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Waveform {
    Noise,
    Sine,
    Triangle,
    Square,
    Sawtooth,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Filter {
    Lowpass,
    Highpass,
    Bandpass,
}

/// One layer of a synthesized sound: a waveform swept from `frequency` to `end_frequency`.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SoundLayer {
    pub waveform: Waveform,
    pub frequency: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_frequency: Option<f64>,
    pub duration_ms: u32,
    pub volume: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attack_ms: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filter: Option<Filter>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct SynthesizedSound {
    layers: Vec<SoundLayer>,
}

/// A sound file in the package, under `ui/sounds/`.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PackagedSound {
    pub file: String,
    pub volume: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Sound {
    Synthesized(Vec<SoundLayer>),
    Packaged(PackagedSound),
}

/// The components a recipe step can use. The lasting components are in [`LastingComponent`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Component {
    Projectile,
    Beam,
    AreaBurst,
    Impact,
    TokenCue,
    Appear,
    Vanish,
    ForcedMovement,
}

/// The built-in drawings. Each component accepts its own closed list ([`Component::styles`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Style {
    Orb,
    Dart,
    Bead,
    Tracer,
    Thrown,
    Ray,
    Lance,
    Chain,
    Tether,
    Blast,
    Frost,
    Flash,
    Shock,
    Cloud,
    Breach,
    Flare,
    Shatter,
    Splash,
    Muzzle,
    Ricochet,
    Stop,
    Spall,
    Tick,
    Damage,
    Heal,
    Buff,
    Debuff,
    ConditionOn,
    ConditionOff,
    Summon,
    Teleport,
    Smoke,
    Deploy,
    Wreck,
    Shove,
    Pull,
    Slide,
    Fire,
    Darkness,
    Light,
    Web,
    Wall,
    Watch,
    Fortify,
    Bond,
}

/// The event fact a step is drawn at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepAnchor {
    Source,
    Targets,
    Point,
    Aim,
    Area,
    Segment,
    Moves,
    Path,
    PathOrigin,
    PathContacts,
}

/// The target outcomes and path contact kinds a step can be limited to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum When {
    Hit,
    Critical,
    Miss,
    Failed,
    Saved,
    Character,
    Cover,
    Penetration,
    Stop,
}

impl When {
    fn is_contact(self) -> bool {
        matches!(self, When::Character | When::Cover | When::Penetration | When::Stop)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Start {
    #[default]
    AfterPrevious,
    WithPrevious,
}

impl Component {
    pub fn styles(self) -> &'static [Style] {
        use Style::*;
        match self {
            Component::Projectile => &[Orb, Dart, Bead, Tracer, Thrown],
            Component::Beam => &[Ray, Lance, Chain, Tether],
            Component::AreaBurst => &[Blast, Frost, Flash, Shock, Cloud, Breach],
            Component::Impact => &[Flare, Shatter, Splash, Muzzle, Ricochet, Stop, Spall, Tick],
            Component::TokenCue => &[Damage, Heal, Buff, Debuff, ConditionOn, ConditionOff],
            Component::Appear | Component::Vanish => &[Summon, Teleport, Smoke, Deploy, Wreck],
            Component::ForcedMovement => &[Shove, Pull, Slide],
        }
    }

    pub fn anchors(self) -> &'static [StepAnchor] {
        use StepAnchor::*;
        match self {
            Component::Projectile => &[Targets, Point, Aim, Path],
            Component::Beam => &[Targets, Path],
            Component::AreaBurst => &[Area, Segment],
            Component::Impact => &[Targets, PathContacts, PathOrigin, Point, Aim, Segment],
            Component::TokenCue => &[Targets, Source],
            Component::Appear | Component::Vanish => &[Point, Source, Targets],
            Component::ForcedMovement => &[Moves],
        }
    }

    /// The optional look fields this component draws with; any other is refused.
    fn fields(self) -> &'static [&'static str] {
        match self {
            Component::Projectile => {
                &["size", "width", "color", "travel_ms", "duration_ms", "curve", "arc", "count", "stagger_ms"]
            }
            Component::Beam => &["width", "color", "travel_ms", "duration_ms"],
            Component::AreaBurst => &["color", "duration_ms"],
            Component::Impact | Component::Appear | Component::Vanish => &["size", "color", "duration_ms"],
            Component::TokenCue => &["color", "duration_ms", "label"],
            Component::ForcedMovement => &["width", "color", "duration_ms"],
        }
    }

    /// The default `duration_ms`: a projectile's fade, a beam's hold, anything else's whole run.
    pub fn default_duration_ms(self) -> u32 {
        match self {
            Component::Projectile => 300,
            Component::Beam => 300,
            Component::AreaBurst => 900,
            Component::Impact => 400,
            Component::TokenCue => 1200,
            Component::Appear | Component::Vanish => 700,
            Component::ForcedMovement => 500,
        }
    }
}

/// A beam's fade after its hold.
pub const BEAM_FADE_MS: u32 = 250;

/// One step of a recipe: one component, where it is drawn, when it starts and how it looks.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub component: Component,
    pub anchor: StepAnchor,
    pub style: Style,
    #[serde(default)]
    pub start: Start,
    #[serde(default)]
    pub delay_ms: u32,
    #[serde(default)]
    pub when: Vec<When>,
    #[serde(default)]
    pub sound: Option<String>,
    #[serde(default)]
    pub size: Option<f64>,
    #[serde(default)]
    pub width: Option<f64>,
    #[serde(default)]
    pub color: Option<Color>,
    #[serde(default)]
    pub travel_ms: Option<u32>,
    #[serde(default)]
    pub duration_ms: Option<u32>,
    #[serde(default)]
    pub curve: Option<f64>,
    #[serde(default)]
    pub arc: Option<f64>,
    #[serde(default)]
    pub count: Option<u32>,
    #[serde(default)]
    pub stagger_ms: Option<u32>,
    #[serde(default)]
    pub label: Option<String>,
}

impl Step {
    pub fn duration_ms(&self) -> u32 {
        self.duration_ms.unwrap_or(self.component.default_duration_ms())
    }

    /// How long a projectile or beam takes to reach its end.
    pub fn travel_ms(&self) -> u32 {
        match self.component {
            Component::Projectile => self.travel_ms.unwrap_or(400),
            Component::Beam => self.travel_ms.unwrap_or(200),
            _ => 0,
        }
    }

    /// From this step's start to its key moment: a projectile's or beam's arrival (the last
    /// one's, for a volley), otherwise its start.
    pub fn key_ms(&self) -> u32 {
        let volley = self.count.unwrap_or(1).saturating_sub(1) * self.stagger_ms.unwrap_or(0);
        self.travel_ms() + volley
    }

    /// From this step's start to its last fade.
    pub fn length_ms(&self) -> u32 {
        match self.component {
            Component::Beam => self.key_ms() + self.duration_ms() + BEAM_FADE_MS,
            _ => self.key_ms() + self.duration_ms(),
        }
    }

    fn fields_set(&self) -> Vec<&'static str> {
        let fields = [
            ("size", self.size.is_some()),
            ("width", self.width.is_some()),
            ("color", self.color.is_some()),
            ("travel_ms", self.travel_ms.is_some()),
            ("duration_ms", self.duration_ms.is_some()),
            ("curve", self.curve.is_some()),
            ("arc", self.arc.is_some()),
            ("count", self.count.is_some()),
            ("stagger_ms", self.stagger_ms.is_some()),
            ("label", self.label.is_some()),
        ];
        fields.into_iter().filter(|(_, set)| *set).map(|(name, _)| name).collect()
    }
}

/// When each step starts, from the recipe's start. A step after the previous one starts at the
/// previous step's key moment, a step with it at the previous step's start, and each adds its
/// own `delay_ms`.
pub fn step_starts(steps: &[Step]) -> Vec<u32> {
    let mut starts = Vec::with_capacity(steps.len());
    let (mut previous_start, mut previous_key) = (0, 0);
    for step in steps {
        let base = match step.start {
            Start::AfterPrevious => previous_key,
            Start::WithPrevious => previous_start,
        };
        let start = base + step.delay_ms;
        starts.push(start);
        previous_start = start;
        previous_key = start + step.key_ms();
    }
    starts
}

/// From a recipe's start to its last fade.
pub fn recipe_length_ms(steps: &[Step]) -> u32 {
    step_starts(steps).iter().zip(steps).map(|(start, step)| start + step.length_ms()).max().unwrap_or(0)
}

/// A recipe: its own steps, or (`use`) a copy of another recipe's with only the palette, the
/// sizes or the sounds changed.
#[derive(Debug, Clone, PartialEq)]
pub struct Recipe {
    pub palette: Option<PaletteChoice>,
    pub base: Option<String>,
    pub size_scale: Option<f64>,
    /// With `use`: a sound of the copied recipe's steps, and the sound that replaces it.
    pub sounds: BTreeMap<String, String>,
    pub steps: Vec<Step>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LastingComponent {
    LastingZone,
    LastingLink,
}

impl LastingComponent {
    pub fn styles(self) -> &'static [Style] {
        use Style::*;
        match self {
            LastingComponent::LastingZone => &[Cloud, Fire, Darkness, Light, Web, Wall, Watch, Fortify],
            LastingComponent::LastingLink => &[Tether, Bond],
        }
    }
}

/// How one state of a lasting zone or link differs from its entry's look.
#[derive(Debug, Clone, PartialEq)]
pub struct LastingState {
    pub style: Option<Style>,
    pub palette: Option<PaletteChoice>,
    pub opacity: Option<f64>,
}

/// How the map draws a zone or link the scene saves, chosen by its display `kind`.
#[derive(Debug, Clone, PartialEq)]
pub struct Lasting {
    pub component: LastingComponent,
    pub style: Style,
    pub palette: Option<PaletteChoice>,
    pub opacity: Option<f64>,
    pub states: BTreeMap<String, LastingState>,
}

/// An admitted `ui/effects.json`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct EffectsFile {
    pub palettes: BTreeMap<String, Palette>,
    pub sounds: BTreeMap<String, Sound>,
    pub recipes: BTreeMap<String, Recipe>,
    pub lasting: BTreeMap<String, Lasting>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFile {
    format: u32,
    #[serde(default)]
    palettes: BTreeMap<String, Json>,
    #[serde(default)]
    sounds: BTreeMap<String, Json>,
    #[serde(default)]
    recipes: BTreeMap<String, Json>,
    #[serde(default)]
    lasting: BTreeMap<String, Json>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRecipe {
    #[serde(default)]
    palette: Option<Json>,
    #[serde(rename = "use", default)]
    base: Option<String>,
    #[serde(default)]
    size_scale: Option<f64>,
    #[serde(default)]
    sounds: Option<BTreeMap<String, String>>,
    #[serde(default)]
    steps: Option<Vec<Json>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawLasting {
    component: LastingComponent,
    style: Style,
    #[serde(default)]
    palette: Option<Json>,
    #[serde(default)]
    opacity: Option<f64>,
    #[serde(default)]
    states: BTreeMap<String, Json>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawState {
    #[serde(default)]
    style: Option<Style>,
    #[serde(default)]
    palette: Option<Json>,
    #[serde(default)]
    opacity: Option<f64>,
}

/// A refusal message: the field's path, then what is wrong with it.
type Checked<T> = Result<T, String>;

fn typed<T: DeserializeOwned>(value: &Json, at: &str) -> Checked<T> {
    serde_json::from_value(value.clone()).map_err(|error| format!("{at}: {error}"))
}

fn in_range(value: f64, low: f64, high: f64, at: &str) -> Checked<()> {
    if (low..=high).contains(&value) {
        Ok(())
    } else {
        Err(format!("{at}: {value} is outside {low} to {high}"))
    }
}

fn at_most(value: u32, high: u32, at: &str) -> Checked<()> {
    if value <= high {
        Ok(())
    } else {
        Err(format!("{at}: {value} is above {high}"))
    }
}

fn names<T>(entries: &BTreeMap<String, T>, limit: usize, at: &str) -> Checked<()> {
    if entries.len() > limit {
        return Err(format!("{at}: more than {limit} entries"));
    }
    match entries.keys().find(|name| !valid_effect_name(name)) {
        Some(name) => Err(format!("{at}.{name}: not a name (1 to 64 of a-z, 0-9, '_', '.' and '-')")),
        None => Ok(()),
    }
}

fn palette_choice(value: &Json, palettes: &BTreeMap<String, Palette>, at: &str) -> Checked<PaletteChoice> {
    let named = |name: &str| {
        if palettes.contains_key(name) {
            Ok(())
        } else {
            Err(format!("{at}: palette '{name}' is not in the file's palettes"))
        }
    };
    match value {
        Json::String(name) => {
            named(name)?;
            Ok(PaletteChoice::Named(name.clone()))
        }
        _ if value.get("param").is_some() => {
            let choice: ParamPalette = typed(value, at)?;
            if !valid_key(&choice.param) {
                return Err(format!("{at}.param: '{}' is not a param name", choice.param));
            }
            named(&choice.default)?;
            Ok(PaletteChoice::ByParam(choice))
        }
        _ => Ok(PaletteChoice::Inline(typed(value, at)?)),
    }
}

fn sound(value: &Json, at: &str) -> Checked<Sound> {
    if value.get("layers").is_none() {
        let packaged: PackagedSound = typed(value, at)?;
        in_range(packaged.volume, 0.0, 1.0, &format!("{at}.volume"))?;
        let file = packaged.file.as_str();
        let name = file.strip_prefix(SOUNDS_DIRECTORY).unwrap_or_default();
        let named = !name.is_empty()
            && (name.ends_with(".mp3") || name.ends_with(".wav"))
            && name
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"_.-".contains(&byte));
        if !named {
            return Err(format!(
                "{at}.file: '{file}' is not ui/sounds/<name>.mp3 or .wav (a-z, 0-9, '_', '.' and '-')"
            ));
        }
        return Ok(Sound::Packaged(packaged));
    }
    let SynthesizedSound { layers } = typed(value, at)?;
    if layers.is_empty() || layers.len() > LAYER_LIMIT {
        return Err(format!("{at}.layers: 1 to {LAYER_LIMIT} layers"));
    }
    for (index, layer) in layers.iter().enumerate() {
        let at = format!("{at}.layers[{index}]");
        in_range(layer.frequency, 20.0, 20000.0, &format!("{at}.frequency"))?;
        if let Some(end) = layer.end_frequency {
            in_range(end, 20.0, 20000.0, &format!("{at}.end_frequency"))?;
        }
        if !(10..=2000).contains(&layer.duration_ms) {
            return Err(format!("{at}.duration_ms: {} is outside 10 to 2000", layer.duration_ms));
        }
        in_range(layer.volume, 0.0, 1.0, &format!("{at}.volume"))?;
        if let Some(attack) = layer.attack_ms {
            at_most(attack, layer.duration_ms, &format!("{at}.attack_ms"))?;
        }
    }
    Ok(Sound::Synthesized(layers))
}

fn step(value: &Json, sounds: &BTreeMap<String, Sound>, at: &str) -> Checked<Step> {
    let step: Step = typed(value, at)?;
    let component = step.component;
    if !component.styles().contains(&step.style) {
        return Err(format!("{at}.style: not a style of this component"));
    }
    if !component.anchors().contains(&step.anchor) {
        return Err(format!("{at}.anchor: this component is not drawn at this anchor"));
    }
    if let Some(field) = step.fields_set().into_iter().find(|field| !component.fields().contains(field)) {
        return Err(format!("{at}.{field}: this component does not use the field"));
    }
    at_most(step.delay_ms, 2000, &format!("{at}.delay_ms"))?;
    for (index, when) in step.when.iter().enumerate() {
        let fits = match step.anchor {
            StepAnchor::Targets => !when.is_contact(),
            StepAnchor::PathContacts => when.is_contact(),
            _ => false,
        };
        if !fits {
            return Err(format!("{at}.when[{index}]: not an outcome or contact kind this anchor has"));
        }
        if step.when[..index].contains(when) {
            return Err(format!("{at}.when[{index}]: listed twice"));
        }
    }
    if let Some(name) = &step.sound {
        if !sounds.contains_key(name) {
            return Err(format!("{at}.sound: '{name}' is not in the file's sounds"));
        }
    }
    if let Some(size) = step.size {
        in_range(size, 0.1, 60.0, &format!("{at}.size"))?;
    }
    if let Some(width) = step.width {
        in_range(width, 0.5, 12.0, &format!("{at}.width"))?;
    }
    if let Some(travel) = step.travel_ms {
        at_most(travel, 3000, &format!("{at}.travel_ms"))?;
    }
    at_most(step.duration_ms(), EFFECT_MS_LIMIT, &format!("{at}.duration_ms"))?;
    if let Some(curve) = step.curve {
        in_range(curve, -1.0, 1.0, &format!("{at}.curve"))?;
    }
    if let Some(arc) = step.arc {
        in_range(arc, 0.0, 2.0, &format!("{at}.arc"))?;
    }
    if let Some(count) = step.count {
        if !(1..=10).contains(&count) {
            return Err(format!("{at}.count: {count} is outside 1 to 10"));
        }
    }
    if let Some(stagger) = step.stagger_ms {
        at_most(stagger, 1000, &format!("{at}.stagger_ms"))?;
    }
    if let Some(label) = &step.label {
        if !valid_key(label) {
            return Err(format!("{at}.label: '{label}' is not a param name"));
        }
    }
    Ok(step)
}

fn recipe(value: &Json, file: &EffectsFile, at: &str) -> Checked<Recipe> {
    let raw: RawRecipe = typed(value, at)?;
    let palette =
        raw.palette.as_ref().map(|value| palette_choice(value, &file.palettes, &format!("{at}.palette")));
    let palette = palette.transpose()?;
    let sounds = raw.sounds.unwrap_or_default();
    let Some(base) = raw.base else {
        if raw.size_scale.is_some() || !sounds.is_empty() {
            return Err(format!("{at}: size_scale and sounds change a copy, so they need use"));
        }
        let values = raw.steps.unwrap_or_default();
        if values.is_empty() || values.len() > STEP_LIMIT {
            return Err(format!("{at}.steps: 1 to {STEP_LIMIT} steps"));
        }
        let steps = values
            .iter()
            .enumerate()
            .map(|(index, value)| step(value, &file.sounds, &format!("{at}.steps[{index}]")))
            .collect::<Checked<Vec<Step>>>()?;
        let length = recipe_length_ms(&steps);
        if length > EFFECT_MS_LIMIT {
            return Err(format!("{at}: runs {length} ms from start to last fade, above {EFFECT_MS_LIMIT}"));
        }
        return Ok(Recipe { palette, base: None, size_scale: None, sounds, steps });
    };
    if raw.steps.is_some() {
        return Err(format!("{at}: a recipe has steps or use, not both"));
    }
    if let Some(scale) = raw.size_scale {
        in_range(scale, 0.25, 4.0, &format!("{at}.size_scale"))?;
    }
    for (old, new) in &sounds {
        if !file.sounds.contains_key(new) {
            return Err(format!("{at}.sounds.{old}: '{new}' is not in the file's sounds"));
        }
    }
    Ok(Recipe { palette, base: Some(base), size_scale: raw.size_scale, sounds, steps: Vec::new() })
}

/// `use` names a recipe with its own steps, and each replaced sound is one those steps play.
fn check_copies(recipes: &BTreeMap<String, Recipe>) -> Checked<()> {
    for (name, recipe) in recipes {
        let Some(base) = &recipe.base else { continue };
        let Some(original) = recipes.get(base).filter(|original| original.base.is_none()) else {
            return Err(format!("recipes.{name}.use: '{base}' is not a recipe with its own steps"));
        };
        for old in recipe.sounds.keys() {
            if !original.steps.iter().any(|step| step.sound.as_deref() == Some(old)) {
                return Err(format!("recipes.{name}.sounds.{old}: no step of '{base}' plays it"));
            }
        }
    }
    Ok(())
}

fn lasting(value: &Json, palettes: &BTreeMap<String, Palette>, at: &str) -> Checked<Lasting> {
    let raw: RawLasting = typed(value, at)?;
    let style_fits = |style: Style, at: &str| {
        if raw.component.styles().contains(&style) {
            Ok(())
        } else {
            Err(format!("{at}: not a style of this component"))
        }
    };
    style_fits(raw.style, &format!("{at}.style"))?;
    let choice = |value: &Option<Json>, at: &str| {
        let Some(value) = value else { return Ok(None) };
        if value.get("param").is_some() {
            return Err(format!("{at}.palette: a lasting look has no event params to choose a palette by"));
        }
        palette_choice(value, palettes, &format!("{at}.palette")).map(Some)
    };
    if let Some(opacity) = raw.opacity {
        in_range(opacity, 0.0, 1.0, &format!("{at}.opacity"))?;
    }
    names(&raw.states, STATE_LIMIT, &format!("{at}.states"))?;
    let mut states = BTreeMap::new();
    for (name, value) in &raw.states {
        let at = format!("{at}.states.{name}");
        let state: RawState = typed(value, &at)?;
        if let Some(style) = state.style {
            style_fits(style, &format!("{at}.style"))?;
        }
        if let Some(opacity) = state.opacity {
            in_range(opacity, 0.0, 1.0, &format!("{at}.opacity"))?;
        }
        let palette = choice(&state.palette, &at)?;
        states.insert(name.clone(), LastingState { style: state.style, palette, opacity: state.opacity });
    }
    let palette = choice(&raw.palette, at)?;
    Ok(Lasting { component: raw.component, style: raw.style, palette, opacity: raw.opacity, states })
}

fn effects_file(bytes: &[u8]) -> Checked<EffectsFile> {
    if bytes.len() > EFFECTS_BYTE_LIMIT {
        return Err(format!("larger than {EFFECTS_BYTE_LIMIT} bytes"));
    }
    let limits = JsonShapeLimits::new(12, 16384).with_object_members(RECIPE_LIMIT);
    let raw = parse_canonical_json_bytes(bytes, "effects file", limits)
        .map_err(|error| error.message().to_owned())?;
    let raw: RawFile = typed(&raw, "$")?;
    if raw.format != 1 {
        return Err("format: must be 1".into());
    }
    names(&raw.palettes, PALETTE_LIMIT, "palettes")?;
    names(&raw.sounds, SOUND_LIMIT, "sounds")?;
    names(&raw.recipes, RECIPE_LIMIT, "recipes")?;
    names(&raw.lasting, LASTING_LIMIT, "lasting")?;
    let mut file = EffectsFile::default();
    for (name, value) in &raw.palettes {
        file.palettes.insert(name.clone(), typed(value, &format!("palettes.{name}"))?);
    }
    for (name, value) in &raw.sounds {
        file.sounds.insert(name.clone(), sound(value, &format!("sounds.{name}"))?);
    }
    for (name, value) in &raw.recipes {
        let recipe = recipe(value, &file, &format!("recipes.{name}"))?;
        file.recipes.insert(name.clone(), recipe);
    }
    check_copies(&file.recipes)?;
    for (name, value) in &raw.lasting {
        file.lasting.insert(name.clone(), lasting(value, &file.palettes, &format!("lasting.{name}"))?);
    }
    Ok(file)
}

/// `ui/effects.json` as a typed file. The owner reads an installed package's file with it; a
/// refusal names the field.
pub fn parse_effects_file(bytes: &[u8]) -> DomainResult<EffectsFile> {
    effects_file(bytes).map_err(|message| DomainError::value(format!("{EFFECTS_PATH}: {message}")))
}

/// The licences a packaged sound may carry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub enum Licence {
    #[serde(rename = "CC0-1.0")]
    Cc0,
    #[serde(rename = "CC-BY-3.0")]
    CcBy3,
    #[serde(rename = "CC-BY-4.0")]
    CcBy4,
    /// The publisher's own work.
    #[serde(rename = "own-work")]
    OwnWork,
}

/// Where a packaged sound came from, and the credit its licence asks for.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SoundSource {
    pub title: String,
    pub author: String,
    pub source_url: String,
    pub licence: Licence,
    pub attribution: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSources {
    format: u32,
    files: BTreeMap<String, Json>,
}

fn sound_sources(bytes: &[u8]) -> Checked<BTreeMap<String, SoundSource>> {
    let limits = JsonShapeLimits::new(6, 4096).with_object_members(SOUND_LIMIT);
    let raw = parse_canonical_json_bytes(bytes, "sound sources", limits)
        .map_err(|error| error.message().to_owned())?;
    let raw: RawSources = typed(&raw, "$")?;
    if raw.format != 1 {
        return Err("format: must be 1".into());
    }
    let mut sources = BTreeMap::new();
    for (path, value) in &raw.files {
        let at = format!("files.{path}");
        let source: SoundSource = typed(value, &at)?;
        let blank = |text: &str| text.trim().is_empty();
        for (field, text) in [("title", &source.title), ("author", &source.author)] {
            if blank(text) || text.chars().count() > TEXT_LIMIT {
                return Err(format!("{at}.{field}: 1 to {TEXT_LIMIT} characters"));
            }
        }
        if source.attribution.chars().count() > TEXT_LIMIT || source.source_url.chars().count() > TEXT_LIMIT {
            return Err(format!("{at}: attribution and source_url are at most {TEXT_LIMIT} characters"));
        }
        let web = source.source_url.starts_with("https://") || source.source_url.starts_with("http://");
        if !web && !(source.licence == Licence::OwnWork && source.source_url.is_empty()) {
            return Err(format!("{at}.source_url: a web address (empty only for own-work)"));
        }
        if matches!(source.licence, Licence::CcBy3 | Licence::CcBy4) && blank(&source.attribution) {
            return Err(format!("{at}.attribution: a CC BY licence needs its attribution text"));
        }
        sources.insert(path.clone(), source);
    }
    Ok(sources)
}

fn u16_le(bytes: &[u8], at: usize) -> u32 {
    u32::from(u16::from_le_bytes([bytes[at], bytes[at + 1]]))
}

fn u32_le(bytes: &[u8], at: usize) -> usize {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]) as usize
}

/// How long a 16-bit PCM WAV file plays.
fn wav_length_ms(bytes: &[u8]) -> Checked<u64> {
    if bytes.len() < 12 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("is not a WAV file".into());
    }
    if u32_le(bytes, 4).checked_add(8) != Some(bytes.len()) {
        return Err("has a RIFF size that does not match the file".into());
    }
    let (mut at, mut format) = (12, None);
    while at + 8 <= bytes.len() {
        let (id, size) = (&bytes[at..at + 4], u32_le(bytes, at + 4));
        let body = at + 8;
        let Some(end) = body.checked_add(size).filter(|end| *end <= bytes.len()) else {
            return Err("has a chunk that runs past the end of the file".into());
        };
        if id == b"fmt " {
            if size < 16 || u16_le(bytes, body) != 1 || u16_le(bytes, body + 14) != 16 {
                return Err("is not 16-bit PCM".into());
            }
            let (channels, rate) = (u16_le(bytes, body + 2), u32_le(bytes, body + 4));
            if !(1..=2).contains(&channels) || !(8000..=48000).contains(&rate) {
                return Err("is not mono or stereo at 8000 to 48000 Hz".into());
            }
            format = Some((channels as usize * 2, rate));
        } else if id == b"data" {
            let Some((frame, rate)) = format else {
                return Err("has its sound data before its format".into());
            };
            if size % frame != 0 {
                return Err("has sound data that is not whole samples".into());
            }
            return Ok((size / frame) as u64 * 1000 / rate as u64);
        }
        at = end + (size & 1);
    }
    Err("has no sound data".into())
}

/// How long an MPEG audio layer III file plays, walking every frame.
fn mp3_length_ms(bytes: &[u8]) -> Checked<u64> {
    const MPEG1_KBPS: [u64; 15] = [0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320];
    const MPEG2_KBPS: [u64; 15] = [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];
    let mut at = 0;
    if bytes.starts_with(b"ID3") {
        if bytes.len() < 10 || bytes[6..10].iter().any(|byte| *byte >= 0x80) {
            return Err("has a damaged ID3 tag".into());
        }
        let size = bytes[6..10].iter().fold(0, |size, byte| (size << 7) | *byte as usize);
        at = 10 + size + if bytes[5] & 0x10 != 0 { 10 } else { 0 };
    }
    let end = if bytes.len() >= 128 && &bytes[bytes.len() - 128..bytes.len() - 125] == b"TAG" {
        bytes.len() - 128
    } else {
        bytes.len()
    };
    let (mut samples, mut file_rate) = (0u64, None);
    while at < end {
        if at + 4 > end {
            return Err(format!("ends inside a frame header at byte {at}"));
        }
        let header = u32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
        let (version, layer) = ((header >> 19) & 3, (header >> 17) & 3);
        let (bitrate, rate_index) = (((header >> 12) & 15) as usize, ((header >> 10) & 3) as usize);
        if header >> 21 != 0x7FF
            || version == 1
            || layer != 1
            || bitrate == 0
            || bitrate == 15
            || rate_index == 3
        {
            return Err(format!("is not MPEG layer III audio at byte {at}"));
        }
        let mpeg1 = version == 3;
        let rates: [u64; 3] = match version {
            3 => [44100, 48000, 32000],
            2 => [22050, 24000, 16000],
            _ => [11025, 12000, 8000],
        };
        let rate = rates[rate_index];
        if *file_rate.get_or_insert(rate) != rate {
            return Err("changes sample rate between frames".into());
        }
        let (kbps, per_frame) = if mpeg1 { (MPEG1_KBPS[bitrate], 144) } else { (MPEG2_KBPS[bitrate], 72) };
        let length = (per_frame * 1000 * kbps / rate) as usize + ((header >> 9) & 1) as usize;
        if at + length > end {
            return Err(format!("ends inside the frame at byte {at}"));
        }
        samples += if mpeg1 { 1152 } else { 576 };
        at += length;
    }
    match file_rate {
        Some(rate) => Ok(samples * 1000 / rate),
        None => Err("has no audio frames".into()),
    }
}

/// A refusal of one package's effect files, naming the file.
pub fn effects_refusal(package_id: &str, file: &str, message: &str) -> DomainError {
    DomainError::command_rejected_with(
        "Package effects are invalid",
        "package_effects_invalid",
        vec![RulesetDiagnostic {
            code: "package_effects_invalid".into(),
            phase: "archive".into(),
            message: format!("{file}: {message}"),
            file: Some(file.into()),
            package_id: Some(package_id.into()),
            guidance: Some(
                "Fix the named field or file. ui/effects.json holds format 1 with palettes, sounds, props and \
                 recipes; each recipe step names a component, an anchor and a style. A sound is synthesized \
                 layers or a WAV or MP3 file under ui/sounds/ with its source and licence in \
                 ui/sounds/sources.json. Save JSON as canonical JSON: sorted keys, compact separators, no \
                 trailing newline."
                    .into(),
            ),
            ..Default::default()
        }],
    )
}

/// Checks one package's effect files. `files` holds every package file
/// [`effect_file_byte_limit`] covers, with its bytes. Returns the parsed `ui/effects.json`, or
/// `None` when the package has no effect files.
pub fn check_effect_files(
    package_id: &str,
    files: &BTreeMap<String, Vec<u8>>,
) -> DomainResult<Option<EffectsFile>> {
    let refuse = |file: &str, message: String| effects_refusal(package_id, file, &message);
    if let Some((path, bytes)) = files
        .iter()
        .find(|(path, bytes)| effect_file_byte_limit(path).is_some_and(|limit| bytes.len() > limit))
    {
        return Err(refuse(path, format!("is {} bytes, above its limit", bytes.len())));
    }
    if let Some(path) = files.keys().find(|path| path.starts_with(PROPS_DIRECTORY)) {
        return Err(refuse(path, "prop drawings are not accepted yet; they arrive with prop motion".into()));
    }
    let Some(bytes) = files.get(EFFECTS_PATH) else {
        return match files.keys().next() {
            Some(path) => Err(refuse(path, format!("is not used: the package has no {EFFECTS_PATH}"))),
            None => Ok(None),
        };
    };
    let file = effects_file(bytes).map_err(|message| refuse(EFFECTS_PATH, message))?;
    let sources = match files.get(SOUND_SOURCES_PATH) {
        Some(bytes) => sound_sources(bytes).map_err(|message| refuse(SOUND_SOURCES_PATH, message))?,
        None => BTreeMap::new(),
    };
    let packaged: BTreeSet<&str> = file
        .sounds
        .values()
        .filter_map(|sound| match sound {
            Sound::Packaged(packaged) => Some(packaged.file.as_str()),
            Sound::Synthesized(_) => None,
        })
        .collect();
    let mut total = 0;
    for path in &packaged {
        let Some(bytes) = files.get(*path) else {
            return Err(refuse(EFFECTS_PATH, format!("sound file '{path}' is not in the package")));
        };
        if !sources.contains_key(*path) {
            return Err(refuse(
                SOUND_SOURCES_PATH,
                format!("files.{path}: missing; every sound file needs its source"),
            ));
        }
        let length = if path.ends_with(".wav") { wav_length_ms(bytes) } else { mp3_length_ms(bytes) };
        let length = length.map_err(|message| refuse(path, message))?;
        if length > u64::from(EFFECT_MS_LIMIT) {
            return Err(refuse(path, format!("plays for {length} ms, above {EFFECT_MS_LIMIT}")));
        }
        total += bytes.len();
    }
    if total > SOUND_FILES_BYTE_LIMIT {
        return Err(refuse(
            SOUNDS_DIRECTORY,
            format!("sound files total {total} bytes, above {SOUND_FILES_BYTE_LIMIT}"),
        ));
    }
    if let Some(path) = sources.keys().find(|path| !packaged.contains(path.as_str())) {
        return Err(refuse(SOUND_SOURCES_PATH, format!("files.{path}: no sound plays this file")));
    }
    let unused = files.keys().find(|path| {
        path.starts_with(SOUNDS_DIRECTORY)
            && path.as_str() != SOUND_SOURCES_PATH
            && !packaged.contains(path.as_str())
    });
    if let Some(path) = unused {
        return Err(refuse(path, "is not used by any sound in ui/effects.json".into()));
    }
    if files.contains_key(SOUND_SOURCES_PATH) && packaged.is_empty() {
        return Err(refuse(SOUND_SOURCES_PATH, "is not used: the package has no sound files".into()));
    }
    Ok(Some(file))
}
