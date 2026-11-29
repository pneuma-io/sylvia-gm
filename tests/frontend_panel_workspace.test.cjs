const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');
const { createStore } = require('../src-tauri/frontend/panel-workspace.js');

function memoryStorage(seed = {}) {
  const values = new Map(Object.entries(seed));
  return {
    getItem(key) { return values.has(key) ? values.get(key) : null; },
    setItem(key, value) { values.set(key, value); },
    values,
  };
}

const surfaces = [
  { id: 'map', title: 'Map', order: 10 },
  { id: 'party', title: 'Party', order: 20, group: 'people' },
  { id: 'inventory', title: 'Inventory', order: 30, group: 'people' },
  { id: 'encounter', title: 'Encounter', order: 40 },
];

test('inspection and expansion persist through arrangement and reopen without entering another campaign default', () => {
  const storage=memoryStorage(),store=createStore(storage);
  store.select({campaignId:'a',rulesetId:'r',surfaces});
  const inspection={campaignId:'a',rulesetId:'r',id:'companion',unavailableId:null,expanded:['hero','companion']};
  store.change({type:'inspection',value:inspection});
  store.change({type:'hide',panelId:'party'});
  store.change({type:'show',panelId:'party'});
  const moved=store.change({type:'move',panelId:'party',destination:{windowId:'new'}});
  store.change({type:'close-window',windowId:moved.windows[0].id});
  assert.deepEqual(store.snapshot().inspection,inspection);
  store.preference('save');
  const reopened=createStore(storage);
  assert.deepEqual(reopened.select({campaignId:'a',rulesetId:'r',surfaces}).inspection,inspection);
  assert.equal(reopened.select({campaignId:'b',rulesetId:'r',surfaces}).inspection,null);
});

function locations(layout) {
  const result = [];
  function collect(tree) {
    if (!tree) return;
    if (tree.kind === 'tabs') result.push(...tree.panels);
    else { collect(tree.first); collect(tree.second); }
  }
  collect(layout.sidebar);
  layout.windows.forEach((window) => collect(window.tree));
  result.push(...layout.hidden);
  return result;
}

test('persists a two-window lifecycle and manually redocks a closed window', () => {
  const storage = memoryStorage();
  const store = createStore(storage, { randomUUID: (() => { let n = 0; return () => `id${++n}`; })() });
  store.select({ campaignId: 'a', rulesetId: 'r', surfaces });
  let layout = store.change({ type: 'move', panelId: 'map', destination: { windowId: 'new' } });
  const mapWindow = layout.windows[0].id;
  layout = store.change({ type: 'move', panelId: 'party', destination: { windowId: 'new' } });
  const peopleWindow = layout.windows[1].id;
  layout = store.change({ type: 'move', panelId: 'inventory', destination: {
    windowId: peopleWindow, targetPanelId: 'party', position: 'below'
  } });
  assert.equal(layout.windows.length, 2);
  assert.deepEqual(locations(layout).sort(), surfaces.map((item) => item.id).sort());
  assert.equal(layout.windows.find((item) => item.id === peopleWindow).tree.axis, 'column');

  const reopened = createStore(storage).select({ campaignId: 'a', rulesetId: 'r', surfaces });
  assert.equal(reopened.windows.length, 2);
  assert.equal(reopened.windows.some((item) => item.id === mapWindow), true);
  const closed = createStore(storage).select({ campaignId: 'a', rulesetId: 'r', surfaces });
  const closer = createStore(storage);
  closer.select({ campaignId: 'a', rulesetId: 'r', surfaces });
  layout = closer.change({ type: 'close-window', windowId: peopleWindow });
  assert.equal(layout.windows.length, 1);
  assert.equal(locations(layout).filter((id) => id === 'party').length, 1);
  assert.equal(locations(layout).filter((id) => id === 'inventory').length, 1);
  assert.equal(closed.windows.length, 2);
});

