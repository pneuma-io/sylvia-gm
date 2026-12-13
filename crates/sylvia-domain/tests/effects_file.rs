//! `ui/effects.json`, packaged sounds and their sources, as admission reads them.

use serde_json::json;
use std::collections::BTreeMap;
use sylvia_base::Json;
use sylvia_domain::effects_file::{
    check_effect_files, parse_effects_file, recipe_length_ms, step_starts, PaletteChoice, Sound,
};
use sylvia_domain::package_library::canonical_json_bytes;

/// The design note's example file, without props.
fn example() -> Json {
    json!({
        "format": 1,
        "palettes": {
            "fire": {"core": "#FFF3D1", "glow": "#FF8A2A", "edge": "#C2410C"},
            "cold": {"core": "#F2FCFF", "glow": "#7FD8FF", "edge": "#2B8AC9"},
            "acid": {"core": "#F4FFD6", "glow": "#9BE15D", "edge": "#4D7C0F"},
            "force": {"core": "#F5F3FF", "glow": "#A78BFA", "edge": "#6D28D9"}
        },
        "sounds": {
            "boom": {"layers": [
                {"waveform": "noise", "frequency": 900, "end_frequency": 120, "duration_ms": 700, "volume": 0.7, "filter": "lowpass"},
                {"waveform": "sine", "frequency": 70, "end_frequency": 40, "duration_ms": 600, "volume": 0.5}
            ]},
            "whoosh": {"layers": [{"waveform": "noise", "frequency": 2000, "duration_ms": 300, "volume": 0.4, "attack_ms": 40}]},
            "hiss": {"layers": [{"waveform": "noise", "frequency": 4000, "duration_ms": 250, "volume": 0.3}]}
        },
        "recipes": {
            "fire_bolt": {"palette": "fire", "steps": [
                {"component": "projectile", "anchor": "targets", "style": "orb", "size": 1.2, "travel_ms": 380, "sound": "whoosh"},
                {"component": "impact", "anchor": "targets", "style": "flare", "size": 4, "duration_ms": 450, "when": ["hit", "critical"]},
                {"component": "token_cue", "anchor": "targets", "style": "damage", "label": "damage_dealt", "when": ["hit", "critical"]}
            ]},
            "fireball": {"palette": {"param": "damage_type", "default": "fire"}, "steps": [
                {"component": "projectile", "anchor": "point", "style": "bead", "size": 0.8, "travel_ms": 420, "arc": 0.25},
                {"component": "area_burst", "anchor": "area", "style": "blast", "duration_ms": 900, "sound": "boom"},
                {"component": "impact", "anchor": "targets", "style": "flare", "size": 3, "duration_ms": 400, "when": ["failed", "saved"]}
            ]},
            "acid_splash": {"use": "fire_bolt", "palette": "acid", "size_scale": 0.8, "sounds": {"whoosh": "hiss"}},
            "rifle_round": {"palette": {"core": "#FFF4DC", "glow": "#F2C14E", "edge": "#F2C14E"}, "steps": [
                {"component": "impact", "anchor": "path_origin", "style": "muzzle"},
                {"component": "projectile", "anchor": "path", "style": "tracer", "width": 2, "travel_ms": 90, "start": "with_previous"},
                {"component": "impact", "anchor": "path_contacts", "style": "ricochet", "color": "#8D99AE", "duration_ms": 140, "when": ["cover"]}
            ]}
        },
        "lasting": {
            "fog_cloud": {"component": "lasting_zone", "style": "cloud", "palette": "cold",
                          "states": {"dense": {"opacity": 0.85}, "fading": {"opacity": 0.4}}},
            "concentration": {"component": "lasting_link", "style": "tether", "palette": "force"}
        }
    })
}

fn parse(value: &Json) -> Result<sylvia_domain::effects_file::EffectsFile, String> {
    parse_effects_file(&canonical_json_bytes(value)).map_err(|error| error.message().to_owned())
}

fn edited(pointer: &str, value: Json) -> Json {
    let mut file = example();
    let (parent, key) = pointer.rsplit_once('/').unwrap();
    let parent = file.pointer_mut(parent).unwrap();
    match parent {
        Json::Array(items) => items[key.parse::<usize>().unwrap()] = value,
        Json::Object(members) if value.is_null() => {
            members.shift_remove(key);
        }
        Json::Object(members) => {
            members.insert(key.to_owned(), value);
        }
        _ => panic!("{pointer} is not in a container"),
    }
    file
}

