// @ts-check
(function () {
  'use strict';
  /**
   * What each update phase shows. `locked`: no new check may start; the other flags name the
   * actions the phase offers.
   * @typedef {{ label?: string, locked?: true, download?: true, cancel?: true, defer?: true, install?: true }} PhaseView
   */
  /** @satisfies {Record<string, PhaseView>} */
  const PHASES = {
    idle: { label: 'Check when you are ready.' },
    recovering: { label: 'Reading previous update status…' },
    unavailable: { locked: true },
    checking: { label: 'Checking official releases…', cancel: true },
    available: { label: 'An update is available.', download: true, defer: true },
    current: { label: 'No newer eligible release was found.' },
    downloading: { label: 'Downloading update…', cancel: true },
    verified: { label: 'Download verified. You can defer installation.', defer: true, install: true },
    deferred: { label: 'Update deferred. Your current app stays open.', download: true, defer: true, install: true },
    cancelled: { label: 'Update cancelled.' },
    interrupted: { label: 'The previous update was interrupted. Your current app is unchanged.' },
    error: {},
    preparing: { label: 'Preparing a safe restart…', locked: true },
    prepared: { label: 'Ready to update and restart.', locked: true, install: true },
    closing: { label: 'Waiting for Sylvia windows and owned background work to close.', locked: true },
    applying: { label: 'Applying update…', locked: true },
    awaiting_restart: { label: 'Waiting for the updated app to confirm startup…', locked: true },
    recovery_required: {
      label: 'The previous update needs recovery before another update can start.',
      locked: true,
    },
    confirmed: { label: 'The updated app and your data opened successfully.' },
    rolled_back: { label: 'The previous app was restored.' },
    rolling_back: {
      label: 'Restoring the previous application using your selected data recovery choice.',
      locked: true,
    },
    rollback_ready: {
      label: 'The previous application is restored and ready for its recovery restart.',
      locked: true,
    },
    rollback_awaiting_restart: { label: 'Waiting for the restored app to confirm startup.', locked: true },
  };
  /**
   * The host's update status (`desktop_update_state` and the other update commands).
   * @typedef {object} UpdateStatus
   * @property {keyof typeof PHASES} phase
   * @property {string} current_version
   * @property {boolean} [busy]
   * @property {boolean} [can_apply]
   * @property {boolean} [downloaded]
   * @property {string | null} [operation_id]
   * @property {string | null} [message]
   * @property {string} [channel]
   * @property {string} [target]
   * @property {string} [distribution]
   * @property {string} [source]
   * @property {unknown} [version]
   * @property {unknown} [notes]
   * @property {string} [transfer_kind]
   * @property {number} [received]
   * @property {number | null} [total]
   */
  /**
   * @param {unknown} value
   * @returns {UpdateStatus}
   */
  function parseStatus(value) {
    if (
      typeof value !== 'object' ||
      value === null ||
      !('phase' in value) ||
      typeof value.phase !== 'string' ||
      !Object.hasOwn(PHASES, value.phase) ||
      !('current_version' in value) ||
      typeof value.current_version !== 'string'
    )
      throw new Error('Invalid update status');
    return /** @type {UpdateStatus} */ (value);
  }

  /** @typedef {'state' | 'check' | 'download' | 'cancel' | 'defer'} UpdateAction */
  /**
   * @param {Element} root
   * @param {Partial<Record<`desktop_update_${UpdateAction}`, (...operationId: string[]) => Promise<unknown>>> | null} bridge
   * @param {((operationId: string) => Promise<void>) | undefined} install
   */
  function mount(root, bridge, install) {
    const { problem, say } = window.SylviaDom;
    /** @param {string} name */
    const node = (name) => /** @type {HTMLElement} */ (root.querySelector(`[data-update-role="${name}"]`));
    let visible = false,
      pending = false,
      epoch = 0;
    /** @type {number | null} */
    let timer = null;
    /** @type {UpdateStatus | null} */
    let snapshot = null;
    const clearTimer = () => {
      if (timer !== null) window.clearTimeout(timer);
      timer = null;
    };

    /** @param {unknown} reply */
    function render(reply) {
      const value = parseStatus(reply);
      const view = /** @type {PhaseView} */ (PHASES[value.phase]);
      snapshot = value;
      const busy = pending || value.busy === true;
      node('identity').textContent =
        `Current ${value.current_version} · ${value.channel || ''} · ${value.target || ''} · ${value.distribution || ''}`;
      node('source').textContent = value.source || 'Official Sylvia GM releases';
      node('version').textContent = typeof value.version === 'string' ? `Available ${value.version}` : '';
      node('notes').textContent = typeof value.notes === 'string' ? value.notes.slice(0, 65536) : '';
      node('notes').hidden = !node('notes').textContent;
      const words = value.message || view.label || 'Updates are unavailable in this build.';
      say(node('status'), value.phase === 'error' ? problem(words) : words);
      if (!value.message && value.phase === 'downloading' && value.transfer_kind === 'previous_installer')
        node('status').textContent = 'Retaining the authenticated current installer for recovery.';
      node('status').setAttribute('role', value.phase === 'error' ? 'alert' : 'status');
      root.setAttribute('aria-busy', String(busy));
      const progress = /** @type {HTMLProgressElement} */ (/** @type {unknown} */ (node('progress')));
      progress.hidden = value.phase !== 'downloading';
      const received = Number.isSafeInteger(value.received) && Number(value.received) >= 0 ? Number(value.received) : 0;
      const total = Number.isSafeInteger(value.total) ? Number(value.total) : 0;
      if (total > 0 && received <= total) {
        progress.max = total;
        progress.value = received;
        node('bytes').textContent = `${received.toLocaleString()} / ${total.toLocaleString()} bytes`;
      } else {
        progress.removeAttribute('value');
        node('bytes').textContent =
          value.phase === 'downloading' ? `${received.toLocaleString()} bytes downloaded` : '';
      }
      node('bytes').hidden = value.phase !== 'downloading';
      node('check').disabled = busy || view.locked === true;
      node('download').hidden = !view.download || value.downloaded === true;
      node('download').disabled = busy;
      node('cancel').hidden = !view.cancel;
      node('cancel').disabled = pending;
      node('defer').hidden = !view.defer;
      node('defer').disabled = busy;
      node('install').hidden = value.can_apply !== true || !view.install;
      node('install').disabled = busy;
      node('not-now').disabled = busy;
      if (!view.install) node('confirm').hidden = true;
    }

    function schedule() {
      clearTimer();
      if (visible && snapshot?.busy === true && !pending) {
        timer = window.setTimeout(() => {
          timer = null;
          void request('state');
        }, 500);
      }
    }

    /** @param {UpdateAction} action */
    async function request(action) {
      if (pending) return;
      const method = bridge?.[`desktop_update_${action}`];
      if (typeof method !== 'function') {
        node('status').textContent = 'In-app updating is unavailable in this build. A manual bootstrap is required.';
        node('check').disabled = true;
        return;
      }
      const identity = snapshot?.operation_id || '';
      if (!['state', 'check'].includes(action) && !/^[0-9a-f]{32}$/.test(identity)) return;
      clearTimer();
      pending = true;
      const started = epoch;
      if (snapshot) render(snapshot);
      try {
        const value = await method(...(['state', 'check'].includes(action) ? [] : [identity]));
        if (started === epoch) render(value);
      } catch {
        if (started === epoch) {
          snapshot = {
            ...(snapshot || {}),
            phase: 'error',
            busy: false,
            current_version: snapshot?.current_version || 'unknown',
            message: 'The update operation could not complete. Saved work is kept. You can retry explicitly.',
          };
          render(snapshot);
        }
      } finally {
        pending = false;
        if (started === epoch && snapshot) render(snapshot);
        if (visible && started !== epoch) void request('state');
        else schedule();
      }
    }

    for (const action of /** @type {UpdateAction[]} */ (['check', 'download', 'cancel', 'defer'])) {
      node(action).addEventListener('click', () => {
        void request(action);
      });
    }
    node('install').addEventListener('click', () => {
      if (!pending && snapshot?.can_apply === true) {
        node('confirm').hidden = false;
        node('confirm-install').focus();
      }
    });
    node('not-now').addEventListener('click', () => {
      if (pending || snapshot?.busy === true) return;
      node('confirm').hidden = true;
      node('install').focus();
    });
    node('confirm-install').addEventListener('click', async () => {
      if (pending || snapshot?.can_apply !== true || typeof install !== 'function') return;
      const identity = snapshot.operation_id || '';
      if (!/^[0-9a-f]{32}$/.test(identity)) return;
      pending = true;
      clearTimer();
      render(snapshot);
      node('status').textContent = 'Saving drafts and preparing a safe restart. Keep this app open.';
      node('confirm-install').disabled = true;
      try {
        await install(identity);
      } catch (error) {
        say(
          node('status'),
          problem('Restart preparation failed. Keep this app open and retry when work has finished.', error),
        );
      } finally {
        pending = false;
        node('confirm-install').disabled = false;
        node('confirm').hidden = true;
        if (visible) void request('state');
      }
    });
    return {
      /** @param {boolean} value */
      setVisible(value) {
        visible = value === true;
        epoch += 1;
        clearTimer();
        if (visible && !pending) void request('state');
      },
    };
  }
  window.SylviaDesktopUpdates = { mount };
})();