test('Ruleset save and resets preserve campaign isolation and map views', () => {
  const storage = memoryStorage();
  const store = createStore(storage, { randomUUID: () => 'fixed' });
  store.select({ campaignId: 'a', rulesetId: 'r', surfaces });
  store.change({ type: 'hide', panelId: 'inventory' });
  store.saveView('map-one', {
    zoom: 1.5, scrollLeft: 20, scrollTop: 30, coverInfo: true,
    selectedGeometry: 'room-2', destination: 'room-9', action: 'move',
  });
  store.preference('save');

  let other = store.select({ campaignId: 'b', rulesetId: 'r', surfaces });
  assert.deepEqual(other.hidden, ['inventory']);
  store.change({ type: 'show', panelId: 'inventory' });
  other = store.preference('mine');
  assert.deepEqual(other.hidden, ['inventory']);

  let first = store.select({ campaignId: 'a', rulesetId: 'r', surfaces });
  assert.deepEqual(first.hidden, ['inventory']);
  assert.deepEqual(store.view('map-one'), {
    zoom: 1.5, scrollLeft: 20, scrollTop: 30, coverInfo: true, selectedGeometry: 'room-2'
  });
  first = store.preference('original');
  assert.deepEqual(first.hidden, []);
  assert.equal(store.view('map-one').zoom, 1.5);
  store.preference('mine');
  assert.deepEqual(store.snapshot().hidden, ['inventory']);
});

test('reconciles new and temporarily absent panels without duplication', () => {
  const storage = memoryStorage();
  const store = createStore(storage, { randomUUID: () => 'fixed' });
  store.select({ campaignId: 'a', rulesetId: 'r', surfaces });
  let layout = store.change({ type: 'move', panelId: 'encounter', destination: { windowId: 'new' } });
  const windowId = layout.windows[0].id;

  layout = store.select({ campaignId: 'a', rulesetId: 'r', surfaces: surfaces.filter((item) => item.id !== 'encounter') });
  assert.equal(layout.windows[0].id, windowId);
  assert.equal(locations(layout).includes('encounter'), true);

  layout = store.select({ campaignId: 'a', rulesetId: 'r', surfaces: [...surfaces, { id: 'journal', order: 50 }] });
  assert.equal(locations(layout).filter((id) => id === 'encounter').length, 1);
  assert.equal(locations(layout).filter((id) => id === 'journal').length, 1);
  assert.equal(layout.windows[0].id, windowId);
});

test('malformed persistence falls back and legacy presentation fields migrate once', () => {
  const storage = memoryStorage({
    'sylvia-gm-panel-workspace-v1:campaign:a': '{broken',
    'sylvia-gm-panel-layout-v1': JSON.stringify({ sidebar_width: 333, panel_sizes: { map: 260 }, tabs: { people: 'party' } }),
  });
  const layout = createStore(storage).select({ campaignId: 'a', rulesetId: 'r', surfaces });
  assert.equal(layout.sidebar_width, 333);
  assert.equal(layout.panel_sizes.map, 260);
  assert.deepEqual(locations(layout).sort(), surfaces.map((item) => item.id).sort());
});

test('Ruleset preference wins over legacy data and legacy tabs migrate on original fallback', () => {
  const originalStorage = memoryStorage({
    'sylvia-gm-panel-layout-v1': JSON.stringify({
      sidebar_width: 333, panel_sizes: { map: 260 }, tabs: { people: 'inventory' }
    }),
  });
  let layout = createStore(originalStorage).select({ campaignId: 'a', rulesetId: 'r', surfaces });
  function activeFor(tree, panelId) {
    if (!tree) return null;
    if (tree.kind === 'tabs' && tree.panels.includes(panelId)) return tree.active;
    return tree.kind === 'split' ? activeFor(tree.first, panelId) || activeFor(tree.second, panelId) : null;
  }
  assert.equal(activeFor(layout.sidebar, 'party'), 'inventory');

  const preferredStorage = memoryStorage({
    'sylvia-gm-panel-layout-v1': JSON.stringify({ sidebar_width: 399, panel_sizes: { map: 300 } }),
  });
  const preferred = createStore(preferredStorage);
  preferred.select({ campaignId: 'seed', rulesetId: 'r', surfaces });
  preferred.change({ type: 'sidebar-width', width: 240 });
  preferred.preference('save');
  layout = preferred.select({ campaignId: 'new', rulesetId: 'r', surfaces });
  assert.equal(layout.sidebar_width, 240);
  assert.equal(layout.panel_sizes.map, 300);
});

