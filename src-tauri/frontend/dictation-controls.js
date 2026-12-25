// @ts-check
/* Sylvia GM — the composer's dictation controls and the dictation model download (window.SylviaDictationControls). */
(() => {
  'use strict';
  // ---- Imports ----
  const { lateBound, state } = window.SylviaState;
  const { $, problem, say } = window.SylviaDom;
  // Defined in scripts that load after this one: looked up when called.
  const { openSettings } = lateBound('SylviaSettingsProviders', ['openSettings']);
  const { saveSelectedSessionDraft } = lateBound('SylviaPlayLoop', ['saveSelectedSessionDraft']);
  // ---- End of imports ----

  /**
   * @typedef {object} DictationSnapshot
   * @property {string} phase
   * @property {string} message
   * @property {string} transcript
   * @property {boolean} canUndo
   */
  /**
   * The composer's dictation controller (window.SylviaDictation.create).
   * @typedef {object} DictationController
   * @property {(options?: { redo?: boolean }) => Promise<void>} start
   * @property {() => Promise<void>} stop
   * @property {(message?: string, options?: { announce?: boolean }) => void} cancel
   * @property {() => void} sync
   * @property {() => DictationSnapshot} snapshot
   * @property {(text: string) => boolean} insertReview
   * @property {() => void} undo
   * @property {(message?: string) => void} clearError
   */

  /** @type {DictationController | null} */
  let dictation = null;
  let dictationRevision = 0;
  /** @type {{ id: string, bridge: any } | null} */
  let dictationModelJob = null;
  let dictationOptionsEpoch = 0;
  /** @param {string} name */
  function savedDictationChoice(name) {
    try {
      return localStorage.getItem(`sylvia-dictation-${name}`) || '';
    } catch {
      return '';
    }
  }
  // Metadata/readiness never starts audio or downloads a model.
  /**
   * @param {any} bridge
   * @param {string | null} [attemptId]
   */
  async function refreshDictationOptions(bridge, attemptId = null) {
    if (!bridge.dictation_capabilities) throw { code: 'unavailable' };
    const epoch = dictationOptionsEpoch;
    const capabilities = await bridge.dictation_capabilities(attemptId);
    if (epoch !== dictationOptionsEpoch) return capabilities;
    /** @type {{ id: string, label?: string, language: string }[] | undefined} */
    const engines = capabilities?.engines;
    if (!Array.isArray(engines) || !engines.length) throw { code: 'unavailable' };
    const select = $('dictation-language');
    const saved = select.value || savedDictationChoice('language');
    select.replaceChildren(
      ...engines.map((engine) => {
        const option = document.createElement('option');
        option.value = engine.id;
        option.textContent = engine.label || engine.language;
        return option;
      }),
    );
    const preferred =
      engines.find((engine) => engine.id === saved) ||
      engines.find(
        (engine) =>
          engine.language === navigator.language || engine.language === (navigator.language || '').split('-')[0],
      );
    select.value = (preferred || engines[0]).id;
    const device = $('dictation-device');
    /** @type {{ id: string, label: string, previous?: string[] }[]} */
    const devices = capabilities.devices || [{ id: 'default', label: 'System default input' }];
    let selectedDevice = device.value || savedDictationChoice('device');
    // A microphone saved under an earlier audio library's list: the worker names the device
    // that had its identity (`previous`), and the choice moves to that device's id once.
    const earlier = /^d-\d+-([0-9a-f]{16})$/.exec(selectedDevice || '');
    if (earlier && !devices.some((item) => item.id === selectedDevice)) {
      const same = devices.filter((item) => Array.isArray(item.previous) && item.previous.includes(earlier[1]));
      if (same.length === 1) {
        selectedDevice = same[0].id;
        try {
          localStorage.setItem('sylvia-dictation-device', selectedDevice);
        } catch {
          /* Input works without storage. */
        }
      }
    }
    if (selectedDevice && selectedDevice !== 'default' && !devices.some((item) => item.id === selectedDevice)) {
      devices.push({ id: selectedDevice, label: 'Selected microphone unavailable — choose an input' });
    }
    device.replaceChildren(
      ...devices.map((item) => {
        const option = document.createElement('option');
        option.value = item.id;
        option.textContent = item.label;
        return option;
      }),
    );
    device.value = devices.some((item) => item.id === selectedDevice) ? selectedDevice : 'default';
    $('dictation-download').hidden = capabilities.ready !== false;
    $('dictation-model-status').textContent =
      capabilities.ready === false
        ? 'The local speech model is not downloaded. Download it once before dictating; no audio is sent.'
        : 'Local speech model ready. Recognition runs on CPU on this PC.';
    $('dictation-options').hidden = false;
    return capabilities;
  }
  /**
   * @param {any} bridge
   * @param {string} attemptId
   */
  async function dictationEngine(bridge, attemptId) {
    const capabilities = await refreshDictationOptions(bridge, attemptId);
    if (capabilities.ready === false) {
      openSettings('dictation');
      throw { code: 'model' };
    }
    return $('dictation-language').value;
  }
  function cancelDictationDownload() {
    if (!dictationModelJob) return;
    const { id, bridge } = dictationModelJob;
    dictationModelJob = null;
    dictationOptionsEpoch += 1;
    void Promise.resolve(bridge.dictation_cancel(id)).catch(() => {});
    $('dictation-model-status').textContent = 'Model download cancelled. Your draft is kept. You can retry.';
    $('dictation-download').textContent = 'Download local speech model';
    renderDictation();
  }
  async function prepareDictationModel() {
    if (dictationModelJob) {
      cancelDictationDownload();
      return;
    }
    const bridge = state.bridge;
    if (!bridge?.dictation_prepare || !bridge.dictation_cancel) return;
    const job = { id: crypto.randomUUID(), bridge };
    dictationModelJob = job;
    dictationOptionsEpoch += 1;
    $('dictation-model-status').textContent =
      'Downloading the local speech model (about 148 MB). No audio is sent. You can cancel or keep typing.';
    $('dictation-download').textContent = 'Cancel model download';
    renderDictation();
    try {
      await bridge.dictation_prepare(job.id);
      if (dictationModelJob !== job) return;
      await refreshDictationOptions(bridge);
      if (dictationModelJob === job) /** @type {DictationController} */ (dictation).clearError();
    } catch (error) {
      if (dictationModelJob !== job) return;
      const full =
        (typeof error === 'string' ? error : /** @type {{ code?: string } | null | undefined} */ (error)?.code) ===
        'storage';
      say(
        $('dictation-model-status'),
        problem(
          full
            ? 'Not enough space for the speech model. Free some space and retry. Your draft is kept.'
            : 'Speech model download failed. Check your connection and retry. Your draft is kept.',
          error,
        ),
      );
    } finally {
      if (dictationModelJob === job) {
        dictationModelJob = null;
        $('dictation-download').textContent = 'Download local speech model';
        renderDictation();
      }
    }
  }
  // Dictation edits this composer only; the normal Send path owns all submissions.
  function initDictation() {
    if (dictation || !window.SylviaDictation || !$('dictation-toggle')) return;
    /** @type {DictationController} */
    const controller = window.SylviaDictation.create({
      backend: {
        start: async (/** @type {{ signal: AbortSignal }} */ { signal }) => {
          const bridge = state.bridge;
          if (!bridge?.dictation_start || !bridge.dictation_stop || !bridge.dictation_cancel) {
            throw { code: 'unavailable' };
          }
          const id = crypto.randomUUID();
          let cancelled = false;
          const cancel = () => {
            if (cancelled) return;
            cancelled = true;
            try {
              void Promise.resolve(bridge.dictation_cancel(id)).catch(() => {});
            } catch {
              /* Best-effort cleanup. */
            }
          };
          signal.addEventListener('abort', cancel, { once: true });
          try {
            const engine = await dictationEngine(bridge, id);
            if (signal.aborted) throw { code: 'unavailable' };
            await bridge.dictation_start(id, engine, $('dictation-device').value || 'default');
            if (signal.aborted) {
              cancel();
              throw { code: 'unavailable' };
            }
            return {
              stop: () => bridge.dictation_stop(id),
              cancel: () => {
                signal.removeEventListener('abort', cancel);
                cancel();
              },
            };
          } catch (error) {
            signal.removeEventListener('abort', cancel);
            cancel();
            throw error;
          }
        },
      },
      context: () =>
        state.view === 'session' && state.activeSessionId
          ? JSON.stringify([state.activeCampaignId, state.activeSessionId, state.activeSessionRole])
          : null,
      draft: () => ({
        text: $('player-input').value,
        revision: dictationRevision,
        start: $('player-input').selectionStart,
        end: $('player-input').selectionEnd,
      }),
      replace: (/** @type {string} */ text, /** @type {number} */ caret) => {
        const input = $('player-input');
        input.value = text;
        dictationRevision += 1;
        input.focus();
        input.setSelectionRange(caret, caret);
        saveSelectedSessionDraft();
      },
      changed: renderDictation,
    });
    dictation = controller;
    $('dictation-toggle').addEventListener('click', toggleDictation);
    $('dictation-download').addEventListener('click', () => {
      void prepareDictationModel();
    });
    for (const name of ['language', 'device'])
      $('dictation-' + name).addEventListener('change', () => {
        try {
          localStorage.setItem(`sylvia-dictation-${name}`, $('dictation-' + name).value);
        } catch {
          /* Input works without storage. */
        }
      });
    $('dictation-cancel').addEventListener('click', () => {
      controller.cancel();
      $('dictation-toggle').focus();
    });
    $('dictation-undo').addEventListener('click', () => controller.undo());
    $('dictation-redo').addEventListener('click', () => {
      void controller.start({ redo: true });
    });
    $('dictation-insert').addEventListener('click', () => controller.insertReview($('dictation-review').value));
    $('player-input').addEventListener('input', () => {
      dictationRevision += 1;
      controller.sync();
    });
    document.addEventListener('keydown', (event) => {
      if (event.isComposing || event.repeat) return;
      if (
        event.altKey &&
        !event.ctrlKey &&
        !event.metaKey &&
        event.key.toLowerCase() === 'm' &&
        !$('dictation-toggle').disabled
      ) {
        event.preventDefault();
        toggleDictation();
      } else if (event.key === 'Escape' && dictationModelJob) {
        event.preventDefault();
        cancelDictationDownload();
      } else if (
        event.key === 'Escape' &&
        ['requesting', 'recording', 'transcribing'].includes(controller.snapshot().phase)
      ) {
        event.preventDefault();
        controller.cancel();
        $('dictation-toggle').focus();
      }
    });
    window.addEventListener('pagehide', () => {
      controller.cancel('', { announce: false });
      cancelDictationDownload();
    });
  }
  // The dictation controller once initDictation has made it, or null.
  function currentDictation() {
    return dictation;
  }
  // The composer's text was replaced outside dictation: dictation must not write over it.
  function composerTextReplaced() {
    dictationRevision += 1;
    dictation?.sync();
  }
  // Whether a dictation model download is in progress.
  function dictationModelDownloading() {
    return Boolean(dictationModelJob);
  }
  function toggleDictation() {
    if (!dictation || $('dictation-toggle').disabled) return;
    if (dictation.snapshot().phase === 'recording') void dictation.stop();
    else void dictation.start();
  }
  function renderDictation(value = dictation?.snapshot()) {
    if (!value || !$('dictation-toggle')) return;
    const busy = ['requesting', 'recording', 'transcribing'].includes(value.phase);
    const recording = value.phase === 'recording';
    // The Linux app carries no speech runtime yet, so its button is off like the browser's.
    const linuxHost = state.applicationInfo?.platform === 'linux';
    const enabled =
      !$('player-input').disabled && state.view === 'session' && !window.__sylviaBrowserInvoke && !linuxHost;
    $('dictation-toggle').disabled =
      (!enabled && !recording) || ['requesting', 'transcribing'].includes(value.phase) || Boolean(dictationModelJob);
    $('dictation-toggle').setAttribute('aria-pressed', String(recording));
    $('dictation-toggle').setAttribute(
      'aria-label',
      window.__sylviaBrowserInvoke
        ? 'Dictation requires the desktop application'
        : linuxHost
          ? 'Dictation is not available in the Linux app yet'
          : recording
            ? 'Stop dictation'
            : 'Start dictation',
    );
    $('dictation-toggle-text').textContent = recording ? 'Stop dictation' : 'Dictate';
    if ($('dictation-status').textContent !== value.message)
      say($('dictation-status'), value.phase === 'error' ? problem(value.message) : value.message);
    $('dictation-status').hidden = value.phase === 'idle' && !value.message;
    $('dictation-language').disabled = busy;
    $('dictation-device').disabled = busy || Boolean(dictationModelJob);
    $('dictation-download').disabled = busy;
    $('dictation-cancel').hidden = !busy && !value.transcript;
    $('dictation-undo').hidden = !value.canUndo || busy || !enabled;
    $('dictation-redo').hidden = !value.canUndo || busy || !enabled;
    $('dictation-review-panel').hidden = !value.transcript;
    if ($('dictation-review').dataset.transcript !== value.transcript) {
      $('dictation-review').value = value.transcript;
      $('dictation-review').dataset.transcript = value.transcript;
    }
  }

  // ---- Public API ----
  window.SylviaDictationControls = {
    composerTextReplaced,
    currentDictation,
    dictationModelDownloading,
    initDictation,
    refreshDictationOptions,
  };
})();
