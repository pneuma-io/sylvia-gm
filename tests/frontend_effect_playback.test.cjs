const test = require('node:test');
const assert = require('node:assert/strict');
require('../src-tauri/frontend/effect-components.js');
const { create, STORAGE_KEY } = require('../src-tauri/frontend/effect-playback.js');
const { shotRecord, shotEffects } = require('./frontend_effect_instances.cjs');

// TD's frozen shot cues reach the page as the instances the owner resolves from them.
const record = (action_id, revision, shots, unavailable = false) => shotRecord(action_id, revision, shots, unavailable);
const waveform = (item) => item.spec.layers[0].waveform;

function clock() {
  let time = 1000;
  let id = 0;
  const jobs = new Map();
  return {
    now: () => time,
    schedule(fn, delay) { jobs.set(++id, { at: time + delay, fn }); return id; },
    cancel(job) { jobs.delete(job); },
    advance(ms) {
      const target = time + ms;
      while (true) {
        const next = [...jobs].filter(([, job]) => job.at <= target).sort((a, b) => a[1].at - b[1].at || a[0] - b[0])[0];
        if (!next) break;
        time = next[1].at;
        jobs.delete(next[0]);
        next[1].fn();
      }
      time = target;
    },
  };
}

function storage(seed) {
  const values = new Map(Object.entries(seed || {}));
  return { getItem: (key) => values.get(key) || null, setItem: (key, value) => values.set(key, value), values };
}

function shot(delay = 0, overrides = {}) {
  return {
    map_id: 'map', origin: [0, 0, 0], destination: [10, 0, 0], delay_ms: delay, miss: false,
    contacts: [{ point: [5, 0, 0], cue: 'cover' }],
    style: {
      color: '#ffcc00', width: 2, travel_ms: 100, impact_ms: 100,
      fire_sound: { waveform: 'noise', frequency: 100, end_frequency: 80, duration_ms: 20, volume: 0.8 },
      cues: { cover: { color: '#00ccff', sound: { waveform: 'sine', frequency: 300, end_frequency: 100, duration_ms: 30, volume: 0.5 } } },
    },
    ...overrides,
  };
}

function harness(options = {}) {
  const timer = clock();
  const played = [];
  const stopped = [];
  const player = create({ storage: options.storage || storage(), now: timer.now, schedule: timer.schedule,
    cancel: timer.cancel, audio: { play(spec, volume) { played.push({ at: timer.now(), spec, volume }); return { stop: () => stopped.push(timer.now()) }; } } });
  return { timer, player, played, stopped };
}

test('uses every backend cue delay in a burst and never invents spacing', async () => {
  const h = harness();
  h.player.enter('session:g1', 4);
  await h.player.unlockAudio();
  h.player.ingest('session:g1', 5, [record('burst', 5, [shot(0), shot(75), shot(150)])]);
  h.timer.advance(151);
  assert.deepEqual(h.played.filter((item) => waveform(item) === 'noise').map((item) => item.at), [1000, 1075, 1150]);
  const muzzles = h.player.snapshot().active.filter((item) => item.effect.style === 'muzzle');
  assert.deepEqual(muzzles.map((item) => item.start_ms), [1000, 1075, 1150]);
});

test('actions that arrive together play in order, each after the last one has arrived', async () => {
  const h = harness();
  h.player.enter('session:g1', 0);
  await h.player.unlockAudio();
  // One beat releases a move and then an attack; they arrive in either order.
  h.player.ingest('session:g1', 2, [record('attack', 2, [shot(0)]), record('move', 1, [shot(0)])]);
  const muzzles = h.player.snapshot().active.filter((item) => item.effect.style === 'muzzle');
  // The first tracer arrives after its 100 ms travel; the next action starts 250 ms later.
  assert.deepEqual(muzzles.map((item) => [item.id, item.start_ms]), [['move:s0.0', 1000], ['attack:s0.0', 1350]]);
  h.timer.advance(400);
  assert.deepEqual(h.played.filter((item) => waveform(item) === 'noise').map((item) => item.at), [1000, 1350]);
  // An action that arrives on its own later starts when it arrives.
  h.player.ingest('session:g1', 3, [record('later', 3, [shot(0)])]);
  const later = h.player.snapshot().active.find((item) => item.id === 'later:s0.0');
  assert.equal(later.start_ms, 1400);
});

