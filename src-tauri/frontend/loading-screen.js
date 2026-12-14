// @ts-check
/* Sylvia GM — the page's starting overlay, made to look like the native starting window (src/splash):
   Sylvia reading beside a little battle map where a party of miniatures hops on and meets its boss,
   with a joke message under it. The messages and casts come from loading-messages.js.

   The overlay also carries update and failure notices. The scene shows only while the overlay says
   one of the ordinary starting lines; any other text (a notice) shows on its own, as before. */
(() => {
  'use strict';
  const overlay = document.getElementById('connecting-overlay');
  const status = overlay?.querySelector('.connecting-text');
  if (!overlay || !status) return;

  /** @type {readonly string[]} */
  const messages = window.SylviaLoadingMessages || [];
  /** @type {readonly string[]} */
  const casts = window.SylviaStartCasts || [];
  const STARTING = ['Connecting to Sylvia GM…', 'Starting Sylvia GM…'];
  const MESSAGE_MS = 3000;
  const PASS_MS = 10000;

  // The map's geometry, in the scene's own units (as src/splash/scene.rs): a 560 by 265 box.
  const BOX_W = 560;
  const BOX_H = 265;
  const MAP_CX = 392;
  const MAP_TOP = 96;
  const TILE_W = 68;
  const TILE_H = 34;
  const SLAB = 11;
  /** @param {number} i @param {number} j @returns {[number, number]} */
  const tile = (i, j) => [MAP_CX + ((i - j) * TILE_W) / 2, MAP_TOP + ((i + j + 1) * TILE_H) / 2];
  // Four heroes on the near corners, the boss at the back.
  const SLOTS = [
    [0, 3],
    [1.2, 3],
    [3, 1.2],
    [3, 0],
    [0.5, 0.5],
  ];

  /**
   * A shuffled order with no repeat until everything has shown, and never two of a group in a row
   * where that can be helped, as the window's order (Order::at in src/splash/scene.rs). The opening
   * comes from the first `first` of the list. Each message is a group of its own; each cast's group
   * is its category.
   * @param {readonly (number | string)[]} groups @param {number} first
   */
  const shuffled = (groups, first) => {
    const count = groups.length;
    /** @type {number[]} */
    let pending = [];
    let last = -1;
    /**
     * Whether, after taking `round[i]`, the rest can follow with no two of a group in a row.
     * @param {number[]} round @param {number} i
     */
    const arrangeable = (round, i) => {
      const taken = groups[round[i]];
      const rest = round.length - 1;
      /** @type {Map<number | string, number>} */
      const counts = new Map();
      round.forEach((m, j) => {
        if (j !== i) counts.set(groups[m], (counts.get(groups[m]) || 0) + 1);
      });
      return [...counts].every(([group, n]) => n <= (group === taken ? Math.floor(rest / 2) : Math.ceil(rest / 2)));
    };
    return () => {
      if (!pending.length && count) {
        const round = Array.from({ length: count }, (_, k) => k);
        for (let i = round.length - 1; i > 0; i--) {
          const j = Math.floor(Math.random() * (i + 1));
          [round[i], round[j]] = [round[j], round[i]];
        }
        if (last < 0) {
          const at = round.indexOf(Math.floor(Math.random() * Math.min(first, count)));
          [round[0], round[at]] = [round[at], round[0]];
        }
        // Take items in shuffled order, skipping one whose group just showed unless the rest could
        // then not avoid it.
        while (round.length) {
          const previous = pending.length ? pending[pending.length - 1] : last;
          const before = previous < 0 ? undefined : groups[previous];
          let at = round.findIndex((m, i) => groups[m] !== before && arrangeable(round, i));
          if (at < 0) at = round.findIndex((m) => groups[m] !== before);
          pending.push(round.splice(Math.max(at, 0), 1)[0]);
        }
      }
      last = /** @type {number} */ (pending.shift());
      return last;
    };
  };

  const svg = 'http://www.w3.org/2000/svg';
  /** @param {string} name @param {Record<string, string | number>} attributes */
  const shape = (name, attributes) => {
    const element = document.createElementNS(svg, name);
    for (const [key, value] of Object.entries(attributes)) element.setAttribute(key, String(value));
    return element;
  };
  /** @param {[number, number][]} points */
  const points = (points) => points.map((p) => p.join(',')).join(' ');

  const scene = document.createElement('div');
  scene.className = 'connecting-scene';
  scene.setAttribute('aria-hidden', 'true');
  const sylvia = document.createElement('img');
  sylvia.className = 'connecting-sylvia';
  sylvia.src = 'assets/tutorial/sylvia-reading.png';
  sylvia.alt = '';
  const map = shape('svg', { class: 'connecting-map', viewBox: `0 0 ${BOX_W} ${BOX_H}` });
  const [left, bottom, right] = [tile(-0.5, 3.5), tile(3.5, 3.5), tile(3.5, -0.5)];
  map.append(
    shape('polygon', {
      points: points([left, bottom, [bottom[0], bottom[1] + SLAB], [left[0], left[1] + SLAB]]),
      fill: '#2b303c',
    }),
    shape('polygon', {
      points: points([bottom, right, [right[0], right[1] + SLAB], [bottom[0], bottom[1] + SLAB]]),
      fill: '#20242e',
    }),
  );
  for (let i = 0; i < 4; i++) {
    for (let j = 0; j < 4; j++) {
      const [x, y] = tile(i, j);
      const corner = (/** @type {number} */ a, /** @type {number} */ b) =>
        /** @type {[number, number]} */ ([x + ((a - b) * TILE_W) / 2, y + ((a + b) * TILE_H) / 2]);
      const fill = (i + j) % 2 ? '#343b4b' : '#3a4152';
      map.append(
        shape('polygon', {
          points: points([corner(-0.5, -0.5), corner(0.5, -0.5), corner(0.5, 0.5), corner(-0.5, 0.5)]),
          fill: '#1a1e27',
        }),
        shape('polygon', {
          points: points([corner(-0.47, -0.47), corner(0.47, -0.47), corner(0.47, 0.47), corner(-0.47, 0.47)]),
          fill,
        }),
      );
    }
  }
  const minis = SLOTS.map(([i, j], k) => {
    const mini = document.createElement('img');
    const boss = k === SLOTS.length - 1;
    const [x, y] = tile(i, j);
    mini.className = boss ? 'connecting-mini connecting-boss' : 'connecting-mini';
    mini.alt = '';
    // The picture's base sits on the tile centre.
    mini.style.left = `${(x / BOX_W) * 100}%`;
    mini.style.top = `${(y / BOX_H) * 100}%`;
    // Each drops in on its own beat (as the window's), and all leave together.
    mini.style.animationDelay = `${boss ? 2700 : 800 + 400 * k}ms, 8400ms`;
    return mini;
  });
  scene.append(sylvia, map, ...minis);

  const joke = document.createElement('div');
  joke.className = 'connecting-joke';
  joke.setAttribute('aria-hidden', 'true');
  const jokeText = document.createElement('span');
  const dots = document.createElement('span');
  dots.className = 'connecting-dots';
  dots.append(document.createElement('i'), document.createElement('i'), document.createElement('i'));
  joke.append(jokeText, dots);
  overlay.prepend(scene);
  status.after(joke);

  const nextMessage = shuffled(
    messages.map((_, k) => k),
    2,
  );
  const nextCast = shuffled(
    casts.map((name) => name.split('-')[0]),
    casts.length,
  );
  /** @type {number | undefined} */
  let messageTimer;
  /** @type {number | undefined} */
  let passTimer;

  const showMessage = () => {
    jokeText.textContent = messages[nextMessage()] || 'Starting Sylvia GM';
    joke.classList.remove('connecting-joke-in');
    void joke.offsetWidth;
    joke.classList.add('connecting-joke-in');
  };
  const showCast = () => {
    const name = casts[nextCast()];
    if (!name) return;
    minis.forEach((mini, k) => {
      mini.src = `assets/start/${name}-${k === minis.length - 1 ? 'boss' : `h${k + 1}`}.png`;
    });
    // The realistic styles stand taller than chibi (as the window draws them).
    scene.classList.toggle('connecting-tall', !name.startsWith('chibi-'));
    // Restart the drop-in and leave animations for the new party.
    scene.classList.remove('connecting-pass');
    void scene.offsetWidth;
    scene.classList.add('connecting-pass');
  };
  const stop = () => {
    window.clearInterval(messageTimer);
    window.clearInterval(passTimer);
    messageTimer = passTimer = undefined;
  };
  const update = () => {
    const starting = !overlay.classList.contains('hidden') && STARTING.includes(status.textContent?.trim() || '');
    overlay.classList.toggle('connecting-starting', starting);
    if (!starting) return stop();
    if (messageTimer !== undefined) return;
    showMessage();
    showCast();
    messageTimer = window.setInterval(showMessage, MESSAGE_MS);
    passTimer = window.setInterval(showCast, PASS_MS);
  };
  const watcher = new MutationObserver(update);
  watcher.observe(status, { childList: true, characterData: true, subtree: true });
  watcher.observe(overlay, { attributes: true, attributeFilter: ['class'] });
  update();
})();
