// @ts-check
/* Dictation owns temporary capture and draft edits, never message submission. */
(function (/** @type {any} */ root, factory) {
  const api = factory();
  if (typeof module === 'object' && module.exports) module.exports = api;
  else root.SylviaDictation = api;
})(typeof window === 'undefined' ? globalThis : window, () => {
  'use strict';

  /** The composer draft: its text, selection and a revision that changes with every edit. */
  /** @typedef {{ text: string, start: number, end: number, revision: unknown }} DictationDraft */
  /** @typedef {{ start: number, end: number }} DraftSelection */
  /** A live microphone capture: stop() resolves with the transcript. */
  /** @typedef {{ stop(): Promise<unknown>, cancel(): void }} DictationCapture */
  /**
   * One dictation, from starting the microphone until its text is inserted or dropped.
   * @typedef {object} DictationAttempt
   * @property {unknown} context  the chat it belongs to
   * @property {DictationDraft} initial
   * @property {DraftSelection} selection
   * @property {AbortController} abort
   * @property {DictationCapture | null} capture
   * @property {unknown} [timer]
   */
  /** @typedef {{ context: unknown, before: string, after: string, revision: unknown, start: number, end: number }} DictationUndo */
  /**
   * @typedef {object} DictationOptions
   * @property {{ start(options: { signal: AbortSignal }): Promise<DictationCapture> }} backend
   * @property {() => unknown} context  the selected chat, or nothing
   * @property {() => DictationDraft} draft
   * @property {(text: string, caret: number) => void} replace
   * @property {(snapshot: object) => void} changed
   * @property {(callback: () => void, ms: number) => unknown} [timer]
   * @property {(handle: any) => void} [clear]
   */

  /** @type {Record<string, string>} */
  const failures = {
    permission: 'Microphone permission was denied. Allow microphone access, then try again. Your draft is kept.',
    device:
      'The selected microphone could not be opened. Check the device and Windows microphone access in Settings, then try again. Your draft is kept.',
    unavailable: 'Local dictation is unavailable. Check dictation settings, or keep typing. Your draft is kept.',
    runtime:
      'The local speech runtime is unavailable. Reinstall the updated Sylvia application, or keep typing. Your draft is kept.',
    crashed:
      'The local speech runtime could not start. Try again, or reinstall Sylvia if this keeps happening. Your draft is kept.',
    model: 'Download the local speech model in dictation settings, then try again. Your draft is kept.',
    download:
      'The local speech model could not be downloaded. Check your connection and retry in dictation settings. Your draft is kept.',
    storage: 'There is not enough space for the local speech model. Free some space and retry. Your draft is kept.',
    language:
      'The selected speech language is unavailable. Choose a supported language or automatic detection. Your draft is kept.',
    busy: 'Local speech setup is already in progress. Wait or cancel it before dictating. Your draft is kept.',
    provider: 'Transcription failed. Try dictating again. Your draft is kept.',
    empty: 'No speech was recognised. Try dictating again. Your draft is kept.',
    timeout: 'Dictation timed out and the microphone was stopped. Try again. Your draft is kept.',
  };

  // A backend starts only on explicit action and returns stop() -> text plus cancel().
  // It must release capture on abort and keep audio/transcripts out of routine diagnostics.
  /** @param {DictationOptions} options */
  function create({ backend, context, draft, replace, changed, timer = setTimeout, clear = clearTimeout }) {
    /** @type {DictationAttempt | null} */
    let active = null;
    /** @type {{ context: unknown, text: string } | null} */
    let review = null;
    /** @type {DictationUndo | null} */
    let undo = null;
    let status = { phase: 'idle', message: '' };
    let statusContext = context();
    /** @type {unknown} */
    let noticeRevision = null;

    const snapshot = () => ({
      ...status,
      transcript: review?.text || '',
      canUndo: Boolean(
        undo && undo.context === context() && undo.after === draft().text && undo.revision === draft().revision,
      ),
    });
    /**
     * @param {string} phase
     * @param {string} message
     */
    const publish = (phase, message) => {
      status = { phase, message };
      statusContext = context();
      noticeRevision = phase === 'idle' && message ? draft().revision : null;
      changed(snapshot());
    };
    /** @param {DictationAttempt} attempt */
    const current = (attempt) => active === attempt && attempt.context === context();
    /** @param {DictationAttempt} attempt */
    const release = (attempt) => {
      clear(attempt.timer);
      attempt.abort.abort();
      try {
        attempt.capture?.cancel();
      } catch {
        /* Capture cleanup must not erase the draft. */
      }
    };
    /**
     * @param {DictationAttempt} attempt
     * @param {string | undefined} code
     */
    const fail = (attempt, code) => {
      if (!current(attempt)) return;
      active = null;
      release(attempt);
      publish('error', failures[/** @type {string} */ (code)] || failures.provider);
    };
    /**
     * @param {DictationAttempt} attempt
     * @param {number} duration
     */
    const deadline = (attempt, duration) => {
      clear(attempt.timer);
      attempt.timer = timer(() => fail(attempt, 'timeout'), duration);
    };

    function cancel(message = 'Dictation cancelled. Your draft is kept.', { announce = true } = {}) {
      const attempt = active;
      const hadWork = Boolean(active || review);
      active = null;
      review = null;
      if (attempt) release(attempt);
      // Cleanup runs on ordinary navigation and Send too; only a real user cancel needs feedback.
      if (announce && !hadWork) return;
      if (hadWork || status.phase !== 'idle' || status.message || statusContext !== context()) {
        publish('idle', announce ? message : '');
      }
    }

    function sync() {
      if (
        (active && active.context !== context()) ||
        (review && review.context !== context()) ||
        (undo && undo.context !== context()) ||
        statusContext !== context()
      ) {
        undo = null;
        cancel('', { announce: false });
      } else if (noticeRevision !== null && noticeRevision !== draft().revision) {
        publish('idle', '');
      } else changed(snapshot());
    }

    // Insert exactly once. A stale result needs an explicit insert at the current selection.
    /**
     * @param {string} text
     * @param {DraftSelection} selection
     * @param {{ context: unknown }} expected
     */
    function insert(text, selection, expected) {
      if (expected.context !== context()) return false;
      const before = draft();
      const start = Math.max(0, Math.min(selection.start, before.text.length));
      const end = Math.max(start, Math.min(selection.end, before.text.length));
      const left = before.text.slice(0, start),
        right = before.text.slice(end);
      const addition =
        (left && !/\s$/.test(left) ? ' ' : '') + text + (right && !/^\s|^[.,!?;:)]/.test(right) ? ' ' : '');
      const after = left + addition + right;
      replace(after, start + addition.length);
      undo = {
        context: context(),
        before: before.text,
        after,
        revision: draft().revision,
        start,
        end: start + addition.length,
      };
      review = null;
      publish('ready', 'Dictation ready. Review or edit your message, then press Send.');
      return true;
    }

    async function start({ redo = false } = {}) {
      if (active || !context()) return;
      const initial = draft();
      const selection =
        redo && snapshot().canUndo
          ? { start: /** @type {DictationUndo} */ (undo).start, end: /** @type {DictationUndo} */ (undo).end }
          : { start: initial.start, end: initial.end };
      /** @type {DictationAttempt} */
      const attempt = { context: context(), initial, selection, abort: new AbortController(), capture: null };
      active = attempt;
      review = null;
      publish('requesting', 'Starting microphone. You can cancel or keep typing.');
      deadline(attempt, 30000);
      try {
        const capture = await backend.start({ signal: attempt.abort.signal });
        attempt.capture = capture;
        if (!current(attempt)) {
          release(attempt);
          return;
        }
        publish('recording', 'Recording. Press Stop dictation to transcribe, or Cancel dictation.');
        deadline(attempt, 120000);
      } catch (error) {
        fail(
          attempt,
          typeof error === 'string' ? error : /** @type {{ code?: string } | null | undefined} */ (error)?.code,
        );
      }
    }

    async function stop() {
      const attempt = active;
      if (!attempt?.capture || status.phase !== 'recording') return;
      publish('transcribing', 'Transcribing. The microphone is stopping. You can cancel or keep typing.');
      deadline(attempt, 120000);
      try {
        const result = await attempt.capture.stop();
        if (!current(attempt)) {
          release(attempt);
          return;
        }
        const text = typeof result === 'string' ? result.trim() : '';
        if (!text) {
          fail(attempt, 'empty');
          return;
        }
        active = null;
        release(attempt);
        const latest = draft();
        if (latest.revision === attempt.initial.revision && latest.text === attempt.initial.text) {
          insert(text, attempt.selection, attempt);
        } else {
          review = { context: attempt.context, text };
          publish(
            'ready',
            'Transcript ready. Your message changed, so review the transcript below and insert it when ready.',
          );
        }
      } catch (error) {
        fail(
          attempt,
          typeof error === 'string' ? error : /** @type {{ code?: string } | null | undefined} */ (error)?.code,
        );
      }
    }

    /** @param {unknown} text */
    function insertReview(text) {
      if (!review || active || review.context !== context()) return false;
      if (!String(text).trim()) return false;
      const selection = draft();
      return insert(String(text).trim(), selection, review);
    }

    function undoInsertion() {
      if (active || !snapshot().canUndo) return;
      const last = /** @type {DictationUndo} */ (undo);
      replace(last.before, last.start);
      undo = null;
      publish('idle', 'Dictation undone. Your previous draft is restored.');
    }

    function clearError(message = '') {
      if (!active && status.phase === 'error') publish('idle', message);
    }

    return { start, stop, cancel, sync, snapshot, insertReview, undo: undoInsertion, clearError };
  }

  return { create };
});
