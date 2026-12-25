'use strict';
// The frontend's sources as the pages load them, for the frontend tests.
//
// The desktop page (`SylviaGMFrontend`) is plain classic scripts with no build step: app.html loads
// them in order and app.js runs last. The scripts in APP_PARTS together make up that page script;
// the other scripts app.html loads (panel-host.js, tutorials.js, ...) publish their own namespaces
// and tests load them only when they ask for them (`scripts`), so a test can stand in for them.
//
// Tests never read app.js by name. They ask this module for the page script:
//
//   runFrontend(context, options)   run the page script in a vm context; returns the context
//   appSource(options)              the page script's text, its parts joined in load order
//   appFiles(options)               the same as a Map from part name to text, for a browser route
//   frontendFile(name, options)     one frontend file's body for a browser route (parts patched)
//   appText()                       the unpatched page script, for source guards
//   section(start, end)             unpatched text from `start` up to `end`, within one part
//   locate(text, snippet)           where `snippet` is in `text`, matched by its tokens: {at, length}
//   hasCode(text, snippet)          whether `snippet` is in `text`, matched by its tokens
//   withoutCode(text, snippet)      `text` with the first match of `snippet` taken out
//   hostSource()                    the desktop host's Rust source, every file under src-tauri/src
//
// Options (all optional):
//   init: false          leave out the DOMContentLoaded line that starts the page
//   expose: {name: [...]}  publish internal bindings as window[name], from whichever part
//                        declares each one
//   inject: [[binding, code], ...]  insert code (a stand-in, usually) into the part that declares
//                        `binding`, after its declarations and before it publishes its namespace
//   patches: [[find, replacement], ...]  replace text in the one part that contains `find`
//   scripts: [...]       other frontend scripts to run first, in app.html's order (runFrontend)

const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const FRONTEND = path.resolve(__dirname, '../src-tauri/frontend');
// The parts of the page script, named here; their order comes from app.html.
const APP_PARTS = [
  'host-commands.js',
  'app-state.js',
  'dom.js',
  'session-activity.js',
  'dictation-controls.js',
  'settings-providers.js',
  'settings-models.js',
  'ruleset-browser.js',
  'saved-characters.js',
  'lorebooks.js',
  'campaign-index.js',
  'game-panels.js',
  'rig-motion.js',
  'panel-cards.js',
  'campaign-records.js',
  'tactical-map.js',
  'network-graph.js',
  'action-queue.js',
  'session-view.js',
  'result-cards.js',
  'session-render.js',
  'campaign-construction.js',
  'one-prompt.js',
  'campaign-actions.js',
  'play-loop.js',
  'shell.js',
  'app.js',
];
// Each part ends by publishing what it offers after this line.
const API_MARKER = '  // ---- Public API ----';
const INIT_LINE = "document.addEventListener('DOMContentLoaded', () => { void SylviaGMFrontend.init(); });";

// Each file is read once per test process: a browser page requests every part, and the sources
// do not change while tests run.
const sources = new Map();
function read(name) {
  if (!sources.has(name)) sources.set(name, fs.readFileSync(path.join(FRONTEND, name), 'utf8'));
  return sources.get(name);
}

// The `<script src>` names a page loads, in order.
function scripts(page = 'app.html') {
  return Array.from(read(page).matchAll(/<script\s+src="([^"]+)"/g), (match) => match[1]);
}

// The page script's parts in load order. app.html and panel.html must both load every part, in
// the same order, with app.js last.
function appParts() {
  const order = scripts('app.html').filter((name) => APP_PARTS.includes(name));
  const panel = scripts('panel.html').filter((name) => APP_PARTS.includes(name));
  if (order.length !== APP_PARTS.length) {
    throw new Error(`app.html does not load every page script part: ${APP_PARTS.filter((name) => !order.includes(name))}`);
  }
  if (panel.join('\n') !== order.join('\n')) throw new Error('panel.html must load the page script parts as app.html does');
  if (order[order.length - 1] !== 'app.js') throw new Error('app.js must be the last page script part');
  return order;
}

// The desktop host's Rust source (src-tauri/src, every file), for checks of what a command does.
function hostSource() {
  const files = [];
  const walk = (folder) => {
    for (const entry of fs.readdirSync(folder, { withFileTypes: true })) {
      const full = path.join(folder, entry.name);
      if (entry.isDirectory()) walk(full);
      else if (entry.name.endsWith('.rs')) files.push(full);
    }
  };
  walk(path.resolve(FRONTEND, '../src'));
  return files.sort().map((file) => fs.readFileSync(file, 'utf8')).join('\n');
}

function appText() {
  return appParts().map(read).join('\n');
}

// Text a test names (a patch, a section bound, the start line) is found by its tokens, not its
// layout: any run of whitespace in the source may stand between any two of its characters, and a
// closing bracket may follow the trailing comma a formatter adds, so formatting the page scripts
// leaves the tests' snippets valid.
function pattern(find) {
  if (typeof find !== 'string') return new RegExp(find.source, find.flags.replace('g', ''));
  const characters = [...find.replace(/\s+/g, '')];
  return new RegExp(characters.map((character, index) =>
    `${index && ')]}'.includes(character) ? ',?\\s*' : ''}${escape(character)}`).join('\\s*'));
}

function locate(text, find) {
  const match = pattern(find).exec(text);
  return match ? { at: match.index, length: match[0].length } : null;
}

const hasCode = (text, find) => locate(text, find) !== null;

