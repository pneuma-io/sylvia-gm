// @ts-check
/* Sylvia GM — DOM lookup and the text the page builds from projections (window.SylviaDom):
   HTML escaping, the bounded Markdown subset narration uses, and the owner's words from an error.
   No state and no host calls. */
(() => {
  'use strict';
  // ---- Imports ----
  // ---- End of imports ----

  // An element by id. Typed loosely on purpose: the page looks up inputs, buttons, dialogs and
  // panels by id, and each caller knows which it asked for.
  /** @type {(id: string) => any} */
  const $ = (id) => document.getElementById(id);

  // ---- HTML escape (prevent injection from projection text) ----
  /** @param {unknown} text */
  function escapeHtml(text) {
    if (text == null) return '';
    return String(text)
      .replace(/&/g, '&amp;')
      .replace(/</g, '&lt;')
      .replace(/>/g, '&gt;')
      .replace(/"/g, '&quot;')
      .replace(/'/g, '&#39;');
  }

  /**
   * Split table cells while preserving escaped pipes and inline-code content.
   * @param {string | undefined} value
   * @returns {string[] | null}
   */
  function splitNarrationTableRow(value) {
    const cells = [];
    let cell = '';
    let delimiterCount = 0;
    let inCode = false;
    const line = String(value || '');
    for (let index = 0; index < line.length; index += 1) {
      const character = line[index];
      if (character === '\\' && line[index + 1] === '|') {
        cell += '|';
        index += 1;
      } else if (character === '`') {
        inCode = !inCode;
        cell += character;
      } else if (character === '|' && !inCode) {
        cells.push(cell.trim());
        cell = '';
        delimiterCount += 1;
      } else {
        cell += character;
      }
    }
    cells.push(cell.trim());
    if (!delimiterCount) return null;
    if (cells[0] === '') cells.shift();
    if (cells[cells.length - 1] === '') cells.pop();
    return cells.length >= 2 ? cells : null;
  }

  /** @param {string[] | null} cells */
  function isNarrationTableSeparator(cells) {
    return Array.isArray(cells) && cells.length >= 2 && cells.every((cell) => /^:?-{3,}:?$/.test(cell));
  }

  // Render the bounded, player-facing Markdown subset used by Builder and GM TALK.
  // Raw HTML is escaped and links are admitted only for explicitly safe schemes.
  /** @param {unknown} value */
  function renderNarrationMarkdown(value) {
    const lines = String(value || '')
      .replace(/\r\n?/g, '\n')
      .split('\n');
    const rendered = [];
    /** @type {string[]} */
    let paragraph = [];
    /** @type {'ul' | 'ol' | null} */
    let listKind = null;
    /** @type {string[]} */
    let listItems = [];
    /** @type {string[]} */
    let quoteLines = [];
    /** @type {string | null} */
    let codeFence = null;
    /** @type {string[]} */
    let codeLines = [];

    const flushParagraph = () => {
      if (!paragraph.length) return;
      rendered.push(`<p>${paragraph.map(renderNarrationInline).join('<br>')}</p>`);
      paragraph = [];
    };
    const flushList = () => {
      if (!listKind) return;
      rendered.push(
        `<${listKind}>${listItems.map((item) => `<li>${renderNarrationInline(item)}</li>`).join('')}</${listKind}>`,
      );
      listKind = null;
      listItems = [];
    };
    const flushQuote = () => {
      if (!quoteLines.length) return;
      rendered.push(`<blockquote>${quoteLines.map(renderNarrationInline).join('<br>')}</blockquote>`);
      quoteLines = [];
    };
    const flushProse = () => {
      flushParagraph();
      flushList();
      flushQuote();
    };
    const flushCode = () => {
      const language = String(codeFence || '').match(/^[A-Za-z0-9_-]+$/)
        ? ` class="language-${escapeHtml(codeFence)}"`
        : '';
      rendered.push(`<pre><code${language}>${escapeHtml(codeLines.join('\n'))}</code></pre>`);
      codeFence = null;
      codeLines = [];
    };

    for (let lineIndex = 0; lineIndex < lines.length; lineIndex += 1) {
      const line = lines[lineIndex];
      const fence = line.match(/^\s*```\s*([A-Za-z0-9_-]*)\s*$/);
      if (codeFence !== null) {
        if (fence) flushCode();
        else codeLines.push(line);
        continue;
      }
      if (fence) {
        flushProse();
        codeFence = fence[1] || '';
        continue;
      }
      if (!line.trim()) {
        flushProse();
        continue;
      }
      const headerCells = splitNarrationTableRow(line);
      const separatorCells = splitNarrationTableRow(lines[lineIndex + 1]);
      if (
        headerCells &&
        separatorCells &&
        headerCells.length === separatorCells.length &&
        isNarrationTableSeparator(separatorCells)
      ) {
        flushProse();
        const rows = [];
        lineIndex += 2;
        while (lineIndex < lines.length) {
          const cells = splitNarrationTableRow(lines[lineIndex]);
          if (!cells || cells.length !== headerCells.length) break;
          rows.push(cells);
          lineIndex += 1;
        }
        lineIndex -= 1;
        const head = headerCells.map((cell) => `<th scope="col">${renderNarrationInline(cell)}</th>`).join('');
        const body = rows.length
          ? `<tbody>${rows
              .map((cells) => `<tr>${cells.map((cell) => `<td>${renderNarrationInline(cell)}</td>`).join('')}</tr>`)
              .join('')}</tbody>`
          : '';
        rendered.push(`<div class="markdown-table-wrap"><table><thead><tr>${head}</tr></thead>${body}</table></div>`);
        continue;
      }
      const heading = line.match(/^(#{1,4})\s+(.+)$/);
      if (heading) {
        flushProse();
        const level = heading[1].length;
        rendered.push(`<h${level}>${renderNarrationInline(heading[2])}</h${level}>`);
        continue;
      }
      if (/^\s*(?:-{3,}|\*{3,}|_{3,})\s*$/.test(line)) {
        flushProse();
        rendered.push('<hr>');
        continue;
      }
      const quote = line.match(/^\s*>\s?(.*)$/);
      if (quote) {
        flushParagraph();
        flushList();
        quoteLines.push(quote[1]);
        continue;
      }
      const unordered = line.match(/^\s*[-+*]\s+(.+)$/);
      const ordered = line.match(/^\s*\d+[.)]\s+(.+)$/);
      const listItem = unordered || ordered;
      if (listItem) {
        flushParagraph();
        flushQuote();
        const nextKind = unordered ? 'ul' : 'ol';
        if (listKind && listKind !== nextKind) flushList();
        listKind = nextKind;
        listItems.push(listItem[1]);
        continue;
      }
      flushList();
      flushQuote();
      paragraph.push(line);
    }
    if (codeFence !== null) flushCode();
    flushProse();
    return rendered.join('');
  }

  /** @param {unknown} value */
  function renderNarrationInline(value) {
    /** @type {string[]} */
    const protectedValues = [];
    const protect = (/** @type {string} */ html) => {
      const marker = `\u0000${protectedValues.length}\u0000`;
      protectedValues.push(html);
      return marker;
    };
    // NUL marks the protected spans below, so the text may not hold one of its own.
    // eslint-disable-next-line no-control-regex
    let text = String(value || '').replace(/\u0000/g, '');
    text = text.replace(/`([^`\n]+)`/g, (_match, code) => protect(`<code>${escapeHtml(code)}</code>`));
    text = text.replace(/\[([^\]\n]+)\]\(([^)\s]+)\)/g, (_match, label, target) => {
      const safeTarget = safeNarrationUrl(target);
      if (!safeTarget) return protect(escapeHtml(label));
      return protect(
        `<a href="${escapeHtml(safeTarget)}" target="_blank" ` + `rel="noopener noreferrer">${escapeHtml(label)}</a>`,
      );
    });
    text = text
      .replace(/\$\\rightarrow\$/g, '→')
      .replace(/\$\\leftarrow\$/g, '←')
      .replace(/\$\\leftrightarrow\$/g, '↔')
      .replace(/\\rightarrow\b/g, '→')
      .replace(/\\leftarrow\b/g, '←')
      .replace(/\\leftrightarrow\b/g, '↔');
    text = escapeHtml(text)
      .replace(/\*\*([^*\n]+)\*\*/g, '<strong>$1</strong>')
      .replace(/__([^_\n]+)__/g, '<strong>$1</strong>')
      .replace(/\*([^*\n]+)\*/g, '<em>$1</em>')
      .replace(/(^|[^\w])_([^_\n]+)_($|[^\w])/g, '$1<em>$2</em>$3');
    // eslint-disable-next-line no-control-regex
    return text.replace(/\u0000(\d+)\u0000/g, (_match, index) => protectedValues[Number(index)] || '');
  }

  /** @param {string} value */
  function safeNarrationUrl(value) {
    const target = String(value || '').trim();
    if (/^#[A-Za-z0-9_-]+$/.test(target)) return target;
    try {
      const parsed = new URL(target);
      return ['http:', 'https:', 'mailto:'].includes(parsed.protocol) ? target : '';
    } catch {
      return '';
    }
  }

  /**
   * @param {{ kind?: string, attempt_id?: string, sequence?: number | null, action_id?: string,
   *   safe_payload?: { action_id?: string, interruption_id?: string } } | null | undefined} projection
   */
  function narrationProjectionIdentity(projection) {
    const kind = String((projection && projection.kind) || '');
    const attemptId = projection && projection.attempt_id;
    if (attemptId && ['talk', 'think'].includes(kind)) {
      return `narration-${attemptId}-${kind}`;
    }
    if (projection && projection.sequence != null) return `sequence-${projection.sequence}`;
    /** @type {{ action_id?: string, interruption_id?: string }} */
    const payload = (projection && projection.safe_payload) || {};
    return `${kind}-${payload.action_id || (projection && projection.action_id) || payload.interruption_id || ''}`;
  }

  /**
   * The desktop host rejects with "owner_code: message"; a status line shows only the owner's words.
   * @param {any} error  whatever was thrown
   */
  function ownerErrorText(error) {
    return String(error?.message || error || '')
      .replace(/^Error:\s*/, '')
      .replace(/^[a-z]+(?:_[a-z]+)+:\s+/, '')
      .trim();
  }

  /**
   * The owner's words about an open question, with the ways on that the card on the page shows. After the
   * rules refuse an answer, the card offers "Set aside" although the dice are rolled; only the page knows.
   * @param {string} text
   */
  function fitOpenQuestion(text) {
    const answer = 'Answer the open question first.';
    if (!text.includes(answer) || !document.querySelector('[data-action="set-mechanics-choice-aside"]')) return text;
    return text.replace(answer, 'Answer or set aside the open question first.');
  }

  /**
   * @param {string} fallback
   * @param {unknown} error
   */
  function friendlyCommandError(fallback, error) {
    const detail = String(error || '')
      .replace(/^Error:\s*/, '')
      .replace(/^[a-z]+(?:_[a-z]+)+:\s+/, '')
      .trim();
    if (!detail || detail === '[object Object]') return fallback;
    return `${fallback}: ${fitOpenQuestion(detail)}`;
  }

  /**
   * A lost upload receipt leaves the saved outcome unknown until reconnect/reconciliation.
   * @param {string} operation
   * @param {any} error  whatever was thrown
   */
  function uploadCommandError(operation, error) {
    return friendlyCommandError(
      `${operation} ${error?.code === 'outcome_unknown' ? 'status unconfirmed' : 'failed'}`,
      error,
    );
  }

  // The player's own clock format.
  /** @type {Intl.DateTimeFormatOptions} */
  const CLOCK = { hour: 'numeric', minute: '2-digit' };

  /**
   * A moment as the player reads it, after "It resets" and the like: "at 6:30 PM" today, with the day otherwise.
   * @param {number} time  milliseconds since the epoch
   */
  function whenText(time) {
    const moment = new Date(time);
    return moment.toDateString() === new Date().toDateString()
      ? `at ${moment.toLocaleTimeString(undefined, CLOCK)}`
      : `on ${moment.toLocaleString(undefined, { weekday: 'long', day: 'numeric', month: 'long', ...CLOCK })}`;
  }

  /**
   * A request waiting to be tried again, for `provider`'s display name: its ID is internal.
   * @param {string} provider
   * @param {string | null | undefined} reason
   * @param {number | null} [againAt]  seconds since the epoch, for a wait the service asked for that is long
   *   enough to plan by; the line says it once, with no countdown, until that time comes
   */
  function retryWaitText(provider, reason, againAt) {
    if (reason !== 'rate_limited') return `Can't reach ${provider}, retrying…`;
    if (!againAt || againAt * 1000 <= Date.now()) return `${provider} asked Sylvia to slow down, retrying…`;
    const at = new Date(againAt * 1000).toLocaleTimeString(undefined, CLOCK);
    return `${provider} asked Sylvia to slow down. Trying again at ${at}.`;
  }

  // ---- Public API ----
  window.SylviaDom = {
    $,
    escapeHtml,
    fitOpenQuestion,
    friendlyCommandError,
    narrationProjectionIdentity,
    ownerErrorText,
    renderNarrationMarkdown,
    retryWaitText,
    uploadCommandError,
    whenText,
  };
})();
