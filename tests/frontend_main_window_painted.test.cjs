const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const frontend = path.join(__dirname, '..', 'src-tauri', 'frontend');
const read = (name) => fs.readFileSync(path.join(frontend, name), 'utf8');
const SCRIPT = 'main-window-painted.js';

// The native "Starting Sylvia…" window closes once the main window's page says it has painted
// (src/splash/mod.rs, Handover). These tests run main-window-painted.js in a page stand-in.

/** A page stand-in: its load state, visibility, animation frames and the host's invoke. */
function page({ readyState = 'complete', visibility = 'visible', host = true, using = true, refuse = false } = {}) {
  const sent = [];
  const frames = [];
  const listeners = { window: new Map(), document: new Map() };
  const on = (map) => (type, listener) => map.set(type, [...(map.get(type) || []), listener]);
  const off = (map) => (type, listener) =>
    map.set(
      type,
      (map.get(type) || []).filter((l) => l !== listener),
    );
  const document = {
    readyState,
    visibilityState: visibility,
    addEventListener: on(listeners.document),
    removeEventListener: off(listeners.document),
  };
  const window = {
    addEventListener: (type, listener) => on(listeners.window)(type, listener),
    __TAURI_INTERNALS__: host
      ? {
          invoke: async (command, args) => {
            sent.push([command, args]);
            if (refuse) throw new Error(`unknown command ${command}`);
          },
        }
      : undefined,
    SylviaHost: using ? { using: (invoke) => (command, args) => invoke(command, args) } : undefined,
  };
  const context = { window, document, requestAnimationFrame: (callback) => frames.push(callback), Promise };
  const fire = (target, type) => {
    for (const listener of listeners[target].get(type) || []) listener();
  };
  const runFrames = () => {
    while (frames.length) frames.shift()();
  };
  return {
    sent,
    run: () => vm.runInNewContext(read(SCRIPT), context),
    load: () => {
      document.readyState = 'complete';
      fire('window', 'load');
    },
    show: () => {
      document.visibilityState = 'visible';
      fire('document', 'visibilitychange');
    },
    hide: () => {
      document.visibilityState = 'hidden';
      fire('document', 'visibilitychange');
    },
    frames,
    runFrames,
  };
}

test('the page says it has painted after its first frame, once', () => {
  const p = page({ readyState: 'loading' });
  p.run();
  assert.equal(p.frames.length, 0, 'nothing before the page has loaded');
  p.load();
  assert.equal(p.sent.length, 0, 'loaded is not painted');
  p.frames.shift()();
  assert.equal(p.sent.length, 0, 'one frame is not enough: wait for it to be drawn');
  p.runFrames();
  assert.deepEqual(p.sent, [['main_window_painted', undefined]]);
  p.load();
  p.show();
  p.runFrames();
  assert.equal(p.sent.length, 1, 'a second load or showing sends nothing more');
});

test('a page that loads while its window is hidden waits until it is shown', () => {
  const p = page({ visibility: 'hidden' });
  p.run();
  p.runFrames();
  assert.equal(p.sent.length, 0, 'a hidden page paints nothing');
  p.hide();
  p.runFrames();
  assert.equal(p.sent.length, 0);
  p.show();
  p.runFrames();
  assert.deepEqual(p.sent, [['main_window_painted', undefined]]);
  p.hide();
  p.show();
  p.runFrames();
  assert.equal(p.sent.length, 1);
});

test('without the desktop host (the WebUI) or its command table, nothing is sent', () => {
  for (const options of [{ host: false }, { using: false }]) {
    const p = page(options);
    p.run();
    p.runFrames();
    assert.equal(p.sent.length, 0);
  }
});

test('a host that refuses the signal leaves the page working', async () => {
  const p = page({ refuse: true });
  const unhandled = [];
  const record = (reason) => unhandled.push(reason);
  process.on('unhandledRejection', record);
  try {
    p.run();
    p.runFrames();
    await new Promise((resolve) => setImmediate(resolve));
  } finally {
    process.off('unhandledRejection', record);
  }
  assert.equal(p.sent.length, 1);
  assert.deepEqual(unhandled, [], 'the refusal is caught');
});

test('every page the main window opens on sends it, after the host command table', () => {
  // src/lib.rs opens the main window on app.html, or update-recovery.html for update recovery.
  const lib = fs.readFileSync(path.join(frontend, '..', 'src', 'lib.rs'), 'utf8');
  const opened = lib.match(/WebviewUrl::App\(if recovery_only \{ "([^"]+)" \} else \{ "([^"]+)" \}/);
  assert(opened, 'the main window pages not found in lib.rs');
  for (const name of [opened[1], opened[2]]) {
    const order = Array.from(read(name).matchAll(/<script\s+src="([^"]+)"/g), (match) => match[1]);
    assert.ok(order.includes(SCRIPT), `${name} does not load ${SCRIPT}`);
    assert.ok(
      order.indexOf('host-commands.js') < order.indexOf(SCRIPT),
      `${name} loads ${SCRIPT} before host-commands.js`,
    );
  }
  assert.match(read('host-commands.js'), /^\s*main_window_painted: \[\],$/m);
  assert.match(lib, /generate_handler!\[\s*main_window_painted,/);
  const inventory = JSON.parse(fs.readFileSync(path.join(frontend, '..', 'webui-data-files.json'), 'utf8'));
  assert.ok(inventory.files.includes(SCRIPT), `the WebUI inventory lists ${SCRIPT}`);
});