#[test]
fn the_example_file_parses() {
    let file = parse(&example()).unwrap();
    assert_eq!(file.palettes.len(), 4);
    assert_eq!(file.recipes["fire_bolt"].steps.len(), 3);
    let copy = &file.recipes["acid_splash"];
    assert_eq!(copy.base.as_deref(), Some("fire_bolt"));
    assert_eq!(copy.sounds["whoosh"], "hiss");
    assert!(copy.steps.is_empty());
    assert!(
        matches!(&file.recipes["fireball"].palette, Some(PaletteChoice::ByParam(choice)) if choice.param == "damage_type")
    );
    assert!(matches!(file.recipes["rifle_round"].palette, Some(PaletteChoice::Inline(_))));
    assert!(matches!(&file.sounds["boom"], Sound::Synthesized(layers) if layers.len() == 2));
    assert_eq!(file.lasting["fog_cloud"].states["fading"].opacity, Some(0.4));
}

#[test]
fn steps_start_at_the_previous_key_moment() {
    let file = parse(&example()).unwrap();
    let fire_bolt = &file.recipes["fire_bolt"].steps;
    // The flare and the label start when the orb arrives; the label runs 1200 ms by default.
    assert_eq!(step_starts(fire_bolt), [0, 380, 380]);
    assert_eq!(recipe_length_ms(fire_bolt), 380 + 1200);
    // The tracer starts with the muzzle flash; the ricochet when the tracer arrives.
    let rifle = &file.recipes["rifle_round"].steps;
    assert_eq!(step_starts(rifle), [0, 0, 90]);
    assert_eq!(recipe_length_ms(rifle), 400);
    // A volley's key moment is its last dart's arrival.
    let volley = edited(
        "/recipes/fire_bolt/steps/0",
        json!({
            "component": "projectile", "anchor": "targets", "style": "dart", "travel_ms": 300, "count": 3,
            "stagger_ms": 150, "sound": "whoosh"
        }),
    );
    let volley = parse(&volley).unwrap();
    assert_eq!(step_starts(&volley.recipes["fire_bolt"].steps), [0, 600, 600]);
}