test('deduplicates action refreshes without restarting visuals or sounds', async () => {
  const h = harness();
  h.player.enter('session:g1', 0);
  await h.player.unlockAudio();
  const entry = record('one', 1, [shot(40)]);
  h.player.ingest('session:g1', 1, [entry]);
  h.timer.advance(10);
  h.player.ingest('session:g1', 1, [entry]);
  // A muzzle flash, a tracer and the cover impact, once.
  assert.equal(h.player.snapshot().active.length, 3);
  h.timer.advance(40);
  assert.equal(h.played.filter((item) => waveform(item) === 'noise').length, 1);
});

test('scope changes and leave-return establish a fresh baseline without backlog', async () => {
  const h = harness();
  h.player.enter('a:g1', 0);
  await h.player.unlockAudio();
  h.player.ingest('a:g1', 1, [record('old', 1, [shot(100)])]);
  h.player.enter('b:g1', 8);
  assert.equal(h.player.snapshot().active.length, 0);
  assert.equal(h.player.ingest('a:g1', 2, [record('wrong', 2, [shot()])]), false);
  h.timer.advance(200);
  assert.equal(h.played.length, 0);
  h.player.leave();
  h.player.enter('a:g2', 12);
  h.player.ingest('a:g2', 12, [record('old-again', 12, [shot()])]);
  assert.equal(h.player.snapshot().active.length, 0);
});

test('transfers wall-time playback to a child without duplicate audio or finished cues', async () => {
  const main = harness();
  main.player.enter('a:g1', 0);
  await main.player.unlockAudio();
  main.player.ingest('a:g1', 1, [record('one', 1, [shot(50)])]);
  main.timer.advance(75);
  const packet = main.player.snapshot();
  const child = harness();
  child.timer.advance(75);
  assert.equal(child.player.receive(packet), true);
  assert.equal(child.player.snapshot().active[0].start_ms, 1050);
  child.timer.advance(200);
  assert.equal(child.played.length, 0);
  assert.equal(child.player.snapshot().active.length, 0);
  assert.equal(await child.player.unlockAudio(), false);
});

test('persists settings, stops sound on mute, and changes visuals immediately', async () => {
  const backing = storage();
  const h = harness({ storage: backing });
  h.player.enter('a:g1', 0);
  await h.player.unlockAudio();
  h.player.ingest('a:g1', 1, [record('one', 1, [shot()])]);
  h.timer.advance(1);
  h.player.configure({ muted: true, visual: 'off' });
  assert.ok(h.stopped.length > 0);
  assert.equal(h.player.frame('map', ([x, y]) => [x, y]), '');
  h.player.configure({ muted: false, visual: 'static', volume: 0.25 });
  const svg = h.player.frame('map', ([x, y]) => [x, y]);
  assert.match(svg, /^<svg/);
  assert.match(svg, /polyline/);
  assert.deepEqual(JSON.parse(backing.values.get(STORAGE_KEY)), { visual: 'static', volume: 0.25, muted: false });
});

test('renders valid fire-sound-null cues without attempting audio', async () => {
  const h = harness();
  h.player.enter('a:g1', 0);
  await h.player.unlockAudio();
  const silent = shot();
  silent.style.fire_sound = null;
  silent.style.cues.cover.sound = null;
  h.player.ingest('a:g1', 1, [record('silent', 1, [silent])]);
  h.timer.advance(60);
  assert.match(h.player.frame('map', ([x, y]) => [x, y]), /^<svg/);
  assert.equal(h.played.length, 0);
});

test('unavailable records still play their valid instances and discard malformed ones', () => {
  const h = harness();
  h.player.enter('a:g1', 0);
  const partial = record('partial', 1, [shot(0, { miss: true })], true);
  partial.effects.push({ ...partial.effects[1], id: 's1.1', points: [[0, 0, 0], [null, 0, 0]] });
  h.player.ingest('a:g1', 1, [partial]);
  assert.deepEqual(h.player.snapshot().active.map((item) => item.id), ['partial:s0.0', 'partial:s0.1']);
});

