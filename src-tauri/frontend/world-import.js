// @ts-check
/* Sylvia GM — "Bring your world into Sylvia": choosing files or a folder, the list of what was found, and saving what the player ticks (window.SylviaWorldImport). */
(() => {
  'use strict';
  // ---- Imports ----
  const { lateBound, state } = window.SylviaState;
  const { $, escapeHtml, friendlyCommandError } = window.SylviaDom;
  const { entryCount, entryCounts, entryMark, listed, refreshLorebookLibrary } = window.SylviaLorebooks;
  // Defined in scripts that load after this one: looked up when called.
  const { renderCharacterProfiles } = lateBound('SylviaCampaignConstruction', ['renderCharacterProfiles']);
  const { messageCount, messageNode, renderStories, speakers } = window.SylviaStories;
  const { renderSavedCharacters } = lateBound('SylviaSavedCharacters', ['renderSavedCharacters']);
  // ---- End of imports ----

  /**
   * One character, persona, lorebook or chat found, as the owner answers it, and what the player did with it.
   * @typedef {JsonRecord & {
   *   kind: 'character' | 'persona' | 'lorebook' | 'chat', name: string, file: string, app?: string, source_sha256: string,
   *   item?: number, in_library: boolean, ticked: boolean, saved?: JsonRecord, failed?: string
   * }} FoundItem
   */
  /** @typedef {{ left_alone: number, pictures: number, archives: number, copies: number, chats: number,
   *   sillytavern: boolean }} Counts */

  const KINDS = /** @type {const} */ ({
    character: ['Character', 'character', 'characters'],
    persona: ['Persona', 'persona', 'personas'],
    lorebook: ['Lorebook', 'lorebook', 'lorebooks'],
    chat: ['Chat', 'chat', 'chats'],
  });
  const KIND_ORDER = Object.keys(KINDS);

  /** @type {{ startCampaign: () => void, chatWith: (characterId: string) => void }} */
  let next = { startCampaign: () => {}, chatWith: () => {} };
  /** The open review's id, held by the owner until the player is done. */
  let reviewId = '';
  /** @type {FoundItem[]} */
  let found = [];
  /** @type {{ file: string, reason: string }[]} */
  let unread = [];
  /** @type {FoundItem | null} */
  let opened = null;
  /** What is being read or saved; a new object ends the one before it. @type {{ stopped: boolean } | null} */
  let work = null;

  /** @param {string} id */
  const node = (id) => $(`world-import-${id}`);
  /** @param {number} count @param {string} one @param {string} many */
  function counted(count, one, many) {
    return `${count.toLocaleString('en-US')} ${count === 1 ? one : many}`;
  }
  /** "8 characters, 1 persona and 2 lorebooks". @param {FoundItem[]} items */
  function countedKinds(items) {
    const parts = KIND_ORDER.map((kind) => {
      const [, one, many] = KINDS[/** @type {keyof typeof KINDS} */ (kind)];
      const count = items.filter((item) => item.kind === kind).length;
      return count ? counted(count, one, many) : '';
    });
    return listed(parts.filter(Boolean));
  }

  // ---- The three pages of the dialog ----
  /** @param {'choose' | 'review' | 'done'} page */
  function showPage(page) {
    for (const name of ['choose', 'review', 'done']) node(name).hidden = name !== page;
  }
  /** @param {string} text */
  function setStatus(text) {
    node('status').textContent = text;
  }
  /** @param {{ stopped: boolean } | null} started */
  function setWork(started) {
    work = started;
    for (const id of ['files', 'folder', 'back', 'bring-in']) node(id).disabled = Boolean(work);
    node('stop').hidden = !work;
    if (!work) updateTicked();
  }
  /** @param {() => void} [closed] what to do when the player leaves */
  function open(closed) {
    if (closed) node('dialog').addEventListener('close', closed, { once: true });
    if (!node('dialog').open) node('dialog').showModal();
    if (work || reviewId) return;
    const browser = document.body.classList.contains('webui');
    // Browsers on some phones can't choose a folder.
    node('folder').hidden = browser && !('webkitdirectory' in document.createElement('input'));
    node('where').textContent = browser
      ? 'Your files are read on the computer running Sylvia and never changed. You can choose several at once. ' +
        'From a folder, only JSON, JSONL, PNG and ZIP files are sent.'
      : 'Your files are read on this computer and never changed.';
    showPage('choose');
    setStatus('');
    node('files').focus();
  }
  /** End the review. What was saved stays; the owner lets go of the rest. */
  function closeReview() {
    if (work) work.stopped = true;
    setWork(null);
    const closing = reviewId;
    reviewId = '';
    found = [];
    unread = [];
    opened = null;
    node('rows').replaceChildren();
    // A review that was never told it is over is removed when the next one opens, or at the next start.
    if (closing) void state.bridge?.close_import_review?.(closing).catch(() => {});
  }

  // ---- Choosing and reading ----
  /** @param {boolean} folder */
  async function choose(folder) {
    if (work || !state.bridge?.open_import_review) return;
    closeReview();
    const reading = { stopped: false };
    setWork(reading);
    setStatus('');
    try {
      let reply = await state.bridge.open_import_review(folder);
      if (reply.status === 'cancelled') return;
      while (true) {
        if (reading.stopped) {
          void state.bridge.close_import_review(reply.review_id).catch(() => {});
          return;
        }
        reviewId = reply.review_id;
        found.push(...reply.items.map((/** @type {JsonRecord} */ item) => asFound(item)));
        unread.push(...reply.unread);
        if (reply.status !== 'reading') break;
        setStatus(`Reading ${(reply.read + 1).toLocaleString('en-US')} of ${counted(reply.files, 'file', 'files')}…`);
        reply = await state.bridge.read_import_review(reviewId);
      }
      showReview(reply.counts);
    } catch (error) {
      if (reading.stopped) return;
      closeReview();
      setStatus(friendlyCommandError('These files could not be read', error));
    } finally {
      if (work === reading) setWork(null);
    }
  }
  /** @param {JsonRecord} item @returns {FoundItem} */
  function asFound(item) {
    // One already saved, without a name, or a chat that was only in the folder waits for the player to tick it.
    const wanted = item.kind !== 'chat' || item.chosen;
    return /** @type {FoundItem} */ ({ ...item, ticked: wanted && !item.in_library && Boolean(item.name) });
  }

  // ---- The list ----
  /** @param {Counts} counts */
  function showReview(counts) {
    found.sort((left, right) => KIND_ORDER.indexOf(left.kind) - KIND_ORDER.indexOf(right.kind));
    showPage('review');
    setStatus('');
    node('found').textContent = found.length
      ? `Found ${countedKinds(found)}. Tick what you want to bring in.`
      : 'Nothing here can be brought in.';
    node('list').hidden = !found.length;
    node('kind').value = '';
    node('search').value = '';
    node('rows').innerHTML = found.map(rowMarkup).join('');
    node('unread').hidden = !unread.length;
    node('unread-title').textContent = `${counted(unread.length, 'file', 'files')} could not be read`;
    node('unread-list').innerHTML = unread
      .map((file) => `<li><strong>${escapeHtml(file.file)}</strong> <span>${escapeHtml(file.reason)}</span></li>`)
      .join('');
    node('left').innerHTML = leftAlone(counts)
      .map((line) => `<li>${escapeHtml(line)}</li>`)
      .join('');
    updateTicked();
    // A file chosen by itself opens at once, as there is nothing to choose between.
    if (found.length === 1) openRow(0);
  }
  /** What else was there, and what the player can do about it. @param {Counts} counts */
  function leftAlone(counts) {
    return [
      counts.sillytavern
        ? 'From SillyTavern’s own folder, Sylvia reads the characters, lorebooks and chats. To bring in your personas, open ' +
          'Persona Management in SillyTavern, choose Backup, then choose that file here.'
        : '',
      counts.chats
        ? `${counted(counts.chats, 'chat is', 'chats are')} too many for one list. To see some, choose one character’s folder in “chats”.`
        : '',
      counts.archives
        ? `${counted(counts.archives, 'ZIP inside another was', 'ZIPs inside another were')} not opened. Unpack that ZIP, then choose the folder.`
        : '',
      counts.pictures ? `${counted(counts.pictures, 'picture has', 'pictures have')} no character inside.` : '',
      counts.copies ? `${counted(counts.copies, 'file is a copy', 'files are copies')} of one in the list.` : '',
      counts.left_alone ? `${counted(counts.left_alone, 'other file', 'other files')} left alone.` : '',
    ].filter(Boolean);
  }
  /** @param {FoundItem} item */
  function rowState(item) {
    if (item.saved) return 'Brought in';
    if (item.failed) return item.failed;
    if (!item.name.trim()) return 'Needs a name';
    return item.in_library ? 'Already in Sylvia' : '';
  }
  /** @param {FoundItem} item @param {number} index */
  function rowMarkup(item, index) {
    const name = item.name || 'No name';
    const about = [KINDS[item.kind][0], item.app, item.file].filter(Boolean).join(' · ');
    const face = ['lorebook', 'chat'].includes(item.kind)
      ? ''
      : window.SylviaGamePanels.characterFace(name, item.portrait);
    return (
      `<li data-found="${index}"${item.saved ? ' data-saved' : ''}><div class="world-import-row">` +
      `<input type="checkbox" aria-label="Bring in ${escapeHtml(name)}"${item.ticked ? ' checked' : ''}` +
      `${item.saved ? ' disabled' : ''}>` +
      `<span class="world-import-face">${face}</span>` +
      `<div><strong>${escapeHtml(name)}</strong><small>${escapeHtml(about)}</small>` +
      `<small class="world-import-state">${escapeHtml(rowState(item))}</small></div>` +
      `<button type="button" class="btn btn-secondary btn-sm" aria-expanded="false">Open</button></div></li>`
    );
  }
  /** @param {FoundItem} item @returns {HTMLElement} */
  function rowOf(item) {
    return /** @type {HTMLElement} */ (node('rows').children[found.indexOf(item)]);
  }
  /** Bring one row up to what became of its item. @param {FoundItem} item */
  function updateRow(item) {
    const row = rowOf(item);
    row.toggleAttribute('data-saved', Boolean(item.saved));
    const name = item.name.trim() || 'No name';
    /** @type {HTMLElement} */ (row.querySelector('strong')).textContent = name;
    /** @type {HTMLElement} */ (row.querySelector('.world-import-state')).textContent = rowState(item);
    const tick = /** @type {HTMLInputElement} */ (row.querySelector('input'));
    tick.checked = item.ticked;
    const face = /** @type {HTMLElement | null} */ (row.querySelector('.world-import-face .character-face'));
    if (face) {
      face.dataset.portraitArt = (!item.without_picture && item.portrait) || '';
      window.SylviaPortraits.fill(face);
    }
    tick.setAttribute('aria-label', `Bring in ${name}`);
    for (const field of row.querySelectorAll('input, textarea')) {
      /** @type {HTMLInputElement} */ (field).disabled = Boolean(item.saved);
    }
  }
  /** @param {HTMLElement} row @param {boolean} expanded */
  function setExpanded(row, expanded) {
    const button = /** @type {HTMLElement} */ (row.querySelector('.world-import-row button'));
    button.textContent = expanded ? 'Close' : 'Open';
    button.setAttribute('aria-expanded', String(expanded));
  }
  /** Open one row's details and close any other's. @param {number} index */
  function openRow(index) {
    const item = found[index];
    if (opened) {
      const row = rowOf(opened);
      row.querySelector('.world-import-details')?.remove();
      setExpanded(row, false);
    }
    opened = opened === item ? null : item;
    if (!opened) return;
    const row = rowOf(item);
    row.insertAdjacentHTML('beforeend', `<div class="world-import-details">${detailsMarkup(item)}</div>`);
    updateRow(item);
    setExpanded(row, true);
    row.scrollIntoView({ block: 'nearest' });
  }
  /** Show the rows of the chosen kind that hold every word looked for. */
  function filterRows() {
    const kind = node('kind').value;
    const words = node('search').value.toLowerCase().split(/\s+/);
    let shown = 0;
    found.forEach((item, index) => {
      const text = `${item.name} ${item.file} ${item.app || ''}`.toLowerCase();
      const fits = (!kind || item.kind === kind) && words.every((/** @type {string} */ word) => text.includes(word));
      if (fits) shown += 1;
      /** @type {HTMLElement} */ (node('rows').children[index]).hidden = !fits;
    });
    node('none').hidden = shown > 0;
    updateTicked();
  }
  /** The items the filter shows that can still be ticked. */
  function tickable() {
    return found.filter(
      (item, index) => !item.saved && !(/** @type {HTMLElement} */ (node('rows').children[index]).hidden),
    );
  }
  function updateTicked() {
    if (!found.length) {
      node('bring-in').disabled = true;
      return;
    }
    const ticked = found.filter((item) => item.ticked).length;
    const shown = tickable();
    node('bring-in').textContent = ticked ? `Bring in ${ticked.toLocaleString('en-US')}` : 'Bring in';
    node('bring-in').disabled = Boolean(work) || !ticked;
    // What was brought in stays, so there is nothing left to cancel.
    node('back').textContent = found.some((item) => item.saved) ? 'Back' : 'Cancel';
    node('all').disabled = !shown.length;
    node('all').textContent = shown.length && shown.every((item) => item.ticked) ? 'Untick all' : 'Tick all';
  }
  function tickAll() {
    const shown = tickable();
    const ticked = !shown.every((item) => item.ticked);
    for (const item of shown) {
      item.ticked = ticked;
      /** @type {HTMLInputElement} */ (rowOf(item).querySelector('input')).checked = ticked;
    }
    updateTicked();
  }

  // ---- One item's details ----
  /** @param {string} text */
  function quiet(text) {
    return text ? `<p class="world-import-quiet">${escapeHtml(text)}</p>` : '';
  }
  /** @param {string} label @param {string[]} [items] */
  function listLine(label, items) {
    return quiet(items?.length ? `${label}: ${items.join('; ')}.` : '');
  }
  /** @param {string} [text] */
  function line(text) {
    return text ? `<p>${escapeHtml(text)}</p>` : '';
  }
  /** @param {FoundItem} item */
  function detailsMarkup(item) {
    const report = item.conversion_preview || item;
    const warnings = (report.warnings || []).join(' ');
    return (
      `<label for="world-import-name">Name</label>` +
      `<input id="world-import-name" type="text" maxlength="160" autocomplete="off" value="${escapeHtml(item.name)}">` +
      (warnings ? `<p class="world-import-warning">${escapeHtml(warnings)}</p>` : '') +
      { lorebook: lorebookMarkup, chat: chatMarkup, character: characterMarkup, persona: characterMarkup }[item.kind](
        item,
        report,
      )
    );
  }
  /** @param {FoundItem} item @param {JsonRecord} report */
  function characterMarkup(item, report) {
    const persona = item.kind === 'persona';
    const lore =
      (report.imported || []).some((/** @type {string} */ part) => part.startsWith('character_book:')) ||
      (report.left_out || []).some(
        (/** @type {string} */ part) => part.startsWith('Lorebook (') && part.includes('too large'),
      );
    const noPicture =
      !item.portrait && !(report.left_out || []).some((/** @type {string} */ part) => part.startsWith('Portrait ('));
    const kept = ['imported', 'transformed', 'preserved_only', 'unsupported', 'omitted'].map(
      (key) => `${key.replaceAll('_', ' ')}: ${(report[key] || []).join('; ') || 'None'}`,
    );
    const note =
      item.character_note === undefined
        ? ''
        : `<label for="world-import-note">Character’s note</label>` +
          `<p id="world-import-note-help" class="world-import-quiet">Sylvia adds this to the end of the description. ` +
          `Change it, or clear it to leave it out.</p>` +
          `<textarea id="world-import-note" rows="4" maxlength="65536" autocomplete="off" ` +
          `aria-describedby="world-import-note-help">${escapeHtml(item.character_note)}</textarea>`;
    return (
      line(item.summary || (persona ? 'This persona has no description.' : 'This character has no description.')) +
      note +
      line(
        [
          persona
            ? 'Sylvia offers this character first when you choose who to play.'
            : 'Ready for Character chat and for campaigns without a ruleset. For a campaign with one, choose this character ' +
              'in New Campaign under “Bring in a character card”, then “Make them a companion”.',
          lore ? 'The lorebook inside comes too: New Campaign offers it with your party.' : '',
        ]
          .filter(Boolean)
          .join(' '),
      ) +
      (item.portrait
        ? `<label class="world-import-picture"><input id="world-import-picture" type="checkbox"` +
          `${item.without_picture ? '' : ' checked'}> Bring in the picture</label>`
        : '') +
      (noPicture ? '<p class="world-import-quiet">No picture in this file.</p>' : '') +
      listLine('Not in this file', report.missing) +
      listLine('Left out', report.left_out) +
      '<p class="world-import-quiet">Instructions and scripts in the file stay inactive. Nothing is downloaded.</p>' +
      `<details><summary>Import details</summary><pre>${escapeHtml(kept.join('\n'))}</pre></details>`
    );
  }
  /** @param {FoundItem} item */
  function chatMarkup(item) {
    const left = [
      item.other_versions && counted(item.other_versions, 'reply you didn’t choose', 'replies you didn’t choose'),
      item.attachments && counted(item.attachments, 'picture or file', 'pictures and files'),
    ].filter(Boolean);
    const more = item.damaged_count > item.damaged_lines.length ? ' and more' : '';
    const damaged = item.damaged_count
      ? `${counted(item.damaged_count, 'line of the file', 'lines of the file')} couldn’t be read: ` +
        `${item.damaged_lines.join(', ')}${more}.`
      : '';
    const asides = item.hidden_count + item.note_count;
    const opening = document.createElement('ol');
    opening.append(...item.opening.map(messageNode));
    return (
      `<p><strong>${escapeHtml([messageCount(item.message_count), speakers(item)].filter(Boolean).join(' · '))}</strong></p>` +
      line('Read it whenever you like in Settings, under “Your stories”. It is not given to a model.') +
      quiet(asides ? `${counted(asides, 'hidden message or note', 'hidden messages and notes')} shown in grey.` : '') +
      listLine('Left out', left) +
      quiet(damaged) +
      `<details><summary>How it begins</summary><ol class="story-messages">${opening.innerHTML}</ol></details>`
    );
  }
  /** @param {FoundItem} item */
  function lorebookMarkup(item) {
    const entries = item.entries || [];
    const room = item.always_on_with_room;
    return (
      `<p><strong>${escapeHtml(entryCounts(entries.length, item.always_on_count, item.off_count))}</strong></p>` +
      line(item.summary) +
      line(
        'Choose it when you start a campaign. The Game Master finds entries by their title, keywords and wording. ' +
          'Timing and trigger settings are not used.',
      ) +
      (room < item.always_on_count
        ? line(
            `${room.toLocaleString('en-US')} of the ${entryCount(item.always_on_count)} always on fit into every turn. ` +
              'The Game Master finds the others when they fit the moment.',
          )
        : '') +
      listLine('Left out', item.left_out) +
      listLine('Trigger patterns not used', item.patterns) +
      '<details><summary>Entries</summary><ul class="lorebook-entry-titles">' +
      entries
        .map((/** @type {any} */ entry) => {
          const mark = entryMark(entry);
          return `<li>${escapeHtml(entry.title)}${mark ? ` <small>${mark}</small>` : ''}</li>`;
        })
        .join('') +
      '</ul></details>'
    );
  }

  // ---- Bringing them in ----
  async function bringIn() {
    if (work || !state.bridge?.save_import_review_item) return;
    const unnamed = found.find((item) => item.ticked && !item.name.trim());
    if (unnamed) {
      if (rowOf(unnamed).hidden) {
        node('kind').value = '';
        node('search').value = '';
        filterRows();
      }
      if (opened !== unnamed) openRow(found.indexOf(unnamed));
      setStatus(`Give this ${KINDS[unnamed.kind][1]} a name.`);
      $('world-import-name').focus();
      return;
    }
    const saving = { stopped: false };
    setWork(saving);
    const ticked = found.filter((item) => item.ticked);
    /** @type {FoundItem[]} */
    const tried = [];
    for (const [index, item] of ticked.entries()) {
      if (saving.stopped) break;
      // The player can still untick one that waits.
      if (!item.ticked) continue;
      tried.push(item);
      setStatus(`Bringing in ${(index + 1).toLocaleString('en-US')} of ${ticked.length.toLocaleString('en-US')}…`);
      try {
        const result = await state.bridge.save_import_review_item({
          review_id: reviewId,
          source_sha256: item.source_sha256,
          item: item.item ?? null,
          name: item.name.trim(),
          character_note: item.character_note,
          without_picture: item.without_picture,
        });
        item.saved = result.profile || result.lorebook || result.chat;
        if (!item.saved?.id) throw new Error('It was not saved');
        item.failed = undefined;
        item.ticked = false;
      } catch (error) {
        item.saved = undefined;
        item.failed = friendlyCommandError('Not brought in', error);
      }
      updateRow(item);
    }
    setWork(null);
    setStatus('');
    await refreshLibrary();
    showDone(ticked.filter((item) => item.ticked || tried.includes(item)));
  }
  async function refreshLibrary() {
    try {
      await refreshLorebookLibrary();
      renderCharacterProfiles();
      renderSavedCharacters();
      renderStories();
    } catch {
      // The items are saved: the lists read them the next time they are opened.
    }
  }
  /** @param {FoundItem[]} tried */
  function showDone(tried) {
    const saved = tried.filter((item) => item.saved);
    const failed = tried.filter((item) => item.failed);
    const waiting = tried.length - saved.length - failed.length;
    if (!saved.length) {
      setStatus(
        failed.length ? 'None of them could be brought in. Each one says why.' : 'Stopped. Nothing was brought in.',
      );
      return;
    }
    showPage('done');
    const ready = saved.length === 1 ? 'is in Sylvia' : 'are in Sylvia';
    node('done-title').textContent = `${countedKinds(saved)} ${ready}.`;
    node('done-list').innerHTML = saved
      .map(
        (item) =>
          `<li><strong>${escapeHtml(item.saved?.name || item.name)}</strong> <small>${KINDS[item.kind][0]}</small></li>`,
      )
      .join('');
    node('done-failed').textContent = [
      failed.length ? `${counted(failed.length, 'item', 'items')} could not be brought in. The list says why.` : '',
      waiting ? `You stopped before ${counted(waiting, 'more item', 'more items')}, still in the list.` : '',
    ]
      .filter(Boolean)
      .join(' ');
    const characters = saved.filter((item) => item.kind === 'character');
    const only = characters.length === 1 ? characters[0].saved : null;
    node('chat').hidden = !characters.length;
    node('chat').textContent = only ? `Chat with ${only.name}` : 'Character chat';
    node('chat').dataset.character = only?.id || '';
    node('more').hidden = found.every((item) => item.saved);
    node('campaign').focus();
  }

  // ---- Wiring ----
  /** @param {typeof next} actions what the last page's buttons do */
  function initWorldImport(actions) {
    next = actions;
    for (const id of ['home-world-import-btn', 'import-character-card-btn'])
      $(id).addEventListener('click', () => open());
    node('files').addEventListener('click', () => void choose(false));
    node('folder').addEventListener('click', () => void choose(true));
    node('stop').addEventListener('click', () => {
      if (work) work.stopped = true;
      // Reading ends here; saving ends after the item it is on.
      if (node('review').hidden) {
        closeReview();
        setStatus('');
      }
    });
    node('bring-in').addEventListener('click', () => void bringIn());
    node('back').addEventListener('click', () => {
      closeReview();
      showPage('choose');
      setStatus('');
    });
    node('all').addEventListener('click', tickAll);
    node('kind').addEventListener('change', filterRows);
    node('search').addEventListener('input', filterRows);
    node('rows').addEventListener('click', (/** @type {Event} */ event) => {
      const button = /** @type {Element} */ (event.target).closest('.world-import-row button');
      const row = /** @type {HTMLElement | null} */ (button?.closest('[data-found]'));
      if (row) openRow(Number(row.dataset.found));
    });
    node('rows').addEventListener('input', (/** @type {Event} */ event) => {
      const input = /** @type {HTMLInputElement} */ (event.target);
      const row = /** @type {HTMLElement} */ (input.closest('[data-found]'));
      const item = found[Number(row.dataset.found)];
      if (input.id === 'world-import-name') {
        // A name typed for a character without one is the player choosing it.
        if (!item.name && input.value.trim() && !item.in_library) item.ticked = true;
        item.name = input.value;
        updateRow(item);
      } else if (input.id === 'world-import-note') item.character_note = input.value;
      else if (input.id === 'world-import-picture') {
        item.without_picture = !input.checked;
        updateRow(item);
      } else if (input.type === 'checkbox') item.ticked = input.checked;
      updateTicked();
    });
    node('more').addEventListener('click', () => {
      showPage('review');
      updateTicked();
      const waiting = found.find((item) => item.failed) || found.find((item) => !item.saved);
      if (waiting) rowOf(waiting).scrollIntoView({ block: 'nearest' });
    });
    /** @param {() => void} then */
    const leave = (then) => {
      node('dialog').close();
      then();
    };
    node('campaign').addEventListener('click', () => leave(next.startCampaign));
    node('chat').addEventListener('click', () => {
      const id = node('chat').dataset.character;
      leave(() => next.chatWith(id));
    });
    node('close').addEventListener('click', () => node('dialog').close());
    node('done-close').addEventListener('click', () => node('dialog').close());
    node('dialog').addEventListener('close', () => {
      // Saving goes on, and its answer waits with the list for when the player is back.
      if (!work || node('review').hidden) closeReview();
    });
  }

  // ---- Public API ----
  window.SylviaWorldImport = { initWorldImport, openWorldImport: open };
})();