#[test]
fn refusals_name_the_field() {
    let step = "/recipes/fire_bolt/steps/0";
    let cases = [
        (edited(&format!("{step}/glow"), json!(1)), "recipes.fire_bolt.steps[0]: unknown field `glow`"),
        (edited(&format!("{step}/style"), json!("blast")), "recipes.fire_bolt.steps[0].style: not a style"),
        (edited(&format!("{step}/component"), json!("prop_motion")), "unknown variant `prop_motion`"),
        (
            edited("/recipes/fireball/steps/1/anchor", json!("targets")),
            "recipes.fireball.steps[1].anchor: this component is not drawn at this anchor",
        ),
        (
            edited("/recipes/fireball/steps/1/size", json!(3)),
            "steps[1].size: this component does not use the field",
        ),
        (edited("/recipes/fireball/steps/1/when", json!(["hit"])), "recipes.fireball.steps[1].when[0]"),
        (edited("/recipes/fire_bolt/steps/1/when", json!(["hit", "hit"])), "when[1]: listed twice"),
        (edited("/recipes/rifle_round/steps/2/when", json!(["hit"])), "recipes.rifle_round.steps[2].when[0]"),
        (edited("/recipes/fire_bolt/steps/1/label", json!("damage_dealt")), "steps[1].label: this component"),
        (edited("/recipes/fire_bolt/steps/2/label", json!("Damage")), "label: 'Damage' is not a param name"),
        (edited("/recipes/fire_bolt/palette", json!("nope")), "recipes.fire_bolt.palette: palette 'nope'"),
        (
            edited(&format!("{step}/sound"), json!("nope")),
            "steps[0].sound: 'nope' is not in the file's sounds",
        ),
        (edited(&format!("{step}/delay_ms"), json!(2500)), "steps[0].delay_ms: 2500 is above 2000"),
        (edited("/recipes/fire_bolt/steps/2/duration_ms", json!(3700)), "recipes.fire_bolt: runs 4080 ms"),
        (
            edited("/recipes/acid_splash/use", json!("acid_splash")),
            "'acid_splash' is not a recipe with its own steps",
        ),
        (edited("/recipes/acid_splash/steps", json!([])), "a recipe has steps or use, not both"),
        (edited("/recipes/fire_bolt/size_scale", json!(2)), "they need use"),
        (
            edited("/recipes/acid_splash/sounds", json!({"boom": "hiss"})),
            "sounds.boom: no step of 'fire_bolt' plays it",
        ),
        (edited("/recipes/Fire", json!({"use": "fire_bolt"})), "recipes.Fire: not a name"),
        (edited("/format", json!(2)), "format: must be 1"),
        (edited("/palettes/fire/core", json!("#FFF")), "colour '#FFF' is not #RRGGBB"),
        (
            edited("/sounds/boom/layers/0/duration_ms", json!(5)),
            "sounds.boom.layers[0].duration_ms: 5 is outside",
        ),
        (edited("/sounds/rifle", json!({"file": "sounds/rifle.mp3", "volume": 0.5})), "sounds.rifle.file:"),
        (edited("/lasting/fog_cloud/style", json!("tether")), "lasting.fog_cloud.style: not a style"),
        (
            edited("/lasting/fog_cloud/palette", json!({"param": "damage_type", "default": "fire"})),
            "lasting.fog_cloud.palette: a lasting look has no event params",
        ),
        (
            edited("/lasting/fog_cloud/states/dense/opacity", json!(2)),
            "lasting.fog_cloud.states.dense.opacity",
        ),
        (edited("/props", json!({})), "unknown field `props`"),
        (edited("/format", Json::Null), "missing field `format`"),
        (edited("/recipes/fire_bolt/steps", json!([])), "recipes.fire_bolt.steps: 1 to 16 steps"),
        (edited("/recipes/acid_splash/use", json!("nope")), "use: 'nope' is not a recipe with its own steps"),
        (
            edited("/recipes/acid_splash/sounds", json!({"whoosh": "nope"})),
            "sounds.whoosh: 'nope' is not in the file's sounds",
        ),
        (
            edited("/recipes/fireball/palette", json!({"param": "damage_type", "default": "nope"})),
            "recipes.fireball.palette: palette 'nope'",
        ),
        (
            edited("/recipes/fireball/palette", json!({"param": "Damage Type", "default": "fire"})),
            "recipes.fireball.palette.param: 'Damage Type' is not a param name",
        ),
        (edited("/recipes/fireball/palette", json!(3)), "recipes.fireball.palette: invalid type"),
        (edited(&format!("{step}/size"), json!(100)), "steps[0].size: 100 is outside 0.1 to 60"),
        (edited(&format!("{step}/width"), json!(20)), "steps[0].width: 20 is outside 0.5 to 12"),
        (edited(&format!("{step}/travel_ms"), json!(4000)), "steps[0].travel_ms: 4000 is above 3000"),
        (edited(&format!("{step}/duration_ms"), json!(5000)), "steps[0].duration_ms: 5000 is above 4000"),
        (edited(&format!("{step}/curve"), json!(2)), "steps[0].curve: 2 is outside -1 to 1"),
        (edited(&format!("{step}/arc"), json!(3)), "steps[0].arc: 3 is outside 0 to 2"),
        (edited(&format!("{step}/count"), json!(0)), "steps[0].count: 0 is outside 1 to 10"),
        (edited(&format!("{step}/stagger_ms"), json!(5000)), "steps[0].stagger_ms: 5000 is above 1000"),
        (edited(&format!("{step}/start"), json!("later")), "unknown variant `later`"),
        (edited("/sounds/boom/layers", json!([])), "sounds.boom.layers: 1 to 4 layers"),
        (
            edited("/sounds/boom/layers/0/frequency", json!(5)),
            "layers[0].frequency: 5 is outside 20 to 20000",
        ),
        (edited("/sounds/boom/layers/0/attack_ms", json!(900)), "layers[0].attack_ms: 900 is above 700"),
        (edited("/sounds/boom/layers/0/waveform", json!("pulse")), "unknown variant `pulse`"),
        (
            edited("/sounds/rifle", json!({"file": "ui/sounds/rifle.mp3", "volume": 2})),
            "sounds.rifle.volume: 2 is outside",
        ),
        (
            edited("/lasting/concentration/palette", json!("nope")),
            "lasting.concentration.palette: palette 'nope'",
        ),
        (edited("/lasting/fog_cloud/states/dense/style", json!("tether")), "states.dense.style: not a style"),
        (edited("/lasting/fog_cloud/component", json!("projectile")), "unknown variant `projectile`"),
        (edited("/lasting/Fog", json!({})), "lasting.Fog: not a name"),
        (edited("/palettes/fire/shine", json!("#FFFFFF")), "palettes.fire: unknown field `shine`"),
    ];
    let mut many = example();
    for index in 0..65 {
        many["palettes"][format!("p{index}")] =
            json!({"core": "#FFFFFF", "glow": "#FFFFFF", "edge": "#FFFFFF"});
    }
    let cases = cases.into_iter().chain([(many, "palettes: more than 64 entries")]);
    for (file, expected) in cases {
        let message = parse(&file).unwrap_err();
        assert!(message.starts_with("ui/effects.json: "), "{message}");
        assert!(message.contains(expected), "{expected:?} not in {message:?}");
    }
    let pretty = serde_json::to_vec_pretty(&example()).unwrap();
    let message = parse_effects_file(&pretty).unwrap_err();
    assert!(message.message().contains("canonical"), "{}", message.message());
    let message = parse_effects_file(&[b' '; 70_000]).unwrap_err();
    assert_eq!(message.message(), "ui/effects.json: larger than 65536 bytes");
}