test('skip clears playback and sound without rewinding the revision watermark', async () => {
  const h = harness();
  h.player.enter('a:g1', 0);
  await h.player.unlockAudio();
  const entry = record('one', 1, [shot()]);
  h.player.ingest('a:g1', 1, [entry]);
  h.player.skip();
  h.player.ingest('a:g1', 1, [entry]);
  assert.equal(h.player.snapshot().revision, 1);
  assert.equal(h.player.snapshot().active.length, 0);
});

test('renders ordered tracer and penetration markers from projected safe points', () => {
  const h = harness();
  h.player.enter('a:g1', 0);
  const value = shot(0, { destination: [15, 0, 0], contacts: [
    { point: [5, 0, 0], cue: 'penetration' }, { point: [10, 0, 0], cue: 'stop' },
  ] });
  value.style.cues = {
    penetration: { color: '#ff00ff', sound: null }, stop: { color: '#ffffff', sound: null },
  };
  h.player.ingest('a:g1', 1, [record('one', 1, [value])]);
  h.timer.advance(70);
  const svg = h.player.frame('map', ([x, y]) => [x * 10, y]);
  assert.match(svg, /<line/);
  assert.match(svg, /data-cue="penetration"/);
  assert.match(svg, /data-cue="stop"/);
  assert.ok(svg.indexOf('penetration') < svg.indexOf('stop'));
});

test('uses distinct fixed marker shapes in motion and static modes', () => {
  const h = harness();
  h.player.enter('a:g1', 0);
  const value = shot(0, { destination: [20, 0, 0], contacts: [
    { point: [4, 0, 0], cue: 'character' }, { point: [8, 0, 0], cue: 'cover' },
    { point: [12, 0, 0], cue: 'stop' }, { point: [16, 0, 0], cue: 'penetration' },
  ] });
  value.style.cues = {
    character: { color: '#111111', sound: null }, cover: { color: '#222222', sound: null },
    stop: { color: '#333333', sound: null }, penetration: { color: '#444444', sound: null },
  };
  h.player.ingest('a:g1', 1, [record('markers', 1, [value])]);
  h.timer.advance(90);
  let svg = h.player.frame('map', ([x, y]) => [x, y]);
  assert.match(svg, /<circle[^>]+data-cue="character"/);
  assert.match(svg, /<rect[^>]+data-cue="cover"/);
  assert.match(svg, /<polygon[^>]+data-cue="stop"/);
  assert.match(svg, /<path[^>]+data-cue="penetration"/);
  h.player.configure({ visual: 'static' });
  svg = h.player.frame('map', ([x, y]) => [x, y]);
  assert.match(svg, /<circle[^>]+data-cue="character"/);
  assert.match(svg, /<rect[^>]+data-cue="cover"/);
  assert.match(svg, /<polygon[^>]+data-cue="stop"/);
  assert.match(svg, /<path[^>]+data-cue="penetration"/);
});

test('aligns visual impact arrival to the same 3D segment fractions as audio', () => {
  const h = harness();
  h.player.enter('a:g1', 0);
  const value = shot(0, { destination: [10, 0, 9], contacts: [{ point: [1, 0, 9], cue: 'cover' }] });
  h.player.ingest('a:g1', 1, [record('depth', 1, [value])]);
  h.timer.advance(40);
  assert.doesNotMatch(h.player.frame('map', ([x, y]) => [x, y]), /data-cue="cover"/);
  h.timer.advance(20);
  assert.match(h.player.frame('map', ([x, y]) => [x, y]), /data-cue="cover"/);
});

test('a miss fades its tracer without impact markers or impact sound', async () => {
  const h = harness();
  h.player.enter('a:g1', 0);
  await h.player.unlockAudio();
  h.player.ingest('a:g1', 1, [record('miss', 1, [shot(0, { miss: true })])]);
  h.timer.advance(50);
  const svg = h.player.frame('map', ([x, y]) => [x, y]);
  assert.match(svg, /<line/);
  assert.doesNotMatch(svg, /data-cue=/);
  assert.deepEqual(h.played.map(waveform), ['noise']);
});