function replaceOnce(text, find, replacement) {
  const found = locate(text, find);
  return found ? `${text.slice(0, found.at)}${replacement}${text.slice(found.at + found.length)}` : text;
}

function partContaining(texts, find, what) {
  const found = [...texts.keys()].filter((name) => pattern(find).test(texts.get(name)));
  if (found.length !== 1) {
    throw new Error(`${what} ${JSON.stringify(String(find)).slice(0, 120)} is in ${found.length ? found.join(', ') : 'no part'}`);
  }
  return found[0];
}

function section(start, end) {
  const texts = new Map(appParts().map((name) => [name, read(name)]));
  const text = texts.get(partContaining(texts, start, 'section start'));
  const from = locate(text, start);
  const rest = locate(text.slice(from.at + from.length), end);
  const to = rest ? from.at + from.length + rest.at : -1;
  if (to < 0) throw new Error(`section end ${JSON.stringify(end)} does not follow ${JSON.stringify(start)} in its part`);
  return text.slice(from.at, to);
}

const escape = (text) => text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

// The part that declares a binding (a function, or a `let`/`var` a test may replace).
function declaringPart(texts, binding) {
  const declaration = new RegExp(`^  (?:async\\s+)?(?:function\\*?\\s+|let\\s+|var\\s+|const\\s+)${escape(binding)}\\b`, 'm');
  const found = [...texts.keys()].filter((name) => declaration.test(texts.get(name)));
  if (found.length !== 1) throw new Error(`${binding} is declared in ${found.length ? found.join(', ') : 'no part'}`);
  return found[0];
}

function insertBeforeApi(texts, name, code) {
  const text = texts.get(name);
  const at = text.lastIndexOf(API_MARKER);
  if (at < 0) throw new Error(`${name} has no "${API_MARKER.trim()}" line`);
  texts.set(name, `${text.slice(0, at)}${code}\n${text.slice(at)}`);
}

// The parts with the options applied, made once per distinct set of options: a browser route asks
// for one part at a time, with the same options, for every part the page loads.
const built = new Map();
function appFiles(options = {}) {
  const key = JSON.stringify(options, (_key, value) => (value instanceof RegExp ? `/${value.source}/${value.flags}` : value));
  if (!built.has(key)) built.set(key, buildAppFiles(options));
  return new Map(built.get(key));
}

function buildAppFiles({ init = true, expose = {}, inject = [], patches = [] } = {}) {
  const texts = new Map(appParts().map((name) => [name, read(name)]));
  for (const [find, replacement] of patches) {
    const name = partContaining(texts, find, 'patch');
    texts.set(name, typeof find === 'string' ? replaceOnce(texts.get(name), find, replacement)
      : texts.get(name).replace(find, replacement));
  }
  for (const [binding, code] of inject) insertBeforeApi(texts, declaringPart(texts, binding), code);
  // Each part adds the bindings it can see. A name a part neither declares nor imports resolves to
  // the global object's property, or to nothing, so it is left to the part that has it.
  for (const [target, names] of Object.entries(expose)) {
    const entries = names.map((name) =>
      `...(typeof ${name} !== 'undefined' && ${name} !== globalThis[${JSON.stringify(name)}] ? { ${name} } : {})`);
    for (const name of texts.keys()) {
      insertBeforeApi(texts, name, `window[${JSON.stringify(target)}] = Object.assign(window[${JSON.stringify(target)}] || {}, { ${entries.join(', ')} });`);
    }
    // Every requested binding must be in the page script, or a typo would expose nothing.
    const whole = appText();
    for (const binding of names) {
      if (!new RegExp(`\\b${escape(binding)}\\b`).test(whole)) throw new Error(`no page script part has ${binding}`);
    }
  }
  if (!init) {
    const name = partContaining(texts, INIT_LINE, 'start line');
    texts.set(name, replaceOnce(texts.get(name), INIT_LINE, ''));
  }
  return texts;
}

function appSource(options) {
  return [...appFiles(options).values()].join('\n');
}

// Runs the page script (and any other scripts asked for) in `context`, as the browser would: one
// script after another in one global scope. Returns the context.
function runFrontend(context, options = {}) {
  const others = options.scripts || [];
  const order = scripts('app.html');
  for (const name of others) {
    if (!order.includes(name) || APP_PARTS.includes(name)) throw new Error(`${name} is not another app.html script`);
  }
  if (!vm.isContext(context)) vm.createContext(context);
  for (const name of order.filter((entry) => others.includes(entry))) vm.runInContext(read(name), context, { filename: name });
  for (const [name, text] of appFiles(options)) vm.runInContext(text, context, { filename: name });
  return context;
}

// A browser route's body for one frontend file: a page script part with the options applied,
// any other file as it is.
function frontendFile(name, options) {
  if (APP_PARTS.includes(name)) return appFiles(options).get(name);
  return fs.readFileSync(path.join(FRONTEND, name));
}

// The page's own error helpers (dom.js), for a test of a script or a section that runs without the
// rest of the page. A stand-in line needs `insertAdjacentHTML`, where an error's report link goes.
function pageDom() {
  const context = { window: {} };
  vm.runInNewContext(read('dom.js'), context);
  return context.window.SylviaDom;
}

module.exports = {
  pageDom,
  FRONTEND, APP_PARTS, INIT_LINE, read, scripts, appParts, appText, section, appFiles, appSource, runFrontend,
  frontendFile, hostSource, locate, hasCode, withoutCode: (text, find) => replaceOnce(text, find, ''),
};