/// A 16-bit PCM WAV file of `ms` milliseconds at 8000 Hz, mono.
fn wav(ms: usize, bits: u16) -> Vec<u8> {
    wav_at(ms, bits, 8000, 1)
}

/// A PCM WAV file of `ms` milliseconds at `rate` Hz with `channels` channels.
fn wav_at(ms: usize, bits: u16, rate: u32, channels: u16) -> Vec<u8> {
    let frame = usize::from(channels) * 2;
    let data = ms * rate as usize / 1000 * frame;
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&u32::try_from(36 + data).unwrap().to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&channels.to_le_bytes());
    bytes.extend_from_slice(&rate.to_le_bytes());
    bytes.extend_from_slice(&(rate * u32::from(channels) * 2).to_le_bytes());
    bytes.extend_from_slice(&(channels * 2).to_le_bytes());
    bytes.extend_from_slice(&bits.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&u32::try_from(data).unwrap().to_le_bytes());
    bytes.resize(bytes.len() + data, 0);
    bytes
}

/// `frames` MPEG-1 layer III frames at 128 kbit/s and 44.1 kHz (417 bytes, 1152 samples each),
/// after an ID3v2 tag.
fn mp3(frames: usize) -> Vec<u8> {
    let mut bytes = b"ID3\x04\x00\x00\x00\x00\x00\x05tag!!".to_vec();
    for _ in 0..frames {
        let start = bytes.len();
        bytes.extend_from_slice(&[0xFF, 0xFB, 0x90, 0x00]);
        bytes.resize(start + 417, 0);
    }
    bytes
}

fn sources(entries: Json) -> Vec<u8> {
    canonical_json_bytes(&json!({"format": 1, "files": entries}))
}

fn credit(licence: &str, attribution: &str) -> Json {
    json!({
        "title": "Shot", "author": "A. Person", "source_url": "https://example.org/shot",
        "licence": licence, "attribution": attribution
    })
}

fn sound_package() -> BTreeMap<String, Vec<u8>> {
    let mut file = example();
    file["sounds"]["shot"] = json!({"file": "ui/sounds/shot.mp3", "volume": 0.65});
    file["sounds"]["thud"] = json!({"file": "ui/sounds/thud.wav", "volume": 1.0});
    let own_work = json!({
        "title": "Thud", "author": "Publisher", "source_url": "", "licence": "own-work", "attribution": ""
    });
    BTreeMap::from([
        ("ui/effects.json".to_owned(), canonical_json_bytes(&file)),
        ("ui/sounds/shot.mp3".to_owned(), mp3(10)),
        ("ui/sounds/thud.wav".to_owned(), wav(500, 16)),
        (
            "ui/sounds/sources.json".to_owned(),
            sources(
                json!({"ui/sounds/shot.mp3": credit("CC-BY-4.0", "Shot by A. Person, CC BY 4.0"), "ui/sounds/thud.wav": own_work}),
            ),
        ),
    ])
}

fn refusal(files: &BTreeMap<String, Vec<u8>>) -> (String, String) {
    let error = check_effect_files("pneuma.test", files).unwrap_err();
    assert_eq!(error.code(), Some("package_effects_invalid"), "{error:?}");
    let diagnostic = &error.diagnostics()[0];
    (diagnostic.file.clone().unwrap(), diagnostic.message.clone())
}