test('fails malformed packets, instances, colors, and projections closed', () => {
  const h = harness();
  assert.equal(h.player.enter('', 0), false);
  h.player.enter('a:g1', 0);
  h.player.ingest('a:g1', 1, [record('bad', 1, [shot(0, { origin: [NaN, 0, 0] })])]);
  assert.equal(h.player.snapshot().active.length, 0);
  h.player.ingest('a:g1', 2, [record('bad-color', 2, [shot(0, { miss: true, style: { ...shot().style, color: 'red' } })])]);
  assert.equal(h.player.snapshot().active.length, 0);
  assert.equal(h.player.receive({ scope: 'a:g1', revision: 2, active: 'wrong' }), false);
  h.player.ingest('a:g1', 3, [record('ok', 3, [shot()])]);
  assert.equal(h.player.frame('map', () => [Infinity, 0]), '');
});

test('strictly rejects coerced points, unknown looks, out-of-range numbers and too many points', () => {
  const h = harness();
  h.player.enter('a:g1', 0);
  const [muzzle, tracer] = shotEffects(shot(0, { miss: true }));
  const invalid = [
    { ...muzzle, points: [['0', 0, 0]] }, { ...muzzle, points: [[false, 0, 0]] },
    { ...muzzle, points: [[null, 0, 0]] }, { ...muzzle, style: 'laser' }, { ...muzzle, style: 'orb' },
    { ...muzzle, component: 'prop_motion' }, { ...muzzle, start_ms: 600001 }, { ...tracer, duration_ms: '90' },
    { ...tracer, points: Array.from({ length: 67 }, (_, x) => [x, 0, 0]) },
    { ...muzzle, palette: { ...muzzle.palette, core: 'red' } }, { ...muzzle, outcome: 'graze' },
    { ...muzzle, sound: { layers: [{ waveform: 'pulse', frequency: 100, duration_ms: 20, volume: 1 }] } },
    { ...muzzle, sound: { file: '../secret.wav', volume: 1 } }, { ...muzzle, label: 7 }, { ...muzzle, width: 40 },
  ];
  invalid.forEach((value, index) => h.player.ingest('a:g1', index + 1,
    [{ action_id: `bad-${index}`, revision: index + 1, unavailable: false, effects: [value] }]));
  assert.equal(h.player.snapshot().active.length, 0);
});

test('audio adapter failures and unavailable WebAudio fail quietly', async () => {
  const timer = clock();
  const player = create({ now: timer.now, schedule: timer.schedule, cancel: timer.cancel,
    audio: { play() { throw new Error('device failed'); } } });
  player.enter('a:g1', 0);
  assert.equal(await player.unlockAudio(), true);
  player.ingest('a:g1', 1, [record('one', 1, [shot()])]);
  assert.doesNotThrow(() => timer.advance(100));

  const previous = globalThis.AudioContext;
  delete globalThis.AudioContext;
  try { assert.equal(await create().unlockAudio(), false); } finally { globalThis.AudioContext = previous; }
});

test('native WebAudio schedules a burst on its audio clock before JS timers run', async () => {
  const timer = clock();
  const starts = [];
  const manualStops = [];
  const parameter = () => ({
    setValueAtTime() {}, linearRampToValueAtTime() {}, exponentialRampToValueAtTime() {},
  });
  class AudioContextMock {
    constructor() { this.state = 'running'; this.currentTime = 4; this.sampleRate = 1000; this.destination = {}; }
    createGain() { return { gain: parameter(), connect: () => this.destination }; }
    createBuffer() { return { getChannelData: () => new Float32Array(80) }; }
    createBufferSource() {
      return {
        connect: (next) => next,
        start(at) { starts.push(at); },
        stop(at) { if (at === undefined) manualStops.push(true); },
      };
    }
    createBiquadFilter() {
      return { type: '', frequency: parameter(), connect: (next) => next };
    }
    createOscillator() {
      return { type: '', frequency: parameter(), connect: (next) => next, start() {}, stop() {} };
    }
  }
  const previous = globalThis.AudioContext;
  globalThis.AudioContext = AudioContextMock;
  try {
    const player = create({ now: timer.now, schedule: timer.schedule, cancel: timer.cancel });
    player.enter('session:g1', 4);
    assert.equal(await player.unlockAudio(), true);
    player.ingest('session:g1', 5, [record('burst', 5, [shot(0), shot(80), shot(160)])]);

    assert.deepEqual(starts, [4, 4.08, 4.16]);
    player.skip();
    assert.equal(manualStops.length, 3, 'future native sources remain stoppable');
  } finally {
    globalThis.AudioContext = previous;
  }
});