test('keeps null width, distinct default IDs, and normalizes malformed identities', () => {
  const colliding = [
    { id: 'one', order: 1, group: 'a.b' },
    { id: 'two', order: 2, group: 'a-b' },
    { id: 'panel:x', order: 3 },
    { id: 'x', order: 4, group: 'panel:x' },
  ];
  let layout = createStore(memoryStorage()).select({ campaignId: 'a', rulesetId: 'r', surfaces: colliding });
  assert.equal(layout.sidebar_width, null);
  const nodeIds = [];
  (function collect(tree) {
    if (!tree) return;
    nodeIds.push(tree.id);
    if (tree.kind === 'split') { collect(tree.first); collect(tree.second); }
  })(layout.sidebar);
  assert.equal(new Set(nodeIds).size, nodeIds.length);

  const malformed = {
    version: 1,
    sidebar: { kind: 'tabs', id: 'same', panels: ['one', 'one', 4], active: 'one' },
    windows: [
      { id: 'window', title: 'A', tree: { kind: 'tabs', id: 'same', panels: ['two'], active: 'two' } },
      { id: 'window', title: 'B', tree: { kind: 'tabs', panels: ['panel:x'], active: 'panel:x' } },
    ],
    hidden: ['x', 'x', null], known: ['one', 'two', 'panel:x', 'x', null, 5],
    panel_sizes: {}, sidebar_width: null, views: {},
  };
  layout = createStore(memoryStorage()).select({ campaignId: 'b', rulesetId: 'r', surfaces: colliding, original: malformed });
  assert.deepEqual(locations(layout).sort(), colliding.map((item) => item.id).sort());
  assert.equal(new Set(layout.windows.map((item) => item.id)).size, layout.windows.length);
  const allNodeIds = [];
  (function collectAll(tree) {
    if (!tree) return;
    allNodeIds.push(tree.id);
    if (tree.kind === 'split') { collectAll(tree.first); collectAll(tree.second); }
  })(layout.sidebar);
  layout.windows.forEach((window) => (function collectAll(tree) {
    if (!tree) return;
    allNodeIds.push(tree.id);
    if (tree.kind === 'split') { collectAll(tree.first); collectAll(tree.second); }
  })(window.tree));
  assert.equal(new Set(allNodeIds).size, allNodeIds.length);
});

test('moving a panel onto itself or its sole window is a no-op', () => {
  const store = createStore(memoryStorage(), { randomUUID: () => 'fixed' });
  store.select({ campaignId: 'a', rulesetId: 'r', surfaces });
  let layout = store.change({ type: 'move', panelId: 'map', destination: { windowId: 'new' } });
  const before = JSON.stringify(layout);
  const windowId = layout.windows[0].id;
  layout = store.change({ type: 'move', panelId: 'map', destination: {
    windowId, targetPanelId: 'map', position: 'tab'
  } });
  assert.equal(JSON.stringify(layout), before);
  layout = store.change({ type: 'move', panelId: 'map', destination: { windowId } });
  assert.equal(JSON.stringify(layout), before);
});

