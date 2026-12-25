// @ts-check
/* "Report a problem": shows the report the owner wrote, all of it, to copy or to open as an issue on
   GitHub. Nothing leaves the app until the player presses one of the two. */
(() => {
  'use strict';

  const ISSUE_PAGE = 'https://github.com/pneuma-io/sylvia-gm/issues/new';

  /**
   * @typedef {object} Report  the owner's reply
   * @property {string} report_id
   * @property {string} text
   * @property {boolean} filled  whether `issue_page` holds the text; a long one doesn't fit a link
   * @property {string} issue_page
   */

  /**
   * Copies the text of an element, also where the page has no clipboard (another device's browser
   * reaching this PC without https).
   * @param {HTMLElement} source
   */
  async function copyText(source) {
    try {
      await navigator.clipboard.writeText(source.textContent || '');
      return true;
    } catch {
      getSelection()?.selectAllChildren(source);
      return document.execCommand('copy');
    }
  }

  window.SylviaProblemReport = {
    /**
     * @param {any} bridge
     * @param {() => { campaignId: string | null, sessionId: string | null }} context  what is open
     */
    init(bridge, context) {
      // Typed loosely, as SylviaDom's $: each caller knows which control it asked for.
      /** @type {(id: string) => any} */
      const get = (id) => document.getElementById(id);
      const dialog = get('problem-report-dialog');
      const box = get('problem-report-text');
      const status = get('problem-report-status');
      const copy = get('problem-report-copy');
      const issue = get('problem-report-issue');
      /** @type {Report | null} the report on screen */
      let shown = null;
      /** @type {Report | null} the last one the owner wrote, for when it has stopped */
      let last = null;
      let asked = 0;

      /** @param {{ message?: string, shownAt?: string }} [error] */
      async function ask(error = {}) {
        last = await bridge.problem_report({
          ...context(),
          message: error.message || null,
          shownAt: error.shownAt || null,
        });
        return last;
      }

      /** @param {Report | null} report */
      function show(report) {
        shown = report;
        box.textContent = report ? report.text : '';
        copy.disabled = issue.disabled = !report;
      }

      copy.addEventListener('click', async () => {
        status.textContent = (await copyText(box))
          ? 'Copied.'
          : 'Could not copy. Select the text and copy it yourself.';
      });

      // A link carries exactly the text in the box, or none of it.
      issue.addEventListener('click', async () => {
        const report = shown;
        if (!report) return;
        let said = '';
        if (!report.filled) {
          said = (await copyText(box))
            ? 'The report was copied. Paste it into the issue.'
            : 'Could not copy. Select the text, copy it and paste it into the issue.';
        }
        let opened = true;
        if (bridge.open_issue_page) {
          // The desktop: the owner opens the player's browser, never a window of Sylvia's.
          const reply = await bridge.open_issue_page(report.report_id).catch(() => null);
          opened = Boolean(reply?.opened);
        } else {
          window.open(report.issue_page, '_blank', 'noopener,noreferrer');
        }
        if (!opened) said = `Could not open your browser. Copy the report and visit ${ISSUE_PAGE}`;
        if (shown === report) status.textContent = said;
      });

      get('problem-report-close').addEventListener('click', () => dialog.close());
      dialog.addEventListener('close', () => {
        // The browser says so a moment later, when the player may have opened the next report.
        if (dialog.open) return;
        asked += 1;
        show(null);
      });

      window.SylviaProblemReport.open = async (/** @type {any} */ error) => {
        const mine = ++asked;
        show(null);
        status.textContent = 'Preparing the report…';
        if (!dialog.open) dialog.showModal();
        /** @type {Report | null} */
        let report;
        let said = '';
        try {
          report = await ask(error);
        } catch {
          report = last;
          said = report
            ? 'Newer errors could not be read because Sylvia stopped responding. This is the last report it wrote.'
            : `The report could not be read because Sylvia stopped responding. You can still report it at ${ISSUE_PAGE}`;
        }
        if (mine !== asked) return;
        show(report);
        status.textContent = said;
      };
      // Kept for when the owner has stopped and can't write one.
      window.SylviaProblemReport.remember = () => void ask().catch(() => {});
    },
    open() {},
    remember() {},
  };
})();
