// The effect instances the owner resolves from one of TD's frozen shot cues, as
// `crates/sylvia-app/src/effect_resolution.rs` (`shot_instances`) builds them: a muzzle flash, a
// tracer along the path and, unless the shot missed, an impact at each contact as the tracer
// reaches it. Page tests use it to feed the projection's `effects` the shape the owner sends.

const TRACER_FADE_MS = 90;
const LOOK = { cover: 'ricochet', stop: 'stop', penetration: 'spall', character: 'tick' };

const single = (color) => ({ core: color.toUpperCase(), glow: color.toUpperCase(), edge: color.toUpperCase() });
const minus = (a, b) => a.map((value, axis) => value - b[axis]);

function sound(spec) {
  if (!spec) return undefined;
  const layer = {
    waveform: spec.waveform, frequency: spec.frequency, end_frequency: spec.end_frequency,
    duration_ms: Math.round(spec.duration_ms), volume: spec.volume,
  };
  if (spec.waveform === 'noise') layer.filter = 'bandpass';
  return { layers: [layer] };
}

function shotEffects(cue, index = 0) {
  const style = cue.style;
  const points = [cue.origin, ...cue.contacts.map((contact) => contact.point), cue.destination];
  const travelled = [0];
  for (let at = 1; at < points.length; at += 1) {
    travelled.push(travelled[at - 1] + Math.hypot(...minus(points[at], points[at - 1])));
  }
  const total = travelled.at(-1);
  const fractions = travelled.map((length) => (total > 0 ? length / total : 0));
  const [start, travel, impact] = [Math.round(cue.delay_ms), Math.round(style.travel_ms), Math.round(style.impact_ms)];
  const base = (id, component, look, at, where) => ({
    id: `s${index}.${id}`, map_id: cue.map_id, component, style: look, start_ms: at, travel_ms: travel,
    duration_ms: impact, points: where, palette: single(style.color), width: style.width, sound_ms: 0,
  });
  const muzzle = { ...base('0', 'impact', 'muzzle', start, [cue.origin]), heading: minus(points[1], points[0]),
    duration_ms: travel + impact };
  if (style.fire_sound) muzzle.sound = sound(style.fire_sound);
  const tracer = { ...base('1', 'projectile', 'tracer', start, points), duration_ms: TRACER_FADE_MS };
  const instances = [muzzle, tracer];
  if (cue.miss) return instances;
  cue.contacts.forEach((contact, number) => {
    const at = start + Math.round(travel * fractions[number + 1]);
    const instance = { ...base(String(number + 2), 'impact', LOOK[contact.cue], at, [contact.point]),
      heading: minus(contact.point, points[number]), cue: contact.cue };
    const cueStyle = style.cues[contact.cue];
    if (cueStyle) {
      instance.palette = single(cueStyle.color);
      if (cueStyle.sound) instance.sound = sound(cueStyle.sound);
    }
    instances.push(instance);
  });
  return instances;
}

// One committed action's record in the projection's `effects`.
function shotRecord(actionId, revision, cues, unavailable = false) {
  return { action_id: actionId, revision, unavailable, effects: cues.flatMap((cue, index) => shotEffects(cue, index)) };
}

module.exports = { shotEffects, shotRecord };
