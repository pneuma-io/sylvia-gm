// @ts-check
// The effect components: each style draws one resolved instance at one moment as SVG markup, in
// a moving form and a still form. Nothing here names a Ruleset, a spell or a weapon; the owner
// resolves recipes into instances (docs/design/effects-system.md, sections 5 and 9).
(function (/** @type {any} */ root, /** @type {() => any} */ factory) {
  const api = factory();
  if (typeof module === 'object' && module.exports) module.exports = api;
  if (root) root.SylviaEffectComponents = api;
})(typeof window !== 'undefined' ? window : globalThis, function () {
  'use strict';
  /**
   * @typedef {{ core: string, glow: string, edge: string }} Palette
   * @typedef {{ waveform: string, frequency: number, end_frequency?: number, duration_ms: number, volume: number,
   *   attack_ms?: number, filter?: string }} SoundLayer
   * @typedef {{ layers: SoundLayer[] } | { file: string, volume: number }} Sound
   * @typedef {{ id: string, map_id: string, component: string, style: string, start_ms: number, travel_ms: number,
   *   duration_ms: number, points: number[][], heading?: number[], area?: any, palette: Palette, color?: string,
   *   size?: number, width?: number, curve?: number, arc?: number, count?: number, stagger_ms?: number,
   *   label?: string, outcome?: string, intensity?: number, cue?: string, sound?: Sound, sound_ms: number }} Instance
   * @typedef {[number, number]} Screen
   * @typedef {{ project: (point: number[]) => Screen | null, glow: (color: string) => string,
   *   seed: (salt?: string) => () => number, still: boolean }} View
   * @typedef {{ core: string[], extra: string[] }} Drawing
   */

  /** @type {Record<string, string[]>} */
  const STYLES = {
    projectile: ['orb', 'dart', 'bead', 'tracer', 'thrown'],
    beam: ['ray', 'lance', 'chain', 'tether'],
    area_burst: ['blast', 'frost', 'flash', 'shock', 'cloud', 'breach'],
    impact: ['flare', 'shatter', 'splash', 'muzzle', 'ricochet', 'stop', 'spall', 'tick'],
    token_cue: ['damage', 'heal', 'buff', 'debuff', 'condition_on', 'condition_off'],
    appear: ['summon', 'teleport', 'smoke', 'deploy', 'wreck'],
    vanish: ['summon', 'teleport', 'smoke', 'deploy', 'wreck'],
    forced_movement: ['shove', 'pull', 'slide'],
  };
  const OUTCOMES = new Set(['hit', 'critical', 'miss', 'failed', 'saved']);
  const CONTACT_CUES = new Set(['character', 'cover', 'penetration', 'stop']);
  const WAVEFORMS = new Set(['noise', 'sine', 'triangle', 'square', 'sawtooth']);
  const FILTERS = new Set(['lowpass', 'highpass', 'bandpass']);
  const AREA_KINDS = new Set(['sphere', 'cone', 'prism', 'cylinder', 'box', 'cells']);
  /** Map-unit sizes for a step that names none. */
  const DEFAULT_SIZE = { projectile: 1, impact: 3, appear: 3, vanish: 3 };

  /** @param {unknown} value @param {number} minimum @param {number} maximum */
  function finite(value, minimum, maximum) {
    if (typeof value !== 'number' || !Number.isFinite(value)) return null;
    return value >= minimum && value <= maximum ? value : null;
  }

  /** @param {unknown} value @returns {number[] | null} */
  function point(value) {
    if (!Array.isArray(value) || value.length !== 3) return null;
    return value.every((item) => typeof item === 'number' && Number.isFinite(item)) ? value.slice() : null;
  }

  /** @param {unknown} value */
  function color(value) {
    return typeof value === 'string' && /^#[0-9a-fA-F]{6}$/.test(value) ? value.toLowerCase() : null;
  }

  /** @param {any} value @returns {Sound | null | undefined} */
  function sound(value) {
    if (value === undefined || value === null) return null;
    if (!value || typeof value !== 'object') return undefined;
    if (typeof value.file === 'string') {
      const volume = finite(value.volume, 0, 1);
      return value.file.startsWith('ui/sounds/') && volume !== null ? { file: value.file, volume } : undefined;
    }
    if (!Array.isArray(value.layers) || !value.layers.length || value.layers.length > 4) return undefined;
    /** @type {SoundLayer[]} */
    const layers = [];
    for (const layer of value.layers) {
      if (!layer || !WAVEFORMS.has(layer.waveform)) return undefined;
      const frequency = finite(layer.frequency, 20, 20000);
      const end = layer.end_frequency === undefined ? frequency : finite(layer.end_frequency, 20, 20000);
      const duration = finite(layer.duration_ms, 10, 4000);
      const volume = finite(layer.volume, 0, 1);
      const attack = layer.attack_ms === undefined ? 0 : finite(layer.attack_ms, 0, 4000);
      if (frequency === null || end === null || duration === null || volume === null || attack === null)
        return undefined;
      if (layer.filter !== undefined && !FILTERS.has(layer.filter)) return undefined;
      layers.push({
        waveform: layer.waveform,
        frequency,
        end_frequency: end,
        duration_ms: duration,
        volume,
        attack_ms: attack,
        ...(layer.filter ? { filter: layer.filter } : {}),
      });
    }
    return { layers };
  }

  /**
   * One instance as the projection sent it, checked field by field, or null when any field is
   * out of shape. The page never draws what it can't read.
   * @param {any} value @returns {Instance | null}
   */
  function instance(value) {
    if (!value || typeof value !== 'object') return null;
    const styles = STYLES[value.component];
    if (!styles || !styles.includes(value.style)) return null;
    if (typeof value.id !== 'string' || !value.id || value.id.length > 64) return null;
    if (typeof value.map_id !== 'string' || !value.map_id) return null;
    const start = finite(value.start_ms, 0, 600000);
    const travel = finite(value.travel_ms, 0, 4000);
    const duration = finite(value.duration_ms, 0, 8000);
    const soundMs = finite(value.sound_ms ?? 0, 0, 8000);
    if (start === null || travel === null || duration === null || soundMs === null) return null;
    if (!Array.isArray(value.points) || value.points.length > 66) return null;
    /** @type {(number[] | null)[]} */
    const points = value.points.map(point);
    if (points.some((item) => !item)) return null;
    const palette = value.palette || {};
    const core = color(palette.core);
    const glow = color(palette.glow);
    const edge = color(palette.edge);
    if (!core || !glow || !edge) return null;
    const instanceSound = sound(value.sound);
    if (instanceSound === undefined) return null;
    /** @type {Instance} */
    const result = {
      id: value.id,
      map_id: value.map_id,
      component: value.component,
      style: value.style,
      start_ms: start,
      travel_ms: travel,
      duration_ms: duration,
      points: /** @type {number[][]} */ (points),
      palette: { core, glow, edge },
      sound_ms: soundMs,
    };
    if (instanceSound) result.sound = instanceSound;
    const optional = /** @type {const} */ ([
      ['size', 0.05, 200],
      ['width', 0.5, 12],
      ['curve', -1, 1],
      ['arc', 0, 2],
      ['count', 1, 10],
      ['stagger_ms', 0, 1000],
      ['intensity', 1, 4],
    ]);
    for (const [name, minimum, maximum] of optional) {
      if (value[name] === undefined || value[name] === null) continue;
      const number = finite(value[name], minimum, maximum);
      if (number === null) return null;
      result[name] = number;
    }
    if (value.color !== undefined && value.color !== null) {
      const tint = color(value.color);
      if (!tint) return null;
      result.color = tint;
    }
    if (value.heading !== undefined && value.heading !== null) {
      const heading = point(value.heading);
      if (!heading) return null;
      result.heading = heading;
    }
    if (value.label !== undefined && value.label !== null) {
      if (typeof value.label !== 'string' || value.label.length > 64) return null;
      result.label = value.label;
    }
    if (value.outcome !== undefined && value.outcome !== null) {
      if (!OUTCOMES.has(value.outcome)) return null;
      result.outcome = value.outcome;
    }
    if (value.cue !== undefined && value.cue !== null) {
      if (!CONTACT_CUES.has(value.cue)) return null;
      result.cue = value.cue;
    }
    if (value.area !== undefined && value.area !== null) {
      if (!value.area || typeof value.area !== 'object' || !AREA_KINDS.has(value.area.kind)) return null;
      result.area = JSON.parse(JSON.stringify(value.area));
    }
    return result;
  }

  /** @param {Instance} item */
  function travelling(item) {
    return item.component === 'projectile' || item.component === 'beam';
  }

  /** From an instance's start to its last fade. @param {Instance} item */
  function lifetime(item) {
    if (!travelling(item)) return item.duration_ms;
    const volley = ((item.count || 1) - 1) * (item.stagger_ms || 0);
    return item.travel_ms + volley + item.duration_ms;
  }

  // ---- drawing helpers ----

  /** @param {number} value */
  function n(value) {
    return Number(value.toFixed(2));
  }
  /** @param {number} value */
  function clamp01(value) {
    return Math.max(0, Math.min(1, value));
  }
  /** @param {number} value */
  function easeOut(value) {
    return 1 - Math.pow(1 - clamp01(value), 3);
  }
  /** @param {string} text */
  function escape(text) {
    return text.replace(/[&<>"']/g, (character) => `&#${character.charCodeAt(0)};`);
  }
  /** @param {Screen} at @param {number} radius @param {string} fill @param {number} opacity */
  function disc(at, radius, fill, opacity) {
    return `<circle cx="${n(at[0])}" cy="${n(at[1])}" r="${n(Math.max(0, radius))}" fill="${fill}" opacity="${n(clamp01(opacity))}"/>`;
  }
  /** @param {Screen} at @param {number} radius @param {string} stroke @param {number} width @param {number} opacity */
  function ring(at, radius, stroke, width, opacity, extra = '') {
    return `<circle cx="${n(at[0])}" cy="${n(at[1])}" r="${n(Math.max(0, radius))}" fill="none" stroke="${stroke}" stroke-width="${n(width)}" opacity="${n(clamp01(opacity))}"${extra}/>`;
  }
  /** @param {Screen} a @param {Screen} b @param {string} stroke @param {number} width @param {number} opacity */
  function line(a, b, stroke, width, opacity, cap = 'round', extra = '') {
    return `<line x1="${n(a[0])}" y1="${n(a[1])}" x2="${n(b[0])}" y2="${n(b[1])}" stroke="${stroke}" stroke-width="${n(width)}" stroke-linecap="${cap}" opacity="${n(clamp01(opacity))}"${extra}/>`;
  }
  /** @param {Screen[]} points */
  function pointList(points) {
    return points.map((item) => `${n(item[0])},${n(item[1])}`).join(' ');
  }
  /** @param {Screen[]} points @param {string} fill @param {string} stroke @param {number} width @param {number} opacity */
  function polygon(points, fill, stroke, width, opacity, extra = '') {
    return `<polygon points="${pointList(points)}" fill="${fill}" stroke="${stroke}" stroke-width="${n(width)}" opacity="${n(clamp01(opacity))}"${extra}/>`;
  }
  /** @param {Screen[]} points @param {string} stroke @param {number} width @param {number} opacity */
  function polyline(points, stroke, width, opacity, extra = '') {
    return `<polyline points="${pointList(points)}" fill="none" stroke="${stroke}" stroke-width="${n(width)}" stroke-linecap="round" stroke-linejoin="round" opacity="${n(clamp01(opacity))}"${extra}/>`;
  }
  /** @param {Screen} a @param {Screen} b @param {number} k @returns {Screen} */
  function lerp(a, b, k) {
    return [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k];
  }
  /** @param {Screen} a @param {Screen} b */
  function distance(a, b) {
    return Math.hypot(b[0] - a[0], b[1] - a[1]);
  }
  /** @param {Screen} a @param {Screen} b @returns {Screen} */
  function unit(a, b) {
    const length = distance(a, b) || 1;
    return [(b[0] - a[0]) / length, (b[1] - a[1]) / length];
  }

  /** Screen pixels per map unit at a point. @param {View} view @param {number[]} at */
  function pixelsPerUnit(view, at) {
    const origin = view.project(at);
    const across = view.project([at[0] + 1, at[1], at[2]]);
    const down = view.project([at[0], at[1] + 1, at[2]]);
    if (!origin || !across || !down) return 1;
    const scale = (distance(origin, across) + distance(origin, down)) / 2;
    return Number.isFinite(scale) && scale > 0 ? scale : 1;
  }

  /** A map direction at a point, as a screen unit vector. @param {View} view @param {number[]} at @param {number[]} heading @returns {Screen | null} */
  function screenHeading(view, at, heading) {
    const length = Math.hypot(heading[0], heading[1], heading[2]) || 1;
    const a = view.project(at);
    const b = view.project([at[0] + heading[0] / length, at[1] + heading[1] / length, at[2] + heading[2] / length]);
    if (!a || !b || distance(a, b) === 0) return null;
    return unit(a, b);
  }

  /** @param {Instance} item */
  function outcomeScale(item) {
    const base = item.outcome === 'critical' ? 1.3 : item.outcome === 'saved' || item.outcome === 'miss' ? 0.6 : 1;
    return item.intensity ? base * (0.7 + 0.15 * item.intensity) : base;
  }

  /** @returns {Drawing} */
  function empty() {
    return { core: [], extra: [] };
  }

  // A route on screen, measured in map distance so timing follows the map, not the camera.
  /** @param {View} view @param {number[][]} points */
  function route(view, points) {
    const screen = points.map((item) => view.project(item));
    if (screen.length < 2 || screen.some((item) => !item)) return null;
    const lengths = points
      .slice(1)
      .map((item, index) => Math.hypot(...item.map((value, axis) => value - points[index][axis])));
    const total = lengths.reduce((sum, value) => sum + value, 0);
    if (!Number.isFinite(total) || total <= 0) return null;
    const placed = /** @type {Screen[]} */ (screen);
    /** @param {number} along map distance from the start @returns {Screen} */
    const at = (along) => {
      let left = Math.max(0, Math.min(total, along));
      for (let index = 0; index < lengths.length; index += 1) {
        if (left <= lengths[index] || index === lengths.length - 1) {
          const k = lengths[index] > 0 ? Math.min(1, left / lengths[index]) : 0;
          return lerp(placed[index], placed[index + 1], k);
        }
        left -= lengths[index];
      }
      return placed[placed.length - 1];
    };
    return { screen: placed, lengths, total, at };
  }

  // ---- TD's gunfire, drawn by the geometry shots have always used ----

  /** The marker a contact has always had. @param {string} cue @param {Screen} at @param {string} stroke @param {number} width @param {number} opacity */
  function contactMarker(cue, at, stroke, width, opacity) {
    const radius = width * 2;
    const common = `fill="none" stroke="${stroke}" stroke-width="${n(width)}" opacity="${n(clamp01(opacity))}" data-cue="${cue}"`;
    if (cue === 'character') return `<circle cx="${n(at[0])}" cy="${n(at[1])}" r="${n(radius)}" ${common}/>`;
    if (cue === 'cover') {
      return `<rect x="${n(at[0] - radius)}" y="${n(at[1] - radius)}" width="${n(radius * 2)}" height="${n(radius * 2)}" ${common}/>`;
    }
    if (cue === 'stop') {
      /** @type {Screen[]} */
      const corners = [
        [at[0], at[1] - radius],
        [at[0] + radius, at[1]],
        [at[0], at[1] + radius],
        [at[0] - radius, at[1]],
      ];
      return `<polygon points="${pointList(corners)}" ${common}/>`;
    }
    return `<path d="M ${n(at[0] - radius)} ${n(at[1] - radius)} L ${n(at[0] + radius)} ${n(at[1] + radius)} M ${n(at[0] + radius)} ${n(at[1] - radius)} L ${n(at[0] - radius)} ${n(at[1] + radius)}" ${common}/>`;
  }

  /** @type {Record<string, string>} */
  const CONTACT_OF_STYLE = { ricochet: 'cover', stop: 'stop', spall: 'penetration', tick: 'character' };

  /** @param {Instance} item @param {number} elapsed @param {View} view @returns {Drawing} */
  function tracer(item, elapsed, view) {
    const drawing = empty();
    const path = route(view, item.points);
    if (!path) return drawing;
    const width = item.width || 2;
    if (view.still) {
      const opacity = 1 - elapsed / lifetime(item);
      drawing.core.push(polyline(path.screen, item.palette.core, width, opacity));
      return drawing;
    }
    const screenTotal = path.screen.slice(1).reduce((sum, at, index) => sum + distance(path.screen[index], at), 0) || 1;
    const progress = item.travel_ms > 0 ? Math.min(1, elapsed / item.travel_ms) : 1;
    const head = progress * path.total;
    // The streak stays about 60 screen pixels long however far the round travels.
    const streak = path.total * Math.max(0.06, Math.min(0.3, 60 / screenTotal));
    const tail = Math.max(0, head - streak);
    const fade = item.duration_ms > 0 ? Math.max(0, elapsed - item.travel_ms) / item.duration_ms : 1;
    const opacity = Math.max(0, 1 - fade);
    if (head - tail <= 0 || opacity <= 0) return drawing;
    // Butt-capped pieces with rising opacity read as one streak fading toward its tail.
    const pieces = 6;
    for (let piece = 0; piece < pieces; piece += 1) {
      const a = path.at(tail + ((head - tail) * piece) / pieces);
      const b = path.at(tail + ((head - tail) * (piece + 1)) / pieces);
      const ramp = Math.pow((piece + 1) / pieces, 1.6);
      drawing.core.push(line(a, b, item.palette.core, width * 2.4, 0.14 * ramp * opacity, 'butt'));
      drawing.core.push(line(a, b, '#fff4dc', Math.max(1, width * 0.65), ramp * opacity, 'butt'));
    }
    return drawing;
  }

  /** @param {Instance} item @param {number} elapsed @param {View} view @returns {Drawing} */
  function muzzle(item, elapsed, view) {
    const drawing = empty();
    const origin = view.project(item.points[0]);
    const direction = origin && item.heading && screenHeading(view, item.points[0], item.heading);
    if (!origin || !direction || view.still) return drawing;
    const width = item.width || 2;
    const travel = item.travel_ms || item.duration_ms / 2;
    const flashMs = Math.min(70, travel * 0.5);
    if (elapsed < flashMs) {
      const fade = 1 - elapsed / flashMs;
      const reach = (3 * width + 5) * (0.6 + 0.4 * fade);
      const half = (0.9 * width + 0.6) * fade;
      const tip = [origin[0] + direction[0] * reach, origin[1] + direction[1] * reach];
      drawing.core.push(
        `<path d="M ${n(origin[0] - direction[1] * half)} ${n(origin[1] + direction[0] * half)} L ${n(tip[0])} ${n(tip[1])} L ${n(origin[0] + direction[1] * half)} ${n(origin[1] - direction[0] * half)} Z" fill="#fff1cf" opacity="${n(fade)}"/>`,
      );
      drawing.core.push(disc(origin, 0.6 * width + 0.6, '#fffaf0', fade));
    }
    if (elapsed < item.duration_ms) {
      const k = elapsed / item.duration_ms;
      const size = Math.max(1, width * 0.6);
      drawing.extra.push(
        disc(
          [origin[0] + direction[0] * (2 + 7 * k) * size, origin[1] + direction[1] * (2 + 7 * k) * size - 2 * k],
          (1.2 + 4 * k) * size,
          '#b9c1ca',
          0.12 * (1 - k),
        ),
      );
    }
    return drawing;
  }

  /** Ricochet and stop sparks, spall chips and hit ticks, beside the contact's marker. @param {Instance} item @param {number} age @param {View} view @returns {Drawing} */
  function contact(item, age, view) {
    const drawing = empty();
    const at = view.project(item.points[0]);
    if (!at || item.duration_ms <= 0) return drawing;
    const cue = item.cue || CONTACT_OF_STYLE[item.style];
    const width = item.width || 2;
    const opacity = 1 - age / item.duration_ms;
    if (view.still) {
      // Still cues keep 0.4.1's static markers, drawn at the shot's own width.
      drawing.core.push(contactMarker(cue, at, item.palette.core, width, opacity));
      return drawing;
    }
    const direction = (item.heading && screenHeading(view, item.points[0], item.heading)) || [1, 0];
    const seed = view.seed();
    const quick = Math.min(1, age / 170);
    const scale = Math.max(1, width);
    if (item.style === 'ricochet' || item.style === 'stop') {
      if (quick < 1) {
        const back = Math.atan2(-direction[1], -direction[0]);
        for (let spark = 0; spark < 5; spark += 1) {
          const angle = back + (seed() - 0.5) * 2.4;
          const reach = (3 + seed() * 5) * scale;
          const near = reach * quick * 0.35;
          const far = reach * (0.3 + quick);
          drawing.extra.push(
            line(
              [at[0] + Math.cos(angle) * near, at[1] + Math.sin(angle) * near],
              [at[0] + Math.cos(angle) * far, at[1] + Math.sin(angle) * far],
              '#ffe3b8',
              1,
              1 - quick,
            ),
          );
        }
      }
      drawing.extra.push(
        disc(
          [at[0] - direction[0] * 3 * (1 - opacity), at[1] - direction[1] * 3 * (1 - opacity) - 2 * (1 - opacity)],
          (1.5 + 6 * (1 - opacity)) * scale * 0.6,
          '#9ea8b3',
          0.3 * opacity,
        ),
      );
    } else if (item.style === 'spall' && quick < 1) {
      for (let chip = 0; chip < 4; chip += 1) {
        const angle = Math.atan2(direction[1], direction[0]) + (seed() - 0.5) * 1.1;
        const reach = (3 + seed() * 6) * scale * (0.2 + quick);
        drawing.extra.push(
          disc([at[0] + Math.cos(angle) * reach, at[1] + Math.sin(angle) * reach], 0.8, '#d8cbb0', 1 - quick),
        );
      }
    } else if (item.style === 'tick' && age < 340) {
      const reach = (5 + 2.5 * quick) * scale * 0.7;
      const tick = 3 * scale * 0.7;
      const fade = Math.max(0, 1 - Math.max(0, age - 120) / 220);
      for (const [sx, sy] of [
        [1, 1],
        [-1, 1],
        [1, -1],
        [-1, -1],
      ]) {
        const ux = sx * 0.707;
        const uy = sy * 0.707;
        drawing.extra.push(
          line(
            [at[0] + ux * reach, at[1] + uy * reach],
            [at[0] + ux * (reach + tick), at[1] + uy * (reach + tick)],
            '#fff4ef',
            1.5,
            fade,
          ),
        );
      }
    }
    drawing.core.push(
      contactMarker(
        cue,
        at,
        item.palette.core,
        Math.max(1, width * 0.7) * (1 + (age / item.duration_ms) * 0.4),
        opacity,
      ),
    );
    return drawing;
  }

  // ---- projectiles ----

  /**
   * One flight's screen position at `k` (0 to 1): along a path's contacts, or bent by `curve`
   * and lifted by `arc` between two points.
   * @param {NonNullable<ReturnType<typeof route>>} path @param {number} k @param {number} curve @param {number} arc
   * @returns {Screen}
   */
  function flight(path, k, curve, arc) {
    const base = path.at(k * path.total);
    if (path.screen.length !== 2 || (!curve && !arc)) return base;
    const [a, b] = path.screen;
    const length = distance(a, b);
    const across = unit(a, b);
    const bend = Math.sin(Math.PI * k);
    return [
      base[0] - across[1] * curve * length * 0.5 * bend,
      base[1] + across[0] * curve * length * 0.5 * bend - arc * length * 0.25 * bend,
    ];
  }

  /** @param {Instance} item @param {number} elapsed @param {View} view @returns {Drawing} */
  function projectile(item, elapsed, view) {
    if (item.style === 'tracer') return tracer(item, elapsed, view);
    const drawing = empty();
    const path = route(view, item.points);
    if (!path) return drawing;
    const count = item.count || 1;
    const scale = pixelsPerUnit(view, item.points[0]);
    const radius = Math.max(1.5, Math.min(40, (item.size || DEFAULT_SIZE.projectile) * scale));
    const tint = item.color || item.palette.core;
    const arc = item.arc ?? (item.style === 'thrown' || item.style === 'bead' ? 0.4 : 0);
    for (let shot = 0; shot < count; shot += 1) {
      const age = elapsed - shot * (item.stagger_ms || 0);
      if (age < 0 || age > item.travel_ms + item.duration_ms) continue;
      // A volley spreads its flights over slightly different curves.
      const spread = count > 1 ? (shot / (count - 1) - 0.5) * 0.6 : 0;
      const curve = Math.max(-1, Math.min(1, (item.curve || 0) + spread));
      if (view.still) {
        const opacity = 1 - age / (item.travel_ms + item.duration_ms);
        const samples = Array.from({ length: 13 }, (_, index) => flight(path, index / 12, curve, arc));
        drawing.core.push(polyline(samples, tint, Math.max(1, item.width || 2), opacity));
        continue;
      }
      const k = item.travel_ms > 0 ? Math.min(1, age / item.travel_ms) : 1;
      const fade = age > item.travel_ms && item.duration_ms > 0 ? 1 - (age - item.travel_ms) / item.duration_ms : 1;
      const head = flight(path, k, curve, arc);
      const behind = flight(path, Math.max(0, k - 0.04), curve, arc);
      const direction = unit(behind, head);
      if (item.style === 'orb') {
        for (let step = 1; step <= 5; step += 1) {
          const trail = flight(path, Math.max(0, k - step * 0.035), curve, arc);
          drawing.extra.push(disc(trail, radius * (1 - step * 0.14), item.palette.glow, (0.45 - step * 0.08) * fade));
        }
        drawing.core.push(disc(head, radius * 2, view.glow(item.palette.glow), fade));
        drawing.core.push(disc(head, radius * 0.6, tint, fade));
      } else if (item.style === 'dart') {
        const tail = [head[0] - direction[0] * radius * 3, head[1] - direction[1] * radius * 3];
        const trail = flight(path, Math.max(0, k - 0.18), curve, arc);
        drawing.extra.push(line(trail, head, item.palette.glow, Math.max(1, radius * 0.5), 0.35 * fade));
        drawing.core.push(line(/** @type {Screen} */ (tail), head, item.palette.glow, Math.max(2, radius), 0.6 * fade));
        drawing.core.push(line(/** @type {Screen} */ (tail), head, tint, Math.max(1, radius * 0.4), fade));
      } else if (item.style === 'bead') {
        const trail = flight(path, Math.max(0, k - 0.1), curve, arc);
        drawing.extra.push(line(trail, head, item.palette.edge, 1, 0.5 * fade));
        drawing.core.push(disc(head, radius * 1.4, view.glow(item.palette.glow), fade));
        drawing.core.push(disc(head, radius * 0.45, tint, fade));
      } else {
        // thrown: a small tumbling shape, no glow.
        const turn = age * 0.02;
        const half = radius * 0.8;
        /** @type {Screen[]} */
        const corners = [0, 1, 2, 3].map((corner) => [
          head[0] + Math.cos(turn + (corner * Math.PI) / 2) * half,
          head[1] + Math.sin(turn + (corner * Math.PI) / 2) * half,
        ]);
        drawing.core.push(polygon(corners, tint, item.palette.edge, 1, fade));
      }
    }
    return drawing;
  }

  // ---- beams ----

  /** @param {Instance} item @param {number} elapsed @param {View} view @returns {Drawing} */
  function beam(item, elapsed, view) {
    const drawing = empty();
    const path = route(view, item.points);
    if (!path) return drawing;
    const width = item.width || 3;
    const tint = item.color || item.palette.core;
    const life = item.travel_ms + item.duration_ms;
    if (view.still) {
      drawing.core.push(polyline(path.screen, tint, width, 1 - elapsed / life));
      return drawing;
    }
    const grow = item.travel_ms > 0 ? easeOut(elapsed / item.travel_ms) : 1;
    const hold = item.travel_ms + item.duration_ms * 0.6;
    const opacity = elapsed <= hold ? 1 : 1 - (elapsed - hold) / (item.duration_ms * 0.4 || 1);
    const reach = grow * path.total;
    const steps = Math.max(2, Math.min(24, Math.ceil(path.screen.length * 4)));
    /** @type {Screen[]} */
    let shape = Array.from({ length: steps + 1 }, (_, index) => path.at((reach * index) / steps));
    if (item.style === 'chain') {
      // Lightning: a jagged line that re-forms every 60 ms, the same on every redraw.
      const seed = view.seed(String(Math.floor(elapsed / 60)));
      shape = shape.map((at, index) => {
        if (index === 0 || index === shape.length - 1) return at;
        const across = unit(shape[index - 1], shape[index + 1]);
        const offset = (seed() - 0.5) * 12;
        return [at[0] - across[1] * offset, at[1] + across[0] * offset];
      });
    } else if (item.style === 'tether') {
      // A soft sag that breathes.
      const sag = Math.min(18, path.total * 0.08) * (1 + 0.2 * Math.sin(elapsed / 120));
      shape = shape.map((at, index) => [at[0], at[1] + Math.sin((Math.PI * index) / steps) * sag]);
    }
    const soft = item.style === 'tether' ? 0.6 : 1;
    drawing.core.push(polyline(shape, item.palette.glow, width * 3, 0.3 * opacity * soft));
    drawing.core.push(polyline(shape, tint, item.style === 'lance' ? width * 1.6 : width, opacity * soft));
    if (item.style === 'lance' || item.style === 'ray') {
      drawing.extra.push(disc(shape[shape.length - 1], width * 2.5, view.glow(item.palette.glow), opacity));
    }
    return drawing;
  }

  // ---- areas ----

  /**
   * The area's footprint as screen polygons, with its origin for growing from.
   * @param {any} area @param {View} view
   * @returns {{ polygons: Screen[][], origin: Screen, center: number[], bands: number[], radial: boolean } | null}
   */
  function footprint(area, view) {
    /** @param {number[][]} points */
    const placed = (points) => {
      const screen = points.map((item) => view.project(item));
      return screen.some((item) => !item) ? null : /** @type {Screen[]} */ (screen);
    };
    /** @param {number[]} center @param {number} radius @param {number} from @param {number} to @param {number} count */
    const arcPoints = (center, radius, from, to, count) =>
      Array.from({ length: count + 1 }, (_, index) => {
        const angle = from + ((to - from) * index) / count;
        return [center[0] + Math.cos(angle) * radius, center[1] + Math.sin(angle) * radius, center[2]];
      });
    /** @type {number[] | null} */
    let center;
    /** @type {number[][][]} */
    let shapes;
    let radial = false;
    if (area.kind === 'sphere' || area.kind === 'cylinder') {
      center = point(area.center);
      const radius = finite(area.radius, 0, 10000);
      if (!center || !radius) return null;
      shapes = [arcPoints(center, radius, 0, Math.PI * 2, 36).slice(0, 36)];
      radial = true;
    } else if (area.kind === 'cone') {
      center = point(area.apex);
      const direction = point(area.direction);
      const length = finite(area.length, 0, 10000);
      const radius = finite(area.radius, 0, 10000);
      if (!center || !direction || !length || radius === null) return null;
      const facing = Math.atan2(direction[1], direction[0]);
      const half = Math.atan2(radius, length);
      shapes = [[center, ...arcPoints(center, Math.hypot(length, radius), facing - half, facing + half, 16)]];
      radial = true;
    } else if (area.kind === 'prism') {
      center = point(area.origin);
      const direction = point(area.direction);
      const length = finite(area.length, 0, 10000);
      const width = finite(area.width, 0, 10000);
      if (!center || !direction || !length || !width) return null;
      const size = Math.hypot(direction[0], direction[1]) || 1;
      const [dx, dy] = [direction[0] / size, direction[1] / size];
      const [px, py] = [(-dy * width) / 2, (dx * width) / 2];
      const z = center[2];
      shapes = [
        [
          [center[0] + px, center[1] + py, z],
          [center[0] + dx * length + px, center[1] + dy * length + py, z],
          [center[0] + dx * length - px, center[1] + dy * length - py, z],
          [center[0] - px, center[1] - py, z],
        ],
      ];
    } else if (area.kind === 'box') {
      const low = point(area.min);
      const high = point(area.max);
      if (!low || !high) return null;
      center = [(low[0] + high[0]) / 2, (low[1] + high[1]) / 2, low[2]];
      shapes = [
        [
          [low[0], low[1], low[2]],
          [high[0], low[1], low[2]],
          [high[0], high[1], low[2]],
          [low[0], high[1], low[2]],
        ],
      ];
    } else if (area.kind === 'cells') {
      const size = finite(area.cell_size, 0, 10000);
      const origin = Array.isArray(area.origin) ? area.origin : null;
      if (!size || !origin || !Array.isArray(area.cells) || !area.cells.length) return null;
      const cells = area.cells.slice(0, 400);
      shapes = cells.map((/** @type {number[]} */ cell) => {
        const [x, y] = [origin[0] + cell[0] * size, origin[1] + cell[1] * size];
        return [
          [x, y, 0],
          [x + size, y, 0],
          [x + size, y + size, 0],
          [x, y + size, 0],
        ];
      });
      const sum = shapes.reduce((total, shape) => [total[0] + shape[0][0], total[1] + shape[0][1]], [0, 0]);
      center = [sum[0] / shapes.length + size / 2, sum[1] / shapes.length + size / 2, 0];
    } else {
      return null;
    }
    // Where walls stop the area, the reach the engine worked out is what fills.
    if (Array.isArray(area.reach) && area.reach.length >= 3 && center) {
      const z = center[2];
      shapes = [area.reach.map((/** @type {number[]} */ corner) => [corner[0], corner[1], z])];
    }
    const origin = center && view.project(center);
    if (!center || !origin) return null;
    const polygons = shapes.map(placed);
    if (polygons.some((item) => !item)) return null;
    const bands = Array.isArray(area.bands)
      ? area.bands.filter((/** @type {unknown} */ band) => typeof band === 'number')
      : [];
    return { polygons: /** @type {Screen[][]} */ (polygons), origin, center, bands, radial };
  }

  /** @param {Screen[]} shape @param {Screen} origin @param {number} k @returns {Screen[]} */
  function scaled(shape, origin, k) {
    return shape.map((at) => lerp(origin, at, k));
  }

  /** @param {Instance} item @param {number} elapsed @param {View} view @returns {Drawing} */
  function segmentBurst(item, elapsed, view) {
    const drawing = empty();
    const a = view.project(item.points[0]);
    const b = view.project(item.points[1]);
    if (!a || !b) return drawing;
    const opacity = 1 - elapsed / (item.duration_ms || 1);
    if (view.still) {
      drawing.core.push(line(a, b, item.palette.edge, 3, opacity));
      return drawing;
    }
    const k = easeOut(elapsed / (item.duration_ms * 0.3 || 1));
    const middle = lerp(a, b, 0.5);
    drawing.core.push(line(lerp(middle, a, k), lerp(middle, b, k), item.palette.glow, 8, 0.4 * opacity));
    drawing.core.push(line(lerp(middle, a, k), lerp(middle, b, k), item.color || item.palette.core, 3, opacity));
    const seed = view.seed();
    const across = unit(a, b);
    for (let chunk = 0; chunk < 10; chunk += 1) {
      const from = lerp(a, b, seed());
      const side = seed() < 0.5 ? -1 : 1;
      const reach = (6 + seed() * 18) * easeOut(elapsed / (item.duration_ms || 1));
      drawing.extra.push(
        disc([from[0] - across[1] * side * reach, from[1] + across[0] * side * reach], 1.4, item.palette.edge, opacity),
      );
    }
    return drawing;
  }

  /** @param {Instance} item @param {number} elapsed @param {View} view @returns {Drawing} */
  function areaBurst(item, elapsed, view) {
    if (!item.area) return item.points.length === 2 ? segmentBurst(item, elapsed, view) : empty();
    const drawing = empty();
    const shape = footprint(item.area, view);
    if (!shape) return drawing;
    const duration = item.duration_ms || 1;
    const tint = item.color || item.palette.core;
    if (view.still) {
      const opacity = 1 - elapsed / duration;
      shape.polygons.forEach((polygonPoints) =>
        drawing.core.push(
          polygon(polygonPoints, item.palette.glow, item.palette.edge, 1.5, opacity, ' fill-opacity="0.15"'),
        ),
      );
      return drawing;
    }
    const expand = duration * 0.35;
    const grow = easeOut(elapsed / expand);
    let opacity = elapsed < expand ? 1 : 1 - (elapsed - expand) / (duration - expand || 1);
    if (item.style === 'flash') opacity *= opacity;
    const shapes = shape.polygons.map((polygonPoints) =>
      shape.polygons.length === 1 ? scaled(polygonPoints, shape.origin, grow) : polygonPoints,
    );
    const fill = item.style === 'frost' ? item.palette.core : item.palette.glow;
    const fillOpacity = item.style === 'flash' ? 0.6 : item.style === 'cloud' ? 0.2 : 0.35;
    shapes.forEach((polygonPoints) =>
      drawing.core.push(polygon(polygonPoints, fill, item.palette.edge, 2, opacity, ` fill-opacity="${fillOpacity}"`)),
    );
    if (shapes.length !== 1) return drawing;
    const outline = shapes[0];
    const seed = view.seed();
    if (item.style === 'blast') {
      drawing.core.push(polygon(scaled(outline, shape.origin, 0.6), tint, 'none', 0, 0.5 * opacity));
      for (let ember = 0; ember < 12; ember += 1) {
        const target = outline[Math.floor(seed() * outline.length)];
        drawing.extra.push(disc(lerp(shape.origin, target, 0.3 + 0.7 * grow * seed()), 1.6, tint, opacity));
      }
    } else if (item.style === 'frost') {
      outline
        .filter((_, index) => index % 3 === 0)
        .forEach((corner) => drawing.extra.push(line(shape.origin, corner, '#ffffff', 1, 0.6 * opacity)));
    } else if (item.style === 'shock') {
      const jagged = outline.map((at) => lerp(shape.origin, at, 1 + (seed() - 0.5) * 0.12));
      drawing.core.push(polygon(jagged, 'none', tint, 2.5, opacity));
    } else if (item.style === 'cloud') {
      for (let puff = 0; puff < 8; puff += 1) {
        const target = outline[Math.floor(seed() * outline.length)];
        const at = lerp(shape.origin, target, seed() * 0.7);
        drawing.extra.push(
          disc(at, distance(shape.origin, target) * 0.3 * grow, view.glow(item.palette.glow), 0.7 * opacity),
        );
      }
    } else if (item.style === 'breach') {
      drawing.core.push(polygon(outline, 'none', tint, 3, opacity));
    }
    // The edge ring, and an inner ring at each band.
    drawing.core.push(polygon(outline, 'none', tint, 2, opacity * (1 - 0.5 * grow)));
    if (shape.radial && shape.bands.length) {
      const edge = outline[Math.floor(outline.length / 2)];
      const radius = distance(shape.origin, edge);
      const scale = pixelsPerUnit(view, shape.center);
      shape.bands.forEach((band) => {
        const k = Math.min(1, (band * scale) / (radius || 1));
        drawing.extra.push(
          polygon(
            scaled(outline, shape.origin, k * grow),
            'none',
            item.palette.edge,
            1,
            0.6 * opacity,
            ' stroke-dasharray="4 3"',
          ),
        );
      });
    }
    return drawing;
  }

  // ---- impacts ----

  /** @param {Instance} item @param {number} elapsed @param {View} view @returns {Drawing} */
  function impact(item, elapsed, view) {
    if (item.style === 'muzzle') return muzzle(item, elapsed, view);
    if (CONTACT_OF_STYLE[item.style]) return contact(item, elapsed, view);
    const drawing = empty();
    const at = view.project(item.points[0]);
    if (!at) return drawing;
    const duration = item.duration_ms || 1;
    const radius = Math.min(
      120,
      (item.size || DEFAULT_SIZE.impact) * pixelsPerUnit(view, item.points[0]) * outcomeScale(item),
    );
    const tint = item.color || item.palette.core;
    const q = clamp01(elapsed / duration);
    const opacity = 1 - q;
    if (view.still) {
      drawing.core.push(ring(at, radius * 0.6, tint, 2, opacity));
      return drawing;
    }
    const pop = easeOut(elapsed / (duration * 0.4));
    const seed = view.seed();
    if (item.style === 'flare') {
      drawing.core.push(disc(at, radius * (0.5 + 0.8 * pop), view.glow(item.palette.glow), opacity));
      drawing.core.push(disc(at, radius * 0.3 * (1 - q * 0.5), tint, opacity));
      for (let ray = 0; ray < 6; ray += 1) {
        const angle = (ray / 6) * Math.PI * 2 + seed() * 0.5;
        const reach = radius * (0.6 + 0.6 * seed()) * pop;
        drawing.extra.push(
          line(at, [at[0] + Math.cos(angle) * reach, at[1] + Math.sin(angle) * reach], tint, 1.5, opacity),
        );
      }
    } else if (item.style === 'shatter') {
      drawing.core.push(disc(at, radius * 0.5 * (1 - q), tint, opacity));
      for (let shard = 0; shard < 7; shard += 1) {
        const angle = seed() * Math.PI * 2;
        const near = radius * 0.3 * pop;
        const far = radius * (0.5 + 0.7 * seed()) * pop;
        drawing.extra.push(
          line(
            [at[0] + Math.cos(angle) * near, at[1] + Math.sin(angle) * near],
            [at[0] + Math.cos(angle) * far, at[1] + Math.sin(angle) * far],
            item.palette.edge,
            2,
            opacity,
          ),
        );
      }
      drawing.core.push(ring(at, radius * pop, item.palette.glow, 1.5, opacity));
    } else {
      // splash: a ring and droplets that fly out and fall.
      drawing.core.push(ring(at, radius * pop, tint, 2, opacity));
      drawing.core.push(disc(at, radius * 0.4 * (1 - q), item.palette.glow, 0.7 * opacity));
      for (let drop = 0; drop < 8; drop += 1) {
        const angle = seed() * Math.PI * 2;
        const reach = radius * (0.4 + 0.8 * seed()) * pop;
        drawing.extra.push(
          disc([at[0] + Math.cos(angle) * reach, at[1] + Math.sin(angle) * reach + 6 * q * q], 1.8, tint, opacity),
        );
      }
    }
    return drawing;
  }

  // ---- token cues ----

  /** @param {Instance} item @param {number} elapsed @param {View} view @returns {Drawing} */
  function tokenCue(item, elapsed, view) {
    const drawing = empty();
    const at = view.project(item.points[0]);
    if (!at) return drawing;
    const duration = item.duration_ms || 1;
    const radius = Math.max(10, Math.min(40, 2.5 * pixelsPerUnit(view, item.points[0])));
    const tint = item.color || item.palette.core;
    const hold = duration * 0.6;
    const opacity = elapsed <= hold ? 1 : 1 - (elapsed - hold) / (duration - hold || 1);
    const pulse = view.still ? 0 : easeOut(elapsed / 400);
    const dashed = item.style === 'condition_off' ? ' stroke-dasharray="4 3"' : '';
    const grow = item.style === 'condition_off' ? 1 - 0.3 * pulse : 1 + 0.35 * pulse;
    drawing.core.push(ring(at, radius * grow, tint, 2.5, opacity, dashed));
    if (!view.still)
      drawing.extra.push(ring(at, radius * (1 + 0.8 * pulse), item.palette.glow, 1.5, 0.5 * opacity * (1 - pulse)));
    if (!view.still && (item.style === 'buff' || item.style === 'debuff')) {
      const sign = item.style === 'buff' ? -1 : 1;
      for (let chevron = 0; chevron < 2; chevron += 1) {
        const y = at[1] + sign * (radius * 0.2 + chevron * 7 + 10 * pulse);
        drawing.extra.push(
          polyline(
            [
              [at[0] - 6, y - sign * 4],
              [at[0], y],
              [at[0] + 6, y - sign * 4],
            ],
            tint,
            2,
            opacity,
          ),
        );
      }
    }
    if (item.style === 'condition_on' && !view.still) {
      const half = 5 * (1 - 0.3 * pulse);
      const top = [at[0], at[1] - radius - 4];
      drawing.extra.push(
        polygon(
          [
            [top[0], top[1] - half],
            [top[0] + half, top[1]],
            [top[0], top[1] + half],
            [top[0] - half, top[1]],
          ],
          tint,
          'none',
          0,
          opacity,
        ),
      );
    }
    if (item.label) {
      // A number the result card shows: damage reads as a loss, healing as a gain.
      const plain = /^[0-9]/.test(item.label);
      const prefix = plain && item.style === 'damage' ? '−' : plain && item.style === 'heal' ? '+' : '';
      const rise = view.still ? 0 : 18 * easeOut(elapsed / (duration * 0.5));
      drawing.core.push(
        `<text x="${n(at[0])}" y="${n(at[1] - radius - 6 - rise)}" text-anchor="middle" font-size="14" font-weight="700" fill="${tint}" stroke="#111418" stroke-width="3" paint-order="stroke" opacity="${n(clamp01(opacity))}">${escape(prefix + item.label)}</text>`,
      );
    }
    return drawing;
  }

  // ---- appear and vanish ----

  /** @param {Instance} item @param {number} elapsed @param {View} view @returns {Drawing} */
  function arrival(item, elapsed, view) {
    const drawing = empty();
    const at = view.project(item.points[0]);
    if (!at) return drawing;
    const duration = item.duration_ms || 1;
    const radius = Math.min(120, (item.size || DEFAULT_SIZE.appear) * pixelsPerUnit(view, item.points[0]));
    const tint = item.color || item.palette.core;
    const q = clamp01(elapsed / duration);
    // Appearing builds up from nothing; vanishing breaks down to nothing.
    const phase = item.component === 'appear' ? q : 1 - q;
    const opacity = item.component === 'appear' ? Math.min(1, 2 * (1 - q) + 0.2) * Math.min(1, q * 3) : 1 - q;
    if (view.still) {
      drawing.core.push(
        ring(at, radius * 0.8, tint, 2, 1 - q, item.component === 'vanish' ? ' stroke-dasharray="4 3"' : ''),
      );
      return drawing;
    }
    const seed = view.seed();
    if (item.style === 'summon') {
      drawing.core.push(ring(at, radius * (1.6 - 0.6 * phase), tint, 2, opacity));
      drawing.core.push(disc(at, radius * phase, view.glow(item.palette.glow), opacity * 0.8));
      for (let mote = 0; mote < 6; mote += 1) {
        const angle = seed() * Math.PI * 2;
        const reach = radius * (0.3 + 0.7 * seed());
        drawing.extra.push(
          disc(
            [at[0] + Math.cos(angle) * reach, at[1] + Math.sin(angle) * reach - 14 * q],
            1.6,
            item.palette.core,
            opacity,
          ),
        );
      }
    } else if (item.style === 'teleport') {
      drawing.core.push(disc(at, radius * 0.9, view.glow(item.palette.glow), opacity * (1 - Math.abs(phase - 0.5))));
      for (let streak = 0; streak < 5; streak += 1) {
        const x = at[0] + (seed() - 0.5) * radius * 1.4;
        const length = radius * (0.8 + seed()) * (1 - phase * 0.6);
        drawing.extra.push(line([x, at[1] + radius * 0.4], [x, at[1] + radius * 0.4 - length], tint, 2, opacity));
      }
    } else if (item.style === 'smoke') {
      for (let puff = 0; puff < 6; puff += 1) {
        const angle = seed() * Math.PI * 2;
        const reach = radius * 0.6 * seed() * (0.5 + q);
        drawing.core.push(
          disc(
            [at[0] + Math.cos(angle) * reach, at[1] + Math.sin(angle) * reach - 6 * q],
            radius * (0.35 + 0.4 * q),
            item.palette.edge,
            0.35 * (1 - q),
          ),
        );
      }
    } else if (item.style === 'deploy') {
      const half = radius * (1.5 - 0.5 * phase);
      const arm = radius * 0.4;
      for (const [sx, sy] of [
        [-1, -1],
        [1, -1],
        [1, 1],
        [-1, 1],
      ]) {
        const corner = [at[0] + sx * half, at[1] + sy * half];
        drawing.core.push(
          polyline(
            [
              [corner[0] - sx * arm, corner[1]],
              [corner[0], corner[1]],
              [corner[0], corner[1] - sy * arm],
            ],
            tint,
            2,
            opacity,
          ),
        );
      }
    } else {
      // wreck: pieces break apart and fall (or gather, appearing).
      for (let piece = 0; piece < 8; piece += 1) {
        const angle = seed() * Math.PI * 2;
        const reach = radius * (0.2 + 0.9 * seed()) * (1 - phase);
        const size = 2 + seed() * 3;
        const x = at[0] + Math.cos(angle) * reach;
        const y = at[1] + Math.sin(angle) * reach + 8 * (1 - phase) * (1 - phase);
        drawing.core.push(
          `<rect x="${n(x - size / 2)}" y="${n(y - size / 2)}" width="${n(size)}" height="${n(size)}" fill="${item.palette.edge}" opacity="${n(clamp01(opacity))}"/>`,
        );
      }
      drawing.extra.push(ring(at, radius * phase, tint, 1.5, opacity * 0.6));
    }
    return drawing;
  }

  // ---- forced movement ----

  /** @param {Instance} item @param {number} elapsed @param {View} view @returns {Drawing} */
  function forcedMovement(item, elapsed, view) {
    const drawing = empty();
    const a = item.points[0] && view.project(item.points[0]);
    const b = item.points[1] && view.project(item.points[1]);
    if (!a || !b) return drawing;
    const duration = item.duration_ms || 1;
    const tint = item.color || item.palette.core;
    const width = item.width || 3;
    const direction = unit(a, b);
    /** @param {Screen} tip @param {number} opacity */
    const arrowHead = (tip, opacity) =>
      polygon(
        [
          tip,
          [tip[0] - direction[0] * 9 - direction[1] * 5, tip[1] - direction[1] * 9 + direction[0] * 5],
          [tip[0] - direction[0] * 9 + direction[1] * 5, tip[1] - direction[1] * 9 - direction[0] * 5],
        ],
        tint,
        'none',
        0,
        opacity,
      );
    if (view.still) {
      const opacity = 1 - elapsed / duration;
      drawing.core.push(line(a, b, tint, 2, opacity, 'round', ' stroke-dasharray="5 4"'));
      drawing.core.push(arrowHead(b, opacity));
      return drawing;
    }
    const k = easeOut(elapsed / (duration * 0.6));
    const opacity = elapsed < duration * 0.6 ? 1 : 1 - (elapsed - duration * 0.6) / (duration * 0.4 || 1);
    const radius = Math.max(8, Math.min(30, 2 * pixelsPerUnit(view, item.points[0])));
    drawing.core.push(ring(a, radius, item.palette.edge, 1.5, 0.6 * (1 - k)));
    const tip = lerp(a, b, k);
    if (item.style === 'slide') {
      /** @type {Screen[]} */
      const wave = Array.from({ length: 13 }, (_, index) => {
        const at = lerp(a, tip, index / 12);
        const offset = Math.sin((index / 12) * Math.PI * 4) * 3;
        return [at[0] - direction[1] * offset, at[1] + direction[0] * offset];
      });
      drawing.core.push(polyline(wave, tint, width, opacity));
    } else {
      const dash = item.style === 'pull' ? ' stroke-dasharray="6 4"' : '';
      drawing.extra.push(line(a, tip, item.palette.glow, width * 2.5, 0.3 * opacity));
      drawing.core.push(line(a, tip, tint, width, opacity, 'round', dash));
    }
    drawing.core.push(arrowHead(tip, opacity));
    return drawing;
  }

  /** @type {Record<string, (item: Instance, elapsed: number, view: View) => Drawing>} */
  const COMPONENTS = {
    projectile,
    beam,
    area_burst: areaBurst,
    impact,
    token_cue: tokenCue,
    appear: arrival,
    vanish: arrival,
    forced_movement: forcedMovement,
  };

  /**
   * One instance at `elapsed` ms after its start, as markup in two parts: the core shapes, which
   * always draw, and the particles, which a busy frame may drop.
   * @param {Instance} item @param {number} elapsed @param {View} view @returns {Drawing}
   */
  function draw(item, elapsed, view) {
    if (elapsed < 0 || elapsed > lifetime(item)) return empty();
    const component = COMPONENTS[item.component];
    return component ? component(item, elapsed, view) : empty();
  }

  return { STYLES, instance, lifetime, draw };
});
