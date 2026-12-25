// @ts-check
/* ============================================================
   Sylvia GM — character portraits, ready-made and imported
   ============================================================
   Where a character has a bundled portrait or came with a picture, its token shows it instead of the initials:
   the Party panel's tokens and medals, the inspected character's plate, and the map's tokens.
   Markup that can show one carries data-portrait-actor="<actor id>"; the initials stay in it as
   the fallback and come back whenever there is no image. Speech boxes carry an empty
   .speaker-portrait slot with the speaker's id (when known) and shown name; it is filled by id
   first, then by name, and stays empty without art.

   The owner's campaign_portraits answers who in the campaign has art (art ids and frames, never
   images) and is asked again only when the cast changes. Each image is asked for once by its art id
   (portrait_image) and kept for the page's life. Nothing here reaches the model.

   Outside a campaign, a saved character's own answer names its art: markup with
   data-portrait-art="<art id>" (characterFace in game-panels.js) shows it in the character lists, the import
   preview and Character chat. A long list (offerFinder) and the import's list can hold thousands: there each waits until it is in view.

   The player can take a saved character's picture off and put it back (pictureButton). Everything that shows
   the character is told by the event 'sylvia-character-picture', and other windows by the channel of that name.
   ============================================================ */

(() => {
  'use strict';

  /** @typedef {{ x?: number, y?: number, zoom?: number }} Frame */
  /** @typedef {{ key: string | null, campaignId: string | null, actors: Record<string, string>,
   *   speakers: Record<string, string>, art: Record<string, { frame?: Frame }> }} Known */

  const IMAGE_URL = /^data:image\/(?:webp|png|jpeg);base64,/;
  /** An imported picture is usually a tall one with the face near the top. @type {Frame} */
  const IMPORTED_FRAME = { x: 0.5, y: 0.15, zoom: 1 };
  /** @type {Known} */
  let known = { key: null, campaignId: null, actors: {}, speakers: {}, art: {} };
  let requestNumber = 0;
  /** Answers already read, by campaign and cast: going back to a view asks nothing again. @type {Map<string, Known>} */
  const answers = new Map();
  const ANSWERS_KEPT = 16;
  /** @type {() => any} */
  let bridgeOf = () => null;
  /** Each art id's image: a data URL, or null when there is none to show. @type {Map<string, string | null>} */
  const images = new Map();
  /** @type {Set<string>} */
  const loading = new Set();

  /** Where to find the page's bridge (the desktop host, the WebUI, or a detached window's relay). */
  function configure(/** @type {() => any} */ getBridge) {
    bridgeOf = getBridge;
  }

  /** The ids of everyone a projection shows: its actors, participants and entities. */
  function castIds(/** @type {JsonRecord | null | undefined} */ projection) {
    const ids = new Set();
    for (const actor of projection?.player_control?.actors || []) if (actor?.id) ids.add(String(actor.id));
    for (const surface of projection?.surfaces || []) {
      const data = surface?.data;
      if (!data || typeof data !== 'object') continue;
      for (const member of Array.isArray(data.participants) ? data.participants : []) {
        if (member?.id) ids.add(String(member.id));
      }
      const entities = data.entities;
      if (Array.isArray(entities)) {
        for (const item of entities) if (item?.id) ids.add(String(item.id));
      } else if (entities && typeof entities === 'object') {
        for (const id of Object.keys(entities)) ids.add(id);
      }
    }
    return Array.from(ids).sort();
  }

  /** The projection shown last. @type {JsonRecord | null | undefined} */
  let shownProjection = null;
  /** Ask again who has art: the player took a picture off, or put one back. */
  function readAgain() {
    answers.clear();
    known = { ...known, key: null };
    if (shownProjection) void update(shownProjection);
  }

  /** Read who has art when the projection's campaign or cast differs from the last one asked about. */
  async function update(/** @type {JsonRecord | null | undefined} */ projection) {
    const campaignId = typeof projection?.campaign_id === 'string' ? projection.campaign_id : null;
    const key = campaignId ? JSON.stringify([campaignId, castIds(projection)]) : null;
    shownProjection = projection;
    if (key === known.key) {
      fill(document);
      return;
    }
    const request = ++requestNumber;
    const kept = key ? answers.get(key) : undefined;
    if (kept) {
      known = kept;
      fill(document);
      return;
    }
    // Another campaign's portraits never show while this one's are read.
    known =
      campaignId === known.campaignId ? { ...known, key } : { key, campaignId, actors: {}, speakers: {}, art: {} };
    const bridge = bridgeOf();
    if (!campaignId || typeof bridge?.campaign_portraits !== 'function') {
      known = { key, campaignId, actors: {}, speakers: {}, art: {} };
      fill(document);
      return;
    }
    /** @type {JsonRecord | null} */
    let answer;
    try {
      answer = await bridge.campaign_portraits(campaignId);
    } catch {
      answer = null;
    }
    if (request !== requestNumber) return;
    const record = (/** @type {unknown} */ value) =>
      value && typeof value === 'object' && !Array.isArray(value) ? /** @type {Record<string, any>} */ (value) : {};
    const answered = answer?.campaign_id === campaignId;
    known = {
      key,
      campaignId,
      actors: answered ? record(answer?.actors) : {},
      speakers: answered ? record(answer?.speakers) : {},
      art: answered ? record(answer?.art) : {},
    };
    // A failed read is asked again next time; an answer is kept.
    if (answered && key) {
      answers.set(key, known);
      if (answers.size > ANSWERS_KEPT) answers.delete(answers.keys().next().value ?? '');
    }
    fill(document);
  }

  /** The art id for an actor, if it has one. */
  function artFor(/** @type {string} */ actorId) {
    const art = known.actors[actorId];
    return typeof art === 'string' ? art : null;
  }

  /** The label a speech box shows when it does not name its speaker. */
  const UNKNOWN_SPEAKER = 'Unknown speaker';

  /** The art id for a speaker: by id first, then by the label the speech box shows. A box that names
   *  no one ("Unknown speaker", or no label) shows no portrait, whatever id it carries. */
  function artForSpeaker(/** @type {string} */ speakerId, /** @type {string} */ label) {
    const name = (label || '').trim();
    if (!name || name === UNKNOWN_SPEAKER) return null;
    const byId = speakerId ? artFor(speakerId) : null;
    if (byId) return byId;
    const art = known.speakers[name];
    return typeof art === 'string' ? art : null;
  }

  /** The art a slot should show: an actor token's, or a speech box's speaker's. */
  function slotArt(/** @type {HTMLElement} */ slot) {
    if (slot.dataset.portraitArt !== undefined) return slot.dataset.portraitArt || null;
    if (slot.dataset.portraitActor !== undefined) return artFor(slot.dataset.portraitActor);
    return artForSpeaker(slot.dataset.speakerId || '', slot.dataset.speakerName || '');
  }

  /** Ask for an image once; show it wherever it is wanted when it comes. */
  async function load(/** @type {string} */ art) {
    if (images.has(art) || loading.has(art)) return;
    const bridge = bridgeOf();
    if (typeof bridge?.portrait_image !== 'function') return;
    loading.add(art);
    /** @type {string | null} */
    let image = null;
    try {
      const answer = await bridge.portrait_image(art);
      if (answer?.art_id === art && typeof answer.image === 'string' && IMAGE_URL.test(answer.image)) {
        image = answer.image;
      }
    } catch {
      image = null;
    }
    loading.delete(art);
    images.set(art, image);
    fill(document);
  }

  /** The frame as CSS: the point that stays in view, and how far in. */
  function applyFrame(/** @type {HTMLImageElement} */ img, /** @type {Frame | undefined} */ frame) {
    const unit = (/** @type {unknown} */ value) =>
      typeof value === 'number' && Number.isFinite(value) ? Math.min(1, Math.max(0, value)) : 0.5;
    const zoom =
      typeof frame?.zoom === 'number' && Number.isFinite(frame.zoom) ? Math.min(4, Math.max(1, frame.zoom)) : 1;
    const position = `${(unit(frame?.x) * 100).toFixed(2)}% ${(unit(frame?.y) * 100).toFixed(2)}%`;
    img.style.objectPosition = position;
    img.style.transformOrigin = position;
    img.style.transform = `scale(${zoom})`;
  }

  /** Show the initials again. */
  function clear(/** @type {HTMLElement} */ slot) {
    slot.querySelector(':scope > .actor-portrait')?.remove();
    slot.classList.remove('has-portrait');
    if (slot.dataset.portraitInitialsLabel !== undefined) {
      slot.setAttribute('aria-label', slot.dataset.portraitInitialsLabel);
      delete slot.dataset.portraitInitialsLabel;
    }
  }

  const inView =
    typeof IntersectionObserver === 'function'
      ? new IntersectionObserver((entries, self) => {
          for (const { isIntersecting, target } of entries) {
            if (!isIntersecting) continue;
            self.unobserve(target);
            const art = slotArt(/** @type {HTMLElement} */ (target));
            if (art) void load(art);
          }
        })
      : null;

  function fillSlot(/** @type {HTMLElement} */ slot) {
    const art = slotArt(slot);
    if (!art) return clear(slot);
    const image = images.get(art);
    if (image === undefined) {
      if (inView && slot.closest('.choices-long, .world-import-rows')) inView.observe(slot);
      else void load(art);
      return clear(slot);
    }
    if (image === null) return clear(slot);
    const shown = /** @type {HTMLElement | null} */ (slot.querySelector(':scope > .actor-portrait'));
    if (shown?.dataset.art === art) return;
    shown?.remove();
    // The frame clips the zoomed image to the token's shape; the token's own labels stay outside it.
    const holder = document.createElement('span');
    holder.className = 'actor-portrait';
    holder.dataset.art = art;
    holder.setAttribute('aria-hidden', 'true');
    const img = document.createElement('img');
    img.className = 'actor-portrait-img';
    img.alt = '';
    img.decoding = 'async';
    img.draggable = false;
    applyFrame(img, known.art[art]?.frame || IMPORTED_FRAME);
    // An image the browser can't draw shows the initials, and isn't asked for again.
    img.addEventListener('error', () => {
      images.set(art, null);
      fill(document);
    });
    img.src = image;
    holder.append(img);
    // A medal draws its face over everything before it: the portrait goes on top of the face.
    if (slot.classList.contains('suite-medal')) slot.append(holder);
    else slot.prepend(holder);
    slot.classList.add('has-portrait');
    if (slot.getAttribute('role') === 'img' && slot.dataset.portraitName) {
      if (slot.dataset.portraitInitialsLabel === undefined) {
        slot.dataset.portraitInitialsLabel = slot.getAttribute('aria-label') || '';
      }
      slot.setAttribute('aria-label', `${slot.dataset.portraitName}: portrait`);
    }
  }

  const SLOTS = '[data-portrait-actor], [data-portrait-art], .npc-dialogue > .speaker-portrait';

  /** Fill every portrait slot in `root`. */
  function fill(/** @type {ParentNode} */ root) {
    if (root instanceof HTMLElement && root.matches(SLOTS)) fillSlot(root);
    root.querySelectorAll(SLOTS).forEach((slot) => fillSlot(/** @type {HTMLElement} */ (slot)));
  }

  // Panels, maps and detached windows redraw on their own; fill whatever they add.
  const observer = new MutationObserver((records) => {
    for (const record of records) {
      record.addedNodes.forEach((node) => {
        if (node instanceof HTMLElement && !node.classList.contains('actor-portrait')) fill(node);
      });
    }
  });
  if (typeof document !== 'undefined' && document.documentElement) {
    observer.observe(document.documentElement, { childList: true, subtree: true });
  }

  // ---- Taking a picture off ----
  const CHANGED = 'sylvia-character-picture';
  const otherWindows = typeof BroadcastChannel === 'function' ? new BroadcastChannel(CHANGED) : null;
  if (otherWindows) otherWindows.onmessage = readAgain;

  /**
   * The button that takes a saved character's picture off, or puts it back. Nothing for one that came without.
   * @param {{ name?: string, portrait?: string, picture_removed?: boolean } | null | undefined} card
   * @param {string} id
   */
  function pictureButton(card, id) {
    if (!card?.portrait && !card?.picture_removed) return '';
    const { escapeHtml } = window.SylviaDom;
    const label = card.portrait ? 'Remove picture' : 'Put the picture back';
    return (
      `<span class="picture-choice"><button type="button" class="btn btn-secondary btn-sm" ` +
      `data-picture-of="${escapeHtml(id)}" data-picture-shown="${card.portrait ? '' : 'yes'}" ` +
      `aria-label="${escapeHtml(`${label}: ${card.name || ''}`)}">${label}</button></span>`
    );
  }
  /** @param {HTMLButtonElement} button */
  async function choosePicture(button) {
    const id = button.dataset.pictureOf || '';
    // Each place redraws its own button, so the focus goes to the new one there.
    const place = button.closest('[id]');
    button.disabled = true;
    try {
      const looks = await bridgeOf().show_character_picture(id, button.dataset.pictureShown === 'yes');
      document.dispatchEvent(new CustomEvent(CHANGED, { detail: looks }));
      otherWindows?.postMessage(null);
      readAgain();
      const buttons = /** @type {HTMLElement[]} */ ([...(place?.querySelectorAll('[data-picture-of]') || [])]);
      buttons.find((other) => other.dataset.pictureOf === id)?.focus();
    } catch (error) {
      button.disabled = false;
      const said = button.parentElement?.querySelector('small') || document.createElement('small');
      said.setAttribute('role', 'alert');
      said.textContent = window.SylviaDom.friendlyCommandError('The picture was not changed', error);
      button.after(said);
    }
  }
  if (typeof document !== 'undefined' && document.addEventListener) {
    document.addEventListener('click', (event) => {
      const target = event.target instanceof Element ? event.target.closest('[data-picture-of]') : null;
      if (target) void choosePicture(/** @type {HTMLButtonElement} */ (target));
    });
  }

  window.SylviaPortraits = Object.freeze({
    configure,
    update,
    fill,
    pictureButton,
    artFor,
    artForSpeaker,
    castIds,
  });
})();