test('built-in noise synthesis applies the declared frequency sweep', async () => {
  const timer = clock();
  const calls = [];
  const parameter = (name) => ({
    setValueAtTime(value) { calls.push([name, 'start', value]); },
    linearRampToValueAtTime(value) { calls.push([name, 'end', value]); },
    exponentialRampToValueAtTime() {},
  });
  class AudioContextMock {
    constructor() { this.state = 'running'; this.currentTime = 2; this.sampleRate = 1000; this.destination = {}; }
    createGain() { return { gain: parameter('gain'), connect: () => this.destination }; }
    createBuffer() { return { getChannelData: () => new Float32Array(20) }; }
    createBufferSource() { return { connect: (next) => next, start() {}, stop() {} }; }
    createBiquadFilter() {
      const filter = { type: '', frequency: parameter('filter'), connect: (next) => next };
      calls.push(['filter-created', filter]);
      return filter;
    }
  }
  const previous = globalThis.AudioContext;
  globalThis.AudioContext = AudioContextMock;
  try {
    const player = create({ now: timer.now, schedule: timer.schedule, cancel: timer.cancel });
    player.enter('a:g1', 0);
    assert.equal(await player.unlockAudio(), true);
    player.ingest('a:g1', 1, [record('noise', 1, [shot()])]);
    timer.advance(1);
    const filter = calls.find((item) => item[0] === 'filter-created')[1];
    assert.equal(filter.type, 'bandpass');
    assert.ok(calls.some((item) => item[0] === 'filter' && item[1] === 'start' && item[2] === 100));
    assert.ok(calls.some((item) => item[0] === 'filter' && item[1] === 'end' && item[2] === 80));
  } finally {
    globalThis.AudioContext = previous;
  }
});

// ---- the components ----

const components = require('../src-tauri/frontend/effect-components.js');

function view(still) {
  let state = 7;
  return {
    project: ([x, y]) => [x * 10, y * 10],
    glow: (color) => `url(#glow-${color.slice(1)})`,
    seed: () => () => (state = (state * 16807) % 2147483647) / 2147483647,
    still,
  };
}

function instance(component, style) {
  const base = {
    id: '0.0.0', map_id: 'map', component, style, start_ms: 0, travel_ms: 0, duration_ms: 600,
    points: [[1, 1, 0]], palette: { core: '#FFF3D1', glow: '#FF8A2A', edge: '#C2410C' }, sound_ms: 0,
  };
  if (component === 'projectile') return { ...base, travel_ms: 400, duration_ms: 300, points: [[0, 0, 0], [10, 0, 0]], size: 1.2, width: 2 };
  if (component === 'beam') return { ...base, travel_ms: 200, duration_ms: 400, points: [[0, 0, 0], [10, 0, 0]], width: 3 };
  if (component === 'forced_movement') return { ...base, points: [[0, 0, 0], [5, 0, 0]] };
  if (component === 'area_burst') return { ...base, points: [], area: { kind: 'sphere', center: [5, 5, 0], radius: 4, bands: [2] } };
  if (component === 'token_cue') return { ...base, label: '22', outcome: 'hit' };
  if (component === 'impact') return { ...base, heading: [1, 0, 0], width: 2, travel_ms: 100 };
  return base;
}

test('every style of every component draws a moving and a still form', () => {
  for (const [component, styles] of Object.entries(components.STYLES)) {
    for (const style of styles) {
      const item = components.instance(instance(component, style));
      assert.ok(item, `${component}.${style} is a valid instance`);
      const middle = components.lifetime(item) / 3;
      const moving = components.draw(item, middle, view(false));
      assert.ok(moving.core.length + moving.extra.length > 0, `${component}.${style} moves`);
      // A muzzle flash has no still form: still cues show the shot's line and markers only.
      if (style !== 'muzzle') assert.ok(components.draw(item, middle, view(true)).core.length > 0, `${component}.${style} is still`);
      assert.deepEqual(components.draw(item, components.lifetime(item) + 1, view(false)), { core: [], extra: [] });
    }
  }
});

