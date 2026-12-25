// @ts-check
/* Ruleset-neutral presentation of owner-projected pieces and grouped table areas. */
(function (/** @type {any} */ root) {
  'use strict';
  /** @typedef {{ id: string, label?: string, available?: boolean, bindings?: Record<string, string> }} PieceAction */
  /** @typedef {{ id?: string, action_id?: string, label?: string, detail?: string, emphasis?: string }} Piece */
  /** @typedef {{ label?: string, concealed?: boolean, count?: number, pieces?: Piece[] }} PieceGroup */
  /** @typedef {{ label?: string, position?: string, groups?: PieceGroup[] }} TableArea */
  /**
   * @typedef {{ format?: number, layout?: string, title?: string, status?: { label?: string, value?: unknown }[],
   *   areas?: TableArea[] }} TableData
   */
  /** @type {Record<string, string>} */
  const ENTITIES = { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' };
  /** @param {unknown} value */
  function escape(value) {
    return String(value ?? '').replace(/[&<>"']/g, (char) => ENTITIES[char]);
  }

  /**
   * @param {TableData | null | undefined} data
   * @param {PieceAction} action
   * @param {unknown} pieceId
   */
  function selection(data, action, pieceId) {
    if (
      typeof pieceId !== 'string' ||
      !pieceId ||
      Object.values(action.bindings || {}).length !== 1 ||
      Object.values(action.bindings || {})[0] !== 'piece'
    )
      return null;
    const permitted = (data?.areas || []).some((area) =>
      (area.groups || []).some(
        (group) =>
          !group.concealed &&
          (group.pieces || []).some((piece) => piece.id === pieceId && piece.action_id === action.id),
      ),
    );
    return permitted ? { piece: pieceId } : null;
  }

  /**
   * @param {TableData | null | undefined} data
   * @param {PieceAction[]} [actions]
   */
  function render(data, actions = []) {
    if (!data || data.format !== 1 || !Array.isArray(data.areas)) {
      const dom = root.SylviaDom;
      const report = dom ? dom.reportMarkup(dom.problem('Table unavailable.')) : '';
      return `<p class="panel-empty" role="status">Table unavailable.${report}</p>`;
    }
    if (data.layout === 'four_sided' && root.SylviaTileTable && root.SylviaTileFaces)
      return root.SylviaTileTable.render(data, actions);
    /** @type {Map<string | undefined, PieceAction>} */
    const controls = new Map(actions.map((action) => [action.id, action]));
    const statuses = (data.status || [])
      .map((row) => `<div><dt>${escape(row.label)}</dt><dd>${escape(row.value)}</dd></div>`)
      .join('');
    const areas = data.areas
      .map((area) => {
        const position = ['top', 'left', 'center', 'right', 'bottom'].includes(area.position ?? '')
          ? area.position
          : 'center';
        const groups = (area.groups || [])
          .map((group) => {
            let pieces;
            if (group.concealed) {
              pieces = `<p class="piece-table-concealed">${
                Number.isInteger(group.count)
                  ? `${group.count} concealed ${group.count === 1 ? 'piece' : 'pieces'}`
                  : 'Concealed pieces'
              }</p>`;
            } else {
              pieces = `<ol class="piece-table-pieces">${(group.pieces || [])
                .map((piece) => {
                  const action = controls.get(piece.action_id);
                  const emphasis = ['accent', 'muted'].includes(piece.emphasis ?? '') ? piece.emphasis : 'normal';
                  const text = `<span>${escape(piece.label)}</span>${
                    piece.detail ? `<small>${escape(piece.detail)}</small>` : ''
                  }`;
                  const content = action
                    ? `<button type="button" class="piece-table-piece ruleset-panel-action" ` +
                      `data-panel-action-id="${escape(action.id)}" ` +
                      (Object.values(action.bindings || {}).includes('piece')
                        ? `data-panel-piece-id="${escape(piece.id)}" `
                        : '') +
                      `aria-label="${escape(action.label)}: ${escape(piece.label)}" ` +
                      `${action.available === true ? '' : 'disabled'}>${text}</button>`
                    : `<span class="piece-table-piece">${text}</span>`;
                  return `<li class="piece-table-${emphasis}">${content}</li>`;
                })
                .join('')}</ol>`;
            }
            return `<div class="piece-table-group"><h5>${escape(group.label)}</h5>${pieces}</div>`;
          })
          .join('');
        return (
          `<section class="piece-table-area piece-table-${position}" ` +
          `aria-label="${escape(area.label)}"><h4>${escape(area.label)}</h4>${groups}</section>`
        );
      })
      .join('');
    return (
      `<div class="piece-table"><header><strong>${escape(data.title)}</strong>` +
      `<dl class="piece-table-status">${statuses}</dl></header>` +
      `<div class="piece-table-areas">${areas}</div></div>`
    );
  }
  root.SylviaPieceTable = { render, selection };
})(typeof window === 'undefined' ? globalThis : window);