test('map views reject commands and malformed camera values from input and storage', () => {
  const storage = memoryStorage();
  const store = createStore(storage);
  store.select({ campaignId: 'a', rulesetId: 'r', surfaces });
  assert.deepEqual(store.saveView('map', {
    zoom: 'huge', scrollLeft: -8, scrollTop: Infinity, coverInfo: 'yes',
    selectedGeometry: { id: 'secret' }, action: 'move', destination: 'north',
  }), { scrollLeft: 0 });
  const saved = JSON.parse(storage.values.get('sylvia-gm-panel-workspace-v1:campaign:a'));
  saved.views.map = { zoom: 99, scrollLeft: '12', coverInfo: true, selectedGeometry: 'x', command: { act: true } };
  storage.values.set('sylvia-gm-panel-workspace-v1:campaign:a', JSON.stringify(saved));
  store.select({ campaignId: 'a', rulesetId: 'r', surfaces });
  assert.deepEqual(store.view('map'), { zoom: 2, coverInfo: true, selectedGeometry: 'x' });
});

test('browser wrapper installs on window when globalThis is separate', () => {
  const source = fs.readFileSync(path.join(__dirname, '../src-tauri/frontend/panel-workspace.js'), 'utf8');
  const context = { window: {}, globalThis: { wrong: true } };
  vm.runInNewContext(source, context);
  assert.equal(typeof context.window.SylviaPanelWorkspace.createStore, 'function');
  assert.equal(context.globalThis.SylviaPanelWorkspace, undefined);
});

test('null selection does not write storage', () => {
  const storage = memoryStorage();
  const store = createStore(storage);
  assert.equal(store.select(null), null);
  assert.equal(storage.values.size, 0);
});

test('Ruleset default placements create their declared window groups', () => {
  const store = createStore(memoryStorage());
  const authored = surfaces.map((surface) => ({ ...surface,
    default_placement: surface.group === 'people' ? 'window' : 'docked' }));
  const layout = store.select({ campaignId: 'a', rulesetId: 'r', surfaces: authored });
  assert.equal(layout.windows.length, 1);
  assert.deepEqual(layout.windows[0].tree.panels, ['party', 'inventory']);
  assert.equal(layout.windows[0].title, 'Party');
  assert.deepEqual(new Set(locations(layout)), new Set(surfaces.map((item) => item.id)));
});


test('fresh game layout keeps the app queue beside the character, not behind Party',()=>{
 const store=createStore(memoryStorage());const panels=[{id:'map',renderer:'coordinate_map'},{id:'party',renderer:'party'},{id:'character',renderer:'unit_list'},{id:'sylvia.action-queue',renderer:'action_queue',default_size:220}];
 const layout=store.select({campaignId:'queue',rulesetId:'rules',surfaces:panels});
 const leaves=[];const visit=t=>{if(t.kind==='tabs')leaves.push(t.panels);else{visit(t.first);visit(t.second);}};visit(layout.sidebar);
 // Accepted panel suite: the queue is a tab in the character column; Party keeps its own leaf.
 assert.ok(leaves.some(ids=>ids[0]==='character'&&ids.includes('sylvia.action-queue')));assert.ok(leaves.some(ids=>ids.length===1&&ids[0]==='party'));
 assert.ok(!leaves.some(ids=>ids.includes('party')&&ids.includes('sylvia.action-queue')));
});
test('adding queue to a saved workspace preserves its existing tree, windows and sizes',()=>{
 const storage=memoryStorage(),store=createStore(storage);store.select({campaignId:'saved',rulesetId:'r',surfaces});store.change({type:'size',panelId:'party',height:321});store.change({type:'move',panelId:'inventory',destination:{windowId:'new'}});const before=store.snapshot();
 const after=createStore(storage).select({campaignId:'saved',rulesetId:'r',surfaces:[...surfaces,{id:'sylvia.action-queue',renderer:'action_queue'}]});
 assert.deepEqual(after.sidebar.first,before.sidebar);assert.deepEqual(after.windows,before.windows);assert.deepEqual(after.panel_sizes,before.panel_sizes);assert.equal(locations(after).filter(id=>id==='sylvia.action-queue').length,1);
});