test('areas fill their shape, cut to the reach where walls stop them', () => {
  const cone = components.instance({ ...instance('area_burst', 'blast'),
    area: { kind: 'cone', apex: [0, 0, 0], direction: [1, 0, 0], length: 15, radius: 7.5 } });
  assert.match(components.draw(cone, 300, view(false)).core.join(''), /<polygon/);
  const reach = [[0, 0], [6, 0], [6, 3], [0, 3]];
  const clipped = components.instance({ ...instance('area_burst', 'frost'),
    area: { kind: 'sphere', center: [0, 0, 0], radius: 20, reach } });
  const still = components.draw(clipped, 100, view(true)).core.join('');
  assert.match(still, /points="0,0 60,0 60,30 0,30"/);
});

test('a token cue label is the card value as text, never markup', () => {
  const item = components.instance({ ...instance('token_cue', 'damage'), label: '<b>22</b>' });
  const text = components.draw(item, 100, view(false)).core.join('');
  assert.match(text, /&#60;b&#62;22&#60;\/b&#62;/);
  assert.doesNotMatch(text, /<b>/);
  const plain = components.draw(components.instance(instance('token_cue', 'damage')), 100, view(false)).core.join('');
  assert.match(plain, />−22<\/text>/);
  const heal = components.draw(components.instance(instance('token_cue', 'heal')), 100, view(false)).core.join('');
  assert.match(heal, />\+22<\/text>/);
});

test('a volley plays each dart a stagger apart and the recipe ends after the last', () => {
  const volley = components.instance({ ...instance('projectile', 'dart'), count: 3, stagger_ms: 150, curve: 0.2 });
  assert.equal(components.lifetime(volley), 400 + 300 + 300);
  const lines = (at) => (components.draw(volley, at, view(false)).core.join('').match(/<line/g) || []).length;
  assert.equal(lines(100), 2);
  assert.equal(lines(320), 6);
});

test('one frame draws at most 600 elements, dropping particles before shapes', () => {
  const h = harness();
  h.player.enter('a:g1', 0);
  const effects = Array.from({ length: 120 }, (_, index) => ({
    ...instance('impact', 'flare'), id: `0.0.${index}`, points: [[index % 12, Math.floor(index / 12), 0]] }));
  h.player.ingest('a:g1', 1, [{ action_id: 'many', revision: 1, unavailable: false, effects }]);
  h.timer.advance(50);
  const svg = h.player.frame('map', ([x, y]) => [x * 10, y * 10]);
  const shapes = svg.match(/<(circle|line|polygon|polyline|rect|path|text)\b/g) || [];
  assert.equal(shapes.length, 600);
  // Every flare keeps its two core circles.
  assert.equal((svg.match(/fill="url\(#sylvia-glow-ff8a2a\)"/g) || []).length, 120);
  assert.match(svg, /<defs><radialGradient id="sylvia-glow-ff8a2a">/);
});

test('a recipe sound plays at its key moment as layered synthesis', async () => {
  const h = harness();
  h.player.enter('a:g1', 0);
  await h.player.unlockAudio();
  const layers = [
    { waveform: 'sine', frequency: 300, end_frequency: 120, duration_ms: 200, volume: 0.5, attack_ms: 10 },
    { waveform: 'noise', frequency: 900, duration_ms: 150, volume: 0.3, filter: 'lowpass' },
  ];
  const orb = { ...instance('projectile', 'orb'), sound: { layers }, sound_ms: 400 };
  const packaged = { ...instance('impact', 'flare'), id: '0.1.0', sound: { file: 'ui/sounds/boom.wav', volume: 0.8 } };
  h.player.ingest('a:g1', 1, [{ action_id: 'bolt', revision: 1, unavailable: false, effects: [orb, packaged] }]);
  h.timer.advance(401);
  assert.deepEqual(h.played.map((item) => item.at), [1000, 1400]);
  assert.deepEqual(h.played[1].spec.layers.map((layer) => [layer.waveform, layer.end_frequency, layer.filter]),
    [['sine', 120, undefined], ['noise', 900, 'lowpass']]);
  assert.deepEqual(h.played[0].spec, { file: 'ui/sounds/boom.wav', volume: 0.8 });
});
