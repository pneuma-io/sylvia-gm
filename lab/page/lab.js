// @ts-check
/* The Combat Lab's page: the desktop app's own play page, answered by the engine in worker.js
   instead of the desktop host. This file is the transport between them, opens the one fight, and
   adds what only the Lab has: how far the download is, and what to do when the fight ends.

   It loads before host-commands.js, which takes window.__sylviaBrowserInvoke as its transport. */
(() => {
  'use strict';

  /** @typedef {{ version: string, title: string, note: string, files: { name: string, url: string, bytes: number }[],
   *   endings: Record<string, { title: string, text: string }> }} Manifest */

  // The commands the engine answers. The page hides or disables what needs any other.
  const ENGINE = [
    'action_sequence',
    'campaign_index',
    'campaign_panels',
    'campaign_portraits',
    'compose_action_sequence',
    'display_changes',
    'display_snapshot',
    'execute_action_sequence',
    'execute_panel_action',
    'execute_player_action',
    'panel_action_receipt',
    'player_action_availability',
    'player_options',
    'player_projection',
    'player_projection_page',
    'player_projection_update',
    'portrait_image',
    'preview_panel_action',
    'preview_player_action',
    'resolve_mechanics_choice',
    'retryable_interruption',
    'session_history_page',
    'set_mechanics_choice_aside',
    'snapshot',
    'submit_session_input',
  ];

  // After the download, a fight that still isn't there by now says so instead of looking stuck.
  const SLOW_MS = 45000;

  const manifest = /** @type {Promise<Manifest>} */ (fetch('lab.json').then((response) => response.json()));

  // What the page asks that has the same answer throughout.
  /** @type {Record<string, (params: any) => unknown>} */
  const FIXED = {
    application_info: async () => {
      const { version, note } = await manifest;
      return { product_name: 'Sylvia GM', version, platform: 'browser', no_game_master_note: note };
    },
    builder_chat_index: () => [],
    cancel_display_load: () => ({ status: 'cancelled' }),
    model_choices: () => [],
    provider_settings: () => ({ configured: [], presets: [], chat_defaults: {} }),
    // The page draws a story only from a host that has this, and then reads the history by pages.
    session_context: ({ sessionId }) => invoke('session_history_page', { sessionId, beforeSequence: null, limit: 200 }),
  };

  /** @type {Map<number, { resolve: (value: any) => void, reject: (error: Error) => void }>} */
  const waiting = new Map();
  let last = 0;
  /** @type {(value: { campaignId: string }) => void} */
  let isReady = () => {};
  /** @type {Promise<{ campaignId: string }>} */
  const ready = new Promise((resolve) => (isReady = resolve));

  // What the app keeps in the tab is for a host that goes on without the page: a reply still being made, to
  // pick up again. The Lab's ends with the page, so a page loaded during a reply would wait for it for good.
  try {
    sessionStorage.clear();
  } catch {
    // A browser that keeps nothing for the page has nothing to forget.
  }

  const page = /** @type {any} */ (window);
  /** @param {string} id */
  const element = (id) => /** @type {HTMLElement} */ (document.getElementById(id));
  const { tell, clear, when } = page.SylviaLabCanRun;

  /** @type {Worker | null} */
  let worker = null;
  let slow = 0;
  let opened = false;

  /** @param {MessageEvent} event */
  function heard({ data }) {
    if (data.failed) {
      clearTimeout(slow);
      tell(data.why, data.failed);
    } else if (data.ready) {
      clearTimeout(slow);
      opened = true;
      isReady(data.ready);
    } else if (data.stage) {
      showProgress(data);
      if (data.stage === 'start') slow = setTimeout(() => tell('slow'), SLOW_MS);
    } else {
      const request = waiting.get(data.id);
      waiting.delete(data.id);
      if (data.ok) request?.resolve(data.result);
      else request?.reject(Object.assign(new Error(data.error.message), { code: data.error.code }));
      if (data.ending) void showEnding(data.ending);
    }
  }

  // A fixed seed plays the same dice every time, for a test: ?dice=7
  const dice = new URLSearchParams(location.search).get('dice');
  when(async () => {
    try {
      const start = await manifest;
      worker = new Worker('worker.js', { type: 'module' });
      worker.addEventListener('error', (event) => tell(opened ? 'stopped' : 'browser', event.message));
      worker.addEventListener('message', heard);
      worker.postMessage({ start, dice: dice === null ? null : Number(dice) });
    } catch (error) {
      tell('download', String(error));
    }
  });

  /** @param {string} method @param {Record<string, unknown>} [params] */
  async function invoke(method, params = {}) {
    if (Object.hasOwn(FIXED, method)) return FIXED[method](params);
    await ready;
    const id = ++last;
    return new Promise((resolve, reject) => {
      waiting.set(id, { resolve, reject });
      /** @type {Worker} */ (worker).postMessage({ id, method, params });
    });
  }

  page.__sylviaBrowserInvoke = invoke;
  page.SylviaWebUI = {
    /** @param {Record<string, unknown>} bridge */
    decorateBridge(bridge) {
      for (const name of Object.keys(bridge))
        if (!ENGINE.includes(name) && !Object.hasOwn(FIXED, name)) delete bridge[name];
      return bridge;
    },
    isStopped: () => false,
  };

  // ---- What only the Lab shows ----
  /** @param {{ progress: number, stage: string }} data */
  function showProgress({ progress, stage }) {
    const bar = /** @type {HTMLProgressElement | null} */ (document.getElementById('lab-progress'));
    if (!bar) return;
    // Starting takes seconds with nothing to count, so the bar says it is busy.
    if (stage === 'start') bar.removeAttribute('value');
    else bar.value = progress;
    element('lab-stage').textContent =
      stage === 'start' ? 'Setting up the fight…' : `Downloading the fight · ${progress}%`;
  }

  /** @param {string} name */
  async function showEnding(name) {
    const { endings } = await manifest;
    const { title, text } = endings[name];
    element('lab-ending-title').textContent = title;
    element('lab-ending-text').textContent = text;
    element('lab-ending').hidden = false;
    document.body.classList.add('lab-ended');
  }

  /** Each page is a new fight under the same name, so what the app kept in the browser about the last one
   *  (an action whose answer hadn't arrived) isn't about this one. @param {string} campaignId */
  function forget(campaignId) {
    try {
      for (const key of Object.keys(localStorage)) if (key.includes(campaignId)) localStorage.removeItem(key);
    } catch {
      // A browser that keeps nothing for the page has nothing to forget.
    }
  }

  document.addEventListener('DOMContentLoaded', () => {
    element('lab-again').addEventListener('click', () => location.reload());
    element('lab-wait').addEventListener('click', clear);
    element('lab-look').addEventListener('click', () => (element('lab-ending').hidden = true));
    // The app takes its starting scene away when it has started; the Lab's stays until the fight is there.
    const scene = element('connecting-overlay');
    const kept = new MutationObserver(() => {
      if (scene.classList.contains('hidden')) scene.classList.remove('hidden');
    });
    kept.observe(scene, { attributes: true, attributeFilter: ['class'] });
    scene.classList.remove('hidden');
    // The app's page starts on its Home, once it has read the campaigns; the Lab has no Home.
    const home = element('home-view');
    const open = async () => {
      if (home.hidden) return;
      started.disconnect();
      const { campaignId } = await ready;
      forget(campaignId);
      const frontend = page.SylviaGMFrontend;
      await frontend.refreshCampaignIndex();
      await frontend.openCampaign(campaignId);
      kept.disconnect();
      scene.classList.add('hidden');
      document.body.classList.remove('lab-starting');
      clear();
    };
    const started = new MutationObserver(() => void open());
    started.observe(home, { attributes: true, attributeFilter: ['hidden'] });
    void open();
  });
})();