// #269: a Ruleset with map, party and character surfaces (SRD Lite declares these plus encounter and inventory).
const suite = [
  { id: 'party', title: 'Party', renderer: 'party', order: 10 },
  { id: 'character', title: 'Character', renderer: 'unit_list', order: 20 },
  { id: 'encounter', title: 'Encounter', renderer: 'encounter', order: 30 },
  { id: 'inventory', title: 'Inventory', renderer: 'inventory', order: 40 },
  { id: 'sylvia.action-queue', title: 'Queued actions', renderer: 'action_queue', order: 50 },
  { id: 'map', title: 'Combat map', renderer: 'tactical_grid', order: 60 },
];
const withoutMap = suite.filter((item) => item.id !== 'map');
const designed = (layout) => ['game-columns', 'game-rows'].includes(layout.sidebar.id);
const once = (layout) => assert.deepEqual([...locations(layout)].sort(), suite.map((item) => item.id).sort());

test('a fallback layout saved before the map arrived is replaced by the designed one when it does (#269)', () => {
  const storage = memoryStorage();
  let layout = createStore(storage).select({ campaignId: 'c', rulesetId: 'srd', surfaces: withoutMap });
  assert.equal(designed(layout), false, 'without a map the fallback stacks the surfaces');
  // Width, map views and inspection are presentation the player chose; tab choices are not arrangement.
  const store = createStore(storage);
  store.select({ campaignId: 'c', rulesetId: 'srd', surfaces: withoutMap });
  store.change({ type: 'sidebar-width', width: 640 });
  store.change({ type: 'tab', groupId: layout.sidebar.second.id, panelId: 'sylvia.action-queue' });
  store.saveView('map', { zoom: 1.5 });
  layout = store.select({ campaignId: 'c', rulesetId: 'srd', surfaces: suite });
  assert.equal(designed(layout), true, 'the designed arrangement replaces the untouched fallback');
  assert.equal(layout.sidebar.id, 'game-columns');
  once(layout);
  assert.equal(layout.sidebar_width, 640);
  assert.deepEqual(layout.views, { map: { zoom: 1.5 } });
  const reopened = createStore(storage).select({ campaignId: 'c', rulesetId: 'srd', surfaces: suite });
  assert.deepEqual(reopened, layout, 'the replacement is saved and stays put');
});

test('a stored 0.4.1 fallback layout from an older surface set opens in the designed arrangement (#269)', () => {
  // As 0.4.1 saved it: four surfaces stacked by the fallback, then the queue and the map appended below.
  const tabs = (id, panel) => ({ kind: 'tabs', id, panels: [panel], active: panel });
  const split = (id, first, second) => ({ kind: 'split', id, axis: 'column', ratio: 0.5, first, second });
  const fallback = (panel) => tabs(`tabs-docked%3Apanel%3A${panel}`, panel);
  const appended = (chain, panel) => split(`split-new-${encodeURIComponent(panel)}`, chain,
    tabs(`tabs-${encodeURIComponent(panel)}`, panel));
  let sidebar = fallback('party');
  ['character', 'encounter', 'inventory'].forEach((panel, index) =>
    { sidebar = split(`split-default-${index + 1}`, sidebar, fallback(panel)); });
  sidebar = appended(appended(sidebar, 'sylvia.action-queue'), 'map');
  const stored = { version: 1, sidebar, windows: [], hidden: [], known: suite.map((item) => item.id),
    panel_sizes: {}, sidebar_width: 520, views: {} };
  const storage = memoryStorage({ 'sylvia-gm-panel-workspace-v1:campaign:old': JSON.stringify(stored) });
  const layout = createStore(storage).select({ campaignId: 'old', rulesetId: 'srd', surfaces: suite });
  assert.equal(layout.sidebar.id, 'game-columns');
  once(layout);
  assert.equal(layout.sidebar_width, 520);
  // A player's layout from the same older set is kept: here, the divider above the map was moved.
  const dragged = JSON.parse(JSON.stringify(stored));
  dragged.sidebar.ratio = 0.7;
  const kept = createStore(memoryStorage({ 'sylvia-gm-panel-workspace-v1:campaign:old': JSON.stringify(dragged) }))
    .select({ campaignId: 'old', rulesetId: 'srd', surfaces: suite });
  assert.deepEqual(kept.sidebar, dragged.sidebar);
});

