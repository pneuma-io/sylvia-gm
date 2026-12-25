// @ts-check
/* Prepared scenarios use owner-validated copies; opening narration is a separate step. */
(function (/** @type {any} */ root) {
  'use strict';

  /**
   * @typedef {object} ReadyMember
   * @property {string} name
   * @property {string} role
   * @property {string} summary
   * @property {string} [profile]
   * @property {{ id: string, level: number }[]} [classes]  none for a ruleset without classes
   * @property {{ art_id: string, frame: { x: number, y: number, zoom: number } }} [portrait]
   */
  /**
   * A prepared adventure in the owner's catalog.
   * @typedef {object} ReadyEntry
   * @property {string} id
   * @property {string} title
   * @property {string} content_sha256
   * @property {string} [summary]
   * @property {ReadyMember[]} [party]
   */
  /**
   * A Start in flight: `basis` is the JSON of [template, content hash, name, provider, model].
   * @typedef {{ basis: string, operation_id: string, reasoning_effort?: string, speed?: string }} StartRequest
   */
  /**
   * @typedef {object} CustomRequest
   * @property {'customize'} kind
   * @property {string} operation_id
   * @property {string} template_id
   * @property {string} expected_content_sha256
   * @property {string} title
   * @property {string} draft_provider_id
   * @property {string} draft_model_id
   */
  /**
   * @typedef {object} ReadyCampaignOptions
   * @property {Document} document
   * @property {Storage} [storage]
   * @property {() => string} uuid
   * @property {() => Promise<ReadyEntry[]>} catalog
   * @property {(command: object) => Promise<any>} start
   * @property {(command: object) => Promise<any>} customize
   * @property {() => Promise<any>} model  the chosen start, `{ cancelled: true }`, or null without a model
   * @property {() => { provider_id: string, model_id: string } | null} [customizationModel]
   * @property {(fallback: string, error: unknown) => string} error
   * @property {(result: any) => Promise<void>} onStarted
   * @property {(row: { id: string, title: string }, result: any, draftRequest: object) => Promise<void>} onCustomize
   */

  /** @param {ReadyCampaignOptions} options */
  function create(options) {
    // Typed loosely, as SylviaDom's $: each caller knows which control it asked for.
    /** @type {(id: string) => any} */
    const node = (id) => options.document.getElementById(id);
    const dialog = node('ready-campaign-dialog');
    /** @type {ReadyEntry[]} */
    let entries = [];
    /** @type {StartRequest | null} */
    let request = null;
    let busy = false;
    let choosing = false;
    /** @type {CustomRequest | null} */
    let customRequest = null;
    const storageKey = 'sylvia-ready-campaign-pending';
    const persist = (/** @type {StartRequest | CustomRequest | null} */ value) => {
      try {
        if (value) options.storage?.setItem(storageKey, JSON.stringify(value));
        else options.storage?.removeItem(storageKey);
      } catch {
        /* The in-memory request still permits an exact retry. */
      }
    };
    const status = (/** @type {string} */ text) => {
      node('ready-campaign-status').textContent = text;
    };
    const selected = () => entries.find((row) => row.id === node('ready-campaign-choice').value);
    // `value` is saved JSON or the in-memory request; only a complete Start comes back.
    const pendingCommand = (/** @type {any} */ value) => {
      try {
        const fields = JSON.parse(value.basis);
        if (
          typeof value.operation_id !== 'string' ||
          !value.operation_id ||
          !Array.isArray(fields) ||
          fields.length !== 5 ||
          fields.some((field) => typeof field !== 'string' || !field)
        )
          return null;
        const [template_id, expected_content_sha256, display_name, provider_id, model_id] = fields;
        // The Game Master effort and speed chosen for this start travel with every retry.
        /** @type {Record<string, string>} */
        const chosen = {};
        for (const field of ['reasoning_effort', 'speed']) {
          if (typeof value[field] === 'string' && value[field]) chosen[field] = value[field];
        }
        return {
          operation_id: value.operation_id,
          template_id,
          expected_content_sha256,
          display_name,
          provider_id,
          model_id,
          ...chosen,
        };
      } catch {
        return null;
      }
    };
    /** @returns {CustomRequest | null} */
    const pendingCustomization = (/** @type {any} */ value) => {
      if (
        value?.kind !== 'customize' ||
        ['operation_id', 'template_id', 'expected_content_sha256', 'title', 'draft_provider_id', 'draft_model_id'].some(
          (field) => typeof value[field] !== 'string' || !value[field],
        )
      )
        return null;
      return {
        kind: 'customize',
        operation_id: value.operation_id,
        template_id: value.template_id,
        expected_content_sha256: value.expected_content_sha256,
        title: value.title,
        draft_provider_id: value.draft_provider_id,
        draft_model_id: value.draft_model_id,
      };
    };
    const lock = (/** @type {boolean} */ value) => {
      busy = value;
      for (const id of [
        'ready-campaign-choice',
        'ready-campaign-name',
        'ready-campaign-start',
        'ready-campaign-customize',
        'ready-campaign-close',
      ])
        node(id).disabled = value;
      // Reconcile an uncertain Start or customization before another command replaces it.
      if (request || customRequest) {
        for (const id of ['ready-campaign-choice', 'ready-campaign-name']) node(id).disabled = true;
      }
      if (request) node('ready-campaign-customize').disabled = true;
      if (customRequest) node('ready-campaign-start').disabled = true;
      if (!request && !customRequest && !selected())
        for (const id of ['ready-campaign-start', 'ready-campaign-customize']) node(id).disabled = true;
    };
    /**
     * A character's authored profile as readable text: headings and paragraphs, never markup.
     * The opening "# Name" repeats the card heading, so it is left out. The introduction and the
     * first section show; later sections (creation and level-up notes) wait in "Build details".
     * @param {string} text
     */
    function profileView(text) {
      const doc = options.document;
      const make = (/** @type {string} */ tag, /** @type {string} */ className, /** @type {string} */ content) => {
        const element = doc.createElement(tag);
        if (className) element.className = className;
        if (content) element.textContent = content;
        return element;
      };
      /** @type {{ heading: string, lines: string[] }[]} */
      const sections = [{ heading: '', lines: [] }];
      for (const line of String(text).replace(/\r\n?/g, '\n').split('\n')) {
        const heading = /^(#{1,6})\s+(.*\S)\s*$/.exec(line);
        const atTop = sections.length === 1 && !sections[0].lines.some((value) => value.trim());
        if (heading && heading[1] === '#' && atTop) continue;
        if (heading) sections.push({ heading: heading[2], lines: [] });
        else /** @type {{ lines: string[] }} */ (sections.at(-1)).lines.push(line);
      }
      const blocks = (/** @type {string[]} */ lines) => {
        /** @type {any[]} */
        const out = [];
        /** @type {any} */
        let list = null;
        let paragraph = /** @type {string[]} */ ([]);
        const flush = () => {
          if (paragraph.length) out.push(make('p', '', paragraph.join(' ')));
          paragraph = [];
        };
        for (const raw of lines) {
          const line = raw.trim();
          const bullet = /^[-*]\s+(.*)$/.exec(line);
          if (!line) {
            flush();
            list = null;
          } else if (bullet) {
            flush();
            if (!list) out.push((list = make('ul', '', '')));
            list.append(make('li', '', bullet[1]));
          } else {
            list = null;
            paragraph.push(line);
          }
        }
        flush();
        return out;
      };
      const section = (/** @type {{ heading: string, lines: string[] }} */ part) => {
        const element = make('section', 'ready-profile-section', '');
        if (part.heading) element.append(make('h4', '', part.heading));
        element.append(...blocks(part.lines));
        return element;
      };
      const body = make('div', 'ready-character-profile', '');
      const [intro, first, ...later] = sections;
      body.append(...blocks(intro.lines));
      if (first) body.append(section(first));
      if (later.length) {
        const more = make('details', 'ready-build-details', '');
        more.append(make('summary', '', 'Build details'), ...later.map(section));
        body.append(more);
      }
      return body;
    }
    function render() {
      const row = selected();
      request = null;
      customRequest = null;
      node('ready-campaign-start').textContent = 'Start this campaign';
      node('ready-campaign-customize').textContent = 'Customize';
      node('ready-campaign-summary').textContent = row?.summary || '';
      node('ready-campaign-name').value = row?.title || '';
      const party = node('ready-campaign-party');
      party.replaceChildren();
      for (const member of row?.party || []) {
        const item = options.document.createElement('li');
        const classes = (member.classes || []).map((value) => `${value.id} ${value.level}`).join(', ');
        const part = (/** @type {string} */ tag, /** @type {string} */ className, /** @type {string} */ text) => {
          const element = options.document.createElement(tag);
          element.className = className;
          element.textContent = text;
          return element;
        };
        const initials = String(member.name || '')
          .split(/\s+/)
          .filter(Boolean)
          .slice(0, 2)
          .map((word) => word[0])
          .join('')
          .toUpperCase();
        // The portrait this character has in play, over the initials (portraits.js).
        const avatar = part('span', 'ready-party-avatar', '');
        avatar.append(part('b', '', initials));
        avatar.setAttribute?.('aria-hidden', 'true');
        if (member.portrait) {
          avatar.setAttribute?.('data-portrait-art', member.portrait.art_id);
          avatar.setAttribute?.('data-portrait-frame', JSON.stringify(member.portrait.frame));
        }
        const heading = part('span', 'ready-party-heading', '');
        // The text reads as before ("Name, class 1 (your character). Summary"); the role shows as a tag.
        heading.append(
          part('strong', 'ready-party-name', member.name),
          part('span', 'ready-party-classes', classes && `, ${classes}`),
          part('span', 'visually-hidden', ' ('),
          part(
            'span',
            `ready-party-role${member.role === 'player_character' ? ' ready-party-role-pc' : ''}`,
            member.role === 'player_character' ? 'your character' : 'companion',
          ),
          part('span', 'visually-hidden', '). '),
        );
        item.append(avatar, heading, part('span', 'ready-party-summary', member.summary));
        if (member.profile) {
          const details = options.document.createElement('details');
          const heading = options.document.createElement('summary');
          heading.textContent = 'Character preview';
          details.append(heading, profileView(member.profile));
          item.append(details);
        }
        party.append(item);
      }
      status('Starting makes your own copy of this adventure to play and change.');
    }
    /** @param {{ template_id: string, display_name: string }} [preferred]  the Start to keep selected */
    async function refreshCatalog(preferred) {
      const rememberedStart = request;
      const rememberedCustomization = customRequest;
      lock(true);
      status('Loading adventures.');
      try {
        entries = await options.catalog();
        const choice = node('ready-campaign-choice');
        choice.replaceChildren();
        for (const row of entries) {
          const option = options.document.createElement('option');
          option.value = row.id;
          option.textContent = row.title;
          choice.append(option);
        }
        let pending;
        try {
          pending = JSON.parse(options.storage?.getItem(storageKey) || 'null');
        } catch {
          pending = null;
        }
        const startRequest = pendingCommand(pending) ? pending : rememberedStart;
        const command = pendingCommand(startRequest);
        const customization = pendingCustomization(pending) || rememberedCustomization;
        const previous = entries.find((row) => row.id === preferred?.template_id);
        choice.value = command?.template_id || customization?.template_id || previous?.id || entries[0]?.id || '';
        render();
        if (!entries.length)
          status('Ready campaigns can’t be loaded right now. You can still start a New Campaign from Home.');
        if (command) {
          request = startRequest;
          node('ready-campaign-name').value = command.display_name;
          node('ready-campaign-start').textContent = 'Resume previous start';
          status(
            `${command.display_name} was still being set up with ${command.model_id}. Choose Resume previous start to finish it first.`,
          );
        } else if (customization) {
          customRequest = customization;
          node('ready-campaign-customize').textContent = 'Resume party customization';
          status(
            `Customizing ${customization.title} didn’t finish. Choose Resume party customization to finish it first.`,
          );
        } else if (previous && preferred) {
          node('ready-campaign-name').value = preferred.display_name;
        }
      } catch (error) {
        entries = [];
        status(options.error('Ready campaigns could not load', error));
      } finally {
        lock(false);
      }
    }
    async function open() {
      // Already open and loaded: keep the adventure and name the player chose.
      if (busy || (dialog.open && entries.length)) return;
      if (!dialog.open) dialog.showModal();
      await refreshCatalog();
    }
    // A Start or customization in flight keeps the dialog and its retry controls.
    function close() {
      if (!busy && dialog.open) dialog.close();
    }
    async function start() {
      const row = selected();
      if (busy || choosing || customRequest) return;
      if (!request) {
        if (!row) return;
        const displayName = node('ready-campaign-name').value.trim();
        if (!displayName) {
          status('Enter a campaign name.');
          return;
        }
        // The model, effort and speed are settled before anything is created or sent.
        choosing = true;
        let model;
        try {
          model = await options.model();
        } finally {
          choosing = false;
        }
        if (!model) {
          status('Choose a model before starting. You can add one in Settings, under Models, then come back here.');
          return;
        }
        if (model.cancelled) {
          status('Start cancelled. Nothing was created or sent to the model.');
          return;
        }
        if (busy || request || customRequest) return;
        request = {
          basis: JSON.stringify([row.id, row.content_sha256, displayName, model.provider_id, model.model_id]),
          operation_id: `ready-${options.uuid()}`,
        };
        for (const field of /** @type {const} */ (['reasoning_effort', 'speed'])) {
          if (typeof model[field] === 'string' && model[field]) request[field] = model[field];
        }
      }
      const command = pendingCommand(request);
      if (!command) {
        status('The earlier start can’t be resumed.');
        return;
      }
      persist(request);
      lock(true);
      // One local command makes the copy; the elapsed time shows it is still working.
      const loading = 'Setting up your campaign copy on this computer. The Game Master starts once it is ready.';
      const began = Date.now();
      status(loading);
      const progress = node('ready-campaign-progress');
      if (progress) progress.hidden = false;
      const timer = setInterval(() => {
        const seconds = Math.round((Date.now() - began) / 1000);
        if (seconds >= 2) status(`${loading} ${seconds} s`);
      }, 1000);
      try {
        let result;
        try {
          result = await options.start(command);
        } finally {
          clearInterval(timer);
          if (progress) progress.hidden = true;
        }
        if (!result.local_ready) throw new Error('Local campaign readiness was not confirmed');
        // Keep the committed receipt separate: an interrupted opening must never create a new copy.
        dialog.close();
        persist(null);
        request = null;
        await options.onStarted(result);
      } catch (error) {
        const notCreated =
          /** @type {{ code?: string } | null | undefined} */ (error)?.code === 'ready_campaign_not_created' ||
          (typeof error === 'string' && error.startsWith('ready_campaign_not_created:'));
        if (notCreated) {
          request = null;
          persist(null);
          await refreshCatalog(command);
          status(
            entries.length
              ? 'No campaign was created. The adventure was updated; check it and the party, then start again.'
              : 'No campaign was created, and ready campaigns can’t be loaded right now. Try again later, or start a New Campaign from Home.',
          );
        } else status(options.error('Campaign could not start; retry resumes the same copy', error));
      } finally {
        lock(false);
      }
    }
    async function customize() {
      const row = selected();
      if (busy || (!row && !customRequest) || request) return;
      if (!customRequest) {
        const model = options.customizationModel?.();
        // Without a resumed customization the guard above has a selected row.
        const entry = /** @type {ReadyEntry} */ (row);
        customRequest = {
          kind: 'customize',
          operation_id: `ready-custom-${options.uuid()}`,
          template_id: entry.id,
          expected_content_sha256: entry.content_sha256,
          title: entry.title,
          draft_provider_id: model?.provider_id || 'unconfigured.local',
          draft_model_id: model?.model_id || 'unconfigured.model',
        };
      }
      persist(customRequest);
      lock(true);
      status('Copying the party for your custom campaign.');
      try {
        const { operation_id, template_id, expected_content_sha256, title } = customRequest;
        const result = await options.customize({ operation_id, template_id, expected_content_sha256 });
        await options.onCustomize({ id: template_id, title }, result, {
          operation_id: `${operation_id}-draft`,
          provider_id: customRequest.draft_provider_id,
          model_id: customRequest.draft_model_id,
        });
        dialog.close();
        persist(null);
        customRequest = null;
      } catch (error) {
        status(options.error('Customization could not finish; retry uses the same party copies', error));
      } finally {
        lock(false);
      }
    }
    node('ready-campaign-choice').addEventListener('change', render);
    node('ready-campaign-start').addEventListener('click', () => {
      void start();
    });
    node('ready-campaign-customize').addEventListener('click', () => {
      void customize();
    });
    node('ready-campaign-close').addEventListener('click', () => {
      if (!busy) dialog.close();
    });
    dialog.addEventListener('cancel', (/** @type {Event} */ event) => {
      if (busy) event.preventDefault();
    });
    return { open, close, start, customize };
  }
  root.SylviaReadyCampaigns = { create };
  if (typeof module !== 'undefined') module.exports = { create };
})(typeof window === 'undefined' ? globalThis : window);
