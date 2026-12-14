// @ts-check
// Plays the effect instances the owner resolves for each committed action: the session scope,
// preferences, skip, child-window snapshot and sound. Drawing is effect-components.js.
// Load effect-components.js first: it publishes SylviaEffectComponents, which this script reads.
(function (/** @type {any} */ root, /** @type {(root: any) => any} */ factory) {
  const api = factory(root);
  if (typeof module === 'object' && module.exports) module.exports = api;
  if (root) root.SylviaEffectPlayback = api;
})(typeof window !== 'undefined' ? window : globalThis, function (/** @type {any} */ root) {
  'use strict';
  /**
   * An instance effect-components.js has checked (its `instance`).
   * @typedef {Record<string, any>} Instance
   * @typedef {{ waveform: string, frequency: number, end_frequency?: number, duration_ms: number, volume: number,
   *   attack_ms?: number, filter?: string }} SoundLayer
   * @typedef {{ id: string, start_ms: number, effect: Instance }} ActiveEffect
   * @typedef {{ visual: string, volume: number, muted: boolean }} Preferences
   */

  // The saved preference keeps the key it had when only shots played, so players keep their choice.
  const STORAGE_KEY = 'sylvia-gm-shot-effects-v1';
  const VISUALS = ['motion', 'static', 'off'];
  /** The most elements one frame draws; particles go first when effects overlap. */
  const FRAME_BUDGET = 600;
  /** The pause between one action's effects and the next when several arrive together. */
  const RECORD_GAP_MS = 250;

  /** @param {unknown} value @param {number} minimum @param {number} maximum */
  function finite(value, minimum, maximum) {
    if (value === null || value === undefined || typeof value === 'boolean' || value === '') return null;
    const number = Number(value);
    return Number.isFinite(number) && number >= minimum && number <= maximum ? number : null;
  }

  /** @param {any} storage @returns {Preferences} */
  function defaultPreferences(storage) {
    const reduced =
      root && typeof root.matchMedia === 'function' && root.matchMedia('(prefers-reduced-motion: reduce)').matches;
    let saved = null;
    try {
      saved = JSON.parse(storage && storage.getItem(STORAGE_KEY));
    } catch {
      /* use defaults */
    }
    const visual = saved && VISUALS.includes(saved.visual) ? saved.visual : reduced ? 'static' : 'motion';
    const volume = finite(saved && saved.volume, 0, 1);
    return {
      visual,
      volume: volume === null ? 0.5 : volume,
      muted: saved && typeof saved.muted === 'boolean' ? saved.muted : false,
    };
  }

  /** @param {unknown} value */
  function copy(value) {
    return JSON.parse(JSON.stringify(value));
  }

  /** @param {SoundLayer[]} layers */
  function soundLength(layers) {
    return Math.max(...layers.map((layer) => layer.duration_ms));
  }

  /**
   * @param {{ storage?: any, now?: () => number, schedule?: (handler: () => void, delay?: number) => any,
   *   cancel?: (id: any) => void, audio?: any }} [options]
   */
  function create({ storage, now = Date.now, schedule = setTimeout, cancel = clearTimeout, audio } = {}) {
    const components = root.SylviaEffectComponents;
    /** @type {string | null} */
    let scope = null;
    let revision = 0;
    /** @type {ActiveEffect[]} */
    let active = [];
    let preferences = defaultPreferences(storage);
    let child = false;
    let unlocked = false;
    /** @type {any} */
    let context = null;
    /** @type {Set<string>} */
    const actions = new Set();
    /** @type {Set<any>} */
    const timers = new Set();
    /** @type {Set<{ stop(): void }>} */
    const sounds = new Set();

    function stopSounds() {
      sounds.forEach((handle) => {
        try {
          handle.stop();
        } catch {
          /* already stopped */
        }
      });
      sounds.clear();
    }

    function clearPlayback() {
      timers.forEach(cancel);
      timers.clear();
      stopSounds();
      active = [];
    }

    function prune(at = now()) {
      active = active.filter((item) => at < item.start_ms + components.lifetime(item.effect));
    }

    /** @param {SoundLayer} layer @param {number} volume @param {number} start */
    function synthesizeLayer(layer, volume, start) {
      const end = start + layer.duration_ms / 1000;
      const frequency = layer.frequency;
      const endFrequency = layer.end_frequency ?? frequency;
      const gain = context.createGain();
      const peak = Math.max(0.0001, layer.volume * volume);
      const attack = (layer.attack_ms || 0) / 1000;
      if (attack > 0) {
        gain.gain.setValueAtTime(0.0001, start);
        gain.gain.linearRampToValueAtTime(peak, Math.min(end, start + attack));
      } else {
        gain.gain.setValueAtTime(peak, start);
      }
      gain.gain.exponentialRampToValueAtTime(0.0001, end);
      let source;
      let filter = null;
      if (layer.filter) {
        filter = context.createBiquadFilter();
        filter.type = layer.filter;
      }
      if (layer.waveform === 'noise') {
        const buffer = context.createBuffer(
          1,
          Math.ceil((context.sampleRate * layer.duration_ms) / 1000),
          context.sampleRate,
        );
        const data = buffer.getChannelData(0);
        for (let index = 0; index < data.length; index += 1) data[index] = Math.random() * 2 - 1;
        source = context.createBufferSource();
        source.buffer = buffer;
        // Noise is shaped by sweeping its filter.
        if (filter) {
          filter.frequency.setValueAtTime(frequency, start);
          filter.frequency.linearRampToValueAtTime(endFrequency, end);
        }
      } else {
        source = context.createOscillator();
        source.type = layer.waveform;
        source.frequency.setValueAtTime(frequency, start);
        source.frequency.linearRampToValueAtTime(endFrequency, end);
        if (filter) filter.frequency.setValueAtTime(frequency * 2, start);
      }
      (filter ? source.connect(filter) : source).connect(gain).connect(context.destination);
      source.start(start);
      source.stop(end);
      return source;
    }

    /** @param {any} spec @param {number} volume @param {number} [delay] @param {number | null} [audioAnchor] */
    function synthesize(spec, volume, delay = 0, audioAnchor = null) {
      if (audio && typeof audio.play === 'function') return audio.play(spec, volume) || null;
      // Packaged sound files arrive with the asset command; until then they play as silence.
      if (!Array.isArray(spec.layers)) return null;
      const AudioContext = root && (root.AudioContext || root.webkitAudioContext);
      if (!AudioContext || !unlocked) return null;
      context ||= new AudioContext();
      const start = (audioAnchor === null ? context.currentTime : audioAnchor) + delay / 1000;
      const sources = spec.layers.map((/** @type {SoundLayer} */ layer) => synthesizeLayer(layer, volume, start));
      return {
        stop() {
          sources.forEach((/** @type {any} */ source) => {
            try {
              source.stop();
            } catch {
              /* already stopped */
            }
          });
        },
      };
    }

    /** @param {any} spec @param {number} [delay] @param {number | null} [audioAnchor] */
    function play(spec, delay = 0, audioAnchor = null) {
      if (child || !unlocked || preferences.muted || preferences.volume === 0 || !spec) return;
      let handle;
      try {
        handle = synthesize(spec, preferences.volume, delay, audioAnchor);
      } catch {
        return;
      }
      if (!handle) return;
      sounds.add(handle);
      const length = Array.isArray(spec.layers) ? soundLength(spec.layers) : 4000;
      const timer = schedule(() => {
        timers.delete(timer);
        sounds.delete(handle);
      }, delay + length);
      timers.add(timer);
    }

    // Native starts use the audio clock so map redraws cannot bunch overdue timer callbacks.
    /** @param {any} spec @param {number} delay @param {number | null} [audioAnchor] */
    function queueSound(spec, delay, audioAnchor = null) {
      if (!spec || child) return;
      if (!audio && audioAnchor !== null) {
        play(spec, Math.max(0, delay), audioAnchor);
        return;
      }
      const timer = schedule(
        () => {
          timers.delete(timer);
          play(spec);
        },
        Math.max(0, delay),
      );
      timers.add(timer);
    }

    /**
     * @param {string} id @param {Instance} effect @param {number} start @param {boolean} withAudio
     * @param {number | null} [audioAnchor] @param {number | null} [audioDelay]
     */
    function addEffect(id, effect, start, withAudio, audioAnchor = null, audioDelay = null) {
      active.push({ id, start_ms: start, effect });
      if (withAudio && effect.sound) {
        const delay = (audioDelay === null ? start - now() : audioDelay) + effect.sound_ms;
        queueSound(effect.sound, delay, audioAnchor);
      }
      const timer = schedule(
        () => {
          timers.delete(timer);
          prune();
        },
        Math.max(0, start + components.lifetime(effect) - now()),
      );
      timers.add(timer);
    }

    /** @param {unknown} nextScope @param {number} baseline */
    function enter(nextScope, baseline) {
      if (typeof nextScope !== 'string' || !nextScope || !Number.isSafeInteger(baseline) || baseline < 0) return false;
      if (scope === nextScope) {
        revision = Math.max(revision, baseline);
        return true;
      }
      clearPlayback();
      actions.clear();
      scope = nextScope;
      revision = baseline;
      child = false;
      return true;
    }

    function leave() {
      clearPlayback();
      actions.clear();
      scope = null;
      revision = 0;
    }

    /** @param {unknown} recordScope @param {number} recordRevision @param {any} records */
    function ingest(recordScope, recordRevision, records) {
      if (
        recordScope !== scope ||
        !Number.isSafeInteger(recordRevision) ||
        recordRevision < 0 ||
        !Array.isArray(records)
      )
        return false;
      const received = now();
      const audioAnchor = !audio && unlocked && context ? context.currentTime : null;
      const ordered = records.slice().sort((a, b) => Number(a && a.revision) - Number(b && b.revision));
      // Actions that arrive together (one beat of a GM response) play in order: each starts once
      // the previous one's drawings have all arrived, without waiting for them to fade.
      let offset = 0;
      for (const record of ordered) {
        if (
          !record ||
          typeof record.action_id !== 'string' ||
          !record.action_id ||
          !Number.isSafeInteger(record.revision) ||
          record.revision < 0
        )
          continue;
        if (record.revision <= revision || record.revision > recordRevision || actions.has(record.action_id)) continue;
        actions.add(record.action_id);
        revision = record.revision;
        if (!Array.isArray(record.effects)) continue;
        let arrived = -1;
        for (const raw of record.effects) {
          const effect = components.instance(raw);
          if (effect) {
            const start = offset + effect.start_ms;
            addEffect(`${record.action_id}:${effect.id}`, effect, received + start, true, audioAnchor, start);
            arrived = Math.max(arrived, start + components.lifetime(effect) - effect.duration_ms);
          }
        }
        if (arrived >= 0) offset = arrived + RECORD_GAP_MS;
      }
      revision = Math.max(revision, recordRevision);
      return true;
    }

    function snapshot() {
      prune();
      return { scope, revision, active: copy(active), preferences: copy(preferences) };
    }

    /** @param {any} packet */
    function receive(packet) {
      if (
        !packet ||
        typeof packet !== 'object' ||
        typeof packet.scope !== 'string' ||
        !packet.scope ||
        !Number.isSafeInteger(packet.revision) ||
        packet.revision < 0 ||
        !Array.isArray(packet.active)
      )
        return false;
      clearPlayback();
      actions.clear();
      scope = packet.scope;
      revision = packet.revision;
      child = true;
      const incomingPreferences = packet.preferences || {};
      preferences = {
        visual: VISUALS.includes(incomingPreferences.visual) ? incomingPreferences.visual : 'motion',
        volume: finite(incomingPreferences.volume, 0, 1) ?? 0.5,
        muted: incomingPreferences.muted === true,
      };
      packet.active.forEach((/** @type {any} */ item) => {
        const effect = components.instance(item && item.effect);
        const start = finite(item && item.start_ms, 0, Number.MAX_SAFE_INTEGER);
        if (effect && start !== null && typeof item.id === 'string' && now() < start + components.lifetime(effect)) {
          addEffect(item.id, effect, start, false);
        }
      });
      return true;
    }

    /** @param {any} patch */
    function configure(patch) {
      if (!patch || typeof patch !== 'object') return copy(preferences);
      const next = { ...preferences };
      if (VISUALS.includes(patch.visual)) next.visual = patch.visual;
      const volume = finite(patch.volume, 0, 1);
      if (volume !== null) next.volume = volume;
      if (typeof patch.muted === 'boolean') next.muted = patch.muted;
      if (next.muted || next.volume < preferences.volume) stopSounds();
      preferences = next;
      if (!child) {
        try {
          storage && storage.setItem(STORAGE_KEY, JSON.stringify(preferences));
        } catch {
          /* preference remains in memory */
        }
      }
      return copy(preferences);
    }

    /** @param {(point: number[]) => unknown} projectPoint @param {number[]} value @returns {[number, number] | null} */
    function project(projectPoint, value) {
      let result;
      try {
        result = projectPoint(value.slice());
      } catch {
        return null;
      }
      if (!Array.isArray(result) || result.length < 2) return null;
      const x = Number(result[0]);
      const y = Number(result[1]);
      return Number.isFinite(x) && Number.isFinite(y) ? [x, y] : null;
    }

    // Deterministic per-effect variation (spark angles) so a redrawn frame keeps the same pixels.
    /** @param {unknown} text */
    function seeded(text) {
      let state = 0;
      for (const character of String(text)) state = (state * 31 + character.charCodeAt(0)) >>> 0;
      return () => (state = (state * 1664525 + 1013904223) >>> 0) / 4294967296;
    }

    /** @param {unknown} mapId @param {any} projectPoint */
    function frame(mapId, projectPoint, at = now()) {
      if (
        preferences.visual === 'off' ||
        typeof mapId !== 'string' ||
        typeof projectPoint !== 'function' ||
        !Number.isFinite(at)
      )
        return '';
      prune(at);
      /** @type {Map<string, string>} */
      const glows = new Map();
      /** @type {string[]} */
      const core = [];
      /** @type {string[]} */
      const extra = [];
      for (const item of active) {
        if (item.effect.map_id !== mapId || at < item.start_ms) continue;
        const view = {
          project: (/** @type {number[]} */ value) => project(projectPoint, value),
          // Glows are radial gradients defined once per colour, not filters.
          glow: (/** @type {string} */ color) => {
            const id = `sylvia-glow-${color.slice(1)}`;
            glows.set(id, color);
            return `url(#${id})`;
          },
          seed: (salt = '') => seeded(`${item.id}${salt}`),
          still: preferences.visual === 'static',
        };
        const drawing = components.draw(item.effect, at - item.start_ms, view);
        core.push(...drawing.core);
        extra.push(...drawing.extra);
      }
      const markup = core.concat(extra.slice(0, Math.max(0, FRAME_BUDGET - core.length)));
      if (!markup.length) return '';
      const defs = Array.from(glows)
        .map(
          ([id, color]) =>
            `<radialGradient id="${id}"><stop offset="0" stop-color="${color}" stop-opacity="0.9"/><stop offset="1" stop-color="${color}" stop-opacity="0"/></radialGradient>`,
        )
        .join('');
      return `<svg xmlns="http://www.w3.org/2000/svg" aria-hidden="true" focusable="false" style="pointer-events:none;overflow:visible">${defs ? `<defs>${defs}</defs>` : ''}${markup.join('')}</svg>`;
    }

    async function unlockAudio() {
      if (child) return false;
      if (audio) {
        unlocked = true;
        return true;
      }
      try {
        const AudioContext = root && (root.AudioContext || root.webkitAudioContext);
        if (!AudioContext) return false;
        context ||= new AudioContext();
        if (context.state === 'suspended') await context.resume();
        unlocked = true;
        return true;
      } catch {
        unlocked = false;
        return false;
      }
    }

    return {
      enter,
      leave,
      ingest,
      snapshot,
      receive,
      preferences: () => copy(preferences),
      configure,
      skip: clearPlayback,
      frame,
      unlockAudio,
    };
  }

  return { create, STORAGE_KEY };
});
