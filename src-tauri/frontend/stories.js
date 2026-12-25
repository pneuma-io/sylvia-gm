// @ts-check
/* Sylvia GM — chats brought in from another app: the player's list, and reading one (window.SylviaStories). */
(() => {
  'use strict';
  // ---- Imports ----
  const { lateBound, state } = window.SylviaState;
  const { $, escapeHtml, friendlyCommandError } = window.SylviaDom;
  // Defined in scripts that load after this one: looked up when called.
  const { askInApp } = lateBound('SylviaGamePanels', ['askInApp']);
  const { listed, refreshLorebookLibrary, setLibraryStatus } = lateBound('SylviaLorebooks', [
    'listed',
    'refreshLorebookLibrary',
    'setLibraryStatus',
  ]);
  // ---- End of imports ----

  /** @typedef {{ voice: 'player' | 'character' | 'narrator' | 'note', name: string, text: string, hidden?: boolean }} StoryMessage */

  /** The chat being read, and the number of its first message on screen. @type {{ chat: JsonRecord, from: number } | null} */
  let reading = null;

  /** @param {number} count */
  function messageCount(count) {
    return `${count.toLocaleString('en-US')} ${count === 1 ? 'message' : 'messages'}`;
  }
  /** "Wren and Tamsin Rook", without a name the chat doesn't have. @param {JsonRecord} chat */
  function speakers(chat) {
    const names = [chat.player, ...(chat.characters || [])].filter(Boolean);
    const more = names.length - 6;
    return listed(more > 0 ? [...names.slice(0, 6), `${more.toLocaleString('en-US')} more`] : names);
  }
  /** One message as the chat had it. Its text is only ever text. @param {StoryMessage} message */
  function messageNode(message) {
    const item = document.createElement('li');
    item.dataset.voice = message.voice;
    item.classList.toggle('story-aside', Boolean(message.hidden) || message.voice === 'note');
    const who = document.createElement('strong');
    const unnamed = message.voice === 'narrator' ? 'Narrator' : message.voice === 'note' ? 'Note' : '';
    who.textContent = unnamed || message.name || 'No name';
    if (message.hidden) {
      const mark = document.createElement('small');
      mark.textContent = ' hidden in your chat';
      who.append(mark);
    }
    const text = document.createElement('p');
    text.textContent = message.text;
    item.append(who, text);
    return item;
  }

  // ---- The player's library ----
  /** @returns {JsonRecord[]} */
  function savedChats() {
    return (state.campaignCreationCatalog || []).filter(
      (/** @type {JsonRecord} */ item) => item.kind === 'imported_chat',
    );
  }
  function renderStories() {
    const chats = savedChats();
    $('story-library').hidden = !chats.length;
    $('story-library-list').innerHTML = chats
      .map(
        (chat) =>
          `<li data-story="${escapeHtml(chat.id)}"><div class="lorebook-row"><div>` +
          `<strong>${escapeHtml(chat.name)}</strong>` +
          `<small>${escapeHtml([speakers(chat), messageCount(chat.message_count)].filter(Boolean).join(' · '))}</small></div>` +
          `<button type="button" class="btn btn-secondary btn-sm" data-story-read>Read</button>` +
          `<button type="button" class="btn btn-secondary btn-sm" data-story-delete>Delete</button></div></li>`,
      )
      .join('');
  }
  /** @param {JsonRecord} chat */
  async function deleteStory(chat) {
    const confirmed = await askInApp({
      title: 'Delete Chat',
      message: `Permanently delete “${chat.name}” from your library? The file in your other app stays as it is.`,
      confirmLabel: 'Delete',
      danger: true,
    });
    if (!confirmed) return;
    try {
      await state.bridge.delete_reusable_library_entry({
        kind: 'imported_chat',
        artifact_id: chat.id,
        expected_content_sha256: chat.content_sha256,
        confirmation: `permanently delete ${chat.id}`,
      });
      await refreshLorebookLibrary();
      renderStories();
      setLibraryStatus(`Deleted ${chat.name}.`);
    } catch (error) {
      setLibraryStatus(friendlyCommandError('This chat could not be deleted', error));
    }
  }

  // ---- Reading one ----
  /** Show the messages from number `from` on. @param {JsonRecord} chat @param {number} from */
  async function readFrom(chat, from) {
    const asked = { chat, from };
    reading = asked;
    $('story-status').textContent = '';
    try {
      const page = await state.bridge.read_imported_chat(chat.id, chat.content_sha256, from);
      if (reading !== asked) return;
      const messages = /** @type {StoryMessage[]} */ (page.messages || []);
      $('story-messages').replaceChildren(...messages.map(messageNode));
      $('story-messages').scrollTop = 0;
      const last = from + messages.length;
      const number = (/** @type {number} */ value) => value.toLocaleString('en-US');
      $('story-place').textContent = `Messages ${number(from + 1)} to ${number(last)} of ${number(chat.message_count)}`;
      $('story-earlier').disabled = from === 0;
      $('story-later').disabled = last >= chat.message_count;
      $('story-earlier').dataset.from = String(Math.max(0, from - PAGE));
      $('story-later').dataset.from = String(last);
    } catch (error) {
      if (reading === asked) $('story-status').textContent = friendlyCommandError('This chat could not be read', error);
    }
  }
  /** How many messages the owner gives at once. */
  const PAGE = 200;
  /** @param {JsonRecord} chat */
  function openStory(chat) {
    $('story-title').textContent = chat.name;
    $('story-speakers').textContent = speakers(chat);
    $('story-place').textContent = '';
    $('story-messages').replaceChildren();
    for (const id of ['story-earlier', 'story-later']) $(id).disabled = true;
    $('story-dialog').showModal();
    void readFrom(chat, 0);
  }

  function initStoryControls() {
    $('story-library-list').addEventListener('click', (/** @type {Event} */ event) => {
      const target = /** @type {Element} */ (event.target);
      const row = /** @type {HTMLElement | null} */ (target.closest('[data-story]'));
      const chat = savedChats().find((item) => item.id === row?.dataset.story);
      if (!chat) return;
      if (target.closest('[data-story-read]')) openStory(chat);
      if (target.closest('[data-story-delete]')) void deleteStory(chat);
    });
    for (const id of ['story-earlier', 'story-later']) {
      $(id).addEventListener('click', () => {
        if (reading) void readFrom(reading.chat, Number($(id).dataset.from));
      });
    }
    $('story-close').addEventListener('click', () => $('story-dialog').close());
    $('story-dialog').addEventListener('close', () => {
      reading = null;
      $('story-messages').replaceChildren();
    });
  }

  // ---- Public API ----
  window.SylviaStories = { initStoryControls, messageCount, messageNode, renderStories, speakers };
})();
