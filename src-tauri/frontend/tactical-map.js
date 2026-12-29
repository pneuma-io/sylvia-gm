// @ts-check
/* Sylvia GM — the tactical map: geometry, selection, previews, zones and the grid's controls (window.SylviaTacticalMap). */
(() => {
  'use strict';
  // ---- Imports ----
  const { lateBound, state } = window.SylviaState;
  const { escapeHtml } = window.SylviaDom;
  const { bodyName } = window.SylviaCreatureNames;
  const {
    actionBindsActor,
    actorInitials,
    controlOffered,
    creatureDefeated,
    creatureDownText,
    currentPanelRenderContext,
    entityTone,
    gamePanels,
    mapActionGroup,
    mapLegendMarkup,
    mapStatusMarkup,
    mapTokenDecorations,
    movementLeft,
    noActorReason,
    panelActionBlockedReason,
    panelActionCheckKey,
    panelGateReason,
    panelIdentifierLabel,
    panelPlayerReason,
    panelRenderScope,
    panelStatus,
    renderRulesetPanelProjection,
    selectedMapActorMarkup,
    shotControlsMarkup,
    tacticalActorId,
    tacticalControlsActor,
  } = window.SylviaGamePanels;
  // Defined in scripts that load after this one: looked up when called.
  const { sequenceModeActive } = lateBound('SylviaActionQueue', ['sequenceModeActive']);
  const { rulesetCardMarkup } = lateBound('SylviaResultCards', ['rulesetCardMarkup']);
  // ---- End of imports ----
  /**
   * @typedef {{ width: number, height: number, lower: number[], upper: number[], cellSize: number }} Dimensions
   * An element of a rendered map panel, with the data attributes its markup writes. The elements found from it are
   * map elements too.
   * @typedef {{ dataset: Record<string, string>,
   *   querySelector(selectors: string): MapElement | null,
   *   querySelectorAll(selectors: string): NodeListOf<MapElement> } & HTMLElement} MapElement
   */

  // At the corner of a figure: a small lying figure for a creature that is down, a cross for a dead one.
  const BODY_MARKS = {
    down: '<circle cx="4" cy="8" r="2"/><path d="M8 9h5M2.5 12.5h11"/>',
    dead: '<path d="M4 4l8 8M12 4l-8 8"/>',
  };

  /** @param {JsonRecord} data */
  function tacticalDimensions(data, continuous = false) {
    const map = data && data.map;
    const bounds = map && map.bounds;
    const grid = map && map.grid;
    if (
      !bounds ||
      !Array.isArray(bounds.min) ||
      !Array.isArray(bounds.max) ||
      !grid ||
      !Number.isFinite(grid.cell_size) ||
      grid.cell_size <= 0
    )
      return null;
    const width = (bounds.max[0] - bounds.min[0]) / grid.cell_size;
    const height = (bounds.max[1] - bounds.min[1]) / grid.cell_size;
    if (
      !Number.isFinite(width) ||
      !Number.isFinite(height) ||
      width <= 0 ||
      height <= 0 ||
      (continuous ? Math.max(width, height) > 128 : Math.ceil(width) * Math.ceil(height) > 4096)
    )
      return null;
    if (!continuous)
      return {
        width: Math.ceil(width),
        height: Math.ceil(height),
        lower: bounds.min,
        upper: bounds.max,
        cellSize: grid.cell_size,
      };
    return { width, height, lower: bounds.min, upper: bounds.max, cellSize: grid.cell_size };
  }
  // Refresh ordinary target aim from the current body; discard stale cell-based intent.
  /** @param {JsonRecord} surface */
  function tacticalSelection(surface) {
    const current = state.tacticalSelections[surface.id];
    const projected =
      surface.data && surface.data.selection && typeof surface.data.selection === 'object'
        ? surface.data.selection
        : {};
    const sameRevision = current && current.map_revision === surface.data.map_revision;
    const selection = sameRevision
      ? current
      : {
          ...projected,
          ...(current?.actor ? { actor: current.actor, actor_turn: current.actor_turn } : {}),
          ...(current?.target ? { target: current.target } : {}),
          ...(current?.zone ? { zone: current.zone } : {}),
          ...(current?.device ? { device: current.device } : {}),
          map_revision: surface.data.map_revision,
        };
    if (!sameRevision) {
      for (const key of ['destination', 'aim_point', 'area', 'orientation', 'path', 'targets']) {
        delete selection[key];
      }
    }
    if (
      selection.actor &&
      (!tacticalControlsActor(surface, selection.actor) ||
        !surface.data.entities?.some((/** @type {JsonRecord} */ entity) => entity.id === selection.actor))
    ) {
      selection.actor = null;
      delete selection.path;
    }
    // In a fight the player's own choice of actor lasts for the turn it was made in; otherwise the
    // acting character is the player's creature whose turn it is. Out of a fight that creature only
    // fills an empty choice.
    const turn = tacticalTurn(surface);
    if (selection.actor_turn !== turn.key) {
      delete selection.actor_turn;
      if (turn.actor && selection.actor !== turn.actor && (turn.fight || !selection.actor)) {
        selection.actor = turn.actor;
        delete selection.targets;
        delete selection.aim_point;
        delete selection.path;
      }
    }
    releaseLostTargets(surface, selection, turn.key);
    if (!sameRevision && selection.target && !current?.destination && (!current || Array.isArray(current.aim_point))) {
      const targetAim = tacticalTargetSelection(surface, selection.target, true).aim_point;
      if (targetAim) selection.aim_point = targetAim;
    }
    if (selection.zone && !surface.data.zones?.some((/** @type {JsonRecord} */ zone) => zone.id === selection.zone)) {
      selection.zone = null;
    }
    if (
      selection.device &&
      !surface.data.entities?.some((/** @type {JsonRecord} */ entity) => entity.id === selection.device)
    ) {
      selection.device = null;
    }
    state.tacticalSelections[surface.id] = selection;
    return selection;
  }
  // What the last draw of each map knew about the player's target: who it was, what it was picked for, who was
  // down, and what to say about the one let go.
  /** @typedef {{ target: string | null, name: string, map: string, pickedFor: string, down: string[], lost: string }} AimRecord */
  /** @type {Map<string, AimRecord>} */
  const aimRecords = new Map();
  /** @param {JsonRecord} surface */
  const aimRecordKey = (surface) => JSON.stringify([state.panelProjection?.campaign_id, surface.id]);
  // A creature that goes down, or leaves the map, stops being the target. One that was already down when the
  // player picked it stays picked only for the action it was picked for, and only this turn: a click on a body to
  // walk there is no target at all.
  /** @param {JsonRecord} surface @param {JsonRecord} selection @param {string} turn */
  function releaseLostTargets(surface, selection, turn) {
    const last = aimRecords.get(aimRecordKey(surface));
    /** @type {JsonRecord[]} */
    const bodies = surface.data.entities || [];
    const down = bodies.filter((body) => creatureDefeated(body.id)).map((body) => body.id);
    const fell = (/** @type {string} */ id) => Boolean(last) && down.includes(id) && !last?.down.includes(id);
    const view = state.tacticalViews[surface.id];
    const chosen = surface.actions?.find((/** @type {JsonRecord} */ action) => action.id === view?.previewActionId);
    const now = JSON.stringify([turn, view?.previewActionId, view?.castChoice?.spell]);
    const map = surface.data.map?.id;
    /** @type {AimRecord} */
    const next = { target: null, name: '', map, pickedFor: now, down, lost: last?.lost || '' };
    if (selection.target) {
      const body = bodies.find((item) => item.id === selection.target);
      const picked = last?.target === selection.target ? last : null;
      const isDown = down.includes(selection.target);
      if (!body || fell(selection.target) || (isDown && picked && picked.pickedFor !== now)) {
        next.lost =
          picked && picked.map === map ? `${picked.name} ${body ? 'is down' : 'is no longer on the map'}.` : '';
        selection.target = null;
        delete selection.aim_point;
      } else if (isDown && chosen && !Object.values(chosen.bindings || {}).includes('target')) {
        selection.target = null;
        next.lost = '';
      } else Object.assign(next, { target: body.id, name: bodyName(body), lost: '' });
    }
    if (Array.isArray(selection.targets)) selection.targets = selection.targets.filter((id) => !fell(id));
    aimRecords.set(aimRecordKey(surface), next);
  }
  /** What became of the last target, before the words that ask for another. @param {JsonRecord} surface */
  function lostTargetNote(surface) {
    const lost = tacticalSelection(surface).target ? '' : aimRecords.get(aimRecordKey(surface))?.lost;
    return lost ? `${lost} ` : '';
  }
  // Whose turn it is, as a key that changes when the turn passes, and that creature's map body when
  // the player controls it. Out of a fight the turn is the player's focused creature, or their only
  // creature on the map.
  /** @param {JsonRecord} surface @returns {{ key: string, actor: string | null, fight: boolean }} */
  function tacticalTurn(surface) {
    const projection = state.panelProjection;
    const combat = projection?.surfaces?.find((/** @type {JsonRecord} */ item) => item.renderer === 'encounter')?.data
      ?.combat;
    const fighting = Boolean(combat?.encounter_active);
    const current = fighting ? combat.current_actor || combat.active_actor || null : null;
    const controlled = (surface.data?.entities || []).filter((/** @type {JsonRecord} */ entity) =>
      tacticalControlsActor(surface, entity.id),
    );
    const bodyFor = (/** @type {unknown} */ actorId) =>
      actorId
        ? controlled.find((/** @type {JsonRecord} */ entity) => tacticalActorId(surface, entity.id) === actorId)?.id ||
          null
        : null;
    if (fighting)
      return { key: JSON.stringify(['turn', combat.round ?? null, current]), actor: bodyFor(current), fight: true };
    const actor =
      bodyFor(projection?.player_control?.focused_actor_id) || (controlled.length === 1 ? controlled[0].id : null);
    return { key: JSON.stringify(['free']), actor, fight: false };
  }
  /** @param {JsonRecord} surface @param {string | null} actorId */
  function tacticalActorChoice(surface, actorId) {
    return { actor: actorId, actor_turn: tacticalTurn(surface).key };
  }
  /**
   * @param {number[]} position
   * @param {Dimensions} dimensions
   * @param {number | null} [size]
   */
  function tacticalPositionStyle(position, dimensions, size = 0.72) {
    const x = (position[0] - dimensions.lower[0]) / dimensions.cellSize;
    const y = (position[1] - dimensions.lower[1]) / dimensions.cellSize;
    const point = `left:${x * 32}px;top:${y * 32}px`;
    return size === null ? point : `${point};width:${size * 32}px;height:${size * 32}px`;
  }
  /** @param {{ min: number[], max: number[] }} volume @param {Dimensions} dimensions */
  function tacticalBoxStyle(volume, dimensions) {
    const x = (volume.min[0] - dimensions.lower[0]) / dimensions.cellSize;
    const y = (volume.min[1] - dimensions.lower[1]) / dimensions.cellSize;
    const width = (volume.max[0] - volume.min[0]) / dimensions.cellSize;
    const height = (volume.max[1] - volume.min[1]) / dimensions.cellSize;
    return `left:${x * 32}px;top:${y * 32}px;width:${width * 32}px;height:${height * 32}px`;
  }
  // Edge-barrier ink lies on an actual grid boundary inside its physical volume.
  // Occupied-cell objects keep their authored footprint; no rules or cover-side queries change.
  /** @param {JsonRecord} item @param {Dimensions} dimensions */
  function tacticalEdgeLineStyle(item, dimensions) {
    if (item.occupies_cells !== false || item.volume?.kind !== 'box') return null;
    const volume = item.volume;
    const vertical = volume.max[1] - volume.min[1] >= volume.max[0] - volume.min[0];
    const axis = vertical ? 0 : 1;
    const low = (volume.min[axis] - dimensions.lower[axis]) / dimensions.cellSize;
    const high = (volume.max[axis] - dimensions.lower[axis]) / dimensions.cellSize;
    const nearest = Math.round((low + high) / 2);
    const coordinate = nearest >= low && nearest <= high ? nearest : (low + high) / 2;
    const offset = (coordinate - low) * 32;
    return vertical ? `left:${offset}px;top:0;height:100%;width:0` : `top:${offset}px;left:0;width:100%;height:0`;
  }
  /** @param {{ min: number[], max: number[] }} volume @param {Dimensions} dimensions */
  function tacticalOccupiedCellsStyle(volume, dimensions) {
    const minX = Math.max(0, Math.floor((volume.min[0] - dimensions.lower[0]) / dimensions.cellSize));
    const minY = Math.max(0, Math.floor((volume.min[1] - dimensions.lower[1]) / dimensions.cellSize));
    const maxX = Math.min(dimensions.width, Math.ceil((volume.max[0] - dimensions.lower[0]) / dimensions.cellSize));
    const maxY = Math.min(dimensions.height, Math.ceil((volume.max[1] - dimensions.lower[1]) / dimensions.cellSize));
    return (
      `left:${minX * 32}px;top:${minY * 32}px;` +
      `width:${Math.max(0, maxX - minX) * 32}px;height:${Math.max(0, maxY - minY) * 32}px`
    );
  }
  /** @param {JsonRecord} item @param {JsonRecord} data */
  function tacticalGeometryInfo(item, data) {
    const display = item.display && typeof item.display === 'object' ? item.display : {};
    const label = display.label || item.id;
    const height = item.volume.max[2] - item.volume.min[2];
    const unit = data.map.grid.unit || '';
    const heightText = `${height}${unit ? ` ${unit}` : ''}`;
    const shortHeight = Number(height.toFixed(2)).toString();
    const authoredHeight =
      typeof display.height_label === 'string' && display.height_label.trim() ? display.height_label.trim() : null;
    const grid = data.map.grid;
    const origin = grid.origin || data.map.bounds.min;
    const occupiedWidths = [0, 1].map(
      (axis) =>
        Math.ceil((item.volume.max[axis] - origin[axis]) / grid.cell_size) -
        Math.floor((item.volume.min[axis] - origin[axis]) / grid.cell_size),
    );
    const reservedCells = occupiedWidths[0] * occupiedWidths[1];
    return {
      label,
      heightText,
      footprintSize:
        [0, 1].map((axis) => Number((item.volume.max[axis] - item.volume.min[axis]).toPrecision(12))).join(' × ') +
        (unit ? ` ${unit}` : ''),
      material:
        typeof display.material_label === 'string' && display.material_label.trim()
          ? display.material_label.trim()
          : 'Not specified',
      shortHeight: `${shortHeight}${unit ? ` ${unit}` : ''}`,
      authoredHeight,
      occupiesCells: item.occupies_cells !== false,
      footprint:
        item.occupies_cells !== false
          ? `${reservedCells} reserved grid ${reservedCells === 1 ? 'cell' : 'cells'}`
          : 'Physical edge barrier',
      movement: item.movement || 'unspecified',
      visibility: item.visibility || 'unspecified',
    };
  }
  /** @param {JsonRecord} surface */
  function tacticalPreviewActions(surface) {
    return Array.isArray(surface && surface.actions)
      ? surface.actions
          .filter(
            (/** @type {JsonRecord} */ action) =>
              (action.map_preview_enabled === true || actionBindsActor(action)) && controlOffered(surface, action),
          )
          .sort(
            (/** @type {JsonRecord} */ a, /** @type {JsonRecord} */ b) =>
              Number(['move', 'move-walk'].includes(b.id)) - Number(['move', 'move-walk'].includes(a.id)),
          )
      : [];
  }
  // A cast template binds its spell and slot from the player's choice among the selected actor's projected
  // `castable_spells`, one button per spell; the owner checks the choice against the same list.
  /** @param {JsonRecord} action */
  function castTemplate(action) {
    return Boolean(action?.bindings) && Object.values(action.bindings).includes('spell');
  }
  // Stopgap: SRD Lite offers these spells on a cast that can't supply an input their cast requires,
  // so the Ruleset refuses every such cast: Ice Knife needs a `targets` list and the one-target cast
  // sends `target`; Guidance needs the skill it helps with (`selected_skill`), which no map cast
  // asks for. They are left to the GM, as the spells the map doesn't offer are, while their
  // offered cast lacks the input; this list goes when the Ruleset offers them on a cast that has it.
  /** @type {Record<string, string[]>} */
  const MAP_CAST_NEEDS = { ice_knife: ['targets'], guidance: ['selected_skill'] };
  /**
   * The spells `entity` can cast from the map, without those whose offered cast can't supply them.
   * @param {JsonRecord | undefined} surface @param {JsonRecord | undefined} entity
   * @returns {JsonRecord[]}
   */
  function mapCastableSpells(surface, entity) {
    if (!Array.isArray(entity?.castable_spells)) return [];
    return entity.castable_spells.filter((/** @type {JsonRecord} */ choice) => {
      const needs = Object.hasOwn(MAP_CAST_NEEDS, choice?.spell) ? MAP_CAST_NEEDS[choice.spell] : [];
      if (!needs.length) return true;
      const route = (surface?.actions || []).find(
        (/** @type {JsonRecord} */ action) => action.id === choice.targeting?.action,
      );
      const supplied = [...Object.keys(route?.bindings || {}), ...Object.keys(route?.params || {})];
      return needs.every((input) => supplied.includes(input));
    });
  }
  /** @param {JsonRecord} surface @param {string | null} actorId @param {JsonRecord} [action] */
  function tacticalCastChoices(surface, actorId, action) {
    const entity = (surface?.data?.entities || []).find((/** @type {JsonRecord} */ item) => item.id === actorId);
    return mapCastableSpells(surface, entity).filter(
      (/** @type {JsonRecord} */ item) => !action || !item.targeting || item.targeting.action === action.id,
    );
  }
  /** @param {JsonRecord} surface */
  function selectedCastAim(surface) {
    const view = state.tacticalViews[surface.id];
    const choice = tacticalCastChoice(surface);
    if (!choice) return null;
    const { actor } = tacticalSelection(surface);
    const aim = tacticalCastChoices(surface, actor).find(
      (/** @type {JsonRecord} */ item) => item.spell === choice.spell,
    )?.targeting;
    if (!aim || aim.action !== view?.previewActionId) return null;
    // Some areas grow with the slot: `sizes` gives the size for each.
    const size = Object.hasOwn(aim.sizes || {}, choice.slot) ? aim.sizes[choice.slot] : aim.size;
    return { ...aim, size };
  }
  /** @param {JsonRecord} surface @param {JsonRecord} selection */
  function castDirection(surface, selection) {
    const actor = surface.data.entities.find((/** @type {JsonRecord} */ item) => item.id === selection.actor);
    if (!actor?.position || !selection.aim_point) return null;
    const x = selection.aim_point[0] - actor.position[0],
      y = selection.aim_point[1] - actor.position[1];
    const length = Math.hypot(x, y);
    return length > 0 && Number.isFinite(length) ? [x / length, y / length] : null;
  }
  // How wide the aimed area is when the chosen point is its middle, in the map's unit. An area aimed in a
  // direction from the caster has no such width.
  /** @param {JsonRecord} surface */
  function castAreaWidth(surface) {
    const aim = selectedCastAim(surface);
    if (!aim?.shape || !(aim.size > 0)) return 0;
    if (['sphere', 'cylinder'].includes(aim.shape)) return aim.size * 2;
    const action = surface.actions.find((/** @type {JsonRecord} */ item) => item.id === aim.action);
    return Object.values(action?.bindings || {}).includes('orientation') ? 0 : aim.size;
  }
  // The overlay describes the intended footprint. Only the saved scene can establish hits and cover.
  /** @param {JsonRecord} surface @param {JsonRecord} selection @param {Dimensions} dimensions */
  function castAreaOverlay(surface, selection, dimensions) {
    const aim = selectedCastAim(surface);
    if (!aim?.shape || !selection.aim_point || !(aim.size > 0)) return '';
    const scale = 32 / dimensions.cellSize;
    const size = aim.size * scale;
    const style =
      'fill="rgba(90, 205, 239, .21)" stroke="#83e4ff" stroke-width="2" stroke-dasharray="6 3" pointer-events="none"';
    // Seen from above, a cylinder's footprint is its circle, and a cube's is its square.
    const width = castAreaWidth(surface) * scale;
    if (width) {
      const x = (selection.aim_point[0] - dimensions.lower[0]) * scale;
      const y = (selection.aim_point[1] - dimensions.lower[1]) * scale;
      return aim.shape === 'sphere' || aim.shape === 'cylinder'
        ? `<circle data-cast-area="${aim.shape}" cx="${x}" cy="${y}" r="${size}" ${style}/>`
        : `<rect data-cast-area="${aim.shape}" x="${x - width / 2}" y="${y - width / 2}" width="${width}" height="${width}" ${style}/>`;
    }
    const dir = castDirection(surface, selection);
    if (!dir || !['cube', 'cone', 'line'].includes(aim.shape)) return '';
    const actor = surface.data.entities.find((/** @type {JsonRecord} */ item) => item.id === selection.actor);
    const body = actor.footprint;
    const edge =
      body?.kind === 'circle'
        ? body.radius
        : body?.half_extents
          ? Math.min(...dir.map((v, i) => (v ? body.half_extents[i] / Math.abs(v) : Infinity)))
          : 0;
    const x = (actor.position[0] + dir[0] * edge - dimensions.lower[0]) * scale;
    const y = (actor.position[1] + dir[1] * edge - dimensions.lower[1]) * scale;
    const angle = (Math.atan2(dir[1], dir[0]) * 180) / Math.PI;
    // A line is as long as its size and 5 feet wide; a cube's side and a cone's far width are its size.
    const half = aim.shape === 'line' ? (5 * scale) / 2 : size / 2;
    const start = aim.shape === 'cone' ? '0,0' : `0,${-half} 0,${half}`;
    return `<polygon data-cast-area="${aim.shape}" transform="translate(${x} ${y}) rotate(${angle})" points="${start} ${size},${half} ${size},${-half}" ${style}/>`;
  }
  /** @param {JsonRecord} surface */
  function tacticalCastChoice(surface) {
    const choice = state.tacticalViews[surface?.id]?.castChoice;
    const actorId = tacticalSelection(surface).actor;
    const listed = tacticalCastChoices(surface, actorId).find(
      (/** @type {JsonRecord} */ item) => item.spell === choice?.spell,
    );
    return listed && listed.slots.includes(choice.slot) ? choice : null;
  }
  /** @param {JsonRecord} surface @param {JsonRecord} view */
  function tacticalPreviewState(surface, view) {
    const actions = tacticalPreviewActions(surface);
    if (!actions.length) return { actions, action: null, check: null };
    const selected =
      actions.find((/** @type {JsonRecord} */ action) => action.id === view.previewActionId) || actions[0];
    view.previewActionId = selected.id;
    return {
      actions,
      action: selected,
      check: state.panelActionChecks.get(panelActionCheckKey(surface, selected)) || null,
    };
  }
  /** @param {JsonRecord} surface @param {JsonRecord | null} check */
  function tacticalCurrentMapPreview(surface, check) {
    const preview = check?.map_preview || null;
    if (!preview || preview.map_revision !== surface.data.map_revision) return null;
    if (surface.data.map.id && preview.map_id !== surface.data.map.id) return null;
    return preview;
  }
  // Explain missing declared map inputs before treating a preview as a failed action.
  /** @param {JsonRecord} surface @param {JsonRecord} action */
  function tacticalSelectionGuidance(surface, action) {
    const bindings = action?.bindings;
    if (!bindings || typeof bindings !== 'object') return null;
    const selection = tacticalActionSelection(surface, action) || {};
    const missing = new Set(
      Object.values(bindings).filter(
        (source) =>
          !['path', 'declared_action'].includes(source) &&
          (selection[source] == null || (source === 'targets' && !selection.targets.length)),
      ),
    );
    if (!missing.size) return null;
    const prompts = [];
    if (missing.has('actor')) {
      // On another creature's turn there is nothing to choose: say whose turn it is.
      const reason = noActorReason(true);
      if (!reason.startsWith('Choose')) return reason;
      prompts.push('Choose an acting character');
    }
    if (missing.has('target')) prompts.push('Select a target');
    if (missing.has('targets')) prompts.push('Choose one or more targets');
    if (missing.has('orientation')) prompts.push('Choose a direction from the caster');
    if (missing.has('zone')) prompts.push('Select a zone');
    if (missing.has('device')) prompts.push('Select a device');
    if (missing.has('spell') || missing.has('slot')) prompts.push('Choose a spell the character can cast');
    if (
      ['destination', 'area'].some((source) => missing.has(source)) ||
      (missing.has('aim_point') && !missing.has('target'))
    )
      prompts.push(surface.renderer === 'coordinate_map' ? 'Select a map point' : 'Select a map cell');
    const instruction = prompts.length ? prompts.join(' and ') : 'Choose the required selections';
    return `${instruction} to preview ${action.label || action.id}.`;
  }
  /** @param {number[]} point @param {Dimensions} dimensions */
  function tacticalWorldPoint(point, dimensions) {
    if (!Array.isArray(point) || point.length !== 3 || !point.every(Number.isFinite)) return null;
    return [
      ((point[0] - dimensions.lower[0]) / dimensions.cellSize) * 32,
      ((point[1] - dimensions.lower[1]) / dimensions.cellSize) * 32,
    ];
  }
  /** @param {JsonRecord | null} mapPreview @param {Dimensions} dimensions */
  function tacticalMapPreviewDetails(mapPreview, dimensions) {
    if (!mapPreview || typeof mapPreview !== 'object') return { svg: '', highlighted: new Set() };
    const highlighted = new Set();
    if (Array.isArray(mapPreview.exposure?.cover_ids)) {
      mapPreview.exposure.cover_ids.forEach((/** @type {string} */ id) => highlighted.add(String(id)));
    }
    const contacts = Array.isArray(mapPreview.ray?.contacts) ? mapPreview.ray.contacts : [];
    contacts.forEach((/** @type {JsonRecord} */ contact) => {
      if (contact && contact.id !== undefined) highlighted.add(String(contact.id));
    });
    const pathPoints = Array.isArray(mapPreview.path?.points)
      ? mapPreview.path.points
          .map((/** @type {number[]} */ point) => tacticalWorldPoint(point, dimensions))
          .filter(Boolean)
      : [];
    const rayOrigin = tacticalWorldPoint(mapPreview.ray?.origin, dimensions);
    const rayDestination = tacticalWorldPoint(mapPreview.ray?.destination, dimensions);
    const contactMarkers = contacts
      .map((/** @type {JsonRecord} */ contact) => tacticalWorldPoint(contact.point, dimensions))
      .filter(Boolean)
      .map(
        (/** @type {number[]} */ point) =>
          `<circle class="tactical-preview-contact" ` + `cx="${point[0]}" cy="${point[1]}" r="4"></circle>`,
      )
      .join('');
    // The filter drops zones without a valid map point.
    const zoneMarkers = /** @type {number[][]} */ (
      (Array.isArray(mapPreview.crossed_zones) ? mapPreview.crossed_zones : [])
        .map((zone) => tacticalWorldPoint(zone.point, dimensions))
        .filter(Boolean)
    )
      .map((point) => `<circle class="tactical-preview-zone" cx="${point[0]}" ` + `cy="${point[1]}" r="3"></circle>`)
      .join('');
    return {
      highlighted,
      svg:
        (pathPoints.length > 1
          ? `<polyline class="tactical-preview-route" points="${pathPoints
              .map((/** @type {number[]} */ point) => `${point[0]},${point[1]}`)
              .join(' ')}"></polyline>`
          : '') +
        (rayOrigin && rayDestination
          ? `<line class="tactical-preview-ray" ` +
            `x1="${rayOrigin[0]}" y1="${rayOrigin[1]}" x2="${rayDestination[0]}" ` +
            `y2="${rayDestination[1]}"></line>`
          : '') +
        contactMarkers +
        zoneMarkers,
    };
  }
  // Explain public visibility and ray contacts without interpreting projectile penetration.
  /** @param {JsonRecord} preview @param {JsonRecord} data */
  function tacticalFiringExplanation(preview, data) {
    const lines = [];
    const publicLabel = (/** @type {string} */ kind, /** @type {string} */ id) => {
      const items = kind === 'geometry' ? data.geometry : kind === 'entity' ? data.entities : [];
      const item = (items || []).find((/** @type {JsonRecord} */ entry) => entry.id === id);
      if (!item) return null;
      if (kind === 'entity') return bodyName(item) || 'Unit';
      return typeof item.display?.label === 'string' && item.display.label.trim()
        ? item.display.label.trim()
        : kind === 'geometry'
          ? 'Barrier'
          : 'Unit';
    };
    const names = (/** @type {string[]} */ labels) =>
      labels.slice(0, 4).join(' → ') + (labels.length > 4 ? ` (+${labels.length - 4} more)` : '');
    const fraction = preview.exposure?.fraction;
    if (Number.isFinite(fraction)) {
      lines.push(
        fraction <= 0
          ? 'Target hidden from this angle.'
          : fraction >= 1
            ? 'Target fully visible from this angle.'
            : 'Target partly visible from this angle.',
      );
      const cover =
        fraction < 1 && Array.isArray(preview.exposure.cover_ids)
          ? preview.exposure.cover_ids.map((/** @type {string} */ id) => publicLabel('geometry', id)).filter(Boolean)
          : [];
      if (cover.length) lines.push(`Obscuring cover: ${names(cover)}.`);
    }
    const contacts = Array.isArray(preview.ray?.contacts)
      ? preview.ray.contacts
          .map((/** @type {JsonRecord} */ contact) => publicLabel(contact.kind, contact.id))
          .filter(Boolean)
      : [];
    if (contacts.length) lines.push(`Firing line meets: ${names(contacts)}.`);
    return lines.map((line) => `<div>${escapeHtml(line)}</div>`).join('');
  }
  // A route's length as the player reads it: whole feet on a map measured in feet, else its cost.
  /** @param {number} cost @param {JsonRecord} data */
  function tacticalRouteText(cost, data) {
    const unit = typeof data?.map?.grid?.unit === 'string' ? data.map.grid.unit : '';
    return unit === 'ft' ? `Route ${Math.round(cost)} ft` : `Route cost ${Number(cost.toFixed(2))}`;
  }
  /** @param {JsonRecord} surface @param {JsonRecord} view */
  function tacticalPreviewMarkup(surface, view) {
    const selected = tacticalPreviewState(surface, view);
    if (!selected.action) return 'No Ruleset map preview is available.';
    const guidance = tacticalSelectionGuidance(surface, selected.action);
    if (guidance) return `<div class="tactical-preview-guidance">${escapeHtml(guidance)}</div>`;
    // While Sylvia is busy the line says so, even where the answer to an earlier check comes in late.
    const gate = panelGateReason();
    if (gate) return `<div class="tactical-preview-guidance">${escapeHtml(gate)}</div>`;
    if (!selected.check || selected.check.pending)
      return `Checking ${escapeHtml(selected.action.label || selected.action.id)} preview…`;
    const preview = selected.check.map_preview;
    // A preview never changes state; the owner rechecks the action when it actually runs. A refused
    // preview shows only its reason: Queue and Commit are off with it.
    const previewOnly = !selected.check.available
      ? ''
      : `<div class="preview-only-note">${
          sequenceModeActive()
            ? 'Preview only. Sylvia checks the rules again when the queue runs.'
            : 'Preview only. Sylvia checks the rules again when you commit.'
        }</div>`;
    const reason = panelPlayerReason(selected.check.reason) || 'This action is unavailable.';
    // With nothing drawn on the map, a refused preview would only repeat the commit strip beside
    // Queue, which says why the action is off; a drawn preview keeps its reason with the drawing.
    const repeated =
      !preview && !selected.check.available && reason === panelActionBlockedReason(surface, selected.action);
    const unavailable = !selected.check.available
      ? `<div class="tactical-preview-unavailable">${escapeHtml(reason)}</div>`
      : '';
    if (!preview)
      return repeated
        ? ''
        : (unavailable ||
            rulesetCardMarkup(selected.check.preview, '') ||
            'Cost preview unavailable. Committing spends the action’s normal resources.') + previewOnly;
    if (
      preview.map_revision !== surface.data.map_revision ||
      (surface.data.map.id && preview.map_id !== surface.data.map.id)
    ) {
      return 'This map preview is out of date. Change the selection to check again.';
    }
    const parts = [];
    if (preview.path) {
      parts.push(
        preview.path.truncated
          ? 'Route search reached its limit'
          : preview.path.found === false
            ? 'No route found'
            : tacticalRouteText(preview.path.cost, surface.data),
      );
    }
    // The firing line's contacts are named below; a bare count says nothing to a player.
    if (preview.exposure && Number.isFinite(preview.exposure.fraction)) {
      parts.push(`Exposed silhouette: ${Math.round(preview.exposure.fraction * 100)}%`);
    }
    if (Array.isArray(preview.crossed_zones) && preview.crossed_zones.length)
      parts.push(`Crosses ${preview.crossed_zones.length} ${preview.crossed_zones.length === 1 ? 'zone' : 'zones'}`);
    const card = rulesetCardMarkup(selected.check.preview, '');
    // The preview area holds two lines, so the drawing is announced only when nothing else is said.
    const facts = parts.map(escapeHtml).join(' · ') || (card ? '' : 'Map preview available.');
    return (
      unavailable +
      (card || '') +
      (facts ? `<div>${facts}</div>` : '') +
      tacticalFiringExplanation(preview, surface.data) +
      `<div>${escapeHtml(preview.notice || '')}</div>` +
      previewOnly
    );
  }
  // Read only the map's public posture and physical height; rulesets own their meaning.
  /** @param {JsonRecord} entity @param {JsonRecord} data */
  function tacticalPostureText(entity, data) {
    if (!entity) return '';
    const stance = typeof entity.display?.stance === 'string' ? entity.display.stance : '';
    const height = Number.isFinite(entity.height)
      ? `${Number(entity.height.toFixed(2))}${data?.map?.grid?.unit ? ` ${data.map.grid.unit}` : ''} high`
      : '';
    return [stance, height].filter(Boolean).join(', ');
  }
  // Map only public display states to fixed visual classes.
  /** @param {JsonRecord} zone */
  function tacticalZoneStateClass(zone) {
    const status = typeof zone?.display?.state === 'string' ? zone.display.state.trim().toLowerCase() : '';
    if (status === 'burning') return ' tactical-zone-burning';
    if (status === 'preview' || status === 'pending preview' || status === 'pending; spell has not resolved')
      return ' tactical-zone-preview';
    return '';
  }
  // Project the admitted public query volume onto XY; no recipient or mechanical queries run here.
  /** @param {JsonRecord} shape @param {Dimensions} dimensions */
  function tacticalZoneDisplayPath(shape, dimensions) {
    const unit = (/** @type {number[]} */ vector) => {
      if (!Array.isArray(vector) || vector.length !== 3 || !vector.every(Number.isFinite)) return null;
      const norm = Math.hypot(...vector);
      return norm > 0 && Number.isFinite(norm) ? vector.map((value) => value / norm) : null;
    };
    const cross = (/** @type {number[]} */ a, /** @type {number[]} */ b) => [
      a[1] * b[2] - a[2] * b[1],
      a[2] * b[0] - a[0] * b[2],
      a[0] * b[1] - a[1] * b[0],
    ];
    const point = (/** @type {number[]} */ value) => tacticalWorldPoint(value, dimensions);
    const pathPoint = (/** @type {number[]} */ value) => `${value[0]},${value[1]}`;
    const positive = (/** @type {number} */ value) => Number.isFinite(value) && value > 0;
    const axis = unit(shape?.direction);
    if (!axis || !positive(shape.length)) return '';
    if (shape.kind === 'prism') {
      const origin = point(shape.origin);
      const reference = unit(shape.up);
      const side = reference && unit(cross(reference, axis));
      const up = side && unit(cross(axis, side));
      if (!origin || !up || !positive(shape.width) || !positive(shape.height)) return '';
      const corners = [];
      for (const length of [0, shape.length]) {
        for (const width of [-shape.width / 2, shape.width / 2]) {
          for (const height of [-shape.height / 2, shape.height / 2]) {
            const corner = point(
              shape.origin.map(
                (/** @type {number} */ value, /** @type {number} */ i) =>
                  value + axis[i] * length + side[i] * width + up[i] * height,
              ),
            );
            if (!corner) return '';
            corners.push(corner);
          }
        }
      }
      const points = corners
        .sort((a, b) => a[0] - b[0] || a[1] - b[1])
        .filter((value, i, rows) => !i || value[0] !== rows[i - 1][0] || value[1] !== rows[i - 1][1]);
      const turn = (/** @type {number[]} */ a, /** @type {number[]} */ b, /** @type {number[]} */ c) =>
        (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
      const half = (/** @type {number[][]} */ rows) => {
        const hull = [];
        for (const value of rows) {
          while (hull.length > 1 && turn(hull[hull.length - 2], hull[hull.length - 1], value) <= 0) hull.pop();
          hull.push(value);
        }
        return hull.slice(0, -1);
      };
      const hull = [...half(points), ...half([...points].reverse())];
      return hull.length > 2 ? `M${hull.map(pathPoint).join(' L')} Z` : '';
    }
    if (shape.kind !== 'cone' || !positive(shape.radius)) return '';
    const apex = point(shape.apex);
    if (!apex) return '';
    const base = point(
      shape.apex.map((/** @type {number} */ value, /** @type {number} */ i) => value + axis[i] * shape.length),
    );
    if (!base) return '';
    const horizontal = Math.hypot(axis[0], axis[1]);
    const u = horizontal ? [axis[0] / horizontal, axis[1] / horizontal] : [1, 0];
    const v = [-u[1], u[0]];
    const radius = (shape.radius * 32) / dimensions.cellSize;
    const minor = radius * Math.abs(axis[2]);
    const distance = (shape.length * horizontal * 32) / dimensions.cellSize;
    const rotate = (Math.atan2(u[1], u[0]) * 180) / Math.PI;
    const at = (/** @type {number} */ x, /** @type {number} */ y) => [
      base[0] + u[0] * x + v[0] * y,
      base[1] + u[1] * x + v[1] * y,
    ];
    if (![radius, minor, distance].every(Number.isFinite)) return '';
    if (minor === 0) {
      return `M${pathPoint(apex)} L${pathPoint(at(0, radius))} L${pathPoint(at(0, -radius))} Z`;
    }
    if (distance <= minor) {
      const right = pathPoint(at(minor, 0));
      const left = pathPoint(at(-minor, 0));
      return `M${right} A${minor},${radius} ${rotate} 1 1 ${left} ` + `A${minor},${radius} ${rotate} 1 1 ${right} Z`;
    }
    const x = -minor * (minor / distance);
    const y = radius * Math.sqrt(Math.max(0, 1 - (minor / distance) ** 2));
    return (
      `M${pathPoint(apex)} L${pathPoint(at(x, y))} ` + `A${minor},${radius} ${rotate} 1 0 ${pathPoint(at(x, -y))} Z`
    );
  }
  // The public links of an entity that end at another token on this map.
  /**
   * @param {JsonRecord} entity @param {JsonRecord[]} entities
   * @returns {{ link: JsonRecord, other: JsonRecord }[]}
   */
  function tacticalEntityLinks(entity, entities) {
    const links = Array.isArray(entity.display?.links) ? entity.display.links : [];
    return links.flatMap((/** @type {JsonRecord} */ link) => {
      const other = link.to !== entity.id && entities.find((item) => item.id === link.to);
      return other && Array.isArray(other.position) ? [{ link, other }] : [];
    });
  }
  // Draw each link as a line between the two tokens' centres, under the tokens and pass-through.
  /** @param {JsonRecord} data @param {Dimensions} dimensions */
  function tacticalLinkMarkup(data, dimensions) {
    /** @type {JsonRecord[]} */
    const entities = Array.isArray(data.entities) ? data.entities : [];
    /** @param {number[]} position @param {number} axis */
    const at = (position, axis) => (((position[axis] - dimensions.lower[axis]) / dimensions.cellSize) * 32).toFixed(1);
    const lines = entities.flatMap((entity) =>
      Array.isArray(entity.position)
        ? tacticalEntityLinks(entity, entities).map(
            ({ link, other }) =>
              `<line class="tactical-link" data-link-from="${escapeHtml(entity.id)}" ` +
              `data-link-to="${escapeHtml(other.id)}" data-link-kind="${escapeHtml(link.kind)}"` +
              (typeof link.state === 'string' ? ` data-link-state="${escapeHtml(link.state)}"` : '') +
              ` x1="${at(entity.position, 0)}" y1="${at(entity.position, 1)}" ` +
              `x2="${at(other.position, 0)}" y2="${at(other.position, 1)}"></line>`,
          )
        : [],
    );
    return lines.length
      ? `<svg class="tactical-map-preview-overlay tactical-link-overlay" data-tactical-links ` +
          `viewBox="0 0 ${dimensions.width * 32} ${dimensions.height * 32}" aria-hidden="true">${lines.join('')}</svg>`
      : '';
  }
  // Draw declared display geometry in the map's coordinate frame, clipped and pass-through.
  /** @param {JsonRecord} zone @param {Dimensions} dimensions */
  function tacticalZoneDisplayMarkup(zone, dimensions) {
    const path = tacticalZoneDisplayPath(zone?.display?.display_geometry, dimensions);
    if (!path) return '';
    const stateClass = tacticalZoneStateClass(zone);
    const color = stateClass.includes('preview') ? '#a69bea' : stateClass.includes('burning') ? '#ed9d45' : '#66cc99';
    const label = [zone.display.label, zone.display.state].filter(Boolean).join(' · ');
    return (
      `<svg class="tactical-map-preview-overlay tactical-zone-display-overlay" ` +
      `viewBox="0 0 ${dimensions.width * 32} ${dimensions.height * 32}" role="img" ` +
      `aria-label="${escapeHtml(label)}" style="z-index:3;overflow:hidden;pointer-events:none">` +
      `<path class="tactical-zone-exact${stateClass}" d="${path}" fill="${color}" ` +
      `fill-opacity="0.13" stroke="${color}" stroke-width="2" ` +
      `stroke-dasharray="5 4" vector-effect="non-scaling-stroke"></path></svg>`
    );
  }
  // Describe public map zones once per presentation, keeping cell overlays pass-through.
  /** @param {JsonRecord[] | undefined} zones */
  function tacticalZoneLegend(zones) {
    const entries = new Map();
    (Array.isArray(zones) ? zones : []).forEach((zone) => {
      if (!zone.shape || !['box', 'cylinder'].includes(zone.shape.kind)) return;
      const display = zone.display;
      if (!display || typeof display.label !== 'string' || !display.label.trim()) return;
      const details = [display.state, display.height_label].filter(
        (value) => typeof value === 'string' && value.trim(),
      );
      const key = JSON.stringify([display.label, ...details]);
      entries.set(
        key,
        `<li class="tactical-zone-key${tacticalZoneStateClass(zone)}">` +
          `<strong>${escapeHtml(display.label)}</strong>` +
          (details.length ? `<span>${details.map(escapeHtml).join(' · ')}</span>` : '') +
          '</li>',
      );
    });
    return entries.size
      ? '<div class="tactical-zone-legend" aria-label="Map effects">' +
          '<span>Map effects</span><ul>' +
          Array.from(entries.values()).join('') +
          '</ul></div>'
      : '';
  }
  /** @param {JsonRecord} surface */
  function tacticalFocusKey(surface) {
    return surface
      ? JSON.stringify([state.activeCampaignId, state.activeSessionId, surface.id, surface.data?.map?.id || surface.id])
      : null;
  }
  /** @param {JsonRecord} view @param {JsonRecord} selection @param {JsonRecord} surface @param {Dimensions} dimensions */
  function tacticalEntryCell(view, selection, surface, dimensions) {
    const inside = (/** @type {unknown} */ cell) =>
      Array.isArray(cell) &&
      Number.isInteger(cell[0]) &&
      Number.isInteger(cell[1]) &&
      cell[0] >= 0 &&
      cell[1] >= 0 &&
      cell[0] < dimensions.width &&
      cell[1] < dimensions.height;
    if (inside(view.focusCell)) return view.focusCell;
    // Leaving a campaign resets map views; the remembered cell returns with the same campaign and session.
    // Without a surface the key is null, which reads the never-set "null" entry.
    const remembered = state.tacticalFocusCells[/** @type {string} */ (tacticalFocusKey(surface))];
    if (inside(remembered)) return remembered;
    if (inside(selection.destination)) return selection.destination;
    const actor = surface?.data?.entities?.find((/** @type {JsonRecord} */ item) => item.id === selection.actor);
    const cell = Array.isArray(actor?.position)
      ? [
          Math.floor((actor.position[0] - dimensions.lower[0]) / dimensions.cellSize),
          Math.floor((actor.position[1] - dimensions.lower[1]) / dimensions.cellSize),
        ]
      : null;
    return inside(cell) ? cell : [0, 0];
  }
  /** @param {JsonRecord} data @param {string} surfaceId */
  function renderTacticalGridPanel(data, surfaceId) {
    if (typeof data?.unavailable_reason === 'string') {
      return `<div class="panel-empty" role="status">${escapeHtml(data.unavailable_reason)}</div>`;
    }
    const continuous =
      state.panelProjection?.surfaces.find((/** @type {JsonRecord} */ item) => item.id === surfaceId)?.renderer ===
      'coordinate_map';
    const dimensions = tacticalDimensions(data, continuous);
    if (!dimensions) return '<div class="panel-empty">Tactical map is unavailable or too large.</div>';
    const surface =
      state.panelProjection &&
      state.panelProjection.surfaces.find((/** @type {JsonRecord} */ entry) => entry.id === surfaceId);
    const selection = surface ? tacticalSelection(surface) : { map_revision: data.map_revision };
    const view = state.tacticalViews[surfaceId] || {
      zoom: 1,
      scrollLeft: 0,
      scrollTop: 0,
      coverInfo: false,
      selectedGeometry: null,
      initialFocus: true,
    };
    state.tacticalViews[surfaceId] = view;
    view.zoom = Number.isFinite(view.zoom) ? Math.max(0.5, Math.min(2, view.zoom)) : 1;
    const previewState = surface
      ? tacticalPreviewState(surface, view)
      : {
          actions: [],
          action: null,
          check: null,
        };
    const currentMapPreview = surface ? tacticalCurrentMapPreview(surface, previewState.check) : null;
    const previewDetails = tacticalMapPreviewDetails(currentMapPreview, dimensions);
    const cells = [];
    const entry = continuous ? null : tacticalEntryCell(view, selection, surface, dimensions);
    for (let y = 0; !continuous && y < dimensions.height; y += 1) {
      for (let x = 0; x < dimensions.width; x += 1) {
        const selected =
          Array.isArray(selection.destination) && selection.destination[0] === x && selection.destination[1] === y;
        cells.push(
          `<button type="button" class="tactical-cell${selected ? ' selected' : ''}" ` +
            `tabindex="${entry[0] === x && entry[1] === y ? 0 : -1}" ` +
            `data-tactical-cell="${x},${y}" data-cell-x="${x}" data-cell-y="${y}" ` +
            `aria-label="Cell ${x + 1}, ${y + 1}" aria-pressed="${selected}"></button>`,
        );
      }
    }
    const terrain = Array.isArray(data.terrain)
      ? data.terrain
          .map((item) => {
            const cell = item.cell;
            return (
              `<span class="tactical-terrain" aria-hidden="true" style="left:${cell[0] * 32}px;` +
              `top:${cell[1] * 32}px" title="Terrain cost ${escapeHtml(item.cost)}"></span>`
            );
          })
          .join('')
      : '';
    const geometry = Array.isArray(data.geometry)
      ? data.geometry
          .map((item) => {
            if (!item.active || !item.volume || item.volume.kind !== 'box') return '';
            const kind = String((item.display && item.display.kind) || 'barrier')
              .toLowerCase()
              .replace(/[^a-z0-9_-]/g, '');
            const info = tacticalGeometryInfo(item, data);
            const selected = view.selectedGeometry === item.id;
            const heightDescription = info.authoredHeight
              ? `${info.authoredHeight}, ${info.heightText} high`
              : `${info.heightText} high`;
            const occupiedCells =
              !continuous && info.occupiesCells
                ? `<span class="tactical-occupied-cells" aria-hidden="true" ` +
                  `style="${tacticalOccupiedCellsStyle(item.volume, dimensions)}"></span>`
                : '';
            const previewHighlight = previewDetails.highlighted.has(String(item.id));
            return (
              occupiedCells +
              `<button type="button" class="tactical-geometry tactical-${escapeHtml(kind)} ` +
              `${info.occupiesCells ? 'occupies-cells' : 'edge-barrier'}${selected ? ' selected' : ''}` +
              `${previewHighlight ? ' preview-highlight' : ''}" ` +
              `aria-label="${escapeHtml(info.label)}, ${escapeHtml(heightDescription)}, ` +
              `${info.occupiesCells ? 'occupies grid cells' : 'physical edge barrier'}" ` +
              `aria-pressed="${selected}" title="${escapeHtml(info.label)} · ` +
              `${escapeHtml(heightDescription)}" ` +
              `data-tactical-geometry="${escapeHtml(item.id)}" ` +
              `style="${tacticalBoxStyle(item.volume, dimensions)}">` +
              (!continuous && !info.occupiesCells
                ? `<span class="tactical-edge-line" aria-hidden="true" style="${tacticalEdgeLineStyle(item, dimensions)}"></span>`
                : '') +
              `<span class="tactical-height-indicator" aria-hidden="true">${escapeHtml(info.shortHeight)}</span>` +
              // A block big enough to hold its name says what it is without the Cover info toggle.
              ([0, 1].every((axis) => item.volume.max[axis] - item.volume.min[axis] >= 2 * dimensions.cellSize)
                ? `<span class="tactical-geometry-name" aria-hidden="true">${escapeHtml(
                    panelIdentifierLabel(info.label).replace(/^[a-z]/, (/** @type {string} */ letter) =>
                      letter.toUpperCase(),
                    ),
                  )}</span>`
                : '') +
              `<span class="tactical-cover-label" aria-hidden="true">${escapeHtml(info.label)} · ` +
              `${escapeHtml(info.authoredHeight || info.heightText)}</span></button>`
            );
          })
          .join('')
      : '';
    const zones = Array.isArray(data.zones)
      ? data.zones
          .map((item) => {
            if (!item.shape) return '';
            if (continuous && item.display?.display_geometry) {
              const exact = tacticalZoneDisplayMarkup(item, dimensions);
              if (exact) return exact;
            }
            if (item.shape.kind === 'cylinder' && continuous) {
              const shape = item.shape;
              const box = {
                min: [shape.center[0] - shape.radius, shape.center[1] - shape.radius],
                max: [shape.center[0] + shape.radius, shape.center[1] + shape.radius],
              };
              return (
                `<span class="tactical-zone coordinate-round${tacticalZoneStateClass(item)}" ` +
                `aria-label="${escapeHtml([item.display.label, item.display.state].filter(Boolean).join(' · '))}" ` +
                `title="${escapeHtml(item.display.label)} · ${escapeHtml(item.display.state || '')} · height ${escapeHtml(shape.height)}" ` +
                `style="${tacticalBoxStyle(box, dimensions)}"></span>`
              );
            }
            if (item.shape.kind !== 'box') return '';
            return (
              `<span class="tactical-zone${tacticalZoneStateClass(item)}" ` +
              `aria-label="${escapeHtml([item.display.label, item.display.state].filter(Boolean).join(' · '))}" ` +
              `style="${tacticalBoxStyle(item.shape, dimensions)}"></span>`
            );
          })
          .join('')
      : '';
    const objectives = Array.isArray(data.objectives)
      ? data.objectives
          .map(
            (item) =>
              `<span class="tactical-objective" title="${escapeHtml(item.label)}" ` +
              `style="${tacticalPositionStyle(item.position, dimensions, 0.5)}">◆</span>`,
          )
          .join('')
      : '';
    const aim = selectedCastAim(surface);
    const limit = aim?.limits?.[view.castChoice?.slot];
    const chosenTargets = limit ? selection.targets || [] : [];
    const nameSlots =
      continuous && Array.isArray(data.entities) ? tacticalNameSlots(data.entities, dimensions) : new Map();
    const spots = continuous && Array.isArray(data.entities) ? sharedSpots(data.entities, dimensions) : new Map();
    const entities = Array.isArray(data.entities)
      ? data.entities
          .map((item) => {
            const defeated = creatureDefeated(item.id);
            const down = creatureDownText(item.id);
            const nameSlot = nameSlots.get(item.id);
            const actor = selection.actor === item.id;
            const target = limit ? chosenTargets.includes(item.id) : selection.target === item.id;
            const crossFocused =
              state.crossSurfaceFocus &&
              state.crossSurfaceFocus.surfaceId === surfaceId &&
              state.crossSurfaceFocus.entityId === item.id;
            const label = bodyName(item);
            const space = item.occupied_space;
            const linked = tacticalEntityLinks(item, data.entities)
              .map(
                ({ link, other }) =>
                  `${link.kind} with ${other.display?.label || other.id}${link.state ? ` (${link.state})` : ''}`,
              )
              .join(', ');
            const posture = [
              defeated ? 'dead' : down,
              tacticalPostureText(item, data),
              linked,
              continuous ? `at ${item.position.join(', ')} ${data.map.grid.unit}` : '',
              continuous && space
                ? space.status === 'declared'
                  ? `Occupied space ${space.diameter} ${data.map.grid.unit} diameter`
                  : space.reason
                : '',
            ]
              .filter(Boolean)
              .join('; ');
            return (
              `<button type="button" class="tactical-entity${actor ? ' actor' : ''}` +
              `${target ? ' target' : ''}${crossFocused ? ' cross-focused' : ''}" ` +
              `data-tactical-entity="${escapeHtml(item.id)}" data-portrait-actor="${escapeHtml(item.id)}" data-tone="${entityTone(item.id, item.display)}" ` +
              `data-token-kind="${escapeHtml(item.display?.kind || 'unit')}" ` +
              (defeated ? 'data-defeated="" ' : '') +
              (down ? 'data-down="" ' : '') +
              (nameSlot && nameSlot.slot !== 'below' ? `data-name-slot="${nameSlot.slot}" ` : '') +
              (continuous ? `data-space-state="${space?.status || 'physical'}" ` : '') +
              `aria-label="${escapeHtml(label)}${posture ? `, ${escapeHtml(posture)}` : ''}" ` +
              `title="${escapeHtml(label)}${posture ? `, ${escapeHtml(posture)}` : ''}" ` +
              `aria-pressed="${actor || target}" style="${tacticalPositionStyle(
                item.position,
                dimensions,
                continuous ? null : undefined,
              )}${continuous ? coordinateBodyStyle(item, dimensions, view.zoom, spots.get(item.id)) : ''}">${mapTokenDecorations(surface, item)}<span class="map-token-label" aria-hidden="true">${escapeHtml(actorInitials(label))}</span>` +
              `<span class="map-name-label" aria-hidden="true"${nameSlot?.width ? ` style="--name-room:${nameSlot.width}px"` : ''}>` +
              `${escapeHtml(label)}</span>` +
              (continuous && space?.status === 'unavailable'
                ? '<span class="coordinate-space-warning" aria-hidden="true">Space unknown</span>'
                : '') +
              (continuous && item.position[2] !== 0
                ? `<span class="coordinate-height-label" aria-hidden="true">` +
                  `${escapeHtml(item.position[2])} ${escapeHtml(data.map.grid.unit)}</span>`
                : '') +
              '</button>'
            );
          })
          .join('')
      : '';
    const entityLabel = (/** @type {string} */ id) =>
      bodyName(data.entities.find((/** @type {JsonRecord} */ entity) => entity.id === id)) || id;
    const selectedEntityLabel = (/** @type {string} */ id) => {
      const entity = data.entities.find((/** @type {JsonRecord} */ item) => item.id === id);
      const posture = [
        tacticalPostureText(entity, data),
        continuous && entity ? `at ${entity.position.join(', ')} ${data.map.grid.unit}` : '',
      ]
        .filter(Boolean)
        .join('; ');
      return `${bodyName(entity) || id}${posture ? ` (${posture})` : ''}`;
    };
    const actorOptions = data.entities.filter((/** @type {JsonRecord} */ entity) =>
      tacticalControlsActor(surface, entity.id),
    );
    const usesZone = Object.values(previewState.action?.bindings || {}).includes('zone');
    const zonePicker = usesZone
      ? `<label>Zone <select data-tactical-zone aria-label="Prepared fire zone">` +
        `<option value="">Select zone</option>` +
        (data.zones || [])
          .map(
            (/** @type {JsonRecord} */ zone) =>
              `<option value="${escapeHtml(zone.id)}" ${zone.id === selection.zone ? 'selected' : ''}>` +
              `${escapeHtml(zone.display?.label || zone.id)}</option>`,
          )
          .join('') +
        `</select></label>`
      : '';
    const usesDevice = Object.values(previewState.action?.bindings || {}).includes('device');
    const devicePicker = usesDevice
      ? `<label>Device <select data-tactical-device aria-label="Action device">` +
        `<option value="">Select device</option>` +
        data.entities
          .map(
            (/** @type {JsonRecord} */ entity) =>
              `<option value="${escapeHtml(entity.id)}" ${entity.id === selection.device ? 'selected' : ''}>` +
              `${escapeHtml(entityLabel(entity.id))}</option>`,
          )
          .join('') +
        `</select></label>`
      : '';
    const selectedGeometry =
      Array.isArray(data.geometry) &&
      data.geometry.find(
        (item) => item.active && item.id === view.selectedGeometry && item.volume && item.volume.kind === 'box',
      );
    const geometryInspection = selectedGeometry
      ? (() => {
          const info = tacticalGeometryInfo(selectedGeometry, data);
          return (
            `<div class="tactical-geometry-inspection" aria-live="polite">` +
            `<strong>${escapeHtml(info.label)}</strong><span>Height: ${escapeHtml(info.heightText)}` +
            `${info.authoredHeight ? ` (${escapeHtml(info.authoredHeight)})` : ''}</span>` +
            `<span>Footprint: ${escapeHtml(info.footprintSize)}</span>` +
            `<span>Material: ${escapeHtml(info.material)}</span>` +
            `<span>${escapeHtml(continuous ? 'Physical bounds shown on the map' : info.footprint)}</span>` +
            `<span>Movement: ${escapeHtml(info.movement)} · Visibility: ` +
            `${escapeHtml(info.visibility)}</span></div>`
          );
        })()
      : `<div class="tactical-geometry-inspection" aria-live="polite">` +
        `Select map geometry to inspect its physical height${continuous ? '' : ' and grid occupancy'}.</div>`;
    const selectedText = selection.target ? `Target: ${selectedEntityLabel(selection.target)}` : '';
    const networkReturns = Array.isArray(data.entities)
      ? data.entities
          .flatMap((entity) =>
            Array.isArray(entity.network_bindings)
              ? entity.network_bindings.map(
                  (/** @type {JsonRecord} */ binding) =>
                    `<button type="button" class="btn btn-secondary btn-sm network-return" ` +
                    `data-network-return-surface="${escapeHtml(binding.surface_id)}" ` +
                    `data-network-return-node="${escapeHtml(binding.node_id)}" ` +
                    `aria-label="Open linked network node for ${escapeHtml(bodyName(entity))}">` +
                    `Network: ${escapeHtml(bodyName(entity))}</button>`,
                )
              : [],
          )
          .join('')
      : '';
    const secondaryChoices =
      `<label>Acting character <select data-tactical-actor aria-label="Choose acting character" ` +
      `${actorOptions.length ? '' : 'disabled'}><option value="">Choose character</option>` +
      actorOptions
        .map(
          (/** @type {JsonRecord} */ entity) =>
            `<option value="${escapeHtml(entity.id)}" ` +
            `${entity.id === selection.actor ? 'selected' : ''}>${escapeHtml(entityLabel(entity.id))}</option>`,
        )
        .join('') +
      `</select></label><label>Target <select data-tactical-target aria-label="Choose target">` +
      `<option value="">Choose target</option>` +
      data.entities
        .map(
          (/** @type {JsonRecord} */ entity) =>
            `<option value="${escapeHtml(entity.id)}" ${entity.id === selection.target ? 'selected' : ''}>` +
            `${escapeHtml(entityLabel(entity.id))}</option>`,
        )
        .join('') +
      '</select></label>';

    const turnStrip = surface ? selectedMapActorMarkup(surface, selection) : '';
    return (
      (turnStrip.includes('<!--map-turn-end-->')
        ? turnStrip.replace('<span class="map-turn-label">', mapStatusMarkup() + '<span class="map-turn-label">')
        : turnStrip + mapStatusMarkup()) +
      `<div class="tactical-toolbar" role="toolbar" aria-label="Tactical map controls">` +
      `<span class="map-zoom-controls"><button type="button" class="btn btn-secondary btn-sm" data-tactical-zoom="out" ` +
      `aria-label="Zoom out">−</button><span class="map-zoom-level" aria-label="Map zoom">${Math.round(view.zoom * 100)}%</span>` +
      `<button type="button" class="btn btn-secondary btn-sm" data-tactical-zoom="in" ` +
      `aria-label="Zoom in">+</button></span>` +
      `<button type="button" class="btn btn-secondary btn-sm" data-tactical-center ` +
      `${selection.actor ? '' : 'disabled'} aria-label="Focus on ${escapeHtml(selection.actor ? entityLabel(selection.actor) : 'selected character')}">Focus</button>` +
      `<button type="button" class="btn btn-secondary btn-sm" data-tactical-cover-info ` +
      `aria-pressed="${Boolean(view.coverInfo)}">Cover info</button>` +
      `<button type="button" class="btn btn-secondary btn-sm map-offview" data-map-offview aria-expanded="${Boolean(view.overview)}" hidden></button>` +
      (continuous ? '' : shotControlsMarkup()) +
      '<!--map-tools-->' +
      '</div>' +
      (usesZone || usesDevice ? `<div class="map-action-inputs">${zonePicker}${devicePicker}</div>` : '') +
      (limit
        ? `<div class="tactical-selection-summary" aria-live="polite">Targets · ${chosenTargets.length} of ${limit} · ${escapeHtml(chosenTargets.map(entityLabel).join(', ') || 'Choose creatures on the map')}. Select again to remove.</div>`
        : aim?.shape
          ? `<div class="tactical-selection-summary" aria-live="polite">${escapeHtml(castAreaWidth(surface) ? 'Choose a center' : 'Choose a direction')} · ${escapeHtml(aim.size)} ${escapeHtml(data.map.grid.unit)} ${escapeHtml(aim.shape)} preview</div>`
          : selectedText
            ? `<div class="tactical-selection-summary" aria-live="polite">${escapeHtml('Target: ' + entityLabel(selection.target))}</div>`
            : '') +
      `<div class="map-stage">${mapLegendMarkup(data, continuous)}${tacticalOverviewMarkup(data, dimensions)}<div class="tactical-scroll" tabindex="0" ` +
      `aria-label="${continuous ? 'Coordinate map; click to select a point, drag to pan' : 'Tactical grid; drag to pan, arrow keys move cell focus'}">` +
      `<div class="tactical-world${continuous ? ' coordinate-world' : ''}${view.coverInfo ? ' show-cover-info' : ''}" ` +
      `style="width:${dimensions.width * 32}px;` +
      `height:${dimensions.height * 32}px;--tactical-zoom:${view.zoom}">` +
      cells.join('') +
      terrain +
      zones +
      geometry +
      objectives +
      tacticalLinkMarkup(data, dimensions) +
      entities +
      (Array.isArray(data.entities) ? tacticalBodyMarks(data.entities, dimensions, continuous, spots) : '') +
      (continuous && Array.isArray(selection.aim_point)
        ? `<span class="coordinate-point-marker" ` +
          `style="${tacticalPositionStyle(selection.aim_point, dimensions, 0.35)}" aria-hidden="true">+</span>`
        : '') +
      `<svg class="tactical-map-preview-overlay" ` +
      `viewBox="0 0 ${dimensions.width * 32} ${dimensions.height * 32}" ` +
      `aria-hidden="true">${continuous ? castAreaOverlay(surface, selection, dimensions) : ''}` +
      `<g data-tactical-map-preview-overlay>${previewDetails.svg}</g></svg>` +
      `<svg class="tactical-shot-overlay" data-shot-overlay ` +
      `viewBox="0 0 ${dimensions.width * 32} ${dimensions.height * 32}" ` +
      `aria-hidden="true"></svg></div></div></div>` +
      (continuous && !previewState.actions.length
        ? ''
        : `<div class="tactical-preview${previewState.action && selection.actor ? ' has-action' : ''}" data-tactical-preview aria-live="polite">` +
          (surface ? tacticalPreviewMarkup(surface, view) : 'No Ruleset map preview is available.') +
          `</div>`)
    ).replace(
      '<!--map-tools-->',
      `<details class="map-detail-controls map-choice-fallback"><summary>Map tools</summary><div class="map-detail-body"><span class="map-revision">Saved map revision ${escapeHtml(data.map_revision)}</span>${secondaryChoices}` +
        (continuous ? coordinatePointControls(data, selection) : '') +
        geometryInspection +
        tacticalZoneLegend(data.zones) +
        (networkReturns ? `<div class="network-return-list">${networkReturns}</div>` : '') +
        '</div></details>',
    );
  }
  // The marks of the dead and the downed lie over every figure's name, so a crowd doesn't hide them. A mark goes
  // with its figure as it is drawn, on the outer side of one drawn beside another. Only where somebody else's
  // living figure still lies over its own does it go beneath: that one would seem to be dead.
  /**
   * @param {JsonRecord[]} entities @param {Dimensions} dimensions @param {boolean} continuous
   * @param {ReturnType<typeof sharedSpots>} spots
   */
  function tacticalBodyMarks(entities, dimensions, continuous, spots) {
    const bodies = entities.map((item) => {
      const spot = spots.get(item.id);
      const [right, below] = spot?.shift || [0, 0];
      return {
        id: item.id,
        dead: creatureDefeated(item.id),
        over: Boolean(spot?.over),
        x: ((item.position[0] - dimensions.lower[0]) / dimensions.cellSize) * 32 + right,
        y: ((item.position[1] - dimensions.lower[1]) / dimensions.cellSize) * 32 + below,
        side: [right < 0 ? -1 : 1, below < 0 ? -1 : 1],
        half: (continuous ? tacticalBodyHalf(item, dimensions) : 0.36 * 32) * (spot?.scale || 1),
      };
    });
    return bodies
      .filter((body) => body.dead || creatureDownText(body.id))
      .map((body) => {
        const [x, y] = [body.x + body.side[0] * body.half * 0.9, body.y + body.side[1] * body.half * 0.66];
        const beneath =
          !body.over &&
          bodies.some(
            (other) =>
              other !== body &&
              !other.dead &&
              // A much smaller figure over this one leaves its corner in view.
              other.half * 1.5 > body.half &&
              Math.hypot(other.x - body.x, other.y - body.y) < Math.max(other.half, body.half),
          );
        const kind = body.dead ? 'dead' : 'down';
        return (
          `<svg class="map-body-mark${beneath ? ' beneath' : ''}" data-body-mark="${kind}" ` +
          `data-mark-of="${escapeHtml(body.id)}" viewBox="0 0 16 16" aria-hidden="true" ` +
          `style="left:${x}px;top:${y}px;--mark-size:${(body.half * 2) / 3}px">${BODY_MARKS[kind]}</svg>`
        );
      })
      .join('');
  }
  // Half a figure's height on the map, in world pixels.
  /** @param {JsonRecord} item @param {Dimensions} dimensions @returns {number} */
  function tacticalBodyHalf(item, dimensions) {
    const scale = 32 / dimensions.cellSize;
    if (item.occupied_space?.status === 'declared') return (item.occupied_space.diameter * scale) / 2;
    if (item.footprint?.kind === 'circle') return item.footprint.radius * scale;
    return Array.isArray(item.footprint?.half_extents) ? item.footprint.half_extents[1] * scale : 9;
  }
  // Occupied space uses the owner's declared diameter; physical clearance remains separate.
  /**
   * @param {JsonRecord} entity @param {Dimensions} dimensions @param {number} [zoom]
   * @param {{ shift?: number[], scale?: number, reach?: number, over?: boolean } | null} [spot]
   */
  function coordinateBodyStyle(entity, dimensions, zoom = 1, spot = null) {
    const [width, depth] = coordinateBodySize(entity, dimensions).map((side) => side * (spot?.scale || 1));
    const round = entity.occupied_space || entity.footprint.kind === 'circle';
    const [x, y] = spot?.shift || [0, 0];
    const place = x || y ? `translate(calc(-50% + ${x}px), calc(-50% + ${y}px))` : 'translate(-50%, -50%)';
    return (
      `;width:${width}px;height:${depth}px;border-radius:${round ? '50%' : '3px'};transform:${place}` +
      `;--coordinate-hit-size:${Math.min(28 / zoom, spot?.reach || Infinity)}px${spot?.over ? ';z-index:9' : ''}`
    );
  }
  /** @param {JsonRecord} entity @param {Dimensions} dimensions @returns {[number, number]} */
  function coordinateBodySize(entity, dimensions) {
    const scale = 32 / dimensions.cellSize;
    const space = entity.occupied_space;
    if (space) return space.status === 'declared' ? [space.diameter * scale, space.diameter * scale] : [18, 18];
    const footprint = entity.footprint;
    if (footprint.kind === 'circle') return [footprint.radius * 2 * scale, footprint.radius * 2 * scale];
    return [footprint.half_extents[0] * 2 * scale, footprint.half_extents[1] * 2 * scale];
  }
  /**
   * How to draw the figures that stand on one spot, so that each can be seen and picked: those of about
   * one size smaller and side by side, and a small one over a much larger one. Only the drawing moves:
   * every distance, line and label still goes by the saved place. A figure alone on its spot has no entry.
   * @param {JsonRecord[]} entities @param {Dimensions} dimensions
   * @returns {Map<string, { shift?: number[], scale?: number, reach?: number, over?: boolean }>}
   */
  function sharedSpots(entities, dimensions) {
    const spots = new Map();
    const bodies = entities
      .filter((item) => Array.isArray(item.position) && item.position.slice(0, 2).every(Number.isFinite))
      .map((item) => ({
        id: item.id,
        size: Math.min(...coordinateBodySize(item, dimensions)),
        x: (item.position[0] * 32) / dimensions.cellSize,
        y: (item.position[1] * 32) / dimensions.cellSize,
        down: Number(creatureDefeated(item.id)),
      }))
      // The larger first; among equals a defeated one last, so the living keep their place in a group.
      .sort((a, b) => b.size - a.size || a.down - b.down);
    /** @type {(typeof bodies)[]} */
    const groups = [];
    for (const body of bodies) {
      const away = (/** @type {(typeof bodies)[0]} */ other) => Math.hypot(body.x - other.x, body.y - other.y);
      const group = groups.find(([first]) => first.size < body.size * 1.5 && away(first) < body.size * 0.4);
      if (group) group.push(body);
      else groups.push([body]);
      if (bodies.some((other) => other.size >= body.size * 1.5 && away(other) < other.size / 2))
        spots.set(body.id, { over: true });
    }
    for (const group of groups.filter((all) => all.length > 1)) {
      const size = group[0].size;
      const out = size * 0.4;
      // Neighbours about the middle are this far apart, so no figure's place to press covers another's.
      const reach = 2 * out * Math.sin(Math.PI / group.length);
      group.forEach((body, index) => {
        const angle = Math.PI / 4 + (index * 2 * Math.PI) / group.length;
        const shift = [Math.cos(angle), Math.sin(angle)].map((part) => Math.round(part * out * 100) / 100);
        spots.set(body.id, { ...spots.get(body.id), shift, scale: 0.6, reach: Math.max(reach, size * 0.6) });
      });
    }
    return spots;
  }
  /**
   * The point a click on open ground chooses: the place clicked, to a tenth of a foot, which is finer than
   * the mouse. For a move, the creature stays whole on the map, and a place that reads as the last foot it
   * has left is that foot: "30 ft" is never refused with 30 ft to move.
   * @param {JsonRecord} surface @param {JsonRecord} view @param {Dimensions} dimensions @param {number[]} clicked
   */
  function tacticalGroundPoint(surface, view, dimensions, clicked) {
    const { actor: chosen } = tacticalSelection(surface);
    const actor = surface.data.entities.find((/** @type {JsonRecord} */ item) => item.id === chosen);
    const moving = mapActionGroup(tacticalPreviewState(surface, view).action || {}) === 'move';
    const body = moving && actor?.footprint;
    const half = body?.half_extents || (body?.radius ? [body.radius, body.radius] : [0, 0]);
    const tenths = dimensions.cellSize / 50;
    /** @param {number[]} point @param {(value: number, axis: number) => number} round */
    const placed = (point, round) =>
      point.map((value, axis) => {
        if (axis === 2) return value;
        const [least, most] = [dimensions.lower[axis] + half[axis], dimensions.upper[axis] - half[axis]];
        const near = Number((round(value / tenths, axis) * tenths).toFixed(4)) + 0;
        return least > most ? near : Math.max(least, Math.min(most, near));
      });
    const point = placed(clicked, Math.round);
    const fight = state.panelProjection?.surfaces?.find(
      (/** @type {JsonRecord} */ item) => item.renderer === 'encounter',
    );
    const left = moving ? movementLeft(fight?.data?.combat) : undefined;
    if (left === undefined || !actor?.position) return point;
    const way = [point[0] - actor.position[0], point[1] - actor.position[1]];
    const far = Math.hypot(way[0], way[1]);
    if (far <= left || far - left >= 0.5) return point;
    // Rounded towards the creature, so that rounding never adds a tenth to the way.
    return placed(
      [actor.position[0] + (way[0] * left) / far, actor.position[1] + (way[1] * left) / far, point[2]],
      (value, axis) => (way[axis] > 0 ? Math.floor(value + 1e-6) : Math.ceil(value - 1e-6)),
    );
  }
  // Coordinate fields provide precise and keyboard-accessible 3D intent without grid snapping.
  /** @param {JsonRecord} data @param {JsonRecord} selection */
  function coordinatePointControls(data, selection) {
    const actor = data.entities.find((/** @type {JsonRecord} */ item) => item.id === selection.actor);
    const point = selection.aim_point || actor?.position || data.map.bounds.min;
    return (
      `<fieldset class="coordinate-point-controls"><legend>Selected point (${escapeHtml(data.map.grid.unit)})</legend>` +
      ['X', 'Y', 'Height']
        .map(
          (label, index) =>
            `<label>${label}<input type="number" step="any" ` +
            `data-coordinate-axis="${index}" aria-label="Map point ${label}" ` +
            `min="${data.map.bounds.min[index]}" max="${data.map.bounds.max[index]}" ` +
            `value="${escapeHtml(point[index])}"></label>`,
        )
        .join('') +
      '</fieldset>'
    );
  }
  /** @param {JsonRecord} surface @param {JsonRecord} patch */
  function updateTacticalSelection(surface, patch) {
    const selection = tacticalSelection(surface);
    Object.assign(selection, patch);
    gamePanels().choose(surface.id, patch);
  }
  // Use the visible body's center for ordinary targeting; a later cell click can aim elsewhere.
  /** @param {JsonRecord} surface @param {string | null} targetId @param {boolean} [single] */
  function tacticalTargetSelection(surface, targetId, single = false) {
    const limit = single ? null : selectedCastAim(surface)?.limits?.[state.tacticalViews[surface.id]?.castChoice?.slot];
    if (limit) {
      const ids = tacticalSelection(surface).targets || [];
      if (targetId && !ids.includes(targetId) && ids.length >= limit)
        panelStatus('Select a chosen creature again to remove it before adding another.');
      const targets = !targetId
        ? []
        : ids.includes(targetId)
          ? ids.filter((/** @type {string} */ id) => id !== targetId)
          : ids.length < limit
            ? [...ids, targetId]
            : ids;
      return { targets, target: null, aim_point: null };
    }
    /** @type {JsonRecord} */
    const patch = {
      target: targetId || null,
      aim_point: null,
      destination: null,
      area: null,
      orientation: null,
      path: null,
    };
    if (!targetId) return patch;
    const target = surface.data.entities.find((/** @type {JsonRecord} */ entity) => entity.id === targetId);
    if (
      !target ||
      !Array.isArray(target.position) ||
      target.position.length !== 3 ||
      !target.position.every(Number.isFinite) ||
      !Number.isFinite(target.height) ||
      target.height <= 0
    )
      return patch;
    patch.aim_point = [target.position[0], target.position[1], target.position[2] + target.height / 2];
    return patch;
  }
  // Reserve the last preview's space while refreshing so layout cannot clamp the map camera.
  /** @param {MapElement} container @param {JsonRecord | null} nextProjection */
  function captureTacticalPreviewHeights(container, nextProjection) {
    const heights = new Map();
    if (
      currentPanelRenderContext()?.campaignId !== nextProjection?.campaign_id ||
      currentPanelRenderContext()?.sessionId !== state.activeSessionId
    )
      return heights;
    container.querySelectorAll('.ruleset-map-panel').forEach((panel) => {
      const id = panel.dataset.panelId;
      const previous = state.panelProjection?.surfaces.find((/** @type {JsonRecord} */ surface) => surface.id === id);
      const next = nextProjection?.surfaces.find((/** @type {JsonRecord} */ surface) => surface.id === id);
      const preview = panel.querySelector('[data-tactical-preview]');
      if (
        preview &&
        ['tactical_grid', 'coordinate_map'].includes(next?.renderer) &&
        previous?.data?.map?.id === next.data?.map?.id
      ) {
        heights.set(id, preview.getBoundingClientRect().height);
      }
    });
    return heights;
  }
  /** @param {JsonRecord} surface @param {JsonRecord} selected */
  function tacticalPreviewPending(surface, selected) {
    return (
      selected.action &&
      !tacticalSelectionGuidance(surface, selected.action) &&
      (!selected.check || selected.check.pending)
    );
  }
  /** @param {MapElement} panel @param {JsonRecord} surface */
  function updateTacticalPreviewDisplay(panel, surface) {
    const dimensions = tacticalDimensions(surface.data, surface.renderer === 'coordinate_map');
    const view = state.tacticalViews[surface.id];
    if (!dimensions || !view) return;
    const selected = tacticalPreviewState(surface, view);
    const mapPreview = tacticalCurrentMapPreview(surface, selected.check);
    const details = tacticalMapPreviewDetails(mapPreview, dimensions);
    const previewHost = panel.querySelector('[data-tactical-preview]');
    if (previewHost) {
      previewHost.style.minHeight = tacticalPreviewPending(surface, selected)
        ? `${previewHost.getBoundingClientRect().height}px`
        : '';
      previewHost.innerHTML = tacticalPreviewMarkup(surface, view);
    }
    const overlay = panel.querySelector('[data-tactical-map-preview-overlay]');
    if (overlay) overlay.innerHTML = details.svg;
    panel.querySelectorAll('[data-tactical-geometry]').forEach((button) => {
      button.classList.toggle('preview-highlight', details.highlighted.has(String(button.dataset.tacticalGeometry)));
    });
  }
  // A new map opens on public bodies instead of an empty corner of large bounds.
  // Restored views and subsequent refreshes retain the player's chosen camera.
  // Without a saved camera, frame every body when they fit; otherwise frame the projected or preferred
  // actor (ids in priority order) together with any other preferred bodies that fit beside it.
  /**
   * @param {JsonRecord} data
   * @param {Dimensions} dimensions
   * @param {JsonRecord} view
   * @param {{ width: number, height: number }} viewport
   * @param {string[]} [preferred]
   */
  function tacticalInitialScroll(data, dimensions, view, viewport, preferred = []) {
    const positions = (Array.isArray(data.entities) ? data.entities : []).filter(
      (entity) =>
        Array.isArray(entity.position) &&
        entity.position.length >= 2 &&
        entity.position
          .slice(0, 2)
          .every(
            (/** @type {number} */ value, /** @type {number} */ axis) =>
              Number.isFinite(value) && value >= dimensions.lower[axis] && value <= dimensions.upper[axis],
          ),
    );
    if (!positions.length || viewport.width <= 0 || viewport.height <= 0) return null;
    const scale = (32 / dimensions.cellSize) * view.zoom;
    const points = positions.map((entity) => entity.position);
    const lower = [0, 1].map((axis) => Math.min(...points.map((point) => point[axis])));
    const upper = [0, 1].map((axis) => Math.max(...points.map((point) => point[axis])));
    const nearby =
      (upper[0] - lower[0]) * scale + 32 <= viewport.width && (upper[1] - lower[1]) * scale + 32 <= viewport.height;
    const ranked = [data.selection?.actor, ...preferred]
      .map((id) => positions.find((entity) => entity.id === id))
      .filter(Boolean);
    const anchor = ranked[0] || positions[0];
    const group = [anchor.position];
    for (const entity of ranked.slice(1)) {
      const next = [...group, entity.position];
      const fits = [0, 1].every(
        (axis) =>
          (Math.max(...next.map((point) => point[axis])) - Math.min(...next.map((point) => point[axis]))) * scale +
            32 <=
          (axis ? viewport.height : viewport.width),
      );
      if (fits) group.push(entity.position);
    }
    const focus = nearby
      ? lower.map((value, axis) => (value + upper[axis]) / 2)
      : [0, 1].map(
          (axis) =>
            (Math.min(...group.map((point) => point[axis])) + Math.max(...group.map((point) => point[axis]))) / 2,
        );
    return {
      left: (focus[0] - dimensions.lower[0]) * scale - viewport.width / 2,
      top: (focus[1] - dimensions.lower[1]) * scale - viewport.height / 2,
    };
  }

  // Names under neighbouring bodies would run into each other. A name that would overlap one already
  // placed moves above its body; with neither side free it is cut to the room it has. World pixels.
  /** @param {JsonRecord[]} entities @param {Dimensions} dimensions @returns {Map<string, { slot: string, width: number | null }>} */
  function tacticalNameSlots(entities, dimensions) {
    /** @type {{ left: number, right: number, top: number, bottom: number }[]} */
    const placed = [];
    const slots = new Map();
    const bodies = entities
      .filter((item) => Array.isArray(item.position) && item.position.slice(0, 2).every(Number.isFinite))
      .map((item) => ({
        item,
        x: ((item.position[0] - dimensions.lower[0]) / dimensions.cellSize) * 32,
        y: ((item.position[1] - dimensions.lower[1]) / dimensions.cellSize) * 32,
        half: tacticalBodyHalf(item, dimensions),
      }))
      // Living bodies, then the rest, so a defeated body's name gives way.
      .sort(
        (a, b) => Number(creatureDefeated(a.item.id)) - Number(creatureDefeated(b.item.id)) || a.y - b.y || a.x - b.x,
      );
    for (const body of bodies) {
      const full = Math.min(140, bodyName(body.item).length * 6 + 10);
      /** @param {string} slot @param {number} width */
      const box = (slot, width) => {
        const top = slot === 'below' ? body.y + body.half + 3 : body.y - body.half - 17;
        return { left: body.x - width / 2, right: body.x + width / 2, top, bottom: top + 14 };
      };
      /** @param {{ left: number, right: number, top: number, bottom: number }} candidate */
      const clashes = (candidate) =>
        placed.filter(
          (other) =>
            other.left < candidate.right &&
            candidate.left < other.right &&
            other.top < candidate.bottom &&
            candidate.top < other.bottom,
        );
      let slot = 'below';
      let width = full;
      if (clashes(box('below', full)).length) {
        if (!clashes(box('above', full)).length) slot = 'above';
        else {
          const room = Math.min(
            ...clashes(box('below', full)).map((other) =>
              other.left >= body.x ? other.left - body.x : other.right <= body.x ? body.x - other.right : 0,
            ),
          );
          width = Math.max(24, Math.floor(room * 2 - 4));
        }
      }
      placed.push(box(slot, width));
      slots.set(body.item.id, { slot, width: width < full ? width : null });
    }
    return slots;
  }
  // The zoom, in the zoom buttons' quarter steps between 0.5 and 2, that frames every placed body
  // with three squares to spare on each side; null when nothing is placed.
  /** @param {JsonRecord} data @param {Dimensions} dimensions @param {{ width: number, height: number }} viewport */
  function tacticalFitZoom(data, dimensions, viewport) {
    const bodies = Array.isArray(data.entities) ? data.entities : [];
    const living = bodies.filter((/** @type {JsonRecord} */ entity) => !creatureDefeated(entity.id));
    const points = (living.length ? living : bodies)
      .map((/** @type {JsonRecord} */ entity) => entity.position)
      .filter(
        (/** @type {unknown} */ position) =>
          Array.isArray(position) && position.length >= 2 && position.slice(0, 2).every(Number.isFinite),
      );
    if (!points.length) return null;
    const span = [0, 1].map(
      (axis) =>
        ((Math.max(...points.map((point) => point[axis])) - Math.min(...points.map((point) => point[axis]))) /
          dimensions.cellSize +
          6) *
        32,
    );
    const fit = Math.min(viewport.width / span[0], viewport.height / span[1]);
    return Math.max(0.5, Math.min(2, Math.floor(fit * 4) / 4));
  }
  // A small overview of the projected bounds and bodies; the viewport box follows the camera.
  /** @param {JsonRecord} data @param {Dimensions} dimensions */
  function tacticalOverviewMarkup(data, dimensions) {
    const span = [0, 1].map((axis) => dimensions.upper[axis] - dimensions.lower[axis]);
    if (!(span[0] > 0 && span[1] > 0)) return '';
    const width = 112,
      height = Math.round(Math.max(40, Math.min(112, (width * span[1]) / span[0])));
    const dots = (Array.isArray(data.entities) ? data.entities : [])
      .filter(
        (entity) =>
          Array.isArray(entity.position) &&
          [0, 1].every(
            (axis) =>
              Number.isFinite(entity.position[axis]) &&
              entity.position[axis] >= dimensions.lower[axis] &&
              entity.position[axis] <= dimensions.upper[axis],
          ),
      )
      .map(
        (entity) =>
          `<i data-tone="${entityTone(entity.id, entity.display)}" style="left:${(((entity.position[0] - dimensions.lower[0]) / span[0]) * 100).toFixed(2)}%;` +
          `top:${(((entity.position[1] - dimensions.lower[1]) / span[1]) * 100).toFixed(2)}%"></i>`,
      )
      .join('');
    return (
      `<span class="map-overview" aria-hidden="true" data-map-overview hidden ` +
      `data-aspect="${(span[1] / span[0]).toFixed(4)}" style="width:${width}px;height:${height}px">${dots}<b data-map-overview-view></b></span>`
    );
  }
  // Count bodies whose tokens sit outside the visible map, and move the overview's viewport box.
  /** @param {MapElement} panel @param {HTMLElement} scroll */
  function updateTacticalOverview(panel, scroll) {
    const overview = panel.querySelector('[data-map-overview]');
    const offview = panel.querySelector('[data-map-offview]');
    if (scroll.isConnected === false || !scroll.clientWidth || !scroll.clientHeight) return;
    const larger = scroll.scrollWidth > scroll.clientWidth + 1 || scroll.scrollHeight > scroll.clientHeight + 1;
    if (overview) {
      overview.hidden = !larger || offview?.getAttribute('aria-expanded') !== 'true';
      // The overview markup always draws its viewport box.
      const box = /** @type {HTMLElement} */ (overview.querySelector('[data-map-overview-view]'));
      box.style.left = `${(scroll.scrollLeft / scroll.scrollWidth) * 100}%`;
      box.style.top = `${(scroll.scrollTop / scroll.scrollHeight) * 100}%`;
      box.style.width = `${Math.min(100, (scroll.clientWidth / scroll.scrollWidth) * 100)}%`;
      box.style.height = `${Math.min(100, (scroll.clientHeight / scroll.scrollHeight) * 100)}%`;
      // Never more than 40% of the visible map's height, so a short map keeps most of its view.
      const aspect = Number(overview.dataset.aspect) || 1;
      const height = Math.round(Math.max(36, Math.min(112, scroll.clientHeight * 0.4)));
      overview.style.height = `${height}px`;
      const width = `${Math.round(Math.max(36, Math.min(112, height / aspect)))}px`;
      overview.style.width = width;
      // It has its own column beside the map, so it covers no token, name label or legend.
      overview.parentElement?.style.setProperty('--overview-width', width);
    }
    if (offview) {
      const view = scroll.getBoundingClientRect();
      const outside = Array.from(scroll.querySelectorAll('[data-tactical-entity]')).filter((node) => {
        const token = node.getBoundingClientRect();
        const x = (token.left + token.right) / 2,
          y = (token.top + token.bottom) / 2;
        return x < view.left || x > view.right || y < view.top || y > view.bottom;
      });
      offview.hidden = !larger;
      offview.textContent = outside.length ? `${outside.length} off view` : 'Overview';
      offview.title = [
        outside.length ? `Off view: ${outside.map((node) => node.getAttribute('aria-label')).join(' · ')}` : '',
        `${offview.getAttribute('aria-expanded') === 'true' ? 'Hide' : 'Show'} the map overview`,
      ]
        .filter(Boolean)
        .join('. ');
    }
  }
  // Map body ids for the acting selection, the player's focused actor, then controlled units before drones.
  /** @param {JsonRecord} surface @param {JsonRecord} projection */
  function tacticalCameraPreference(surface, projection) {
    const bodyFor = (/** @type {string | null} */ actorId) =>
      surface.data.entities?.find((/** @type {JsonRecord} */ entity) => tacticalActorId(surface, entity.id) === actorId)
        ?.id;
    const control = projection?.player_control;
    const actors =
      control?.available === true && Array.isArray(control.actors)
        ? control.actors.map((/** @type {JsonRecord} */ actor) => actor.id)
        : [];
    const kind = (/** @type {string} */ id) =>
      surface.data.entities?.find((/** @type {JsonRecord} */ entity) => entity.id === id)?.display?.kind;
    const controlled = actors.map(bodyFor).filter(Boolean);
    return [
      tacticalSelection(surface).actor,
      bodyFor(control?.focused_actor_id),
      ...controlled.filter((/** @type {string} */ id) => !['drone', 'device'].includes(kind(id))),
      ...controlled,
    ].filter(Boolean);
  }
  // Map resize observers live only as long as the map DOM they measure; each panel render replaces it.
  const tacticalResizeObservers = new Set();
  function disconnectTacticalObservers() {
    tacticalResizeObservers.forEach((observer) => observer.disconnect());
    tacticalResizeObservers.clear();
  }
  /** @param {MapElement} container @param {JsonRecord} projection */
  function wireTacticalGrid(container, projection, previewHeights = new Map()) {
    container.querySelectorAll('[data-panel-id]').forEach((panel) => {
      const surface = projection.surfaces.find((/** @type {JsonRecord} */ entry) => entry.id === panel.dataset.panelId);
      if (!surface || !['tactical_grid', 'coordinate_map'].includes(surface.renderer)) return;
      const continuous = surface.renderer === 'coordinate_map';
      const dimensions = tacticalDimensions(surface.data, continuous);
      if (!dimensions) return;
      // A map panel with dimensions always draws its scroll area.
      const scroll = /** @type {HTMLElement} */ (panel.querySelector('.tactical-scroll'));
      const view = state.tacticalViews[surface.id] || {
        zoom: 1,
        scrollLeft: 0,
        scrollTop: 0,
        initialFocus: true,
      };
      state.tacticalViews[surface.id] = view;
      const preview = panel.querySelector('[data-tactical-preview]');
      if (
        preview &&
        previewHeights.has(surface.id) &&
        tacticalPreviewPending(surface, tacticalPreviewState(surface, view))
      ) {
        preview.style.minHeight = `${previewHeights.get(surface.id)}px`;
      }
      const maximumScrollLeft = () => Math.max(0, scroll.scrollWidth - scroll.clientWidth);
      const maximumScrollTop = () => Math.max(0, scroll.scrollHeight - scroll.clientHeight);
      const retainScroll = () => {
        view.initialFocus = false;
        view.scrollLeft = Math.max(0, Math.min(maximumScrollLeft(), scroll.scrollLeft));
        view.scrollTop = Math.max(0, Math.min(maximumScrollTop(), scroll.scrollTop));
        gamePanels().saveView(surface, view);
      };
      // A map opening without a saved camera zooms to frame the bodies in the fight, so tokens a square
      // apart stay readable; the player's zoom is kept from then on.
      // Until the player zooms, a change of layout frames the fight again in the new space. Only the
      // width counts, in coarse steps, so a preview growing under the map never moves the camera.
      const viewportKey = `w${Math.round(scroll.clientWidth / 50)}`;
      if (view.zoomAuto && view.zoomFitted && view.zoomFitted !== viewportKey) {
        view.initialFocus = true;
        view.zoomFitted = null;
      }
      if (view.initialFocus && !view.zoomFitted && scroll.clientWidth > 0 && scroll.clientHeight > 0) {
        view.zoomFitted = viewportKey;
        view.zoomAuto = true;
        const fitted = tacticalFitZoom(surface.data, dimensions, {
          width: scroll.clientWidth,
          height: scroll.clientHeight,
        });
        if (fitted && fitted !== view.zoom) {
          view.zoom = fitted;
          /** @type {HTMLElement | null} */ (panel.querySelector('.tactical-world'))?.style.setProperty(
            '--tactical-zoom',
            String(fitted),
          );
          const level = panel.querySelector('.map-zoom-level');
          if (level) level.textContent = `${Math.round(fitted * 100)}%`;
        }
      }
      const initial = view.initialFocus
        ? tacticalInitialScroll(
            surface.data,
            dimensions,
            view,
            { width: scroll.clientWidth, height: scroll.clientHeight },
            tacticalCameraPreference(surface, projection),
          )
        : null;
      scroll.scrollLeft = Math.max(0, Math.min(maximumScrollLeft(), initial?.left ?? view.scrollLeft ?? 0));
      scroll.scrollTop = Math.max(0, Math.min(maximumScrollTop(), initial?.top ?? view.scrollTop ?? 0));
      if (view.initialFocus && initial) {
        view.initialFocus = false;
        retainScroll();
      }
      scroll.addEventListener('scroll', retainScroll, { passive: true });
      let overviewQueued = false;
      const refreshOverview = () => {
        if (overviewQueued) return;
        overviewQueued = true;
        window.requestAnimationFrame(() =>
          setTimeout(() => {
            overviewQueued = false;
            updateTacticalOverview(panel, scroll);
          }, 0),
        );
      };
      // Measure after the next paint, never during render or a playback frame: layout reads would delay shots.
      refreshOverview();
      scroll.addEventListener('scroll', refreshOverview, { passive: true });
      if (typeof ResizeObserver === 'function') {
        const observer = new ResizeObserver(() => {
          if (scroll.isConnected) refreshOverview();
        });
        observer.observe(scroll);
        tacticalResizeObservers.add(observer);
      }
      panel.querySelector('[data-map-offview]')?.addEventListener('click', (event) => {
        view.overview = /** @type {HTMLElement} */ (event.currentTarget).getAttribute('aria-expanded') !== 'true';
        /** @type {HTMLElement} */ (event.currentTarget).setAttribute('aria-expanded', String(view.overview));
        updateTacticalOverview(panel, scroll);
      });
      panel.querySelector('[data-tactical-center]')?.addEventListener('click', () => {
        const actor = surface.data.entities.find(
          (/** @type {JsonRecord} */ item) => item.id === tacticalSelection(surface).actor,
        );
        if (!actor) return;
        const scale = (32 / dimensions.cellSize) * view.zoom;
        scroll.scrollLeft = Math.max(
          0,
          Math.min(maximumScrollLeft(), (actor.position[0] - dimensions.lower[0]) * scale - scroll.clientWidth / 2),
        );
        scroll.scrollTop = Math.max(
          0,
          Math.min(maximumScrollTop(), (actor.position[1] - dimensions.lower[1]) * scale - scroll.clientHeight / 2),
        );
        retainScroll();
      });

      /** @type {{ pointerId: number, startX: number, startY: number, scrollLeft: number, scrollTop: number,
       *   dragging: boolean } | null} */
      let pan = null;
      let suppressSelectionUntil = 0;
      scroll.addEventListener('pointerdown', (event) => {
        if (event.button !== 0 || !event.isPrimary) return;
        pan = {
          pointerId: event.pointerId,
          startX: event.clientX,
          startY: event.clientY,
          scrollLeft: scroll.scrollLeft,
          scrollTop: scroll.scrollTop,
          dragging: false,
        };
      });
      scroll.addEventListener('pointermove', (event) => {
        if (!pan || pan.pointerId !== event.pointerId) return;
        const deltaX = event.clientX - pan.startX;
        const deltaY = event.clientY - pan.startY;
        if (!pan.dragging && Math.hypot(deltaX, deltaY) < 4) return;
        if (!pan.dragging) {
          pan.dragging = true;
          scroll.setPointerCapture(event.pointerId);
          scroll.classList.add('panning');
        }
        event.preventDefault();
        scroll.scrollLeft = pan.scrollLeft - deltaX;
        scroll.scrollTop = pan.scrollTop - deltaY;
        retainScroll();
      });
      const finishPan = (/** @type {PointerEvent} */ event) => {
        if (!pan || pan.pointerId !== event.pointerId) return;
        if (pan.dragging) {
          suppressSelectionUntil = performance.now() + 100;
          if (scroll.hasPointerCapture(event.pointerId)) {
            scroll.releasePointerCapture(event.pointerId);
          }
        }
        scroll.classList.remove('panning');
        retainScroll();
        pan = null;
      };
      scroll.addEventListener('pointerup', finishPan);
      scroll.addEventListener('pointercancel', finishPan);
      panel.querySelector('[data-tactical-actor]')?.addEventListener('change', (event) => {
        const actorId = /** @type {HTMLSelectElement} */ (event.target).value;
        if (
          actorId &&
          (!tacticalControlsActor(surface, actorId) ||
            !surface.data.entities.some((/** @type {JsonRecord} */ entity) => entity.id === actorId))
        )
          return;
        updateTacticalSelection(surface, tacticalActorChoice(surface, actorId || null));
        renderRulesetPanelProjection(projection);
      });
      panel.querySelector('[data-tactical-target]')?.addEventListener('change', (event) => {
        const targetId = /** @type {HTMLSelectElement} */ (event.target).value;
        if (targetId && !surface.data.entities.some((/** @type {JsonRecord} */ entity) => entity.id === targetId))
          return;
        updateTacticalSelection(surface, tacticalTargetSelection(surface, targetId));
        renderRulesetPanelProjection(projection);
      });
      panel.querySelector('[data-tactical-zone]')?.addEventListener('change', (event) => {
        const zone = /** @type {HTMLSelectElement} */ (event.target).value;
        if (zone && !surface.data.zones?.some((/** @type {JsonRecord} */ item) => item.id === zone)) return;
        updateTacticalSelection(surface, { zone: zone || null });
        renderRulesetPanelProjection(projection);
      });
      panel.querySelector('[data-tactical-device]')?.addEventListener('change', (event) => {
        const device = /** @type {HTMLSelectElement} */ (event.target).value;
        if (device && !surface.data.entities?.some((/** @type {JsonRecord} */ item) => item.id === device)) return;
        updateTacticalSelection(surface, { device: device || null });
        renderRulesetPanelProjection(projection);
      });
      panel.querySelectorAll('[data-tactical-entity]').forEach((button) => {
        button.addEventListener('click', () => {
          if (performance.now() <= suppressSelectionUntil) return;
          const selection = tacticalSelection(surface);
          const entityId = button.dataset.tacticalEntity;
          const hasScope = Boolean(projection.player_control);
          const aim = selectedCastAim(surface);
          const chooseActor =
            !aim?.limits &&
            !aim?.shape &&
            tacticalControlsActor(surface, entityId) &&
            (hasScope || !selection.actor || selection.actor === entityId);
          // Choosing the actor keeps the target: a creature can still be targeted by another, or itself.
          updateTacticalSelection(
            surface,
            chooseActor ? tacticalActorChoice(surface, entityId) : tacticalTargetSelection(surface, entityId),
          );
          renderRulesetPanelProjection(projection);
        });
      });
      panel.querySelector('[data-tactical-cover-info]')?.addEventListener('click', () => {
        view.coverInfo = !view.coverInfo;
        gamePanels().saveView(surface, view);
        renderRulesetPanelProjection(projection);
      });
      panel.querySelectorAll('[data-tactical-action]').forEach((button) =>
        button.addEventListener('click', () => {
          const actionId = button.dataset.tacticalAction;
          if (!tacticalPreviewActions(surface).some((/** @type {JsonRecord} */ action) => action.id === actionId))
            return;
          // A spell card that is off says why instead of readying its spell.
          if (button.getAttribute('aria-disabled') === 'true') {
            panelStatus(button.getAttribute('aria-description') || '');
            return;
          }
          view.previewActionId = actionId;
          if (button.dataset.castSpell) {
            updateTacticalSelection(surface, { targets: [] });
            view.castChoice = { spell: button.dataset.castSpell, slot: button.dataset.castSlot };
            const aim = selectedCastAim(surface);
            if (
              aim &&
              !Object.values(
                surface.actions.find((/** @type {JsonRecord} */ a) => a.id === actionId)?.bindings || {},
              ).includes('target')
            )
              updateTacticalSelection(surface, { target: null, aim_point: null });
          }
          renderRulesetPanelProjection(projection);
        }),
      );
      panel.querySelectorAll('[data-tactical-geometry]').forEach((button) => {
        button.addEventListener('click', (event) => {
          if (performance.now() <= suppressSelectionUntil) return;
          event.stopPropagation();
          view.selectedGeometry = button.dataset.tacticalGeometry;
          gamePanels().saveView(surface, view);
          renderRulesetPanelProjection(projection);
        });
      });
      if (continuous) {
        const selectPoint = (/** @type {number[]} */ point, afterFocusChange = false) => {
          if (
            !point.every(
              (value, axis) =>
                Number.isFinite(value) && value >= dimensions.lower[axis] && value <= dimensions.upper[axis],
            )
          )
            return;
          updateTacticalSelection(surface, { aim_point: point, target: null, destination: null });
          if (afterFocusChange && window.requestAnimationFrame) {
            const scope = panelRenderScope(projection);
            // Let native Tab/Shift+Tab finish before replacing its destination field.
            window.requestAnimationFrame(() => {
              if (
                scope &&
                state.activeCampaignId === scope.campaignId &&
                state.activeSessionId === scope.sessionId &&
                state.panelProjection === projection
              ) {
                renderRulesetPanelProjection(projection);
              }
            });
          } else renderRulesetPanelProjection(projection);
        };
        panel.querySelectorAll('[data-coordinate-axis]').forEach((input) => {
          input.addEventListener('change', () => {
            const point = Array.from(panel.querySelectorAll('[data-coordinate-axis]'), (field) =>
              field.value.trim() ? Number(field.value) : NaN,
            );
            selectPoint(point, true);
          });
        });
        panel.querySelector('.tactical-world')?.addEventListener('click', (event) => {
          if (event.target !== event.currentTarget || performance.now() <= suppressSelectionUntil) return;
          const rect = /** @type {HTMLElement} */ (event.currentTarget).getBoundingClientRect();
          const actor = surface.data.entities.find(
            (/** @type {JsonRecord} */ item) => item.id === tacticalSelection(surface).actor,
          );
          selectPoint(
            tacticalGroundPoint(surface, view, dimensions, [
              dimensions.lower[0] +
                ((event.clientX - rect.left) / rect.width) * (dimensions.upper[0] - dimensions.lower[0]),
              dimensions.lower[1] +
                ((event.clientY - rect.top) / rect.height) * (dimensions.upper[1] - dimensions.lower[1]),
              // At the acting character's own height, never a target's aim height.
              actor?.position[2] ?? dimensions.lower[2],
            ]),
          );
        });
      }
      panel.querySelectorAll('[data-tactical-cell]').forEach((button) => {
        button.addEventListener('click', () => {
          if (performance.now() <= suppressSelectionUntil) return;
          const x = Number(button.dataset.cellX);
          const y = Number(button.dataset.cellY);
          const actor = surface.data.entities.find(
            (/** @type {JsonRecord} */ item) => item.id === tacticalSelection(surface).actor,
          );
          const center = [
            dimensions.lower[0] + (x + 0.5) * dimensions.cellSize,
            dimensions.lower[1] + (y + 0.5) * dimensions.cellSize,
            dimensions.lower[2],
          ];
          const orientation = actor ? [center[0] - actor.position[0], center[1] - actor.position[1]] : [1, 0];
          updateTacticalSelection(surface, {
            destination: [x, y],
            aim_point: center,
            area: {
              kind: 'box',
              min: [center[0] - dimensions.cellSize / 2, center[1] - dimensions.cellSize / 2, dimensions.lower[2]],
              max: [center[0] + dimensions.cellSize / 2, center[1] + dimensions.cellSize / 2, dimensions.upper[2]],
            },
            orientation,
          });
          renderRulesetPanelProjection(projection);
        });
        button.addEventListener('focus', () => {
          // Focus is presentation only: it moves the grid's single Tab stop, never the selection.
          panel.querySelectorAll('[data-tactical-cell][tabindex="0"]').forEach((cell) => {
            cell.tabIndex = -1;
          });
          button.tabIndex = 0;
          view.focusCell = [Number(button.dataset.cellX), Number(button.dataset.cellY)];
          state.tacticalFocusCells[/** @type {string} */ (tacticalFocusKey(surface))] = view.focusCell;
        });
        button.addEventListener('keydown', (event) => {
          const delta = /** @type {Record<string, number[]>} */ ({
            ArrowLeft: [-1, 0],
            ArrowRight: [1, 0],
            ArrowUp: [0, -1],
            ArrowDown: [0, 1],
          })[event.key];
          if (!delta) return;
          event.preventDefault();
          const x = Number(button.dataset.cellX) + delta[0];
          const y = Number(button.dataset.cellY) + delta[1];
          const next = panel.querySelector(`[data-tactical-cell="${x},${y}"]`);
          // The implicit focus scroll can leave the new cell partly outside the map; show all of it.
          next?.focus({ preventScroll: true });
          next?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
        });
      });
      panel.querySelectorAll('[data-tactical-zoom]').forEach((button) => {
        button.addEventListener('click', () => {
          retainScroll();
          const delta = button.dataset.tacticalZoom === 'in' ? 0.25 : -0.25;
          const nextZoom = Math.max(0.5, Math.min(2, view.zoom + delta));
          view.zoomAuto = false;
          const ratio = nextZoom / view.zoom;
          // Keep the world point at the viewport centre fixed while scaling the map.
          view.scrollLeft = Math.max(0, (scroll.scrollLeft + scroll.clientWidth / 2) * ratio - scroll.clientWidth / 2);
          view.scrollTop = Math.max(0, (scroll.scrollTop + scroll.clientHeight / 2) * ratio - scroll.clientHeight / 2);
          view.zoom = nextZoom;
          state.tacticalViews[surface.id] = view;
          gamePanels().saveView(surface, view);
          renderRulesetPanelProjection(projection);
        });
      });
    });
  }
  /** @param {JsonRecord} surface @param {JsonRecord} action */
  function tacticalActionSelection(surface, action) {
    const bindings = action && action.bindings;
    if (!bindings || typeof bindings !== 'object') return null;
    const current = { ...tacticalSelection(surface), ...(tacticalCastChoice(surface) || {}) };
    /** @type {JsonRecord} */
    const selected = { map_revision: surface.data.map_revision };
    Object.values(bindings).forEach((source) => {
      if (source === 'path') return;
      if (source === 'orientation' && castTemplate(action)) selected.orientation = castDirection(surface, current);
      else if (source === 'targets') selected.targets = [...(current.targets || [])];
      else selected[source] = source === 'declared_action' ? action.id : current[source];
    });
    return selected;
  }

  // ---- Public API ----
  window.SylviaTacticalMap = {
    captureTacticalPreviewHeights,
    castTemplate,
    mapCastableSpells,
    tacticalCastChoice,
    tacticalCastChoices,
    disconnectTacticalObservers,
    renderTacticalGridPanel,
    tacticalActionSelection,
    tacticalActorChoice,
    tacticalDimensions,
    tacticalPostureText,
    tacticalPreviewState,
    tacticalSelection,
    tacticalSelectionGuidance,
    lostTargetNote,
    tacticalTurn,
    tacticalWorldPoint,
    updateTacticalPreviewDisplay,
    wireTacticalGrid,
  };
})();