test('a layout the player changed is never replaced by the designed one (#269)', () => {
  const changes = {
    'moved to a window': { type: 'move', panelId: 'inventory', destination: { windowId: 'new' } },
    'moved into a tab group': { type: 'move', panelId: 'inventory',
      destination: { windowId: 'sidebar', targetPanelId: 'party', position: 'tab' } },
    'moved beside a panel': { type: 'move', panelId: 'encounter',
      destination: { windowId: 'sidebar', targetPanelId: 'party', position: 'right' } },
    'resized with a divider': (layout) => ({ type: 'ratio', nodeId: layout.sidebar.id, ratio: 0.3 }),
    'resized a panel': { type: 'size', panelId: 'character', height: 340 },
    'closed a panel': { type: 'hide', panelId: 'inventory' },
    'closed and showed a panel again': [{ type: 'hide', panelId: 'inventory' }, { type: 'show', panelId: 'inventory' }],
  };
  for (const [name, change] of Object.entries(changes)) {
    const storage = memoryStorage();
    const store = createStore(storage, { randomUUID: () => 'player' });
    let layout = store.select({ campaignId: 'p', rulesetId: 'srd', surfaces: withoutMap });
    for (const command of [].concat(change)) layout = store.change(typeof command === 'function' ? command(layout) : command);
    const before = store.snapshot();
    for (const reopened of [store, createStore(storage)]) {
      const after = reopened.select({ campaignId: 'p', rulesetId: 'srd', surfaces: suite });
      assert.equal(designed(after), false, `${name}: kept`);
      assert.deepEqual(after.sidebar.first, before.sidebar, `${name}: the arrangement is untouched; the map joins below`);
      assert.deepEqual(after.windows, before.windows, name);
      assert.deepEqual(after.hidden, before.hidden, name);
      assert.deepEqual(after.panel_sizes, before.panel_sizes, name);
    }
  }
});

test('surfaces that come and go never rearrange the panels (#269)', () => {
  // The fallback placed a journal that is absent now: wait until every panel it placed is back.
  const journal = { id: 'journal', title: 'Journal', renderer: 'markdown', order: 70 };
  const storage = memoryStorage();
  const store = createStore(storage);
  store.select({ campaignId: 'j', rulesetId: 'srd', surfaces: [...withoutMap, journal] });
  let layout = store.select({ campaignId: 'j', rulesetId: 'srd', surfaces: suite });
  assert.equal(designed(layout), false, 'not while the journal is away');
  layout = store.select({ campaignId: 'j', rulesetId: 'srd', surfaces: [...suite, journal] });
  assert.equal(designed(layout), true, 'once every placed panel is present');
  // A designed layout stays as it is when a surface leaves and comes back.
  const settled = store.snapshot();
  layout = store.select({ campaignId: 'j', rulesetId: 'srd', surfaces: [...suite, journal].filter((item) => item.id !== 'encounter') });
  assert.deepEqual(layout.sidebar, settled.sidebar);
  layout = store.select({ campaignId: 'j', rulesetId: 'srd', surfaces: [...suite, journal] });
  assert.deepEqual(layout, settled);
  // A saved Ruleset preference is the player's own and is never replaced.
  const preferred = memoryStorage();
  const mine = createStore(preferred);
  mine.select({ campaignId: 'k', rulesetId: 'srd', surfaces: withoutMap });
  mine.preference('save');
  for (let opened = 0; opened < 2; opened += 1) {
    const other = createStore(preferred).select({ campaignId: 'k2', rulesetId: 'srd', surfaces: suite });
    assert.equal(designed(other), false, 'a campaign that copied the preference keeps it on every open');
  }
});
