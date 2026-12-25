// @ts-check
/* Browser transport. The existing frontend owns presentation and owner commands own play. */
(() => {
  'use strict';
  let stopped = false;
  let authenticationLocked = false;
  const headers = { 'X-Sylvia-WebUI': '1' };

  /** @param {string} message */
  function unconfirmed(message) {
    return Object.assign(new Error(message), { code: 'outcome_unknown' });
  }

  /** @param {Response} response */
  async function responseValue(response) {
    if (response.status === 401)
      throw Object.assign(
        new Error(
          'WebUI session expired or signed out. Reload to sign in and inspect saved work; this request was not repeated.',
        ),
        { code: 'authentication_required' },
      );
    let envelope;
    try {
      envelope = await response.json();
    } catch {
      throw unconfirmed(
        'The local WebUI response could not be read. Reload to reconnect and check saved work; this request was not repeated.',
      );
    }
    if (!response.ok || !envelope.ok)
      throw Object.assign(new Error(envelope.error?.message || 'The command was rejected.'), {
        code: envelope.error?.code || 'command_rejected',
      });
    return envelope.result;
  }

  // A lost HTTP response cannot establish whether the owner committed the request.
  /**
   * @param {string} url
   * @param {RequestInit} options
   */
  async function postResponse(url, options) {
    try {
      return await responseValue(await fetch(url, options));
    } catch (error) {
      if (error instanceof TypeError)
        throw unconfirmed(
          'The local connection was interrupted. Saved work is retained. Reload to reconnect; this request was not repeated.',
        );
      throw error;
    }
  }

  /**
   * @param {string} method
   * @param {Record<string, unknown>} [params]
   * @param {string} [id]
   */
  async function rpc(method, params = {}, id = crypto.randomUUID()) {
    if (stopped) throw new Error('The local WebUI is stopped. Launch it again to continue.');
    // No automatic command retry. An uncertain receipt uses the owner's existing
    // action-receipt/reconnect paths, preserving the original operation identity.
    return postResponse('/api/command', {
      method: 'POST',
      headers: { ...headers, 'Content-Type': 'application/json' },
      credentials: 'same-origin',
      body: JSON.stringify({ id, method, params }),
    });
  }

  /**
   * @param {string} accept
   * @param {boolean} [multiple]
   * @param {boolean} [folder] every file in one folder the player chooses, and in the folders in it
   * @returns {Promise<File[]>}
   */
  function chooseFiles(accept, multiple = false, folder = false) {
    return new Promise((resolve) => {
      const input = document.createElement('input');
      input.type = 'file';
      input.accept = accept;
      input.multiple = multiple;
      input.webkitdirectory = folder;
      input.hidden = true;
      let settled = false;
      const finish = () => {
        if (settled) return;
        settled = true;
        resolve([.../** @type {FileList} */ (input.files)]);
        input.remove();
      };
      input.addEventListener('change', finish, { once: true });
      input.addEventListener('cancel', finish, { once: true });
      document.body.appendChild(input);
      input.click();
    });
  }

  /** @type {Record<string, [string, string]>} */
  const uploads = {
    install_package_file: ['package', '.sylvia-gm-package,.sylvia-gm-plan'],
    recover_campaign_file: ['recovery', '.sylvia-gm-campaign'],
    open_import_review: ['import', '.json,.jsonl,.png,.zip'],
    ingest_builder_sources: ['builder', '.md,.txt,.json,.yaml,.yml,.pdf,.csv,.tsv,.html,.docx'],
  };
  const exports = new Set([
    'export_campaign_file',
    'export_package_candidate_file',
    'export_campaign_plan_file',
    'backup_authority',
  ]);

  /**
   * @param {string} kind
   * @param {Record<string, unknown>} params
   * @param {File[]} files
   */
  function upload(kind, params, files) {
    const body = new FormData();
    body.append('params', JSON.stringify(params));
    // By name: a file from a chosen folder is otherwise sent under its path there.
    files.forEach((file) => body.append('file', file, file.name));
    return postResponse(`/api/upload/${kind}`, {
      method: 'POST',
      headers,
      credentials: 'same-origin',
      body,
    });
  }

  // ---- A folder for "Bring your world into Sylvia" ----
  /**
   * The chosen folder's files that Sylvia still wants, by their places in the list it was given, in
   * the groups it takes them in.
   * @type {{ id: string, files: File[], wanted: number[][] } | null}
   */
  let folderToSend = null;
  /** The names in the folder go first. Sylvia answers with the files it wants, and no other is sent. */
  async function openFolderReview() {
    folderToSend = null;
    const files = await chooseFiles('', true, true);
    if (!files.length) return { status: 'cancelled' };
    const { wanted, ...reply } = await rpc('list_import_folder', {
      names: files.map((file) => file.webkitRelativePath),
      sizes: files.map((file) => file.size),
    });
    if (wanted.length) folderToSend = { id: reply.review_id, files, wanted };
    return reply;
  }
  /** @param {NonNullable<typeof folderToSend>} folder */
  async function sendFolderFiles({ id, files, wanted }) {
    const next = wanted.shift() || [];
    if (!wanted.length) folderToSend = null;
    return upload(
      'import',
      { reviewId: id, files: next },
      next.map((index) => files[index]),
    );
  }

  /**
   * @param {string} method
   * @param {Record<string, unknown>} [params]
   */
  async function invoke(method, params = {}) {
    if (method === 'open_import_review' && params.folder) return openFolderReview();
    if (method === 'read_import_review' && folderToSend && folderToSend.id === params.reviewId)
      return sendFolderFiles(folderToSend);
    if (Object.hasOwn(uploads, method)) {
      const [kind, accept] = uploads[method];
      const files = await chooseFiles(accept, kind === 'builder' || kind === 'import');
      if (!files.length) return { status: 'cancelled' };
      return upload(kind, params, files);
    }
    const result = await rpc(method, params);
    if (exports.has(method) && result.download) {
      const link = document.createElement('a');
      link.href = result.download;
      link.download = result.filename;
      document.body.appendChild(link);
      link.click();
      link.remove();
    }
    return result;
  }

  /** @param {Record<string, unknown>} bridge */
  function decorateBridge(bridge) {
    // Existing unavailable-capability presentation remains in charge of these controls.
    for (const key of [
      'dictation_capabilities',
      'dictation_start',
      'dictation_prepare',
      'dictation_stop',
      'dictation_cancel',
      'open_admin_audit_window',
      'export_admin_audit_file',
      'preview_local_report',
      'save_local_report',
      'cancel_local_report',
    ])
      delete bridge[key];
    return bridge;
  }

  document.addEventListener('DOMContentLoaded', () => {
    const remote = document.documentElement.dataset.webuiRemote === 'true';
    document.body.classList.add('webui');
    const style = document.createElement('style');
    style.textContent =
      '.webui .session-frame{height:calc(var(--webui-viewport-height,100dvh) - var(--webui-bar-height,34px));' +
      'margin-top:calc(var(--webui-bar-height,34px) + var(--webui-viewport-top,0px))}' +
      '.webui-session-bar{position:fixed;inset:var(--webui-viewport-top,0px) 0 auto;min-height:34px;z-index:1100;display:flex;' +
      'align-items:center;gap:12px;padding:0 12px;background:var(--bg-secondary);' +
      'color:var(--text-narration);font:12px sans-serif;border-bottom:1px solid var(--border-color)}' +
      '.webui-session-bar button{font:inherit}.webui-session-bar output{flex:1}';
    document.head.appendChild(style);
    const bar = document.createElement('div');
    bar.className = 'webui-session-bar';
    bar.innerHTML =
      '<output role="status">Local WebUI · Connecting…</output>' +
      '<button class="btn btn-secondary btn-sm" type="button" data-webui-reconnect>Reload / reconnect</button>' +
      (remote ? '<button class="btn btn-secondary btn-sm" type="button" data-webui-logout>Sign out</button>' : '') +
      '<button class="btn btn-secondary btn-sm" type="button" data-webui-stop>' +
      (remote ? 'Stop WebUI for all devices' : 'Stop local WebUI') +
      '</button>';
    document.body.prepend(bar);
    const status = /** @type {HTMLOutputElement} */ (bar.querySelector('output'));
    const stopButton = /** @type {HTMLButtonElement} */ (bar.querySelector('[data-webui-stop]'));
    /** @type {HTMLDialogElement | null} */
    let recoveryDialog = null;
    let frameWasInert = false;

    // Keep every draft and unfinished form in this document. Nothing private goes into
    // URLs or browser storage, and authentication never resubmits an application command.
    function recoverAuthentication(state = 'expired') {
      if (!authenticationLocked)
        frameWasInert = /** @type {HTMLElement} */ (document.getElementById('session-frame')).inert;
      authenticationLocked = true;
      document.body.classList.add('webui-auth-locked');
      /** @type {HTMLElement} */ (document.getElementById('session-frame')).inert = true;
      if (!recoveryDialog) {
        recoveryDialog = document.createElement('dialog');
        recoveryDialog.className = 'webui-auth-recovery';
        recoveryDialog.setAttribute('aria-labelledby', 'webui-reauth-title');
        recoveryDialog.innerHTML =
          '<form><h1 id="webui-reauth-title"></h1>' +
          '<p data-recovery-note></p><p>Unsent text stays only in this tab until it can be saved. ' +
          'Keep this tab open; closing or reloading it can discard unsaved text.</p>' +
          '<label for="webui-reauth-key">Access key</label>' +
          '<input id="webui-reauth-key" type="password" autocomplete="current-password" ' +
          'required maxlength="128" spellcheck="false" autocapitalize="none">' +
          '<button type="submit">Sign in</button>' +
          '<output role="status" aria-live="polite"></output></form>';
        recoveryDialog.addEventListener('cancel', (event) => event.preventDefault());
        const form = /** @type {HTMLFormElement} */ (recoveryDialog.querySelector('form'));
        const input = /** @type {HTMLInputElement} */ (form.querySelector('input'));
        const button = /** @type {HTMLButtonElement} */ (form.querySelector('button'));
        const message = /** @type {HTMLOutputElement} */ (form.querySelector('output'));
        let authenticated = false;
        form.addEventListener('submit', async (event) => {
          event.preventDefault();
          button.disabled = true;
          try {
            if (!authenticated) {
              const body = JSON.stringify({ key: input.value });
              input.value = '';
              const response = await fetch('/auth/login', {
                method: 'POST',
                headers: {
                  ...headers,
                  'Content-Type': 'application/json',
                },
                credentials: 'same-origin',
                body,
              });
              if (!response.ok)
                throw new Error(
                  response.status === 429
                    ? 'Sign-in limit reached. Wait one minute before trying again.'
                    : 'Sign-in failed. Check the access key and try again.',
                );
              authenticated = true;
            }
            // Retrying text-only persistence is safe; input/actions/uploads are never repeated.
            await window.SylviaGMFrontend.flushBrowserDrafts();
            let resumeError = null;
            authenticationLocked = false;
            try {
              await window.SylviaGMFrontend.setBrowserVisibility(!document.hidden);
            } catch (/** @type {any} */ error) {
              if (error.code === 'authentication_required') {
                authenticationLocked = true;
                throw error;
              }
              resumeError = error;
            }
            document.body.classList.remove('webui-auth-locked');
            /** @type {HTMLElement} */ (document.getElementById('session-frame')).inert = frameWasInert;
            /** @type {HTMLDialogElement} */ (recoveryDialog).close();
            /** @type {HTMLDialogElement} */ (recoveryDialog).remove();
            recoveryDialog = null;
            status.textContent = resumeError
              ? 'Signed in · Drafts saved · Connection needs attention. Reload to inspect saved work.'
              : 'Private WebUI · Signed in · Drafts saved · Requests were not repeated.';
          } catch (/** @type {any} */ error) {
            if (error.code === 'authentication_required') authenticated = false;
            message.textContent = authenticated
              ? 'Signed in, but drafts could not be saved. Keep this tab open and try saving again.'
              : error instanceof TypeError
                ? 'Connection interrupted. Unsent text is still in this tab.'
                : error.message;
            input.disabled = authenticated;
            input.required = !authenticated;
            button.textContent = authenticated ? 'Save drafts and reconnect' : 'Sign in';
            button.disabled = false;
            if (!authenticated) input.focus();
          }
        });
        document.body.appendChild(recoveryDialog);
        recoveryDialog.showModal();
      }
      /** @type {Record<string, [string, string]>} */
      const messages = {
        expired: [
          'Sign in to reconnect',
          'Your session expired. Sign in here to reconnect without losing your unsent text.',
        ],
        signing_out: ['Tab locked · Signing out', 'This tab is locked. Waiting for the server to confirm sign-out.'],
        signed_out: ['Signed out', 'This tab is locked. Sign in here to recover your unsent text.'],
        logout_unconfirmed: [
          'Tab locked · Sign-out unconfirmed',
          'Server-side sign-out could not be confirmed. The session may still be active. ' +
            'Sign in here to recover your text, or stop the WebUI on the host to revoke all sessions.',
        ],
      };
      /** @type {Element} */ (recoveryDialog.querySelector('h1')).textContent = messages[state][0];
      /** @type {Element} */ (recoveryDialog.querySelector('[data-recovery-note]')).textContent = messages[state][1];
      // Do not allow reauthentication to race a logout that is still in flight.
      const pending = state === 'signing_out';
      /** @type {HTMLInputElement} */ (recoveryDialog.querySelector('input')).disabled = pending;
      /** @type {HTMLButtonElement} */ (recoveryDialog.querySelector('button')).disabled = pending;
    }

    if (remote) {
      status.textContent = 'Private WebUI · Connecting…';
      const logoutButton = /** @type {HTMLButtonElement} */ (bar.querySelector('[data-webui-logout]'));
      logoutButton.onclick = async () => {
        logoutButton.disabled = true;
        recoverAuthentication('signing_out');
        try {
          // Failed persistence cannot prevent revocation. Retain unsaved text in the locked tab.
          try {
            await window.SylviaGMFrontend.flushBrowserDrafts();
          } catch {
            /* Keep in memory. */
          }
          try {
            await postResponse('/auth/logout', { method: 'POST', headers, credentials: 'same-origin' });
          } catch (/** @type {any} */ error) {
            if (error.code !== 'authentication_required') throw error;
            // A 401 confirms this session already has no application authority.
          }
          recoverAuthentication('signed_out');
        } catch {
          recoverAuthentication('logout_unconfirmed');
        } finally {
          logoutButton.disabled = false;
        }
      };
    }
    /** @type {HTMLButtonElement} */ (bar.querySelector('[data-webui-reconnect]')).onclick = async () => {
      try {
        await window.SylviaGMFrontend.flushBrowserDrafts();
        location.reload();
      } catch (/** @type {any} */ error) {
        if (remote && error.code === 'authentication_required') recoverAuthentication();
        else status.textContent = error.message;
      }
    };
    // Each desktop-only Settings page says what the browser cannot do, under its own heading.
    for (const [id, text] of [
      [
        'settings-panel-accounts',
        'In the browser, ChatGPT and Claude setup and sign-in need the Sylvia desktop app. ' +
          'Models you have already saved remain available.',
      ],
      [
        'settings-panel-dictation',
        'Dictation needs the Sylvia desktop app. The browser never asks for your microphone.',
      ],
      [
        'settings-panel-admin',
        'In the browser, the live inspector window and Audit export need the Sylvia desktop app.',
      ],
      ['settings-panel-about', 'Updates are installed by the Sylvia desktop app, not the browser.'],
    ]) {
      const panel = document.getElementById(id);
      if (!panel) continue;
      const note = document.createElement('p');
      note.className = 'settings-note settings-browser-limit';
      note.textContent = text;
      const head = panel.querySelector('.settings-page-head');
      if (head) head.after(note);
      else panel.prepend(note);
    }
    stopButton.onclick = async () => {
      stopButton.disabled = true;
      try {
        await window.SylviaGMFrontend.flushBrowserDrafts();
        await postResponse('/api/stop', {
          method: 'POST',
          headers,
          credentials: 'same-origin',
        });
        stopped = true;
        status.textContent =
          (remote ? 'WebUI stopped for all devices' : 'Local WebUI stopped') +
          ' · Saved work retained · Launch again to continue.';
        /** @type {HTMLElement} */ (document.getElementById('session-frame')).inert = true;
      } catch (/** @type {any} */ error) {
        status.textContent = error.message;
        stopButton.disabled = false;
      }
    };
    void rpc('campaign_index')
      .then(() => {
        status.textContent = remote
          ? 'Private WebUI · Signed in · Closing a tab keeps saved sessions available.'
          : 'Local WebUI · This computer only · Closing a tab keeps saved sessions available.';
      })
      .catch((error) => {
        status.textContent = error.message;
      });
  });

  window.__sylviaBrowserInvoke = invoke;
  window.SylviaWebUI = { decorateBridge, rpc, isStopped: () => stopped || authenticationLocked };
})();
