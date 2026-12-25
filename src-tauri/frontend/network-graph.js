// @ts-check
/* Sylvia GM — the network graph panel (window.SylviaNetworkGraph). */
(() => {
  'use strict';
  // ---- Imports ----
  const { lateBound, state } = window.SylviaState;
  const { escapeHtml, problem, reportMarkup } = window.SylviaDom;
  const {
    actionBindsActor,
    gamePanels,
    panelActionCheckKey,
    panelIdentifierLabel,
    playerControlsActor,
    renderRulesetPanelProjection,
  } = window.SylviaGamePanels;
  // Defined in scripts that load after this one: looked up when called.
  const { rulesetCardMarkup } = lateBound('SylviaResultCards', ['rulesetCardMarkup']);
  // ---- End of imports ----

  /** @typedef {{ id: string, label: string, enabled?: boolean, state?: string }} NetworkFunction */
  /**
   * A device in the visible graph.
   * @typedef {object} NetworkNode
   * @property {string} id
   * @property {string} label
   * @property {string} [kind]
   * @property {string} [group_id]
   * @property {NetworkFunction[]} [functions]
   * @property {{ surface_id: string, entity_id: string }} [physical_binding]
   * @property {unknown} [status]
   * @property {unknown} [access]
   * @property {unknown} [control]
   * @property {unknown} [detection]
   */
  /** @typedef {{ id: string, source: string, target: string, direction?: string, label?: string }} NetworkLink */
  /**
   * The graph a network surface projects.
   * @typedef {object} NetworkGraphData
   * @property {string} [graph_id]
   * @property {unknown} [graph_revision]
   * @property {NetworkNode[]} nodes
   * @property {NetworkLink[]} links
   * @property {{ id: string, label: string }[]} [groups]
   * @property {object} [selection]
   */
  /** @typedef {{ id: string, bindings?: Record<string, string> }} NetworkAction */
  /** @typedef {{ id: string, renderer?: string, data: NetworkGraphData, actions?: NetworkAction[] }} NetworkSurface */
  /** The actor, device, function and route a player chose, keyed as the action bindings name them. */
  /** @typedef {JsonRecord} NetworkSelection */
  /** @typedef {{ id: string, name?: string, label?: string }} ControlledActor */
  /** A button this panel rendered, with the data attributes it was given. */
  /** @typedef {HTMLElement & { dataset: Record<string, string> }} NetworkButton */

  // Network actor choices require an explicit current Ruleset control scope.
  /** @param {string} actorId */
  function networkControlsActor(actorId) {
    return state.panelProjection?.player_control?.available === true && playerControlsActor(actorId);
  }
  // Keep visible choices across graph updates; readiness is rechecked against the new revision.
  /**
   * @param {NetworkSurface} surface
   * @returns {NetworkSelection}
   */
  function networkSelection(surface) {
    const current = state.networkSelections[surface.id];
    const sameGraph = current && current.graph_id === surface.data.graph_id;
    if (sameGraph && current.graph_revision === surface.data.graph_revision) {
      if (current.actor && !networkControlsActor(current.actor)) current.actor = null;
      return current;
    }
    const projected =
      surface.data && surface.data.selection && typeof surface.data.selection === 'object'
        ? surface.data.selection
        : {};
    /** @type {NetworkSelection} */
    const selection = {
      ...projected,
      ...(current?.actor ? { actor: current.actor } : {}),
      graph_id: surface.data.graph_id,
      graph_revision: surface.data.graph_revision,
    };
    if (sameGraph) {
      const node = surface.data.nodes.find((item) => item.id === current.node);
      if (node) {
        selection.node = node.id;
        selection.remote_function = node.functions?.some((item) => item.id === current.remote_function)
          ? current.remote_function
          : undefined;
      }
      if (surface.data.links.some((item) => item.id === current.link)) selection.link = current.link;
      const route = current.route_step;
      if (
        Array.isArray(route) &&
        route.length === 3 &&
        route.slice(0, 2).every((id) => surface.data.nodes.some((item) => item.id === id))
      ) {
        const link = surface.data.links.find((item) => item.id === route[2]);
        if (
          link &&
          ((link.source === route[0] && link.target === route[1]) ||
            (link.direction === 'bidirectional' && link.target === route[0] && link.source === route[1]))
        ) {
          selection.route_step = [...route];
        }
      }
    }
    if (selection.actor && !networkControlsActor(selection.actor)) selection.actor = null;
    state.networkSelections[surface.id] = selection;
    return selection;
  }
  /**
   * @param {string} surfaceId
   * @param {string} selector
   */
  function openBoundSurface(surfaceId, selector) {
    const target =
      state.panelProjection &&
      state.panelProjection.surfaces.find((/** @type {NetworkSurface} */ surface) => surface.id === surfaceId);
    if (!target) return;
    void gamePanels().reveal(surfaceId);
    requestAnimationFrame(() => document.querySelector(selector)?.focus());
  }
  // Use the selected actor's current owner-checked preview; topology alone grants no access.
  /** @param {NetworkSurface | null | undefined} surface */
  function networkAccessPreview(surface) {
    if (!surface) return '';
    const selection = networkSelection(surface);
    if (!selection.actor) return '';
    const actions = surface.actions || [];
    const selectedFunction = selection.remote_function
      ? actions.filter((action) => Object.values(action.bindings || {}).includes('remote_function'))
      : [];
    const candidates = selectedFunction.length ? selectedFunction : actions;
    let unavailableReason = '';
    for (const action of candidates) {
      const check = state.panelActionChecks.get(panelActionCheckKey(surface, action));
      if (check?.available && check.preview?.summary?.length) {
        return rulesetCardMarkup(check.preview, '') || '';
      }
      if (selectedFunction.length && check?.available === false && check.reason) {
        unavailableReason ||= check.reason;
      }
    }
    return unavailableReason ? `<p class="network-access-reason">${escapeHtml(unavailableReason)}</p>` : '';
  }
  /**
   * @param {NetworkGraphData | null | undefined} data
   * @param {string} surfaceId
   */
  function renderNetworkGraphPanel(data, surfaceId) {
    if (!data || !Array.isArray(data.nodes) || !Array.isArray(data.links)) {
      return `<div class="panel-empty">Network graph is unavailable.${reportMarkup(problem('Network graph is unavailable.'))}</div>`;
    }
    /** @type {NetworkSurface | undefined} */
    const surface =
      state.panelProjection &&
      state.panelProjection.surfaces.find((/** @type {NetworkSurface} */ entry) => entry.id === surfaceId);
    /** @type {NetworkSelection} */
    const selection = surface
      ? networkSelection(surface)
      : {
          graph_revision: data.graph_revision,
        };
    const playerControl = state.panelProjection && state.panelProjection.player_control;
    /** @type {ControlledActor[]} */
    const actorOptions =
      playerControl?.available === true && Array.isArray(playerControl.actors)
        ? playerControl.actors.filter(
            (/** @type {ControlledActor | null} */ actor) => typeof actor?.id === 'string' && actor.id,
          )
        : [];
    const actorControl = surface?.actions?.some(actionBindsActor)
      ? `<label>Actor <select data-network-actor aria-label="Controlled network actor" ` +
        `${actorOptions.length ? '' : 'disabled'}><option value="">Select actor</option>` +
        actorOptions
          .map(
            (actor) =>
              `<option value="${escapeHtml(actor.id)}" ` +
              `${actor.id === selection.actor ? 'selected' : ''}>` +
              `${escapeHtml(actor.name || actor.label || actor.id)}` +
              `${playerControl.focused_actor_id === actor.id ? ' (current)' : ''}</option>`,
          )
          .join('') +
        `</select></label>`
      : '';
    /** @type {Map<string, string>} */
    const groupLabels = new Map(Array.isArray(data.groups) ? data.groups.map((group) => [group.id, group.label]) : []);
    const diagram = networkTopologyMarkup(data, selection);
    /** @type {Map<string, NetworkNode[]>} */
    const grouped = new Map();
    data.nodes.forEach((node) => {
      if (diagram && node.id !== selection.node) return;
      const groupId = node.group_id || '__ungrouped';
      if (!grouped.has(groupId)) grouped.set(groupId, []);
      /** @type {NetworkNode[]} */ (grouped.get(groupId)).push(node);
    });
    const groups = Array.from(grouped.entries())
      .map(([groupId, nodes]) => {
        const cards = nodes
          .map((node) => {
            const selected = selection.node === node.id;
            const functions = Array.isArray(node.functions)
              ? node.functions
                  .map((operation) => {
                    const functionSelected =
                      selection.remote_function &&
                      selection.node === node.id &&
                      selection.remote_function === operation.id;
                    return (
                      `<button type="button" class="network-function${functionSelected ? ' selected' : ''}" ` +
                      `data-network-function="${escapeHtml(operation.id)}" ` +
                      `data-network-function-node="${escapeHtml(node.id)}" ` +
                      `aria-pressed="${functionSelected}" ${operation.enabled ? '' : 'disabled'}>` +
                      `${escapeHtml(operation.label)}${operation.state ? ` · ${escapeHtml(operation.state)}` : ''}` +
                      `</button>`
                    );
                  })
                  .join('')
              : '';
            const binding = node.physical_binding;
            const physical = binding
              ? `<button type="button" class="network-physical-link" ` +
                `data-network-physical-surface="${escapeHtml(binding.surface_id)}" ` +
                `data-network-physical-entity="${escapeHtml(binding.entity_id)}">Locate on map</button>`
              : '';
            const states = /** @type {const} */ (['status', 'access', 'control', 'detection'])
              .filter((field) => node[field])
              .map(
                (field) =>
                  `<div><dt>${escapeHtml(panelIdentifierLabel(field))}</dt>` +
                  `<dd data-network-state="${escapeHtml(String(node[field]).toLowerCase())}">${escapeHtml(panelIdentifierLabel(String(node[field])))}</dd></div>`,
              )
              .join('');
            const heading = diagram
              ? `<div class="network-device-heading"><strong>${escapeHtml(node.label)}</strong></div>`
              : `<button type="button" class="network-node-select" data-network-node="${escapeHtml(node.id)}" aria-pressed="${selected}">` +
                `<strong>${escapeHtml(node.label)}</strong><small>${escapeHtml(panelIdentifierLabel(node.kind))}</small></button>`;
            return (
              `<article class="network-node${selected ? ' selected' : ''}" ` +
              `data-network-node-card="${escapeHtml(node.id)}">` +
              heading +
              (states ? `<dl class="network-node-state">${states}</dl>` : '') +
              (functions
                ? `<div class="network-functions" aria-label="Available functions">` + `${functions}</div>`
                : '') +
              physical +
              `</article>`
            );
          })
          .join('');
        const label = groupId === '__ungrouped' ? 'Network' : groupLabels.get(groupId) || groupId;
        return (
          `<section class="network-segment" aria-label="${escapeHtml(label)}">` +
          `<h4>${escapeHtml(label)}</h4><div class="network-node-list">${cards}</div></section>`
        );
      })
      .join('');
    const links = data.links
      .map((link) => {
        const selected = selection.link === link.id;
        const source = data.nodes.find((node) => node.id === link.source);
        const target = data.nodes.find((node) => node.id === link.target);
        const arrow = link.direction === 'directed' ? '→' : '↔';
        return (
          `<button type="button" class="network-link${selected ? ' selected' : ''}" ` +
          `data-network-link="${escapeHtml(link.id)}" data-network-source="${escapeHtml(link.source)}" ` +
          `data-network-target="${escapeHtml(link.target)}" aria-pressed="${selected}" ` +
          `aria-label="${escapeHtml((source && source.label) || link.source)} ${arrow} ` +
          `${escapeHtml((target && target.label) || link.target)}">` +
          `${escapeHtml((source && source.label) || link.source)} ${arrow} ` +
          `${escapeHtml((target && target.label) || link.target)}` +
          `${link.label ? ` · ${escapeHtml(link.label)}` : ''}</button>`
        );
      })
      .join('');
    return (
      `<div class="network-toolbar"><span>${escapeHtml(data.nodes.length)} known devices</span>` +
      actorControl +
      `</div><div data-network-access-preview aria-live="polite">${networkAccessPreview(surface)}</div>` +
      `<div class="network-graph" aria-label="Visible network topology">${diagram}${
        groups ||
        `<div class="panel-empty">${data.nodes.length ? 'Select a device to inspect its state and functions.' : 'No known devices yet.'}</div>`
      }</div>` +
      `<details class="network-connections"><summary>Connections</summary>` +
      `<div class="network-link-list" aria-label="Visible network links">${links || 'No known connections'}</div></details>`
    );
  }
  // Lay out only the bounded public graph. Connections never imply access or privilege.
  /**
   * @param {NetworkGraphData} data
   * @param {NetworkSelection} selection
   */
  function networkTopologyMarkup(data, selection) {
    if (!data.nodes.length || data.nodes.length > 64) return '';
    /** @type {Map<string, any>} */
    const neighbors = new Map(data.nodes.map((node) => [node.id, []]));
    for (const link of data.links) {
      if (!neighbors.has(link.source) || !neighbors.has(link.target)) continue;
      neighbors.get(link.source).push(link.target);
      neighbors.get(link.target).push(link.source);
    }
    const levels = new Map();
    for (const root of data.nodes) {
      if (levels.has(root.id)) continue;
      levels.set(root.id, 0);
      const queue = [root.id];
      for (let index = 0; index < queue.length; index++) {
        const id = queue[index];
        for (const neighbor of neighbors.get(id)) {
          if (levels.has(neighbor)) continue;
          levels.set(neighbor, Math.min(5, levels.get(id) + 1));
          queue.push(neighbor);
        }
      }
    }
    const rows = new Map(),
      positions = new Map();
    for (const node of data.nodes) {
      const column = levels.get(node.id),
        row = rows.get(column) || 0;
      positions.set(node.id, { x: 12 + column * 194, y: 12 + row * 94 });
      rows.set(column, row + 1);
    }
    const width = Math.max(...levels.values()) * 194 + 194;
    const height = Math.max(...rows.values()) * 94 + 12;
    const lines = data.links
      .map((link) => {
        const from = positions.get(link.source),
          to = positions.get(link.target);
        if (!from || !to) return '';
        const forward = to.x > from.x;
        const x1 = from.x + (forward ? 166 : 0),
          x2 = to.x + (forward ? 0 : 166);
        const y1 = from.y + 35,
          y2 = to.y + 35;
        return (
          `<path d="M ${x1} ${y1} C ${(x1 + x2) / 2} ${y1}, ${(x1 + x2) / 2} ${y2}, ${x2} ${y2}" ` +
          `class="${selection.link === link.id ? 'selected' : ''}"/>`
        );
      })
      .join('');
    const nodes = data.nodes
      .map((node) => {
        const position = positions.get(node.id),
          selected = node.id === selection.node;
        return (
          `<button type="button" class="network-diagram-node${selected ? ' selected' : ''}" ` +
          `data-network-node="${escapeHtml(node.id)}" aria-pressed="${selected}" title="${escapeHtml(node.label)}" ` +
          `style="left:${position.x}px;top:${position.y}px">` +
          `<strong>${escapeHtml(node.label)}</strong>` +
          `<small>${escapeHtml(panelIdentifierLabel(node.kind))}</small></button>`
        );
      })
      .join('');
    return (
      `<div class="network-diagram-scroll"><div class="network-diagram" style="width:${width}px;height:${height}px">` +
      `<svg aria-hidden="true" width="${width}" height="${height}" viewBox="0 0 ${width} ${height}">${lines}</svg>${nodes}</div></div>`
    );
  }
  /**
   * @param {any} container  the panel host, whose panels this file rendered
   * @param {{ surfaces: NetworkSurface[] }} projection
   */
  function wireNetworkGraph(container, projection) {
    container.querySelectorAll('[data-panel-id]').forEach((/** @type {any} */ panel) => {
      const surface = projection.surfaces.find((entry) => entry.id === panel.dataset.panelId);
      if (!surface || surface.renderer !== 'network_graph') return;
      panel
        .querySelector('[data-network-actor]')
        ?.addEventListener('change', (/** @type {Event & { target: HTMLSelectElement }} */ event) => {
          const actorId = event.target.value;
          if (actorId && !networkControlsActor(actorId)) return;
          const selection = networkSelection(surface);
          selection.actor = actorId || null;
          gamePanels().choose(surface.id, { actor: selection.actor });
          renderRulesetPanelProjection(projection);
        });
      panel.querySelectorAll('[data-network-node]').forEach((/** @type {NetworkButton} */ button) => {
        button.addEventListener('click', () => {
          const selection = networkSelection(surface);
          selection.node = button.dataset.networkNode;
          selection.remote_function = null;
          gamePanels().choose(surface.id, selection);
          renderRulesetPanelProjection(projection);
        });
      });
      panel.querySelectorAll('[data-network-function]').forEach((/** @type {NetworkButton} */ button) => {
        button.addEventListener('click', () => {
          const selection = networkSelection(surface);
          selection.node = button.dataset.networkFunctionNode;
          selection.remote_function = button.dataset.networkFunction;
          gamePanels().choose(surface.id, selection);
          renderRulesetPanelProjection(projection);
        });
      });
      panel.querySelectorAll('[data-network-link]').forEach((/** @type {NetworkButton} */ button) => {
        button.addEventListener('click', () => {
          const selection = networkSelection(surface);
          selection.link = button.dataset.networkLink;
          selection.route_step = [
            button.dataset.networkSource,
            button.dataset.networkTarget,
            button.dataset.networkLink,
          ];
          gamePanels().choose(surface.id, selection);
          renderRulesetPanelProjection(projection);
        });
      });
      panel.querySelectorAll('[data-network-physical-surface]').forEach((/** @type {NetworkButton} */ button) => {
        button.addEventListener('click', () => {
          state.crossSurfaceFocus = {
            surfaceId: button.dataset.networkPhysicalSurface,
            entityId: button.dataset.networkPhysicalEntity,
          };
          openBoundSurface(
            button.dataset.networkPhysicalSurface,
            `[data-tactical-entity="${CSS.escape(button.dataset.networkPhysicalEntity)}"]`,
          );
        });
      });
    });
    container.querySelectorAll('[data-network-return-surface]').forEach((/** @type {NetworkButton} */ button) => {
      button.addEventListener('click', () => {
        const network = projection.surfaces.find((surface) => surface.id === button.dataset.networkReturnSurface);
        if (!network) return;
        networkSelection(network).node = button.dataset.networkReturnNode;
        openBoundSurface(network.id, `[data-network-node="${CSS.escape(button.dataset.networkReturnNode)}"]`);
      });
    });
  }
  /**
   * @param {NetworkSurface} surface
   * @param {NetworkAction | null | undefined} action
   */
  function networkActionSelection(surface, action) {
    const bindings = action && action.bindings;
    if (!bindings || typeof bindings !== 'object') return null;
    const current = networkSelection(surface);
    /** @type {NetworkSelection} */
    const selected = { graph_revision: surface.data.graph_revision };
    Object.values(bindings).forEach((source) => {
      selected[source] = source === 'declared_action' ? action.id : current[source];
    });
    return selected;
  }

  // ---- Public API ----
  window.SylviaNetworkGraph = {
    networkAccessPreview,
    networkActionSelection,
    networkControlsActor,
    networkSelection,
    renderNetworkGraphPanel,
    wireNetworkGraph,
  };
})();