#[test]
fn packaged_sounds_need_a_good_file_and_a_source() {
    assert!(check_effect_files("pneuma.test", &BTreeMap::new()).unwrap().is_none());
    let file = check_effect_files("pneuma.test", &sound_package()).unwrap().unwrap();
    assert!(matches!(&file.sounds["shot"], Sound::Packaged(sound) if sound.volume == 0.65));

    let changed = |path: &str, bytes: Option<Vec<u8>>| {
        let mut files = sound_package();
        match bytes {
            Some(bytes) => files.insert(path.to_owned(), bytes),
            None => files.remove(path),
        };
        refusal(&files)
    };
    let source = "ui/sounds/sources.json";
    let cases = [
        (changed("ui/sounds/shot.mp3", Some(mp3(160))), "ui/sounds/shot.mp3", "plays for 4179 ms"),
        (changed("ui/sounds/thud.wav", Some(wav(4100, 16))), "ui/sounds/thud.wav", "plays for 4100 ms"),
        (changed("ui/sounds/thud.wav", Some(wav(100, 8))), "ui/sounds/thud.wav", "is not 16-bit PCM"),
        (
            changed("ui/sounds/shot.mp3", Some(mp3(3)[..900].to_vec())),
            "ui/sounds/shot.mp3",
            "ends inside the frame",
        ),
        (
            changed("ui/sounds/shot.mp3", Some(b"not audio".to_vec())),
            "ui/sounds/shot.mp3",
            "is not MPEG layer III",
        ),
        (
            changed("ui/sounds/shot.mp3", None),
            "ui/effects.json",
            "'ui/sounds/shot.mp3' is not in the package",
        ),
        (changed("ui/sounds/extra.mp3", Some(mp3(1))), "ui/sounds/extra.mp3", "is not used by any sound"),
        (
            changed("ui/props/rifle.svg", Some(b"<svg/>".to_vec())),
            "ui/props/rifle.svg",
            "prop drawings are not accepted",
        ),
        (
            changed(source, Some(sources(json!({"ui/sounds/thud.wav": credit("CC0-1.0", "")})))),
            source,
            "files.ui/sounds/shot.mp3: missing",
        ),
        (
            changed(
                source,
                Some(sources(json!({
                    "ui/sounds/shot.mp3": credit("CC-BY-3.0", " "),
                    "ui/sounds/thud.wav": credit("CC0-1.0", "")
                }))),
            ),
            source,
            "a CC BY licence needs its attribution text",
        ),
        (
            changed(
                source,
                Some(sources(json!({
                    "ui/sounds/shot.mp3": credit("CC-BY-NC-4.0", "x"),
                    "ui/sounds/thud.wav": credit("CC0-1.0", "")
                }))),
            ),
            source,
            "unknown variant `CC-BY-NC-4.0`",
        ),
        (
            changed(
                source,
                Some(sources(json!({
                    "ui/sounds/shot.mp3": credit("CC0-1.0", ""),
                    "ui/sounds/thud.wav": credit("CC0-1.0", ""),
                    "ui/sounds/gone.wav": credit("CC0-1.0", "")
                }))),
            ),
            source,
            "files.ui/sounds/gone.wav: no sound plays this file",
        ),
    ];
    for ((file, message), expected_file, expected) in cases {
        assert_eq!(file, expected_file, "{message}");
        assert!(message.contains(expected), "{expected:?} not in {message:?}");
    }
    let damaged = |edit: &dyn Fn(&mut Vec<u8>)| {
        let mut bytes = wav(100, 16);
        edit(&mut bytes);
        changed("ui/sounds/thud.wav", Some(bytes)).1
    };
    assert!(damaged(&|bytes| bytes.push(0)).contains("has a RIFF size that does not match the file"));
    assert!(damaged(&|bytes| bytes[12..16].copy_from_slice(b"LIST"))
        .contains("has its sound data before its format"));
    let mut tag = mp3(2);
    tag[6] = 0x80;
    assert!(changed("ui/sounds/shot.mp3", Some(tag)).1.contains("has a damaged ID3 tag"));
    let mut mixed = mp3(1);
    let start = mixed.len();
    mixed.extend_from_slice(&[0xFF, 0xFB, 0x94, 0x00]);
    mixed.resize(start + 384, 0);
    assert!(changed("ui/sounds/shot.mp3", Some(mixed)).1.contains("changes sample rate between frames"));
    assert!(damaged(&|bytes| bytes[8..12].copy_from_slice(b"WAVX")).contains("is not a WAV file"));
    let fast = changed("ui/sounds/thud.wav", Some(wav_at(100, 16, 96000, 1))).1;
    assert!(fast.contains("is not mono or stereo at 8000 to 48000 Hz"), "{fast}");
    let set_u32 = |bytes: &mut Vec<u8>, at: usize, value: usize| {
        bytes[at..at + 4].copy_from_slice(&u32::try_from(value).unwrap().to_le_bytes());
    };
    let half_sample = damaged(&|bytes| {
        bytes.pop();
        let (riff, data) = (bytes.len() - 8, bytes.len() - 44);
        set_u32(bytes, 4, riff);
        set_u32(bytes, 40, data);
    });
    assert!(half_sample.contains("has sound data that is not whole samples"), "{half_sample}");
    assert!(damaged(&|bytes| bytes[36..40].copy_from_slice(b"junk")).contains("has no sound data"));
    assert!(
        damaged(&|bytes| set_u32(bytes, 40, 5000)).contains("has a chunk that runs past the end of the file")
    );
    assert!(changed("ui/sounds/shot.mp3", Some(mp3(0))).1.contains("has no audio frames"));
    let mut cut = mp3(1);
    cut.extend_from_slice(&[0xFF, 0xFB]);
    assert!(changed("ui/sounds/shot.mp3", Some(cut)).1.contains("ends inside a frame header at byte"));
    let mut silent = BTreeMap::from([
        ("ui/effects.json".to_owned(), canonical_json_bytes(&example())),
        (source.to_owned(), sources(json!({}))),
    ]);
    assert_eq!(
        refusal(&silent),
        (source.to_owned(), format!("{source}: is not used: the package has no sound files"))
    );
    silent.remove(source);
    assert!(check_effect_files("pneuma.test", &silent).unwrap().is_some());
    let (file, message) = changed("ui/sounds/thud.wav", Some(vec![0; 300_000]));
    assert_eq!(
        (file.as_str(), message.as_str()),
        ("ui/sounds/thud.wav", "ui/sounds/thud.wav: is 300000 bytes, above its limit")
    );
    let bad_sources = [
        (json!({"format": 2, "files": {}}), "format: must be 1"),
        (
            json!({"format": 1, "files": {"ui/sounds/shot.mp3": {"title": " ", "author": "A", "source_url": "https://x.org", "licence": "CC0-1.0", "attribution": ""}}}),
            "title: 1 to 500 characters",
        ),
        (
            json!({"format": 1, "files": {"ui/sounds/shot.mp3": {"title": "T", "author": "A", "source_url": "", "licence": "CC0-1.0", "attribution": ""}}}),
            "source_url: a web address",
        ),
        (
            json!({"format": 1, "files": {"ui/sounds/shot.mp3": {"title": "T", "author": "A", "source_url": "https://x.org", "licence": "CC0-1.0", "attribution": "", "year": 2026}}}),
            "unknown field `year`",
        ),
    ];
    for (value, expected) in bad_sources {
        let (file, message) = changed(source, Some(canonical_json_bytes(&value)));
        assert_eq!(file, source);
        assert!(message.contains(expected), "{expected:?} not in {message:?}");
    }

    // Seventeen files of about 250 KiB each pass one by one and fail together.
    let mut big = example();
    let mut files = BTreeMap::new();
    let mut entries = serde_json::Map::new();
    for index in 0..17 {
        let path = format!("ui/sounds/big{index}.wav");
        big["sounds"][format!("big{index}")] = json!({"file": path, "volume": 1.0});
        files.insert(path.clone(), wav_at(1300, 16, 48000, 2));
        entries.insert(path, credit("CC0-1.0", ""));
    }
    files.insert("ui/effects.json".into(), canonical_json_bytes(&big));
    files.insert(source.into(), sources(Json::Object(entries)));
    let (file, message) = refusal(&files);
    assert_eq!(file, "ui/sounds/");
    assert!(message.contains("sound files total"), "{message}");

    let mut no_file = sound_package();
    no_file.remove("ui/effects.json");
    let (file, message) = refusal(&no_file);
    assert!(
        file.starts_with("ui/sounds/") && message.contains("the package has no ui/effects.json"),
        "{message}"
    );
}
