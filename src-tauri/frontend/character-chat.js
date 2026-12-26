// @ts-check
/* Character chat: talk one-to-one with a saved Universal character card, outside any campaign. */
(function (root) {
  'use strict';

  const MAX_TEXT = 8000;
  /**
   * @typedef {{ artifact_id: string, name: string, summary?: string, has_greeting?: boolean, content_sha256: string,
   *   portrait?: string, picture_removed?: boolean, persona?: boolean }} CharacterCard
   * @typedef {{ provider_id: string, model_id: string, provider_name?: string, model_name?: string }} ChatModel
   * @typedef {{ chat_id: string, character_name: string, preview?: string }} SavedChat
   * @typedef {{ chat_id: string, provider_id: string, user_name: string, card_available: boolean,
   *   character: { artifact_id: string, name: string, summary?: string, portrait?: string, picture_removed?: boolean }, messages: { role: string, text: string }[] }} CharacterChatRecord
   * @typedef {{ basis: string, operation_id: string }} PendingOperation
   * @typedef {{ chat_id: string, operation_id: string, stopping: boolean }} Reply
   * @typedef {{ document: Document, uuid: () => string, bridge: () => any, models: () => ChatModel[] | null | undefined,
   *   defaultModel: () => ChatModel | null | undefined, error: (fallback: string, error: unknown) => string,
   *   bringIn: (closed: () => void) => void }} CharacterChatOptions
   */

  // Build the dialog once; all card and model text is set with textContent, never as HTML.
  /** @param {Document} document */
  function markup(document) {
    const dialog = document.createElement('dialog');
    dialog.id = 'character-chat-dialog';
    dialog.className = 'character-chat-dialog';
    dialog.setAttribute('aria-labelledby', 'character-chat-title');
    dialog.innerHTML = `
      <header class="cc-header">
        <button class="btn btn-secondary btn-sm cc-back" id="character-chat-back" type="button" hidden>Chats</button>
        <h2 id="character-chat-title">Character chat</h2>
        <button class="btn btn-secondary btn-sm" id="character-chat-close" type="button">Close</button>
      </header>
      <div class="cc-body">
        <aside class="cc-side" id="character-chat-side" aria-label="Characters and saved chats">
          <section class="cc-new" aria-labelledby="character-chat-new-title">
            <h3 id="character-chat-new-title">Start a chat</h3>
            <label for="character-chat-card">Character</label>
            <select id="character-chat-card"></select>
            <div class="character-row">
              <span id="character-chat-card-face"></span>
              <p class="cc-card-summary" id="character-chat-card-summary"></p>
              <span id="character-chat-card-picture"></span>
            </div>
            <button class="btn btn-secondary btn-sm" id="character-chat-bring-in" type="button">Bring in a character</button>
            <label for="character-chat-user-name">Your name in the chat</label>
            <input id="character-chat-user-name" type="text" maxlength="60" placeholder="You" autocomplete="off" list="character-chat-personas">
            <datalist id="character-chat-personas"></datalist>
            <label for="character-chat-model">Model</label>
            <select id="character-chat-model"></select>
            <button class="btn btn-primary" id="character-chat-start" type="button">Start chat</button>
          </section>
          <section class="cc-saved" aria-labelledby="character-chat-saved-title">
            <h3 id="character-chat-saved-title">Saved chats</h3>
            <ul id="character-chat-saved"></ul>
          </section>
        </aside>
        <section class="cc-conversation" id="character-chat-conversation" aria-labelledby="character-chat-name" hidden>
          <div class="cc-identity">
            <span id="character-chat-face"></span>
            <div>
              <h3 id="character-chat-name"></h3>
              <p id="character-chat-summary"></p>
            </div>
            <span id="character-chat-picture"></span>
          </div>
          <ol class="cc-log" id="character-chat-log" role="log" aria-live="polite"></ol>
          <p class="cc-typing" id="character-chat-typing" hidden></p>
          <form class="cc-composer" id="character-chat-form">
            <label class="visually-hidden" for="character-chat-input">Message</label>
            <textarea id="character-chat-input" rows="2" maxlength="${MAX_TEXT}" placeholder="Say something…"></textarea>
            <button class="btn btn-primary" id="character-chat-send" type="submit">Send</button>
            <button class="btn btn-secondary" id="character-chat-stop" type="button" hidden>Stop</button>
          </form>
        </section>
        <p class="cc-empty" id="character-chat-empty"></p>
      </div>
      <p class="cc-status" id="character-chat-status" role="status" aria-live="polite"></p>`;
    document.body.append(dialog);
    return dialog;
  }

  // Show *actions* in italics, the common card convention, without interpreting any markup.
  /** @param {Document} document @param {Element} parent @param {string} text */
  function appendText(document, parent, text) {
    const pattern = /\*([^*\n]+)\*/g;
    let last = 0;
    for (const match of text.matchAll(pattern)) {
      if (match.index > last) parent.append(document.createTextNode(text.slice(last, match.index)));
      const action = document.createElement('em');
      action.textContent = match[1];
      parent.append(action);
      last = match.index + match[0].length;
    }
    if (last < text.length) parent.append(document.createTextNode(text.slice(last)));
  }

  /** @param {CharacterChatOptions} options */
  function create(options) {
    const document = options.document;
    const dialog = /** @type {HTMLDialogElement} */ (
      document.getElementById('character-chat-dialog') || markup(document)
    );
    /** @type {(id: string) => any} */
    const node = (id) => document.getElementById(id);
    /** @type {CharacterCard[]} */
    let cards = [];
    /** @type {SavedChat[]} */
    let chats = [];
    /** @type {CharacterChatRecord | null} */
    let chat = null;
    let busy = false;
    let nameTyped = false;
    /** @type {PendingOperation | null} */
    let pendingStart = null;
    /** @type {PendingOperation | null} */
    let pendingSend = null;
    // The reply in progress: its message's identity, so its status and Stop name only it.
    /** @type {Reply | null} */
    let replying = null;

    const status = (/** @type {string} */ text, kind = '') => {
      node('character-chat-status').textContent = text;
      node('character-chat-status').dataset.kind = kind;
    };
    const fail = (/** @type {string} */ fallback, /** @type {unknown} */ error) =>
      status(options.error(fallback, error), 'error');
    // WebUI errors carry a code; desktop errors arrive as "code: message" text.
    const errorCode = (/** @type {any} */ error) =>
      error?.code || (/^(?:Error:\s*)?([a-z][a-z0-9_]*):\s/.exec(String(error))?.[1] ?? '');
    const bridge = () => {
      const value = options.bridge();
      if (!value?.character_chat) throw new Error('Character chat is not available in this window');
      return value;
    };
    const selectedCard = () => cards.find((card) => card.artifact_id === node('character-chat-card').value);
    const models = () => options.models() || [];
    const selectedModel = () => {
      const value = node('character-chat-model').value;
      return value === '' ? null : models()[Number(value)] || null;
    };
    const { characterFace, characterSummary, pictureButton } = root.SylviaGamePanels;
    const narrow = () => dialog.classList.contains('cc-narrow');

    function lock() {
      const composerReady = Boolean(chat?.card_available) && !busy;
      node('character-chat-start').disabled = busy || !selectedCard() || !selectedModel();
      node('character-chat-bring-in').disabled = busy;
      node('character-chat-input').disabled = !composerReady;
      node('character-chat-send').disabled = !composerReady;
      // A chat that can't go on has no box, unless it holds words the player typed before that.
      node('character-chat-form').hidden =
        chat?.card_available === false && !busy && !node('character-chat-input').value;
      node('character-chat-back').disabled = busy;
      for (const button of node('character-chat-saved').querySelectorAll('button')) button.disabled = busy;
    }

    function layout() {
      dialog.classList.toggle('cc-narrow', (dialog.clientWidth || root.innerWidth || 1024) < 700);
      const conversationOpen = Boolean(chat);
      node('character-chat-conversation').hidden = !conversationOpen;
      node('character-chat-empty').hidden = conversationOpen || narrow();
      node('character-chat-side').hidden = narrow() && conversationOpen;
      node('character-chat-back').hidden = !(narrow() && conversationOpen);
    }

    /** Back to choosing a character or a saved chat. */
    function leaveChat() {
      chat = null;
      pendingSend = null;
      layout();
      renderSaved();
      lock();
    }

    // A persona's name is who the player is in the chat, until they type another.
    function renderPersonas() {
      const names = [...new Set(cards.filter((card) => card.persona).map((card) => card.name.slice(0, 60).trim()))];
      node('character-chat-personas').replaceChildren(...names.map((name) => new Option(name, name)));
      if (names.length === 1 && !nameTyped) node('character-chat-user-name').value = names[0];
    }

    function renderCards() {
      const select = node('character-chat-card');
      const previous = select.value;
      select.replaceChildren();
      for (const card of [...cards.filter((item) => !item.persona), ...cards.filter((item) => item.persona)]) {
        const option = document.createElement('option');
        option.value = card.artifact_id;
        option.textContent = card.persona ? `${card.name} (you)` : card.name;
        select.append(option);
      }
      if (cards.some((card) => card.artifact_id === previous)) select.value = previous;
      select.disabled = !cards.length;
      node('character-chat-empty').textContent = cards.length
        ? 'Choose a character to start a chat, or open a saved one.'
        : 'Bring in a character to start a chat.';
      renderCardSummary();
      const modelSelect = node('character-chat-model');
      const previousModel = selectedModel();
      const fallback = options.defaultModel();
      modelSelect.replaceChildren();
      models().forEach((choice, index) => {
        const option = document.createElement('option');
        option.value = String(index);
        option.textContent = `${choice.provider_name || choice.provider_id} · ${choice.model_name || choice.model_id}`;
        modelSelect.append(option);
      });
      const wanted = previousModel || fallback;
      const index = models().findIndex(
        (choice) => wanted && choice.provider_id === wanted.provider_id && choice.model_id === wanted.model_id,
      );
      modelSelect.value = index >= 0 ? String(index) : models().length ? '0' : '';
    }

    function renderCardSummary() {
      const card = selectedCard();
      node('character-chat-card-face').innerHTML = card ? characterFace(card.name, card.portrait) : '';
      node('character-chat-card-picture').innerHTML = card ? pictureButton(card, card.artifact_id) : '';
      node('character-chat-card-summary').textContent = card
        ? [characterSummary(card), card.has_greeting ? '' : 'This card has no greeting, so you speak first.']
            .filter(Boolean)
            .join(' ')
        : 'No characters yet. Bring one in from SillyTavern, Marinara Engine or any character card file.';
    }

    function renderSaved() {
      const list = node('character-chat-saved');
      list.replaceChildren();
      if (!chats.length) {
        const empty = document.createElement('li');
        empty.className = 'cc-saved-empty';
        empty.textContent = 'No saved chats yet.';
        list.append(empty);
      }
      for (const row of chats) {
        const item = document.createElement('li');
        const button = document.createElement('button');
        button.type = 'button';
        button.className = 'cc-saved-chat';
        button.dataset.chatId = row.chat_id;
        if (chat?.chat_id === row.chat_id) button.setAttribute('aria-current', 'true');
        const name = document.createElement('strong');
        name.textContent = row.character_name;
        const preview = document.createElement('span');
        preview.textContent = row.preview || 'No messages yet';
        button.append(name, preview);
        button.addEventListener('click', () => {
          void openChat(row.chat_id);
        });
        item.append(button);
        list.append(item);
      }
    }

    /** @param {string} role @param {string} text */
    function messageItem(role, text, extraClass = '') {
      const item = document.createElement('li');
      item.className = `cc-message cc-${role}${extraClass ? ` ${extraClass}` : ''}`;
      const speaker = document.createElement('span');
      speaker.className = 'cc-speaker';
      speaker.textContent =
        role === 'character'
          ? /** @type {CharacterChatRecord} */ (chat).character.name
          : /** @type {CharacterChatRecord} */ (chat).user_name;
      const body = document.createElement('p');
      appendText(document, body, text);
      item.append(speaker, body);
      return item;
    }

    /** The picture of the character in the open chat, and its button. */
    function renderChatPicture() {
      if (!chat) return;
      const { artifact_id: id, name, portrait } = chat.character;
      node('character-chat-face').innerHTML = characterFace(name, portrait);
      node('character-chat-picture').innerHTML = pictureButton(chat.character, id);
    }

    // Shown only while a chat is open.
    function renderChat() {
      const current = /** @type {CharacterChatRecord} */ (chat);
      renderChatPicture();
      node('character-chat-name').textContent = current.character.name;
      node('character-chat-summary').textContent = current.card_available
        ? characterSummary(current.character)
        : 'This character card is no longer in your library. You can read this chat, but not continue it.';
      const log = node('character-chat-log');
      log.replaceChildren(...current.messages.map((message) => messageItem(message.role, message.text)));
      if (!current.messages.length) {
        const hint = document.createElement('li');
        hint.className = 'cc-hint';
        hint.textContent = `Say hello to ${current.character.name}.`;
        log.append(hint);
      }
      log.scrollTop = log.scrollHeight;
      renderSaved();
      layout();
      lock();
    }

    async function refresh() {
      const result = await bridge().character_chat({ action: 'catalog' });
      cards = result.cards || [];
      chats = result.chats || [];
      renderPersonas();
      renderCards();
      renderSaved();
      if (result.unreadable_count) {
        status(`${result.unreadable_count} saved card or chat could not be read and is hidden.`, 'warning');
      }
    }

    /** @param {string} chatId */
    async function openChat(chatId) {
      if (busy) return;
      busy = true;
      lock();
      status('Opening chat…');
      try {
        chat = await bridge().character_chat({ action: 'open', chat_id: chatId });
        pendingSend = null;
        renderChat();
        status('');
        node('character-chat-input').focus();
      } catch (error) {
        fail('Could not open that chat', error);
      } finally {
        busy = false;
        lock();
      }
    }

    async function startChat() {
      const card = selectedCard();
      const model = selectedModel();
      if (busy || !card || !model) return;
      const userName = node('character-chat-user-name').value.trim();
      const basis = [card.artifact_id, card.content_sha256, model.provider_id, model.model_id, userName].join('\n');
      // Repeating the same start (for example after a lost reply) reuses its identity.
      if (pendingStart?.basis !== basis) pendingStart = { basis, operation_id: options.uuid() };
      busy = true;
      lock();
      status(`Starting a chat with ${card.name}…`);
      try {
        chat = await bridge().character_chat({
          action: 'create',
          operation_id: pendingStart.operation_id,
          artifact_id: card.artifact_id,
          expected_content_sha256: card.content_sha256,
          provider_id: model.provider_id,
          model_id: model.model_id,
          user_name: userName || undefined,
        });
        pendingStart = null;
        pendingSend = null;
        await refresh();
        renderChat();
        status('');
        node('character-chat-input').focus();
      } catch (error) {
        const code = errorCode(error);
        if (code === 'character_profile_unavailable' || code === 'stale_character_profile') {
          pendingStart = null;
          try {
            await refresh();
          } catch {
            /* The message below still says what to do. */
          }
          status(
            'That character card changed or was removed. The list is refreshed; choose a card and start again.',
            'error',
          );
        } else {
          fail('Could not start the chat', error);
        }
      } finally {
        busy = false;
        lock();
      }
    }

    // While a reply runs, show whether it is waiting to be tried again (the provider by its
    // display name only; its ID is internal).
    /** @param {string | null | undefined} retrying */
    function typingText(retrying) {
      const current = /** @type {CharacterChatRecord} */ (chat);
      if (!retrying) return `${current.character.name} is writing…`;
      const choice = models().find((candidate) => candidate.provider_id === current.provider_id);
      const provider = choice?.provider_name || 'the model provider';
      return retrying === 'rate_limited'
        ? `${provider} asked Sylvia to slow down, retrying…`
        : `Can't reach ${provider}, retrying…`;
    }

    /** @param {Reply} reply */
    function watchReply(reply) {
      root.setTimeout(async () => {
        if (replying !== reply || reply.stopping) return;
        try {
          const status = await bridge().character_chat({
            action: 'reply_status',
            chat_id: reply.chat_id,
            operation_id: reply.operation_id,
          });
          if (replying === reply && !reply.stopping)
            node('character-chat-typing').textContent = typingText(status?.retrying);
        } catch {
          /* The reply's own result still arrives; the next look may succeed. */
        }
        watchReply(reply);
      }, 1000);
    }

    async function stopReply() {
      const reply = replying;
      if (!reply || reply.stopping) return;
      reply.stopping = true;
      node('character-chat-stop').disabled = true;
      node('character-chat-typing').textContent = 'Stopping…';
      try {
        await bridge().character_chat({
          action: 'stop_reply',
          chat_id: reply.chat_id,
          operation_id: reply.operation_id,
        });
      } catch (error) {
        reply.stopping = false;
        node('character-chat-stop').disabled = false;
        fail('Could not stop the reply', error);
      }
    }

    async function send() {
      const input = node('character-chat-input');
      const text = input.value.trim();
      if (busy || !chat?.card_available || !text) return;
      const basis = `${chat.chat_id}\n${chat.messages.length}\n${text}`;
      // An unchanged resend after an uncertain failure keeps its identity, so it cannot duplicate.
      if (pendingSend?.basis !== basis) pendingSend = { basis, operation_id: options.uuid() };
      busy = true;
      lock();
      const log = node('character-chat-log');
      log.querySelector('.cc-hint')?.remove();
      const draft = messageItem('user', text, 'cc-sending');
      log.append(draft);
      log.scrollTop = log.scrollHeight;
      node('character-chat-typing').textContent = typingText(null);
      node('character-chat-typing').hidden = false;
      status('');
      const reply = { chat_id: chat.chat_id, operation_id: pendingSend.operation_id, stopping: false };
      replying = reply;
      node('character-chat-send').hidden = true;
      node('character-chat-stop').hidden = false;
      node('character-chat-stop').disabled = false;
      watchReply(reply);
      try {
        chat = await bridge().send_character_chat_message({
          chat_id: chat.chat_id,
          operation_id: pendingSend.operation_id,
          text,
          expected_message_count: chat.messages.length,
        });
        pendingSend = null;
        input.value = '';
        const row = chats.find((item) => item.chat_id === /** @type {CharacterChatRecord} */ (chat).chat_id);
        if (row) {
          row.preview = /** @type {CharacterChatRecord} */ (chat).messages.at(-1)?.text.slice(0, 140) || '';
          chats = [row, ...chats.filter((item) => item !== row)];
        }
        renderChat();
      } catch (error) {
        draft.remove();
        const code = errorCode(error);
        if (code === 'outcome_unknown') {
          // Keep the same identity: if the message was saved, sending again returns it unrepeated.
          status(
            'Sylvia could not confirm whether your message was saved. Send it again: if it was saved, it will not be repeated.',
            'error',
          );
        } else if (code === 'character_chat_stale' || code === 'character_card_unavailable') {
          pendingSend = null;
          try {
            chat = await bridge().character_chat({
              action: 'open',
              chat_id: /** @type {CharacterChatRecord} */ (chat).chat_id,
            });
            renderChat();
          } catch {
            /* The message below still says what to do. */
          }
          status(
            code === 'character_chat_stale'
              ? 'This chat changed in another window. It now shows the saved messages, and your text is still here.'
              : 'This character card is no longer in your library, so the chat is read-only. Your text is still here.',
            'error',
          );
        } else if (code === 'character_chat_stopped') {
          pendingSend = null;
          status('Stopped. Nothing was saved, and your text is still here.');
        } else {
          fail('Your message was not sent. Your text is still here, so you can send it again', error);
        }
      } finally {
        replying = null;
        node('character-chat-send').hidden = false;
        node('character-chat-stop').hidden = true;
        node('character-chat-typing').hidden = true;
        busy = false;
        lock();
        if (!input.disabled) input.focus();
      }
    }

    /** @param {string} [characterId] the character to start with, when there is one */
    async function open(characterId) {
      if (!dialog.open) dialog.showModal();
      layout();
      // Reopening shows the in-flight operation; only that operation may release its lock.
      if (busy) {
        lock();
        return;
      }
      if (characterId) leaveChat();
      status('Loading characters…');
      busy = true;
      lock();
      try {
        await refresh();
        if (characterId && cards.some((card) => card.artifact_id === characterId)) {
          node('character-chat-card').value = characterId;
          renderCardSummary();
        }
        status(models().length ? '' : 'Connect a model in Settings before starting a character chat.');
      } catch (error) {
        fail('Could not load character cards', error);
      } finally {
        busy = false;
        lock();
      }
    }

    document.addEventListener('sylvia-character-picture', (/** @type {any} */ event) => {
      const { artifact_id: id, portrait, picture_removed } = event.detail;
      const card = cards.find((item) => item.artifact_id === id);
      if (card) Object.assign(card, { portrait, picture_removed });
      if (chat && chat.character.artifact_id === id) Object.assign(chat.character, { portrait, picture_removed });
      renderCardSummary();
      renderChatPicture();
    });
    node('character-chat-close').addEventListener('click', () => dialog.close());
    // The import opens over this dialog; what came in is in the list when it closes.
    node('character-chat-bring-in').addEventListener('click', () =>
      options.bringIn(() => {
        if (dialog.open) void open();
      }),
    );
    node('character-chat-back').addEventListener('click', leaveChat);
    node('character-chat-card').addEventListener('change', () => {
      renderCardSummary();
      lock();
    });
    node('character-chat-user-name').addEventListener('input', () => {
      nameTyped = true;
    });
    node('character-chat-model').addEventListener('change', lock);
    node('character-chat-start').addEventListener('click', () => {
      void startChat();
    });
    node('character-chat-stop').addEventListener('click', () => {
      void stopReply();
    });
    node('character-chat-form').addEventListener('submit', (/** @type {Event} */ event) => {
      event.preventDefault();
      void send();
    });
    node('character-chat-input').addEventListener('keydown', (/** @type {KeyboardEvent} */ event) => {
      if (event.key === 'Enter' && !event.shiftKey && !event.isComposing) {
        event.preventDefault();
        void send();
      }
    });
    dialog.addEventListener('cancel', (event) => {
      if (busy) event.preventDefault();
    });
    root.addEventListener?.('resize', () => {
      if (dialog.open) layout();
    });

    return { open, openChat, close: () => dialog.close(), state: () => ({ cards, chats, chat, busy }) };
  }

  root.SylviaCharacterChat = { create };
})(window);
