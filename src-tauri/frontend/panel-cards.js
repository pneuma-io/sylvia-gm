// @ts-check
/* Sylvia GM — the party, character, grimoire, operator, encounter, objectives and inventory panels (window.SylviaPanelCards). */
(() => {
  'use strict';
  // ---- Imports ----
  const { lateBound, state } = window.SylviaState;
  const { escapeHtml } = window.SylviaDom;
  const {
    actionBindsActor,
    actionReadinessMarkup,
    actorInitials,
    actorTokenMarkup,
    carriedCount,
    characterInspection,
    characterPickerMarkup,
    conditionPanelMarkup,
    controlOffered,
    displayIdentifier,
    entityTone,
    hpPanelMarkup,
    inspectableCharacters,
    magicCopy,
    mapActingActorId,
    mapBodyForActor,
    messageAction,
    offHandCopy,
    notOffered,
    ownerOption,
    panelActionAvailable,
    panelActionBlockedReason,
    paidChangeNote,
    panelActionCheckKey,
    panelActionState,
    panelFeatureReason,
    panelIdentifierLabel,
    panelPlayerReason,
    panelWidget,
    playerControlsActor,
    readySlot,
    resourcePipsMarkup,
    spellCardBlockedReason,
    spellCardMarkup,
    spellLevelLabel,
    suiteActionIcon,
    suiteBar,
    suiteIcon,
    suiteMedal,
    suitePips,
    suiteStatRow,
    suiteWeaponLine,
    tacticalActorId,
    weaponReadinessMarkup,
    weaponRigMarkup,
    weaponSetMarkup,
    wordsReason,
  } = window.SylviaGamePanels;
  const { weaponCardMarkup, weaponReloadPlan } = window.SylviaRigMotion;
  const { creatureName } = window.SylviaCreatureNames;
  // Defined in scripts that load after this one: looked up when called.
  const { mapCastableSpells, tacticalPostureText } = lateBound('SylviaTacticalMap', [
    'mapCastableSpells',
    'tacticalPostureText',
  ]);
  const { sequenceModeActive } = lateBound('SylviaActionQueue', ['sequenceModeActive']);
  // ---- End of imports ----
  /**
   * The pieces of a character sheet that the detail view has already worked out.
   * @typedef {{ participant: JsonRecord | undefined, entity: JsonRecord, name: string, details: JsonRecord, level?: unknown, values: string }} SheetParts
   * An element of the drawn panels; the elements found from it are panel elements too.
   * @typedef {{ dataset: Record<string, string>, open: boolean,
   *   querySelector(selectors: string): PanelElement | null,
   *   querySelectorAll(selectors: string): NodeListOf<PanelElement>,
   *   closest(selectors: string): PanelElement | null } & HTMLElement} PanelElement
   */

  // The resources a character has: a resource whose recorded maximum is 0 belongs to a feature the
  // character doesn't have (Second Wind on a bard), so it isn't shown, as the party step's summary
  // already doesn't.
  /** @param {JsonRecord} entity */
  function heldResources(entity) {
    const resources = entity && entity.resources && typeof entity.resources === 'object' ? entity.resources : {};
    const maxima =
      entity && entity.resource_maxima && typeof entity.resource_maxima === 'object' ? entity.resource_maxima : {};
    return Object.entries(resources).filter(([name]) => maxima[name] !== 0);
  }

  // ---- Feature tiles: a class feature's tile starts its action, or says in words why it can't ----
  // Where the Ruleset says who has a control, the owner's answer places it. Its `cost` hints are read
  // only for a control no rules place.
  /** @param {JsonRecord} surface @param {JsonRecord} action @param {string} actorId */
  function hintsPlace(surface, action, actorId) {
    return ownerOption(surface, action, actorId).granted == null;
  }
  const MAP_RENDERERS = ['tactical_grid', 'coordinate_map'];
  /** @param {JsonRecord} surface @param {string} actorId */
  function characterClassIds(surface, actorId) {
    const details =
      surface.data?.participants?.find((/** @type {JsonRecord} */ item) => item.id === actorId)?.data || {};
    const entity = surface.data?.entities?.[actorId] || {};
    const listed = Array.isArray(details.classes)
      ? details.classes.map((/** @type {JsonRecord} */ item) => item?.id)
      : [];
    return [...listed, details.class_id, details.class, entity.class_id]
      .filter((value) => typeof value === 'string' && value)
      .map((value) => value.toLowerCase());
  }
  // A feature limited to one class is offered only to characters of that class.
  /** @param {JsonRecord} surface @param {string} actorId @param {JsonRecord} action */
  function featureFits(surface, actorId, action) {
    const wanted = action.cost?.class;
    return typeof wanted !== 'string' || characterClassIds(surface, actorId).includes(wanted.toLowerCase());
  }
  // The character's own feature actions: costed, actor-bound or message actions of this panel.
  /** @param {JsonRecord} action */
  function characterFeatureAction(action) {
    return Boolean(action?.cost) && (messageAction(action) || actionBindsActor(action));
  }
  /**
   * The declared action a resource starts for this character: one of the panel's own, else one on
   * the map (a feature that needs a target there).
   * @param {JsonRecord} surface @param {string} actorId @param {string} key
   */
  function resourceFeature(surface, actorId, key) {
    const own = (surface.actions || []).find(
      (/** @type {JsonRecord} */ action) =>
        characterFeatureAction(action) &&
        action.cost.resource === key &&
        controlOffered(surface, action, actorId) &&
        (!hintsPlace(surface, action, actorId) || featureFits(surface, actorId, action)),
    );
    if (own) return { owner: surface, action: own };
    const map = (state.panelProjection?.surfaces || []).find((/** @type {JsonRecord} */ item) =>
      MAP_RENDERERS.includes(item.renderer),
    );
    const onMap = (map?.actions || []).find(
      (/** @type {JsonRecord} */ action) =>
        action.cost?.resource === key && actionBindsActor(action) && controlOffered(map, action, actorId),
    );
    return onMap ? { owner: map, action: onMap } : null;
  }
  /**
   * One feature button. A rules action runs from the panel; a map action readies on the map in a fight
   * and otherwise offers its words for the GM; a message action offers its words. The reason line
   * says why it can't be used now, or what a click does.
   * @param {JsonRecord} owner @param {JsonRecord} action @param {string} actorId @param {string} inner
   * @param {string} [attributes]  more attributes for the button, each followed by a space
   */
  function featureButtonMarkup(owner, action, actorId, inner, attributes = '') {
    const fighting = (state.panelProjection?.surfaces || []).some(
      (/** @type {JsonRecord} */ item) => item.renderer === 'encounter' && item.data?.combat?.encounter_active === true,
    );
    const onMap = MAP_RENDERERS.includes(owner.renderer);
    const id = escapeHtml(action.id);
    const why = (/** @type {string} */ reason, /** @type {string} */ hint) =>
      `<small class="feature-why" data-action-why="${escapeHtml(hint)}">${escapeHtml(reason || hint)}</small>`;
    const off = (/** @type {string} */ reason) =>
      reason ? `disabled title="${escapeHtml(reason)}" aria-description="${escapeHtml(reason)}" ` : '';
    if (!onMap && !messageAction(action)) {
      const reason = panelActionBlockedReason(owner, action, actorId);
      return (
        `<button type="button" class="feature-tile ruleset-panel-action${reason ? ' is-off' : ''}" ${attributes}data-panel-action-id="${id}" ` +
        `data-panel-actor-id="${escapeHtml(actorId)}" ${panelActionState(owner, action, actorId)}>${inner}${why(reason, ownerOption(owner, action, actorId).cost?.text || '')}</button>`
      );
    }
    const reason = onMap && fighting ? panelFeatureReason(owner, action, actorId) : wordsReason(owner, action, actorId);
    if (onMap && fighting && mapBodyForActor(actorId))
      return (
        `<button type="button" class="feature-tile${reason ? ' is-off' : ''}" ${attributes}${off(reason)}data-ready-map-action="${id}" ` +
        `data-ready-map="${escapeHtml(owner.id)}" data-ready-actor="${escapeHtml(actorId)}">` +
        `${inner}${why(reason, `Choose a target on the ${owner.title || 'map'}`)}</button>`
      );
    if (typeof action.say !== 'string') return '';
    return (
      `<button type="button" class="feature-tile feature-say${reason ? ' is-off' : ''}" ${attributes}${off(reason)}data-say-action="${id}" ` +
      `data-say-surface="${escapeHtml(owner.id)}" data-say-actor="${escapeHtml(actorId)}">` +
      `${inner}${why(reason, 'Tell the GM')}</button>`
    );
  }
  /**
   * A resource tile: its name and what is left (Hit Dice show their size), as a button for the
   * feature it powers when the panels offer one, or as the plain count.
   * @param {JsonRecord} surface @param {string} actorId @param {string} key @param {unknown} value
   */
  function featureTileMarkup(surface, actorId, key, value) {
    const entity = surface.data?.entities?.[actorId] || {};
    const dice = key === 'hit_die' && Number.isInteger(entity.hit_die_size);
    const label = dice ? 'Hit Dice' : panelIdentifierLabel(key);
    const shown = dice ? `${value}d${entity.hit_die_size}` : value;
    const plain = `<span data-resource-tile="${escapeHtml(key)}">${escapeHtml(label)}<b>${escapeHtml(shown)}</b></span>`;
    const feature = resourceFeature(surface, actorId, key);
    if (!feature) return plain;
    const button = featureButtonMarkup(
      feature.owner,
      feature.action,
      actorId,
      `<span class="feature-name">${escapeHtml(feature.action.label || label)}</span><b>${escapeHtml(shown)}</b>`,
      `data-resource-tile="${escapeHtml(key)}" `,
    );
    return button || plain;
  }
  /**
   * The character's resource tiles; a feature button reads its surface from the panel around it.
   * @param {JsonRecord} surface @param {string} actorId @param {[string, unknown][]} resources
   */
  function featureTilesMarkup(surface, actorId, resources) {
    return resources.length
      ? `<div class="character-resources">${resources
          .map(([key, value]) => featureTileMarkup(surface, actorId, key, value))
          .join('')}</div>`
      : '';
  }
  // A change of stance and a weapon's own handling: a sheet draws these in groups of their own, and
  // Inventory repeats the handling, whoever says the character has them.
  /** @param {JsonRecord} action */
  function postureAction(action) {
    return action.intent === 'set_stance' || action.id.startsWith('stance-');
  }
  /** @param {JsonRecord} action */
  function handlingAction(action) {
    return ['cycle_weapon', 'reload_weapon', 'recover_recoil'].includes(action.intent);
  }
  // What the sheet's weapon group holds: that handling, and whatever else is drawn as one of its steps.
  /** @param {JsonRecord} action */
  function weaponStep(action) {
    return (
      handlingAction(action) ||
      action.intent === 'load_shell' ||
      ['cycle', 'reload', 'drop', 'recoil', 'shell'].includes(suiteActionIcon(action))
    );
  }
  /** @param {JsonRecord} action */
  function groupedAction(action) {
    return postureAction(action) || weaponStep(action);
  }
  // The panel's actions a feature tile or the features block already offers this character, and those
  // it doesn't have.
  /** @param {JsonRecord} surface @param {JsonRecord} action @param {string} actorId */
  function shownAsFeature(surface, action, actorId) {
    if (!hintsPlace(surface, action, actorId))
      return !groupedAction(action) || !controlOffered(surface, action, actorId);
    return (
      Boolean(action?.cost?.resource) ||
      typeof action?.cost?.class === 'string' ||
      messageAction(action) ||
      partyAction(action)
    );
  }
  /** @param {JsonRecord} action */
  function partyAction(action) {
    return Boolean(action?.bindings) && Object.values(action.bindings).includes('party');
  }
  /**
   * Class features without a counted resource (Cunning Action, Lay on Hands), items a character can
   * use (a Healer's Kit) and the party's rests. What else the owner says the character has is one group;
   * the other groups hold what only the panel's hints place.
   * @param {JsonRecord} surface @param {string} actorId
   */
  function characterFeaturesMarkup(surface, actorId) {
    const entity = surface.data?.entities?.[actorId] || {};
    const named = (/** @type {JsonRecord} */ action) =>
      `<span class="feature-name">${escapeHtml(action.label || panelIdentifierLabel(action.id))}</span>`;
    const features = (surface.actions || [])
      .filter(
        (/** @type {JsonRecord} */ action) =>
          characterFeatureAction(action) &&
          !action.cost.resource &&
          !partyAction(action) &&
          hintsPlace(surface, action, actorId) &&
          typeof action.cost.class === 'string' &&
          featureFits(surface, actorId, action),
      )
      .map((/** @type {JsonRecord} */ action) => featureButtonMarkup(surface, action, actorId, named(action)));
    const map = (state.panelProjection?.surfaces || []).find((/** @type {JsonRecord} */ item) =>
      MAP_RENDERERS.includes(item.renderer),
    );
    const items = (map?.actions || [])
      .filter(
        (/** @type {JsonRecord} */ action) =>
          typeof action.cost?.item === 'string' &&
          actionBindsActor(action) &&
          hintsPlace(map, action, actorId) &&
          carriedCount(entity, action.cost.item) >= 1,
      )
      .map((/** @type {JsonRecord} */ action) => {
        const uses = entity[`${action.cost.item}_uses`];
        return featureButtonMarkup(
          map,
          action,
          actorId,
          named(action) + (Number.isFinite(uses) ? `<b>${escapeHtml(uses)}</b>` : ''),
        );
      });
    const held = new Set(heldResources(entity).map(([name]) => name));
    const onTile = (/** @type {JsonRecord} */ action) =>
      held.has(action.cost?.resource) && resourceFeature(surface, actorId, action.cost.resource)?.action === action;
    // The character's own controls, then the map's that can also be asked for in words. One that a resource
    // tile starts is drawn there, with its count.
    const placed = [
      ...(surface.actions || [])
        .filter(
          (/** @type {JsonRecord} */ action) =>
            messageAction(action) || (actionBindsActor(action) && !groupedAction(action)),
        )
        .map((/** @type {JsonRecord} */ action) => ({ owner: surface, action })),
      ...(map?.actions || [])
        .filter((/** @type {JsonRecord} */ action) => typeof action.say === 'string' && actionBindsActor(action))
        .map((/** @type {JsonRecord} */ action) => ({ owner: map, action })),
    ]
      .filter(
        ({ owner, action }) =>
          !partyAction(action) && !onTile(action) && ownerOption(owner, action, actorId).granted === true,
      )
      .map(({ owner, action }) => featureButtonMarkup(owner, action, actorId, named(action)));
    const rests = (surface.actions || [])
      .filter((/** @type {JsonRecord} */ action) => partyAction(action) && controlOffered(surface, action, actorId))
      .map((/** @type {JsonRecord} */ action) => featureButtonMarkup(surface, action, actorId, named(action)));
    const group = (/** @type {string} */ title, /** @type {string[]} */ buttons) =>
      buttons.filter(Boolean).length
        ? `<div class="feature-group" role="group" aria-label="${escapeHtml(title)}"><span>${escapeHtml(title)}</span>` +
          `<div class="feature-buttons">${buttons.join('')}</div></div>`
        : '';
    const body =
      group('Features and items', placed) +
      group('Class features', features) +
      group('Use an item', items) +
      group('Rest', rests);
    return body ? `<div class="character-features">${body}</div>` : '';
  }

  /** @param {JsonRecord} data @param {JsonRecord} surface */
  function renderPartyPanel(data, surface) {
    const recorded = data && Array.isArray(data.participants) ? data.participants : [];
    const participants = [
      ...recorded,
      ...(state.panelProjection?.player_control?.actors || [])
        .filter(
          (/** @type {JsonRecord} */ item) =>
            data?.entities?.[item.id] && !recorded.some((/** @type {JsonRecord} */ member) => member.id === item.id),
        )
        .map((/** @type {JsonRecord} */ item) => ({
          id: item.id,
          kind: '',
          data: { name: creatureName(item.id) || item.name || item.id },
        })),
    ];
    const entities = data && data.entities && typeof data.entities === 'object' ? data.entities : {};
    const playerControl = state.panelProjection && state.panelProjection.player_control;
    const controlledActorIds =
      playerControl && Array.isArray(playerControl.actors)
        ? new Set(playerControl.actors.map((/** @type {JsonRecord} */ actor) => actor.id))
        : null;
    const actorActions = surface && Array.isArray(surface.actions) ? surface.actions.filter(actionBindsActor) : [];
    if (!participants.length) return '<div class="panel-empty">No party members.</div>';
    const ordered = [
      ...participants.filter(
        (participant) => (participant.data?.party_role || participant.kind) === 'player_character',
      ),
      ...participants.filter(
        (participant) => (participant.data?.party_role || participant.kind) !== 'player_character',
      ),
    ];
    const acting = mapActingActorId();
    const partyStyle = panelWidget('party').style;
    const cards = ordered.map((participant) => {
      const details = participant.data || {};
      const detailSurface =
        state.panelProjection?.surfaces.find(
          (/** @type {JsonRecord} */ item) =>
            item.renderer === 'unit_list' &&
            (item.data?.entities?.[participant.id] ||
              item.data?.participants?.some((/** @type {JsonRecord} */ member) => member.id === participant.id)),
        ) || surface;
      // Namespaced content kinds identify definitions, not player-facing party roles.
      const role =
        details.party_role ||
        (typeof participant.kind === 'string' && !participant.kind.includes('.') ? participant.kind : '');
      const entity = detailSurface?.data?.entities?.[participant.id] || entities[participant.id] || {};
      const resources = heldResources(entity)
        .map(([name, value]) => `${panelIdentifierLabel(name)}: ${value}`)
        .join(' · ');
      const playerControlled = controlledActorIds && controlledActorIds.has(participant.id);
      const combat = state.panelProjection?.surfaces.find(
        (/** @type {JsonRecord} */ item) => item.renderer === 'encounter',
      )?.data?.combat;
      const currentActor = combat?.encounter_active && (combat.current_actor || combat.active_actor) === participant.id;
      const controlLabels = [playerControlled ? 'Player controlled' : '', currentActor ? 'Current turn' : ''].filter(
        Boolean,
      );
      const controls = actorActions
        .filter((/** @type {JsonRecord} */ action) => controlOffered(surface, action, participant.id))
        .map((/** @type {JsonRecord} */ action) => {
          return (
            `<button class="btn btn-secondary btn-sm ruleset-panel-action" type="button" ` +
            `data-panel-action-id="${escapeHtml(action.id || '')}" ` +
            `data-panel-actor-id="${escapeHtml(participant.id)}" ` +
            `${panelActionState(surface, action, participant.id)}>${escapeHtml(action.label || action.id || 'Action')}</button>`
          );
        })
        .join('');
      const maps =
        state.panelProjection?.surfaces.filter(
          (/** @type {JsonRecord} */ item) =>
            ['tactical_grid', 'coordinate_map'].includes(item.renderer) &&
            Array.isArray(item.data?.entities) &&
            item.data.entities.some(
              (/** @type {JsonRecord} */ member) => tacticalActorId(item, member.id) === participant.id,
            ),
        ) || [];
      const selectedOnMap = characterInspection().id === participant.id;
      const mapBody = maps[0]?.data.entities.find(
        (/** @type {JsonRecord} */ member) => tacticalActorId(maps[0], member.id) === participant.id,
      );
      const posture = tacticalPostureText(mapBody, maps[0]?.data);
      const selectActor = inspectableCharacters().some((/** @type {JsonRecord} */ item) => item.id === participant.id)
        ? `<button type="button" class="btn btn-secondary btn-sm" ` +
          `data-party-select-actor="${escapeHtml(participant.id)}" aria-pressed="${selectedOnMap}" aria-label="${selectedOnMap ? 'Inspecting' : 'Inspect'} ${escapeHtml(details.name || participant.id)}">` +
          `${selectedOnMap ? 'Inspecting' : 'Inspect'}</button>`
        : '';
      const referencedActions =
        detailSurface === surface
          ? []
          : (detailSurface.actions || []).filter(
              (/** @type {JsonRecord} */ action) =>
                actionBindsActor(action) &&
                controlOffered(detailSurface, action, participant.id) &&
                !actorActions.some((/** @type {JsonRecord} */ item) => item.id === action.id),
            );
      const detailActions = referencedActions.length
        ? `<div class="panel-unit-meta">` +
          referencedActions
            .map(
              (/** @type {JsonRecord} */ action) =>
                `${escapeHtml(action.label || action.id)}${panelActionAvailable(detailSurface, action, participant.id) ? '' : ' (unavailable)'}`,
            )
            .join(' · ') +
          `</div><button type="button" class="btn btn-secondary btn-sm" data-character-action-panel="${escapeHtml(detailSurface.id)}">` +
          `Open ${escapeHtml(detailSurface.title || 'Character')} actions</button>`
        : '';
      const inspection = characterInspection();
      // Suite card: the whole card face is the inspect control; vitals, AP and weapon read at a glance.
      const shortClass = [
        details.class_id || details.class || entity.class_id
          ? panelIdentifierLabel(details.class_id || details.class || entity.class_id)
          : '',
        Number.isFinite(details.level ?? entity.level) ? `L${details.level ?? entity.level}` : '',
      ]
        .filter(Boolean)
        .join(' · ');
      // Adventurer card (fantasy PanelWidget style): an HP medal, the class by name and level, and AC and HP as numbers.
      const adventurer = partyStyle === 'adventurer-cards';
      const adventurerClass =
        Array.isArray(details.classes) && details.classes.length
          ? details.classes
              .map(
                (/** @type {JsonRecord} */ item) =>
                  `${panelIdentifierLabel(item.id || '').replace(/\b\w/g, (/** @type {string} */ letter) => letter.toUpperCase())}${Number.isFinite(item.level) ? ` ${item.level}` : ''}`,
              )
              .join(' / ')
          : shortClass;
      const adventurerVitals = [
        Number.isFinite(entity.armor_class) ? `AC <b>${escapeHtml(entity.armor_class)}</b>` : '',
        Number.isFinite(entity.hp)
          ? `HP <b>${escapeHtml(entity.hp)}</b>${Number.isFinite(entity.max_hp) ? `/${escapeHtml(entity.max_hp)}` : ''}`
          : '',
      ].filter(Boolean);
      const cardFace = adventurer
        ? `${suiteMedal(participant.id, details.name, entity, 40)}<span class="sq-main"><span class="sq-name"><strong>${escapeHtml(details.name || participant.id)}</strong>` +
          (adventurerClass ? `<small>${escapeHtml(adventurerClass)}</small>` : '') +
          '</span>' +
          (adventurerVitals.length
            ? `<span class="sq-bars sq-vitals">${adventurerVitals.map((item) => `<span class="sq-num">${item}</span>`).join('')}</span>`
            : '') +
          '</span>'
        : `${actorTokenMarkup(participant.id, details.name)}<span class="sq-main"><span class="sq-name"><strong>${escapeHtml(details.name || participant.id)}</strong>` +
          (shortClass ? `<small>${escapeHtml(shortClass)}</small>` : '') +
          '</span>' +
          `<span class="sq-bars">${suiteBar(entity.hp, entity.max_hp, 'hp', 'HP') || (Number.isFinite(entity.hp) ? `<span class="sq-num">HP <b>${escapeHtml(entity.hp)}</b></span>` : '')}` +
          `${suitePips(entity.ap, entity.max_ap)}${Number.isFinite(entity.ap) && !suitePips(entity.ap, entity.max_ap) ? `<span class="sq-num">AP <b>${escapeHtml(entity.ap)}</b></span>` : ''}</span>` +
          suiteWeaponLine(entity.weapon) +
          '</span>';
      const selectFace = inspectableCharacters().some((/** @type {JsonRecord} */ item) => item.id === participant.id)
        ? `<button type="button" class="squad-card-face" ` +
          `data-party-select-actor="${escapeHtml(participant.id)}" aria-pressed="${selectedOnMap}" aria-label="${selectedOnMap ? 'Inspecting' : 'Inspect'} ${escapeHtml(details.name || participant.id)}">` +
          `${cardFace}</button>`
        : `<div class="squad-card-face">${cardFace}</div>`;
      void selectActor;
      const markup =
        `<div class="panel-unit squad-card${selectedOnMap ? ' character-inspected' : ''}${acting === participant.id ? ' roster-acting' : ''}" data-panel-entity="${escapeHtml(participant.id)}">` +
        `<div class="panel-unit-heading">${selectFace}` +
        (role ? `<span class="panel-unit-role">${escapeHtml(panelIdentifierLabel(role))}</span>` : '') +
        (acting === participant.id ? '<span class="panel-tag" data-tone="ally">Acting</span>' : '') +
        `</div>` +
        `<div class="roster-vitals">${hpPanelMarkup(entity)}${personalResourceMarkup(entity)}</div>` +
        droneStatusMarkup(entity, (/** @type {string} */ id) => creatureName(id) || displayIdentifier(id)) +
        conditionPanelMarkup(entity) +
        `<details class="roster-inspection" data-character-expansion="${escapeHtml(participant.id)}"${inspection.expanded.includes(participant.id) ? ' open' : ''}><summary aria-label="Details for ${escapeHtml(details.name || participant.id)}">Details</summary>` +
        (controlLabels.length
          ? `<div class="panel-unit-meta">${controlLabels.map(escapeHtml).join(' · ')}</div>`
          : '') +
        characterDetailMarkup(detailSurface, participant.id, true) +
        (posture ? `<div class="panel-unit-meta">${escapeHtml(posture)}</div>` : '') +
        (resources ? `<div class="panel-unit-meta">${escapeHtml(resources)}</div>` : '') +
        (controls || detailActions
          ? `<details class="character-stat-group"><summary>Available actions</summary><div class="ruleset-panel-actions">${controls}</div>${detailActions}</details>`
          : '') +
        '</details>' +
        `</div>`;
      return { markup, drone: mapBodyForActor(participant.id)?.display?.kind === 'drone' };
    });
    const drones = cards.filter((card) => card.drone);
    // Contacts: projected opposing bodies this roster already carries, read-only (no control or inspection).
    // Only a projected side counts; a monster coloured hostile on the map without one is not a contact, and
    // one the Encounter panel lists is not repeated here.
    const fighting = new Set(
      (state.panelProjection?.surfaces || [])
        .filter((/** @type {JsonRecord} */ item) => item.renderer === 'encounter')
        .flatMap((/** @type {JsonRecord} */ item) => encounterOrder(item.data)),
    );
    const contacts = Object.entries(entities)
      .filter(([id, entity]) => {
        if (!entity || typeof entity !== 'object') return false;
        if (participants.some((member) => member.id === id) || controlledActorIds?.has(id)) return false;
        if (fighting.has(id)) return false;
        const display = mapBodyForActor(id)?.display || { side: entity.side };
        return Boolean(display.side) && entityTone(id, display) === 'hostile';
      })
      .map(([id, entity]) => {
        const name = creatureName(id) || displayIdentifier(id);
        return (
          `<div class="squad-card squad-contact${entity.downed ? ' down' : ''}" data-contact-entity="${escapeHtml(id)}">` +
          `<span class="panel-actor-token" data-tone="hostile" data-portrait-actor="${escapeHtml(id)}" aria-hidden="true">${escapeHtml(actorInitials(name))}</span>` +
          `<span class="sq-main"><span class="sq-name"><strong title="${escapeHtml(name)}">${escapeHtml(name)}</strong>` +
          `${entity.class_id ? `<small>${escapeHtml(panelIdentifierLabel(entity.class_id))}</small>` : ''}</span>` +
          `<span class="sq-bars">${
            suiteBar(entity.hp, entity.max_hp, 'hostile', 'HP') ||
            (Number.isFinite(entity.hp) ? `<span class="sq-num">HP <b>${escapeHtml(entity.hp)}</b></span>` : '')
          }</span></span></div>`
        );
      });
    return (
      `<div class="squad-list">` +
      cards
        .filter((card) => !card.drone)
        .map((card) => card.markup)
        .join('') +
      (drones.length
        ? `<div class="roster-group-label">Drones</div>${drones.map((card) => card.markup.replace('class="panel-unit squad-card', 'class="panel-unit squad-card squad-drone')).join('')}`
        : '') +
      (contacts.length ? `<div class="roster-group-label">Contacts</div>${contacts.join('')}` : '') +
      '</div>'
    );
  }
  // Resource values come from committed state; an absent maximum never becomes a guessed bar.
  /** @param {JsonRecord} entity @param {(id: string) => string} names */
  function droneStatusMarkup(entity, names) {
    const rows = [];
    if (typeof entity.controlled_by === 'string' && entity.controlled_by)
      rows.push(`Controlled by ${names(entity.controlled_by)}`);
    const order = entity.standing_order;
    if (order && typeof order === 'object' && order.active === true) {
      rows.push(
        [
          'Standing order',
          typeof order.target === 'string' ? names(order.target) : '',
          typeof order.authorized_fire === 'boolean'
            ? order.authorized_fire
              ? 'fire authorised'
              : 'fire not authorised'
            : '',
          typeof order.collateral_limit === 'string' ? displayIdentifier(order.collateral_limit) : '',
        ]
          .filter(Boolean)
          .join(' · '),
      );
    }
    return rows.length ? `<div class="panel-unit-meta drone-status">${rows.map(escapeHtml).join('<br>')}</div>` : '';
  }
  /** @param {JsonRecord} entity */
  function personalResourceMarkup(entity) {
    const values = [
      ['RES', 'res'],
      ['AP', 'ap'],
    ].filter(([, field]) => Number.isFinite(entity[field]));
    return values.length
      ? `<div class="panel-unit-meta personal-resources">${values
          .map(([label, field]) => {
            const maximum = entity[`max_${field}`];
            return (
              `<span class="resource-stat" data-resource-stat="${field}"><span class="resource-chip" data-resource="${field}">` +
              `${label} ${entity[field]}${Number.isFinite(maximum) ? ` / ${maximum}` : ''}</span>` +
              `${field === 'ap' ? resourcePipsMarkup(entity[field], maximum) : ''}</span>`
            );
          })
          .join('')}</div>`
      : '';
  }
  // Only a declared or checked refusal folds an action away. One whose answer is still to come stays where it
  // was before the redraw, or in the open.
  /** @param {JsonRecord} surface @param {JsonRecord} action @param {string} actorId */
  function actionFolded(surface, action, actorId) {
    if (notOffered(surface, action, actorId)) return true;
    if (!action.checks_required) return false;
    const answer = checkedAnswer(surface, action, actorId);
    return answer
      ? answer.available === false
      : state.foldedActions.has(foldedActionKey(surface.id, actorId, action.id));
  }
  /** The rules' answer for this action, or null until there is one. @param {JsonRecord} surface @param {JsonRecord} action @param {string} actorId */
  function checkedAnswer(surface, action, actorId) {
    const check = state.panelActionChecks.get(panelActionCheckKey(surface, action, actorId));
    return check && !check.pending && !check.failed ? check : null;
  }
  /** @param {unknown[]} place the panel, the character and the action */
  function foldedActionKey(...place) {
    return JSON.stringify(place);
  }
  /** Which actions are folded away in the panels drawn now. @param {PanelElement} container */
  function foldedActions(container) {
    return new Set(
      Array.from(container.querySelectorAll('.character-handling [data-panel-action-id]'), (button) =>
        foldedActionKey(
          button.closest('[data-panel-id]')?.dataset.panelId,
          button.dataset.panelActorId,
          button.dataset.panelActionId,
        ),
      ),
    );
  }
  const foldedCountText = (/** @type {number} */ count) => `${count} unavailable now`;
  // Both places are always drawn, the empty one hidden, so an answer can move an action without a redraw.
  /**
   * @param {JsonRecord} surface @param {string} actorId @param {JsonRecord[]} actions
   * @param {(actions: JsonRecord[]) => string} buttons @param {{ heading?: string, openClass?: string }} [looks]
   */
  function actionPlacesMarkup(surface, actorId, actions, buttons, { heading = 'Actions', openClass = '' } = {}) {
    if (!actions.length) return '';
    const folded = actions.filter((action) => actionFolded(surface, action, actorId));
    const open = actions.filter((action) => !folded.includes(action));
    return (
      `<div class="character-ready-actions"${open.length ? '' : ' hidden'}><span>${heading}</span>` +
      `<div class="ruleset-panel-actions${openClass}">${buttons(open)}</div></div>` +
      `<details class="character-handling" data-character-stat="${escapeHtml(JSON.stringify([actorId, 'handling']))}"${folded.length ? '' : ' hidden'}>` +
      `<summary>${foldedCountText(folded.length)}</summary><div class="ruleset-panel-actions">${buttons(folded)}</div></details>`
    );
  }
  // Moves each answered action to where its answer puts it. The buttons themselves move, so what is wired to
  // them and a fold the player opened are kept. The keyboard follows a button that comes into the open, and
  // goes to the fold's own line when its button is folded away.
  /**
   * @param {PanelElement} container @param {JsonRecord} projection
   * @param {Element | null} keyboardOn what the keyboard was on when the answers came, before they switched any button off
   */
  function placeAnsweredActions(container, projection, keyboardOn) {
    container.querySelectorAll('.character-action-groups').forEach((/** @type {PanelElement} */ group) => {
      const open = group.querySelector?.('.character-ready-actions');
      const fold = group.querySelector?.('.character-handling');
      const surface = projection.surfaces.find((/** @type {JsonRecord} */ item) => item.id === group.dataset.panelId);
      if (!open || !fold || !surface) return;
      const summary = fold.querySelector('summary');
      const openList = open.querySelector('.ruleset-panel-actions');
      const foldList = fold.querySelector('.ruleset-panel-actions');
      if (!summary || !openList || !foldList) return;
      const buttonsIn = (/** @type {PanelElement} */ list) => [...list.querySelectorAll('[data-panel-action-id]')];
      const order = (/** @type {PanelElement} */ button) =>
        surface.actions.findIndex((/** @type {JsonRecord} */ item) => item.id === button.dataset.panelActionId);
      /** @type {PanelElement | null} */
      let refocus = null;
      for (const button of [...buttonsIn(openList), ...buttonsIn(foldList)]) {
        const action = surface.actions[order(button)];
        const actorId = button.dataset.panelActorId;
        if (!action || (action.checks_required && !checkedAnswer(surface, action, actorId))) continue;
        const list = actionFolded(surface, action, actorId) ? foldList : openList;
        if (button.parentElement === list) continue;
        const focused = keyboardOn === button;
        const next = buttonsIn(list).find((item) => order(item) > order(button));
        list.insertBefore(button, next || null);
        if (focused) refocus = list === openList ? button : summary;
      }
      const count = foldList.children.length;
      if (!count && keyboardOn === summary) refocus = openList.querySelector('button:not(:disabled)');
      summary.textContent = foldedCountText(count);
      open.hidden = !openList.children.length;
      fold.hidden = !count;
      refocus?.focus({ preventScroll: true });
    });
  }
  // Use the owning admitted surface so inventory shortcuts retain native bindings and checks.
  /** @param {JsonRecord} surface @param {string} actorId */
  function characterActionMarkup(surface, actorId, equipmentOnly = false) {
    const actions = (surface.actions || []).filter(
      (/** @type {JsonRecord} */ action) =>
        actionBindsActor(action) &&
        !shownAsFeature(surface, action, actorId) &&
        (!equipmentOnly || handlingAction(action)),
    );
    if (!actions.length) return '';
    const stance = surface.data?.entities?.[actorId]?.stance;
    const buttons = (/** @type {JsonRecord[]} */ choices) =>
      choices
        .map(
          (/** @type {JsonRecord} */ action) =>
            `<button type="button" class="btn btn-secondary btn-sm ruleset-panel-action" ` +
            `data-panel-action-id="${escapeHtml(action.id)}" data-panel-actor-id="${escapeHtml(actorId)}" ` +
            `${action.params?.stance != null && action.params.stance === stance ? 'aria-current="true" ' : ''}` +
            `${panelActionState(surface, action, actorId)}>${escapeHtml(action.label || action.id)}</button>`,
        )
        .join('');
    const posture = actions.filter(postureAction);
    const handling = actions.filter((/** @type {JsonRecord} */ action) => !posture.includes(action));
    const plan = weaponReloadPlan(surface.data?.entities?.[actorId]?.weapon, surface.actions);
    // One Reload queues the declared steps this weapon needs; the individual actions stay available below.
    const reload =
      sequenceModeActive() && (plan.steps.length || plan.summary)
        ? `<div class="weapon-reload">` +
          `<button type="button" class="btn btn-primary btn-sm" data-weapon-reload="${escapeHtml(actorId)}" ` +
          `${plan.steps.length && !state.panelCommitPending ? '' : 'disabled'}>Reload</button>` +
          `<span class="weapon-reload-plan">${escapeHtml(plan.steps.length ? `Queues ${plan.summary}` : plan.summary)}</span></div>`
        : '';
    return (
      `<div class="character-action-groups" data-panel-id="${escapeHtml(surface.id)}">` +
      reload +
      (posture.length
        ? `<div class="character-posture"><span>Posture</span><div class="ruleset-panel-actions posture-switch" role="group" aria-label="Posture">${buttons(posture)}</div></div>`
        : '') +
      actionPlacesMarkup(surface, actorId, handling, buttons, {
        heading: equipmentOnly ? 'Equipment actions' : 'Actions',
      }) +
      '</div>'
    );
  }
  // This bounded renderer focuses an admitted participant and reuses the ordinary actor controls.
  /** @param {JsonRecord} surface */
  function renderCharacterPanel(surface) {
    const participants = surface.data?.participants || [];
    const inspection = characterInspection();
    const selected = inspection.id;
    const entities = surface.data?.entities || {};
    const actors = state.panelProjection?.player_control?.actors || [];
    const actorId = selected;
    if (!actorId)
      return (
        characterPickerMarkup() +
        `<div class="panel-empty" data-character-unavailable="${escapeHtml(inspection.unavailableId || '')}">` +
        (inspection.unavailableId ? 'The previously inspected character is unavailable. ' : '') +
        'Choose a character to inspect.</div>'
      );
    const participant = participants.find((/** @type {JsonRecord} */ item) => item.id === actorId);
    const entity = entities[actorId];
    const name =
      creatureName(actorId) || actors.find((/** @type {JsonRecord} */ item) => item.id === actorId)?.name || actorId;
    if (!participant && !entity)
      return (
        characterPickerMarkup() +
        `<div class="panel-empty" data-character-unavailable="${escapeHtml(actorId)}">` +
        `<strong>${escapeHtml(name)}</strong><p>Character details are unavailable for this character.</p></div>`
      );
    const selector = characterPickerMarkup();
    return selector + characterDetailMarkup(surface, actorId);
  }
  // Share the complete admitted detail presentation between Party and Character.
  /** @param {JsonRecord} surface @param {string} actorId */
  function characterDetailMarkup(surface, actorId, compact = false) {
    const participant = surface.data?.participants?.find((/** @type {JsonRecord} */ item) => item.id === actorId);
    const entity = surface.data?.entities?.[actorId] || {};
    const name = creatureName(actorId) || actorId;
    const details = participant?.data || {};
    const level = details.level ?? entity.level;
    const description = [
      details.class_id || details.class || entity.class_id,
      Number.isFinite(level) ? `Level ${level}` : '',
    ]
      .filter(Boolean)
      .map((value) => escapeHtml(panelIdentifierLabel(value)))
      .join(' · ');
    const values = ['aptitudes', 'skills']
      .map((field) => {
        const entries = Object.entries(entity?.[field] || details[field] || {}).filter(([, value]) =>
          Number.isFinite(value),
        );
        return entries.length
          ? `<details class="character-stat-group" data-character-stat="${escapeHtml(JSON.stringify([actorId, field]))}"><summary>${escapeHtml(panelIdentifierLabel(field))}</summary>` +
              entries
                .map(([name, value]) => `<span>${escapeHtml(panelIdentifierLabel(name))} <b>${value}</b></span>`)
                .join('') +
              '</details>'
          : '';
      })
      .join('');
    // The fantasy character sheet draws every character without a carried firearm, caster or not.
    if (
      !compact &&
      panelWidget('unit_list').style === 'character-sheet' &&
      !(entity.weapon && typeof entity.weapon === 'object')
    )
      return grimoireMarkup(surface, actorId, { participant, entity, name, details, values });
    if (!compact) return operatorMarkup(surface, actorId, { participant, entity, name, details, level, values });
    return (
      `<div class="${compact ? 'character-expanded-details' : 'character-hero'}" data-character-details="${escapeHtml(actorId)}"${compact ? '' : ` ${participant ? 'data-panel-entity' : 'data-character-entity'}="${escapeHtml(actorId)}"`}>` +
      (compact
        ? description
          ? `<p class="character-description">${description}</p>`
          : ''
        : `<div class="character-identity">${actorTokenMarkup(actorId, name)}` +
          `<div><small>Inspecting</small><h3><strong>${escapeHtml(name)}</strong></h3>${description ? `<span class="character-description">${description}</span>` : ''}` +
          (details.party_role
            ? `<span class="panel-unit-role">${escapeHtml(panelIdentifierLabel(details.party_role))}</span>`
            : '') +
          '</div></div>') +
      (compact
        ? ''
        : `<div class="character-vitals">${hpPanelMarkup(entity)}${personalResourceMarkup(entity)}</div>` +
          conditionPanelMarkup(entity)) +
      (!compact && weaponCardMarkup(entity)
        ? `<div class="character-loadout"><strong>Ready weapon</strong>${weaponCardMarkup(entity)}`
        : `<div class="character-loadout"><strong>Ready equipment</strong>${weaponReadinessMarkup(entity || {})}` +
          (entity?.weapon?.id ? `<h4>${escapeHtml(panelIdentifierLabel(entity.weapon.id))}</h4>` : '')) +
      weaponSetMarkup(entity) +
      (!compact && entity?.resources
        ? `<div class="character-resources">${heldResources(entity)
            .map(([key, value]) => `<span>${escapeHtml(panelIdentifierLabel(key))}<b>${escapeHtml(value)}</b></span>`)
            .join('')}</div>`
        : '') +
      '</div>' +
      (compact ? '' : characterActionMarkup(surface, actorId)) +
      actionReadinessMarkup(entity || {}, actorId) +
      '</div>' +
      (!participant
        ? '<p class="panel-unit-meta">Full character details are unavailable. These are the selected character’s current combat stats.</p>'
        : '') +
      values
    );
  }
  // Operator (accepted suite): a portrait plate with vitals and posture beside it, then the ready weapon with its
  // rig, readouts, one Reload and the granular handling steps. Only projected values and declared actions appear;
  // no portrait is projected, so the plate shows the initials fallback the suite specifies.
  // The first map surface and its declared, actor-bound cast actions.
  function mapCastActions() {
    const map = (state.panelProjection?.surfaces || []).find((/** @type {JsonRecord} */ item) =>
      ['tactical_grid', 'coordinate_map'].includes(item.renderer),
    );
    return {
      map,
      casts: (map?.actions || []).filter(
        (/** @type {JsonRecord} */ action) => action.intent === 'cast_spell' && actionBindsActor(action),
      ),
    };
  }
  // Caster sheet for an actor without a carried firearm when the map declares cast actions. Every number shown is a
  // projected value and every label is the projected label or one derived from its projected key; no ruleset
  // arithmetic, unit, attribute list or level naming is assumed here.
  // A package-declared, catalogue-derived category per spell (for example `fire_bolt: evocation`). The owning
  // surface's map is preferred; any other surface projecting the same map is the fallback. Absent entries show nothing.
  /** @param {JsonRecord} surface */
  function projectedSpellCategories(surface) {
    const isMap = (/** @type {unknown} */ value) => value && typeof value === 'object' && !Array.isArray(value);
    if (isMap(surface?.data?.spell_categories)) return surface.data.spell_categories;
    const other = (state.panelProjection?.surfaces || []).find((/** @type {JsonRecord} */ item) =>
      isMap(item?.data?.spell_categories),
    );
    return other ? other.data.spell_categories : {};
  }
  // What each spell does in one line, from the Ruleset's projected spell summaries.
  /** @param {JsonRecord} surface @returns {Record<string, string>} */
  function projectedSpellSummaries(surface) {
    const isMap = (/** @type {unknown} */ value) => value && typeof value === 'object' && !Array.isArray(value);
    if (isMap(surface?.data?.spell_summaries)) return surface.data.spell_summaries;
    const other = (state.panelProjection?.surfaces || []).find((/** @type {JsonRecord} */ item) =>
      isMap(item?.data?.spell_summaries),
    );
    return other ? other.data.spell_summaries : {};
  }
  // Roman numerals for the fantasy sheet's numbered resource tiers (1 to 39); other numbers stay as they are.
  /** @param {number} number */
  function romanNumeral(number) {
    if (!Number.isInteger(number) || number < 1 || number > 39) return String(number);
    return (
      'X'.repeat(Math.floor(number / 10)) + ['', 'I', 'II', 'III', 'IV', 'V', 'VI', 'VII', 'VIII', 'IX'][number % 10]
    );
  }
  /** @param {JsonRecord} surface @param {string} actorId @param {SheetParts} parts */
  function grimoireMarkup(surface, actorId, { participant, entity, name, details, values }) {
    const { map, casts } = mapCastActions();
    const categories = projectedSpellCategories(surface);
    const summaries = projectedSpellSummaries(surface);
    const sheet = panelWidget('unit_list');
    const fantasy = sheet.style === 'character-sheet';
    const word = (/** @type {unknown} */ value) =>
      String(panelIdentifierLabel(value || '')).replace(/\b\w/g, (letter) => letter.toUpperCase());
    const initials = (/** @type {string} */ key) =>
      word(key)
        .split(/\s+/)
        .map((part) => part.charAt(0))
        .join('');
    const classes = Array.isArray(details.classes)
      ? details.classes
          .map(
            (/** @type {JsonRecord} */ item) =>
              `${word(item.id)}${Number.isFinite(item.level) ? ` ${item.level}` : ''}`,
          )
          .join(' / ')
      : '';
    // Species, class, then background, each named as what it is: "Elf · Ranger 1 · Soldier background",
    // never "Elf Soldier", which reads as one ancestry.
    const species = typeof details.species === 'string' && details.species ? word(details.species) : '';
    const background =
      typeof details.background === 'string' && details.background ? `${word(details.background)} background` : '';
    const fraction =
      Number.isFinite(entity.hp) && Number.isFinite(entity.max_hp) && entity.max_hp > 0
        ? Math.max(0, Math.min(1, entity.hp / entity.max_hp))
        : null;
    const flask = Number.isFinite(entity.hp)
      ? `<span class="grim-flask" title="${escapeHtml(word('hp'))}"><svg viewBox="0 0 30 40" aria-hidden="true"><defs><clipPath id="flask-${escapeHtml(actorId)}">` +
        `<path d="M11 2h8v9c6 3 9 8 9 14a13 13 0 0 1-26 0c0-6 3-11 9-14z"/></clipPath></defs><path class="fl-glass" d="M11 2h8v9c6 3 9 8 9 14a13 13 0 0 1-26 0c0-6 3-11 9-14z"/>` +
        (fraction === null
          ? ''
          : `<rect class="fl-liquid" clip-path="url(#flask-${escapeHtml(actorId)})" x="0" y="${(39 - 28 * fraction).toFixed(1)}" width="30" height="40"/>`) +
        `</svg><b>${escapeHtml(entity.hp)}${Number.isFinite(entity.max_hp) ? `<small>/${escapeHtml(entity.max_hp)}</small>` : ''}</b><small>HP</small></span>`
      : '';
    const shield = Number.isFinite(entity.armor_class)
      ? `<span class="grim-shield" title="${escapeHtml(word('armor_class'))}"><svg viewBox="0 0 24 24" aria-hidden="true"><path d="M12 3l7 3v6c0 5-3 8-7 9-4-1-7-4-7-9V6z"/></svg>` +
        `<b>${escapeHtml(entity.armor_class)}</b><small>${escapeHtml(initials('armor_class'))}</small></span>`
      : '';
    // The distance unit is the map's own projected grid unit; without one the value stands alone.
    const unit = map?.data?.map?.grid?.unit;
    const speedValue = entity.speed ?? details.speed;
    const speed = Number.isFinite(speedValue)
      ? `<span class="grim-speed"><b>${escapeHtml(speedValue)}</b><small>${escapeHtml([unit, word('speed')].filter(Boolean).join(' · '))}</small></span>`
      : '';
    // Numbered resource families (key_1 … key_n) read as one ribbon labelled from their shared projected key.
    /** @type {Map<string, [number, number, string][]>} */
    const families = new Map();
    for (const [key, value] of heldResources(entity)) {
      const match = /^(.+?)_(\d+)$/.exec(key);
      if (!match || !Number.isInteger(value)) continue;
      if (!families.has(match[1])) families.set(match[1], []);
      /** @type {[number, number, string][]} */ (families.get(match[1])).push([Number(match[2]), value, key]);
    }
    families.forEach((items) => items.sort((a, b) => a[0] - b[0]));
    const familyKeys = new Set(
      Array.from(families.values())
        .flat()
        .map((item) => item[2]),
    );
    // A cast template becomes one card per spell this actor can cast (the map projects the list per actor);
    // a fixed cast is one card for its declared spell.
    const body = (map?.data?.entities || []).find(
      (/** @type {JsonRecord} */ item) => item.actor_ref === actorId || item.id === actorId,
    );
    const choicesFor = (/** @type {JsonRecord} */ action) =>
      mapCastableSpells(body).filter(
        (/** @type {JsonRecord} */ item) => !item.targeting || item.targeting.action === action.id,
      );
    const castCards = (/** @type {JsonRecord} */ action) => {
      if (!Object.values(action.bindings || {}).includes('spell')) return [spellCard(action)];
      const choices = choicesFor(action);
      return choices.map((/** @type {JsonRecord} */ choice) =>
        spellCard(action, { spell: choice.spell, slot: readySlot(map, action, body?.id, choice), label: choice.label }),
      );
    };
    /** @param {JsonRecord} action @param {{ spell: string, slot: string, label: string } | null} [choice] */
    const spellReason = (action, choice = null) =>
      spellCardBlockedReason(
        map,
        action,
        body?.id,
        choice || { spell: action.params?.spell, slot: action.params?.slot_resource },
      );
    /** @param {JsonRecord} action @param {{ spell: string, slot: string, label: string } | null} [choice] */
    const spellCard = (action, choice = null) => {
      const resource = choice ? choice.slot : action.params?.slot_resource;
      const spell = choice ? choice.spell : action.params?.spell;
      const label = choice ? choice.label : action.label || panelIdentifierLabel(action.id);
      const category = typeof categories[spell] === 'string' ? categories[spell].trim() : '';
      const count = resource ? entity.resources?.[resource] : undefined;
      const inputs = Object.values(action.bindings || {});
      const instruction = inputs.includes('targets')
        ? 'choose creatures'
        : inputs.includes('orientation')
          ? 'choose a direction'
          : inputs.includes('aim_point')
            ? 'choose a point'
            : inputs.includes('target')
              ? 'choose a target'
              : 'cast on yourself';
      return spellCardMarkup({
        attributes:
          `data-grimoire-cast="${escapeHtml(action.id)}" data-grimoire-map="${escapeHtml(map.id)}" ` +
          (body ? `data-grimoire-actor="${escapeHtml(body.id)}" ` : '') +
          (choice
            ? `data-grimoire-spell="${escapeHtml(choice.spell)}" data-grimoire-slot="${escapeHtml(choice.slot)}" `
            : '') +
          (category ? `data-spell-category="${escapeHtml(category)}" ` : '') +
          `aria-label="Ready ${escapeHtml(label)}: ${instruction} on ${escapeHtml(map.title || 'the map')}"`,
        icon: suiteIcon(suiteActionIcon(action) || 'burstarea'),
        label,
        level: spellLevelLabel(resource),
        summary: typeof summaries[spell] === 'string' ? summaries[spell].trim() : '',
        school: category ? word(category) : '',
        left: Number.isInteger(count) ? count : null,
        reason: spellReason(action, choice),
        sharedReason,
      });
    };
    // A reason every card shares (another character's turn, Sylvia responding) is said once.
    /** @type {string[]} */
    const cardReasons = casts.flatMap((/** @type {JsonRecord} */ action) =>
      Object.values(action.bindings || {}).includes('spell')
        ? choicesFor(action).map((/** @type {JsonRecord} */ choice) =>
            spellReason(action, {
              spell: choice.spell,
              slot: readySlot(map, action, body?.id, choice),
              label: choice.label,
            }),
          )
        : [spellReason(action)],
    );
    const sharedReason =
      cardReasons.length > 1 && cardReasons.every((reason) => reason && reason === cardReasons[0])
        ? cardReasons[0]
        : '';
    // Projected scores as projected, in projected order; membership in a projected proficiency list is highlighted.
    // A declared ability order (a field of the character-sheet style) places those first; the rest follow as projected.
    const abilityOrder = Array.isArray(sheet.fields.abilities) ? sheet.fields.abilities : [];
    const abilityRank = (/** @type {string} */ key) =>
      abilityOrder.includes(key) ? abilityOrder.indexOf(key) : abilityOrder.length;
    const abilities =
      details.abilities && typeof details.abilities === 'object'
        ? Object.entries(details.abilities)
            .filter(([, score]) => Number.isFinite(score))
            .sort(([a], [b]) => abilityRank(a) - abilityRank(b))
        : [];
    const savesKey = 'saving_throw_proficiencies';
    const saves = Array.isArray(details[savesKey]) ? details[savesKey] : [];
    const otherResources = heldResources(entity).filter(([key]) => !familyKeys.has(key));
    // A character with nothing the map can cast (a fighter, a companion) gets no spell heading at all.
    const spellCards = casts.flatMap(castCards);
    const mapSpells = new Set(
      casts.flatMap((/** @type {JsonRecord} */ action) =>
        Object.values(action.bindings || {}).includes('spell')
          ? choicesFor(action).map((/** @type {JsonRecord} */ choice) => choice.spell)
          : [action.params?.spell],
      ),
    );
    return (
      `<div class="character-hero grimoire" data-character-details="${escapeHtml(actorId)}" ${participant ? 'data-panel-entity' : 'data-character-entity'}="${escapeHtml(actorId)}">` +
      `<header class="grim-head"><div class="grim-plinth" role="img" data-portrait-actor="${escapeHtml(actorId)}" data-portrait-name="${escapeHtml(name)}" aria-label="${escapeHtml(name)}: initials (no portrait projected)"><b>${escapeHtml(actorInitials(name))}</b><small>no portrait · initials</small></div>` +
      `<div class="grim-id"><small class="op-kicker">Inspecting</small><h3><strong>${escapeHtml(name)}</strong></h3><p>${escapeHtml([species, classes, background].filter(Boolean).join(' · '))}</p>` +
      `<div class="grim-vitals">${flask}${shield}${speed}</div></div></header>` +
      conditionPanelMarkup(entity) +
      (spellCards.length
        ? `<section class="grim-book" ${sharedReason ? `data-grimoire-shared-why="${escapeHtml(sharedReason)}"` : ''}><span class="grim-sec">Prepared · choose, then target on the ${escapeHtml(map.title || 'map')}</span>` +
          (sharedReason ? `<p class="grim-book-why" role="note">${escapeHtml(sharedReason)}</p>` : '') +
          `${spellCards.join('')}</section>`
        : '') +
      Array.from(
        families,
        ([prefix, items]) =>
          `<section class="grim-slots" aria-label="${escapeHtml(word(prefix))}"><span class="grim-sec">${escapeHtml(word(prefix))}</span>` +
          `<div class="grim-ribbon">${items
            .map(
              ([number, value, key]) =>
                `<span class="grim-tier" title="${escapeHtml(word(key))}: ${escapeHtml(value)}"><small>${escapeHtml(fantasy ? romanNumeral(number) : number)}</small>` +
                `${'<i class="on"></i>'.repeat(Math.min(value, 6))}${value === 0 ? '<em>0</em>' : ''}</span>`,
            )
            .join('')}</div></section>`,
      ).join('') +
      (abilities.length
        ? `<div class="grim-runes" role="list" aria-label="${escapeHtml(word('abilities'))}">${abilities
            .map(
              ([key, score]) =>
                `<span role="listitem" class="grim-rune${saves.includes(key) ? ' save' : ''}" title="${escapeHtml(word(key))} ${escapeHtml(score)}${saves.includes(key) ? ` · ${escapeHtml(word(savesKey))}` : ''}">` +
                `<small>${escapeHtml(String(key).slice(0, 3).toUpperCase())}</small><b>${escapeHtml(score)}</b></span>`,
            )
            .join('')}</div>`
        : '') +
      `<div class="character-loadout grim-gear">${weaponSetMarkup(entity)}</div>` +
      featureTilesMarkup(surface, actorId, otherResources) +
      characterFeaturesMarkup(surface, actorId) +
      preparedSpellAskMarkup(entity, mapSpells, spellCards.length > 0, word, categories, summaries) +
      proficiencyMarkup(surface, actorId, details, entity, word) +
      characterActionMarkup(surface, actorId) +
      actionReadinessMarkup(entity || {}, actorId) +
      (!participant
        ? '<p class="panel-unit-meta">Full character details are unavailable. These are the selected character’s current combat stats.</p>'
        : '') +
      values +
      '</div>'
    );
  }
  /**
   * The prepared spells the panels can't cast, as buttons that start the sentence to the GM:
   * every one out of combat, and in a fight those the map doesn't offer.
   * @param {JsonRecord} entity
   * @param {Set<unknown>} mapSpells  the spells the map offers this character as cards
   * @param {boolean} mapListed  whether the sheet already lists spells the map can cast
   * @param {(value: unknown) => string} word
   * @param {Record<string, string>} categories
   * @param {Record<string, string>} summaries  what each spell does, in one line
   */
  function preparedSpellAskMarkup(entity, mapSpells, mapListed, word, categories, summaries) {
    const prepared = Array.isArray(entity.prepared_spells)
      ? entity.prepared_spells.filter((/** @type {unknown} */ spell) => typeof spell === 'string' && spell)
      : [];
    const asks = prepared.filter((/** @type {string} */ spell) => !mapSpells.has(spell));
    if (!asks.length) return '';
    const heading = mapListed ? 'More prepared spells · ask the GM' : 'Prepared spells · ask the GM to cast';
    return (
      `<section class="grim-book grim-asks" aria-label="${escapeHtml(heading)}"><span class="grim-sec">${escapeHtml(heading)}</span>` +
      asks
        .map((/** @type {string} */ spell) => {
          const label = word(spell);
          const category = typeof categories[spell] === 'string' ? word(categories[spell].trim()) : '';
          const summary = typeof summaries[spell] === 'string' ? summaries[spell].trim() : '';
          return (
            `<button type="button" class="grim-ask" data-grimoire-ask="${escapeHtml(label)}" ` +
            `aria-label="Cast ${escapeHtml(label)}: start the message to the GM">` +
            `<span class="grim-spell-main"><b>${escapeHtml(label)}</b>${category ? `<small>${escapeHtml(category)}</small>` : ''}` +
            `${summary ? `<small class="grim-spell-summary">${escapeHtml(summary)}</small>` : ''}</span>` +
            `<span class="grim-ask-chip">Ask the GM</span></button>`
          );
        })
        .join('') +
      '</section>'
    );
  }
  /**
   * The groups of finished lines the Ruleset gives for this character, by group id. The page works
   * out none of them. A group for every creature is no part of a character's sheet.
   * @param {JsonRecord} surface @param {string} actorId
   * @returns {[string, { label: string, rows: JsonRecord[] }][]}
   */
  function characterLineGroups(surface, actorId) {
    const lines = surface.data?.character_lines;
    if (!lines || !Object.hasOwn(lines, actorId)) return [];
    return Object.entries(lines[actorId])
      .filter(([, group]) => group?.creatures !== true)
      .map(([id, group]) => [
        id,
        { label: String(group?.label ?? ''), rows: Array.isArray(group?.rows) ? group.rows : [] },
      ]);
  }
  /**
   * A row's name and number. `bonus` shows the number with its sign.
   * @param {JsonRecord} row @param {boolean} bonus
   */
  function characterLineName(row, bonus) {
    if (!Number.isFinite(row.number)) return `<b>${escapeHtml(row.text)}</b>`;
    const number = bonus && row.number >= 0 ? `+${row.number}` : String(row.number).replace('-', '−');
    return `<b>${escapeHtml(row.text)}</b> <span class="grim-line-number">${escapeHtml(number)}</span>`;
  }
  /**
   * What the character's features do: each group the Ruleset gives under its own label, a row to a
   * line. Those in `drawn` have a place of their own on the sheet.
   * @param {JsonRecord} surface @param {string} actorId @param {string[]} [drawn]
   */
  function characterLinesMarkup(surface, actorId, drawn = []) {
    return characterLineGroups(surface, actorId)
      .filter(([id, group]) => group.rows.length && !drawn.includes(id))
      .map(
        ([id, group]) =>
          `<section class="grim-lines" data-character-lines="${escapeHtml(id)}"><span class="grim-sec">${escapeHtml(group.label)}</span><ul>` +
          group.rows
            .map(
              (row) =>
                `<li${row.marked ? ' class="marked"' : ''}>${characterLineName(row, id === 'skill_proficiencies')}` +
                `${row.note ? `<small>${escapeHtml(row.note)}</small>` : ''}</li>`,
            )
            .join('') +
          '</ul></section>',
      )
      .join('');
  }
  /**
   * What the character is trained in and the feats they have, from the character's own record;
   * its Expertise skills are kept with its current state. When the Ruleset gives every skill with
   * its bonus, those stand in for the record's list and the trained ones are marked.
   * @param {JsonRecord} surface @param {string} actorId
   * @param {JsonRecord} details @param {JsonRecord | undefined} entity @param {(value: unknown) => string} word
   */
  function proficiencyMarkup(surface, actorId, details, entity, word) {
    /** @type {JsonRecord} */
    const record = { ...details, expertise: entity?.expertise_skills };
    const skillsField = 'skill_proficiencies';
    const skills = characterLineGroups(surface, actorId).find(([id]) => id === skillsField)?.[1].rows || [];
    const skillLines = skills.length
      ? `<div class="grim-proficiency" data-proficiency="${skillsField}"><small>Skills</small><ul class="grim-skills">` +
        skills
          .map((row) =>
            row.marked
              ? `<li class="marked">${characterLineName(row, true)}<span class="visually-hidden"> proficient</span></li>`
              : `<li>${characterLineName(row, true)}</li>`,
          )
          .join('') +
        '</ul></div>'
      : '';
    const groups = [
      [skillsField, 'Skills'],
      ['expertise', 'Expertise'],
      ['tool_proficiencies', 'Tools'],
      ['weapon_proficiencies', 'Weapons'],
      ['armor_proficiencies', 'Armour'],
      ['origin_feats', 'Feats'],
      ['feats', 'Feats'],
    ]
      .map(([field, title]) => {
        if (field === skillsField && skillLines) return skillLines;
        const items = Array.isArray(record[field])
          ? record[field].filter((/** @type {unknown} */ item) => typeof item === 'string' && item)
          : [];
        return items.length
          ? `<div class="grim-proficiency" data-proficiency="${escapeHtml(field)}"><small>${escapeHtml(title)}</small>` +
              `<span>${items.map((/** @type {string} */ item) => escapeHtml(word(item.replace(/^musical_instrument_/, '')))).join(', ')}</span></div>`
          : '';
      })
      .join('');
    return (
      characterLinesMarkup(surface, actorId, [skillsField]) +
      (groups
        ? `<section class="grim-proficiencies"><span class="grim-sec">Proficiencies</span>${groups}</section>`
        : '')
    );
  }
  /** @param {JsonRecord} surface @param {string} actorId @param {SheetParts} parts */
  function operatorMarkup(surface, actorId, { participant, entity, name, details, level, values }) {
    // The caster sheet is chosen only from declared map actions, never from which stat fields an entity happens to carry.
    if (!(entity.weapon && typeof entity.weapon === 'object') && mapCastActions().casts.length)
      return grimoireMarkup(surface, actorId, { participant, entity, name, details, values });
    const classId = details.class_id || details.class || entity.class_id;
    const actions = (surface.actions || []).filter(
      (/** @type {JsonRecord} */ action) => actionBindsActor(action) && !shownAsFeature(surface, action, actorId),
    );
    const button = (/** @type {JsonRecord} */ action, /** @type {string} */ cls, label = action.label || action.id) =>
      `<button type="button" class="${cls} ruleset-panel-action" data-panel-action-id="${escapeHtml(action.id)}" ` +
      `data-panel-actor-id="${escapeHtml(actorId)}" ` +
      `${action.params?.stance != null && action.params.stance === entity.stance ? 'aria-current="true" ' : ''}` +
      `${panelActionState(surface, action, actorId)}>${suiteIcon(suiteActionIcon(action))}` +
      `<span>${escapeHtml(label)}</span></button>`;
    const posture = actions.filter(postureAction);
    const handling = actions.filter((/** @type {JsonRecord} */ action) => !posture.includes(action));
    const weapon = entity.weapon && typeof entity.weapon === 'object' ? entity.weapon : null;
    const manip = weapon ? handling.filter(weaponStep) : [];
    const other = handling.filter((/** @type {JsonRecord} */ action) => !manip.includes(action));
    const opSwitch = (() => {
      const choices = inspectableCharacters().filter((/** @type {JsonRecord} */ item) => playerControlsActor(item.id));
      if (choices.length < 2) return '';
      return `<nav class="op-switch" aria-label="Operator">${choices
        .map(
          (/** @type {JsonRecord} */ item) =>
            `<button type="button" class="op-pick${item.id === actorId ? ' on' : ''}" data-operator-pick="${escapeHtml(item.id)}" ` +
            `aria-pressed="${item.id === actorId}" aria-label="Show ${escapeHtml(item.name)} in ${escapeHtml(surface.title || 'Character')}">` +
            `${actorTokenMarkup(item.id, item.name)}<span>${escapeHtml(item.name)}</span></button>`,
        )
        .join('')}</nav>`;
    })();
    const chevrons = [classId ? panelIdentifierLabel(classId) : '', Number.isFinite(level) ? `L${level}` : ''].filter(
      Boolean,
    );
    const description = [classId, Number.isFinite(level) ? `Level ${level}` : '']
      .filter(Boolean)
      .map((value) => escapeHtml(panelIdentifierLabel(value)))
      .join(' · ');
    const hero =
      `<section class="op-hero"><div class="op-art no-art" role="img" data-portrait-actor="${escapeHtml(actorId)}" data-portrait-name="${escapeHtml(name)}" aria-label="${escapeHtml(name)}: initials (no portrait projected)">` +
      `<div class="op-monogram"><b>${escapeHtml(actorInitials(name))}</b><span>No portrait · initials</span></div>` +
      (chevrons.length
        ? `<div class="op-chevrons">${chevrons.map((text) => `<span>${escapeHtml(text)}</span>`).join('')}</div>`
        : '') +
      '</div>' +
      `<div class="op-stats"><small class="op-kicker">Inspecting</small><h3><strong>${escapeHtml(name)}</strong></h3>` +
      (details.party_role
        ? `<span class="panel-unit-role">${escapeHtml(panelIdentifierLabel(details.party_role))}</span>`
        : '') +
      (description ? `<span class="character-description op-kicker">${description}</span>` : '') +
      `<div class="character-vitals" aria-hidden="true">${suiteStatRow('HP', entity, 'hp', 'hp')}${suiteStatRow('RES', entity, 'res', 'res')}${suiteStatRow('AP', entity, 'ap', 'ap')}</div>` +
      `<div class="op-kicker">${hpPanelMarkup(entity)}${personalResourceMarkup(entity)}</div>` +
      (posture.length
        ? `<div class="op-stances posture-switch" role="group" aria-label="Posture">${posture
            .map((/** @type {JsonRecord} */ action) =>
              button(
                action,
                'op-stance',
                String(action.label || action.id)
                  .replace(/^Go\s+/i, '')
                  .replace(/^\w/, (letter) => letter.toUpperCase()),
              ),
            )
            .join('')}</div>`
        : '') +
      '</div></section>';
    let weaponSection;
    if (weapon) {
      const chamber = typeof weapon.chamber === 'string' ? weapon.chamber.toLowerCase() : '';
      const rounds = weapon.magazine?.rounds;
      const capacity = weapon.feed === 'TUBE' ? weapon.tube_capacity : weapon.magazine?.capacity;
      const spares = Array.isArray(weapon.spare_magazines)
        ? weapon.spare_magazines.filter((/** @type {JsonRecord} */ item) => Number.isFinite(item?.rounds))
        : [];
      const retained = Array.isArray(weapon.retained_magazines) ? weapon.retained_magazines : null;
      const phase =
        weapon.needs_cycle === true && weapon.chamber === 'SPENT'
          ? 'Spent case chambered · cycle before firing'
          : weapon.needs_cycle === true
            ? 'Chamber empty · cycle to feed a round'
            : weapon.chamber === 'EMPTY'
              ? 'Chamber empty'
              : weapon.chamber === 'SPENT'
                ? 'Spent case chambered'
                : 'Ready';
      const cell = (/** @type {string} */ label, /** @type {unknown} */ value) =>
        value == null || value === '' ? '' : `<span><small>${label}</small><b>${value}</b></span>`;
      const readouts = [
        cell(
          weapon.feed === 'TUBE' ? 'Tube' : 'Mag',
          Number.isFinite(rounds)
            ? `${escapeHtml(rounds)}${Number.isFinite(capacity) ? `<i>/${escapeHtml(capacity)}</i>` : ''}`
            : null,
        ),
        cell(
          'Spares',
          weapon.feed === 'TUBE'
            ? Number.isFinite(weapon.spare_shells)
              ? `${escapeHtml(weapon.spare_shells)}<i> sh</i>`
              : null
            : Array.isArray(weapon.spare_magazines)
              ? escapeHtml(spares.length)
              : null,
        ),
        cell('Retained', retained ? escapeHtml(retained.length) : null),
        cell('Recoil', Number.isFinite(weapon.current_recoil) ? escapeHtml(weapon.current_recoil) : null),
        cell(
          'Dmg · Pen',
          Number.isFinite(weapon.damage)
            ? `${escapeHtml(weapon.damage)}${Number.isFinite(weapon.material_pen) ? `<i> · ${escapeHtml(weapon.material_pen)}${Number.isFinite(weapon.target_pen) ? `/${escapeHtml(weapon.target_pen)}` : ''}</i>` : ''}`
            : null,
        ),
      ]
        .filter(Boolean)
        .join('');
      const facts = [
        Array.isArray(weapon.fire_modes) && weapon.fire_modes.length
          ? weapon.fire_modes.map((/** @type {unknown} */ mode) => displayIdentifier(String(mode))).join(' · ')
          : '',
        Array.isArray(weapon.range_breakpoints_m) && weapon.range_breakpoints_m.length
          ? `Range ${weapon.range_breakpoints_m.join(' / ')} m`
          : '',
        Number.isFinite(weapon.reload_ap) ? `Base reload ${weapon.reload_ap} AP` : '',
        Number.isFinite(weapon.cycle_ap) && weapon.cycle_ap > 0 ? `Cycle ${weapon.cycle_ap} AP` : '',
      ].filter(Boolean);
      const plan = weaponReloadPlan(weapon, surface.actions);
      const reload =
        sequenceModeActive() && (plan.steps.length || plan.summary)
          ? `<div class="op-reload weapon-reload" role="group" aria-label="Reload sequence">` +
            `<button type="button" class="suite-act op-reload-btn" data-weapon-reload="${escapeHtml(actorId)}" ` +
            `${plan.steps.length && !state.panelCommitPending ? '' : 'disabled'}>${suiteIcon('reload')}<span>Reload</span></button>` +
            `<p class="op-reload-plan"><small>Sequence</small><span class="weapon-reload-plan">${escapeHtml(plan.steps.length ? `Queues ${plan.summary}` : plan.summary)}</span></p></div>`
          : '';
      weaponSection =
        `<section class="op-weapon character-loadout" data-rig-owner="${escapeHtml(actorId)}">` +
        `<header class="op-weapon-head"><strong>${escapeHtml(panelIdentifierLabel(weapon.label || weapon.id || 'Weapon'))}</strong>` +
        (weapon.mechanism
          ? `<span class="suite-tag">${weapon.mechanism === 'SELF_LOADING' ? 'Self-loading' : 'Manual action'}</span>`
          : '') +
        (weapon.feed
          ? `<span class="suite-tag">${weapon.feed === 'TUBE' ? 'Tube feed' : weapon.feed === 'BELT' ? 'Belt' : 'Detachable mag'}</span>`
          : '') +
        (chamber
          ? `<span class="op-chamber" data-chamber="${escapeHtml(chamber)}" title="Chamber state (authoritative)">● ${chamber === 'live' ? 'Live round' : chamber === 'spent' ? 'Spent case' : panelIdentifierLabel(chamber)}</span>`
          : '') +
        `</header><div class="op-rig-stage" data-rig-stage="${escapeHtml(actorId)}">${weaponRigMarkup(weapon)}</div>` +
        `<div class="op-rig-phase" data-rig-phase="${escapeHtml(actorId)}" aria-live="polite">${phase === 'Ready' ? 'Ready' : `<span class="warn">${escapeHtml(phase)}</span>`}</div>` +
        (readouts ? `<div class="op-readouts">${readouts}</div>` : '') +
        (facts.length
          ? `<div class="op-weapon-facts">${facts.map((fact) => `<span>${escapeHtml(fact)}</span>`).join('')}</div>`
          : '') +
        reload +
        (manip.length
          ? `<div class="op-manip" role="group" aria-label="Weapon handling · individual steps" data-panel-id="${escapeHtml(surface.id)}">` +
            manip.map((/** @type {JsonRecord} */ action) => button(action, 'suite-act')).join('') +
            '</div>'
          : '') +
        '</section>';
    } else {
      weaponSection = `<div class="character-loadout"><strong>Ready equipment</strong>${weaponReadinessMarkup(entity || {})}</div>`;
    }
    const resources = featureTilesMarkup(surface, actorId, entity?.resources ? heldResources(entity) : []);
    return (
      `<div class="character-hero operator" data-character-details="${escapeHtml(actorId)}" ${participant ? 'data-panel-entity' : 'data-character-entity'}="${escapeHtml(actorId)}">` +
      opSwitch +
      hero +
      conditionPanelMarkup(entity) +
      weaponSection +
      weaponSetMarkup(entity) +
      resources +
      characterFeaturesMarkup(surface, actorId) +
      (other.length
        ? `<div class="character-action-groups" data-panel-id="${escapeHtml(surface.id)}">` +
          actionPlacesMarkup(
            surface,
            actorId,
            other,
            (actions) => actions.map((action) => button(action, 'suite-act')).join(''),
            { openClass: ' op-actions' },
          ) +
          '</div>'
        : '') +
      actionReadinessMarkup(entity || {}, actorId) +
      (!participant
        ? '<p class="panel-unit-meta">Full character details are unavailable. These are the selected character’s current combat stats.</p>'
        : '') +
      characterLinesMarkup(surface, actorId) +
      values +
      '</div>'
    );
  }
  // The creatures the Encounter panel lists, in turn order: none while no fight is on.
  /** @param {JsonRecord} data @returns {string[]} */
  function encounterOrder(data) {
    const combat = data?.combat;
    if (combat?.encounter_active !== true) return [];
    const turnOrderIds = Array.isArray(combat.order)
      ? combat.order
          .map((/** @type {JsonRecord} */ entry) =>
            typeof entry === 'string' ? entry : entry && (entry.entity_id || entry.id),
          )
          .filter(Boolean)
      : [];
    return [
      ...new Set(
        (turnOrderIds.length ? turnOrderIds : [combat.order_first, combat.order_second, combat.current_actor]).filter(
          Boolean,
        ),
      ),
    ];
  }
  /** @param {JsonRecord} data */
  function renderEncounterPanel(data) {
    const combat = data && data.combat && typeof data.combat === 'object' ? data.combat : {};
    if (combat.encounter_active !== true) return '';
    const entities = data && data.entities && typeof data.entities === 'object' ? data.entities : {};
    const participants = data && Array.isArray(data.participants) ? data.participants : [];
    const names = Object.fromEntries([
      ...Object.keys(entities).map((id) => [id, creatureName(id) || id]),
      ...participants.map((/** @type {JsonRecord} */ entry) => [entry.id, creatureName(entry.id) || entry.id]),
    ]);
    const orderedIds = encounterOrder(data);
    const header =
      `<div class="ladder-head"><div class="ladder-seal" aria-hidden="true"><small>Round</small><b>${escapeHtml(combat.round || 1)}</b></div>` +
      `<div class="panel-unit-meta">Round ${escapeHtml(combat.round || 1)} · ` +
      `Current: ${escapeHtml(names[combat.current_actor] || combat.current_actor || '—')}</div></div>`;
    const place = (/** @type {string} */ id) => orderedIds.indexOf(id) + 1;
    // A package-declared map of each actor's recorded turn-order value; an actor without one shows only its place.
    const orderValues = data && data.order_values && typeof data.order_values === 'object' ? data.order_values : {};
    const orderValue = (/** @type {string} */ id) => (Number.isFinite(orderValues[id]) ? orderValues[id] : null);
    const current = orderedIds.indexOf(combat.current_actor);
    const rotated = current < 0 ? orderedIds : [...orderedIds.slice(current), ...orderedIds.slice(0, current)];
    // The dead have no turn to come. One is shown as dead only where the player can know it: a party member, a body
    // the map shows, or a fight without a map. Any other is left out, and nothing says so.
    const mapped = (state.panelProjection?.surfaces || []).some(
      (/** @type {JsonRecord} */ item) =>
        ['tactical_grid', 'coordinate_map'].includes(item.renderer) && item.data?.entities?.length > 0,
    );
    const dead = (/** @type {string} */ id) => entities[id]?.is_alive === false;
    const knownDead = (/** @type {string} */ id) =>
      dead(id) &&
      (!mapped ||
        participants.some((/** @type {JsonRecord} */ entry) => entry.id === id) ||
        Boolean(mapBodyForActor(id)));
    const card = (/** @type {string} */ id, /** @type {number} */ index) => {
      const entity = entities[id] || {};
      const now = id === combat.current_actor;
      const fallen = knownDead(id);
      const participant = participants.find((/** @type {JsonRecord} */ entry) => entry.id === id)?.data || {};
      const classes = Array.isArray(participant.classes)
        ? participant.classes
            .map(
              (/** @type {JsonRecord} */ item) =>
                `${String(panelIdentifierLabel(item.id || '')).replace(/\b\w/g, (letter) => letter.toUpperCase())}${Number.isFinite(item.level) ? ` ${item.level}` : ''}`,
            )
            .join(' / ')
        : '';
      const vitals = [
        Number.isFinite(entity.armor_class) ? `AC ${entity.armor_class}` : '',
        Number.isFinite(entity.hp) ? `${entity.hp}${Number.isFinite(entity.max_hp) ? `/${entity.max_hp}` : ''} HP` : '',
        orderValue(id) === null ? `Turn order ${place(id)}` : `Turn order ${place(id)} (${orderValue(id)})`,
      ].filter(Boolean);
      const tone = entityTone(id);
      const medal = suiteMedal(id, names[id], entity, now ? 64 : 34);
      if (now)
        return (
          `<section class="panel-unit ladder-now turn-current${fallen ? ' down' : ''}" data-panel-entity="${escapeHtml(id)}" data-tone="${tone}" aria-label="Acting now">` +
          `${medal}<div class="ladder-now-text"><span class="ladder-now-tag">Acting now</span><strong>${escapeHtml(names[id] || id)}</strong>` +
          `<span class="ladder-now-class">${escapeHtml(classes || panelIdentifierLabel(entity.creature_kind || 'creature'))} · ${fallen ? 'Dead' : 'Current turn'}</span>` +
          (vitals.length
            ? `<span class="ladder-vitals">${vitals.map((item) => `<span>${escapeHtml(item)}</span>`).join('')}</span>`
            : '') +
          conditionPanelMarkup(entity) +
          '</div></section>'
        );
      return (
        `<div class="panel-unit ladder-rung${fallen ? ' down' : ''}" data-panel-entity="${escapeHtml(id)}" data-tone="${tone}">` +
        (fallen
          ? ''
          : orderValue(id) === null
            ? `<span class="ladder-init" aria-label="Turn order ${place(id)}">${place(id)}</span>`
            : `<span class="ladder-init has-value" data-order-value="${escapeHtml(orderValue(id))}" aria-label="Turn order ${place(id)}, order value ${escapeHtml(orderValue(id))}" ` +
              `title="Turn order ${place(id)} · order value ${escapeHtml(orderValue(id))}">${escapeHtml(orderValue(id))}</span>`) +
        medal +
        `<span class="ladder-name"><strong>${escapeHtml(names[id] || id)}</strong><small>${escapeHtml(
          [
            Number.isFinite(entity.armor_class) ? `AC ${entity.armor_class}` : '',
            Number.isFinite(entity.hp)
              ? `${entity.hp}${Number.isFinite(entity.max_hp) ? `/${entity.max_hp}` : ''} HP`
              : '',
          ]
            .filter(Boolean)
            .join(' · ') || panelIdentifierLabel(entity.creature_kind || 'creature'),
        )}</small></span>${fallen ? '' : `<span class="ladder-in">in ${index}</span>`}` +
        conditionPanelMarkup(entity) +
        '</div>'
      );
    };
    const units = rotated.filter((id) => id === combat.current_actor || !dead(id)).map(card);
    const fallenUnits = rotated.filter((id) => id !== combat.current_actor && knownDead(id)).map(card);
    return (
      `<div class="ladder">${header}${units[0] || ''}` +
      (units.length > 1
        ? `<span class="ladder-sec">Up next</span><div class="ladder-list">${units.slice(1).join('')}</div>`
        : '') +
      (fallenUnits.length
        ? `<span class="ladder-sec">Dead (${fallenUnits.length})</span><div class="ladder-list ladder-dead">${fallenUnits.join('')}</div>`
        : '') +
      '</div>'
    );
  }
  /** @param {unknown} data */
  function renderObjectivesPanel(data) {
    const objectives = Array.isArray(data) ? data : [];
    if (!objectives.length) return '<div class="panel-empty">No current objectives.</div>';
    return objectives
      .map(
        (objective) =>
          `<div class="panel-unit">` +
          `<div class="panel-objective-heading"><strong>${escapeHtml(objective.title || objective.id)}</strong></div>` +
          `<div class="panel-objective-detail">${escapeHtml(objective.description || '')}</div>` +
          `</div>`,
      )
      .join('');
  }
  /** @param {number} number  1 or more */
  function ordinalWord(number) {
    const tens = number % 100;
    const suffix = tens >= 11 && tens <= 13 ? 'th' : ['th', 'st', 'nd', 'rd'][number % 10] || 'th';
    return `${number}${suffix}`;
  }
  /** @param {JsonRecord} participant @param {JsonRecord} entity @param {JsonRecord} surface */
  function renderPreparedEquipment(participant, entity, surface) {
    const policy = surface?.data?.equipment;
    if (!policy || !Array.isArray(policy.sets) || !Array.isArray(policy.weapons)) return '';
    const inventory = Array.isArray(entity.inventory) ? entity.inventory : [];
    const sets = entity.weapon_sets || {};
    state.equipmentDrafts ||= new Map();
    const rows = policy.sets.map((/** @type {JsonRecord} */ set) => {
      const key = JSON.stringify([surface.id, participant.id, set.id]);
      const saved = sets[set.id] || {};
      const refs = entity.weapon_copy_refs?.[set.id] || {};
      const savedMain = policy.weapons.find((/** @type {JsonRecord} */ item) => item.id === saved.main_hand);
      const savedSignature = JSON.stringify([saved.main_hand || '', saved.off_hand || '', refs]);
      const priorDraft = state.equipmentDrafts.get(key);
      /** @type {JsonRecord} */
      const fresh = {
        savedSignature,
        main_hand: saved.main_hand || '',
        main_copy: refs.main_hand || 1,
        off_copy: offHandCopy(saved, refs, savedMain),
        off_hand: saved.off_hand || (set.id === policy.shield_set ? entity.worn_shield?.inventory_item || '' : ''),
      };
      const options = policy.weapons
        .filter(
          (/** @type {JsonRecord} */ item) =>
            inventory.includes(item.id) && carriedCount(entity, item.id) > 0 && item.sets?.includes(set.id),
        )
        .flatMap((/** @type {JsonRecord} */ item) => {
          const quantity = carriedCount(entity, item.id);
          const ledger = entity.inventory_weapon_copies?.[item.id];
          const copies = ledger
            ? Array.from(
                { length: Math.max(0, ledger.maximum - ledger.minimum + 1) },
                (_, i) => ledger.minimum + i,
              ).filter((serial) => !ledger.removed.includes(serial))
            : Array.from({ length: quantity }, (_, i) => i + 1);
          // Copies of one weapon read as the weapon, then "(2nd)", "(3rd)": the serial is the Ruleset's. A magic
          // copy reads by its own name.
          /** @type {Map<string, number>} */
          const seen = new Map();
          return copies.map((serial) => {
            const label = magicCopy(entity, item.id, serial)?.name || item.label || panelIdentifierLabel(item.id);
            const position = (seen.get(label) || 0) + 1;
            seen.set(label, position);
            return { ...item, serial, label: position > 1 ? `${label} (${ordinalWord(position)})` : label };
          });
        })
        .concat(
          namedWeapons(policy, inventory)
            .filter(({ id, weapon }) => carriedCount(entity, id) > 0 && weapon.sets?.includes(set.id))
            .map(({ id, weapon, label }) => ({ ...weapon, id, label })),
        );
      const shields =
        set.id === policy.shield_set && entity.worn_shield?.inventory_item
          ? [{ id: entity.worn_shield.inventory_item, label: shownShield(policy, entity, inventory) }]
          : [];
      // A choice that has left the pack since it was made is dropped: Equip sends only what the list offers.
      const offered = [...shields, ...options];
      const stillThere = [
        ['main_hand', 'main_copy'],
        ['off_hand', 'off_copy'],
      ].every(
        ([slot, copy]) =>
          !priorDraft?.[slot] ||
          (priorDraft[slot] === fresh[slot] && priorDraft[copy] === fresh[copy]) ||
          offered.some(
            (/** @type {JsonRecord} */ item) =>
              item.id === priorDraft[slot] && (!item.serial || item.serial === priorDraft[copy]),
          ),
      );
      const draft = priorDraft?.savedSignature === savedSignature && stillThere ? priorDraft : fresh;
      state.equipmentDrafts.set(key, draft);
      const main =
        options.find(
          (/** @type {JsonRecord} */ item) =>
            item.id === draft.main_hand && (!item.serial || item.serial === draft.main_copy),
        ) || policy.weapons.find((/** @type {JsonRecord} */ item) => item.id === draft.main_hand);
      const select = (
        /** @type {string} */ slot,
        /** @type {string} */ label,
        /** @type {JsonRecord[]} */ choices,
        disabled = false,
      ) =>
        `<label class="equipment-slot-label">${escapeHtml(label)}<select class="equipment-slot" ` +
        `data-equipment-owner="${escapeHtml(participant.id)}" data-equipment-set="${escapeHtml(set.id)}" ` +
        `data-equipment-slot="${slot}" aria-label="${escapeHtml(participant.data?.name || participant.id)} ${escapeHtml(set.label)} ${escapeHtml(label)}" ` +
        `${disabled ? 'disabled' : ''}><option value="">Unselected</option>` +
        choices
          .map(
            (/** @type {JsonRecord} */ item) =>
              `<option value="${escapeHtml(JSON.stringify([item.id, item.serial || null]))}" ${draft[slot] === item.id && (!item.serial || draft[slot === 'main_hand' ? 'main_copy' : 'off_copy'] === item.serial) ? 'selected' : ''}>` +
              `${escapeHtml(item.label || panelIdentifierLabel(item.id))}</option>`,
          )
          .join('') +
        '</select></label>';
      const prepareAction = surface.actions?.find((/** @type {JsonRecord} */ a) => a.id === set.prepare_action);
      const switchAction = surface.actions?.find((/** @type {JsonRecord} */ a) => a.id === set.switch_action);
      // Equip only offers a change from what the set holds, and the set in use isn't offered again.
      const unchanged =
        draft.main_hand === fresh.main_hand &&
        draft.main_copy === fresh.main_copy &&
        draft.off_hand === fresh.off_hand &&
        draft.off_copy === fresh.off_copy;
      const controls = [
        [unchanged ? null : prepareAction, policy.prepare_label || 'Equip', `Queued the new ${set.label} weapons`],
        [sets.active_set === set.id ? null : switchAction, 'Use this set', `Queued a switch to the ${set.label} set`],
      ]
        .map(([action, label, note]) => {
          if (!action || !controlOffered(surface, action, participant.id)) return '';
          // An empty set says beside its button why it can't be used: a tooltip alone is easy to miss.
          const answer =
            action === switchAction && !saved.main_hand ? ownerOption(surface, action, participant.id) : {};
          const why =
            answer.available === false && !/^Checking/.test(answer.reason) ? panelPlayerReason(answer.reason) : '';
          return (
            `<button type="button" class="btn btn-secondary btn-sm ruleset-panel-action" ` +
            `data-panel-action-id="${escapeHtml(action.id)}" data-panel-actor-id="${escapeHtml(participant.id)}" ` +
            `data-queue-note="${escapeHtml(note)}" ` +
            `${panelActionState(surface, action, participant.id)}>${escapeHtml(label)}` +
            `<small class="equipment-paid-change" data-paid-change>${escapeHtml(paidChangeNote(surface, action, participant.id))}</small></button>` +
            (why ? `<small class="equipment-why">${escapeHtml(why)}</small>` : '')
          );
        })
        .join('');
      const offControl =
        main?.hands === 2
          ? `<div class="equipment-slot-label">${escapeHtml(policy.off_hand_label || 'Off hand')}<span class="equipment-occupied">Both hands: ${escapeHtml(main.label)}</span></div>`
          : select('off_hand', policy.off_hand_label || 'Off hand', [...shields, ...options]);
      return (
        `<div class="equipment-set" data-equipment-row="${escapeHtml(set.id)}"><div class="equipment-set-heading">` +
        `<strong>${escapeHtml(set.label)}</strong>${sets.active_set === set.id ? '<span class="equipment-active">Active</span>' : ''}</div>` +
        `<div class="equipment-slots">${select('main_hand', policy.main_hand_label || 'Main hand', options)}${offControl}</div>` +
        `<div class="panel-unit-controls">${controls}</div></div>`
      );
    });
    return (
      `<section class="prepared-equipment" aria-label="Prepared equipment"><h4>Equipment</h4>` +
      `${sets.active_set ? '' : '<p class="panel-unit-meta">Choose a weapon set before attacking.</p>'}${rows.join('')}${(() => {
        const shield = shownShield(policy, entity, inventory);
        if (!shield) return '';
        const id = entity.worn_shield ? policy.remove_shield_action : policy.wear_shield_action;
        const action = surface.actions?.find((/** @type {JsonRecord} */ candidate) => candidate.id === id);
        if (!action || !controlOffered(surface, action, participant.id)) return '';
        return (
          `<div class="equipment-shield"><span>${escapeHtml(shield)} ${entity.worn_shield ? 'equipped' : 'carried'}</span>` +
          `<button type="button" class="btn btn-secondary btn-sm ruleset-panel-action" data-panel-action-id="${escapeHtml(id)}" ` +
          `data-panel-actor-id="${escapeHtml(participant.id)}" ${panelActionState(surface, action, participant.id)}>` +
          `${entity.worn_shield ? 'Remove shield' : 'Equip shield'}</button></div>`
        );
      })()}` +
      `<p class="panel-unit-meta">${escapeHtml(policy.cost_note || '')}</p></section>`
    );
  }
  /** @param {JsonRecord} surface @param {JsonRecord} action @param {string} actorId */
  function inventoryEquipmentSelection(surface, action, actorId) {
    const bindings = action.bindings || {};
    /** @type {JsonRecord} */
    const selection = { actor: actorId };
    if (Object.values(bindings).includes('declared_action')) {
      const set = surface.data?.equipment?.sets?.find(
        (/** @type {JsonRecord} */ item) => item.prepare_action === action.id,
      );
      if (!set) return null;
      const draft = state.equipmentDrafts?.get(JSON.stringify([surface.id, actorId, set.id]));
      if (!draft) return null;
      const policy = surface.data.equipment;
      const main =
        policy.weapons.find((/** @type {JsonRecord} */ item) => item.id === draft.main_hand) ||
        namedWeapons(policy, [draft.main_hand])[0]?.weapon;
      /** @type {JsonRecord} */
      const loadout = {
        set_name: set.id,
        main_hand: draft.main_hand,
        off_hand: main?.hands === 2 ? '' : draft.off_hand,
      };
      if (draft.main_hand && draft.main_copy) loadout.main_copy = draft.main_copy;
      if (
        loadout.off_hand &&
        surface.data.equipment.weapons.some((/** @type {JsonRecord} */ item) => item.id === loadout.off_hand)
      )
        loadout.off_copy = draft.off_copy;
      selection.declared_action = [loadout];
    }
    return selection;
  }
  // Custom items and older package versions fall back to the readable item id.
  /** @param {string} id @param {Record<string, unknown> | undefined} names */
  function inventoryItemLabel(id, names) {
    if (names && Object.hasOwn(names, id) && typeof names[id] === 'string' && names[id]) return names[id];
    const label = panelIdentifierLabel(id);
    return /^[a-z][a-z0-9]*$/.test(label) ? label[0].toUpperCase() + label.slice(1) : label;
  }
  /**
   * How many carried copies of a weapon each magic item name has.
   * @param {JsonRecord} entity @param {string} weapon
   */
  function magicNames(entity, weapon) {
    /** @type {Map<string, number>} */
    const names = new Map();
    for (const item of Array.isArray(entity?.magic_items) ? entity.magic_items : [])
      if (item?.weapon === weapon) names.set(String(item.name), (names.get(String(item.name)) || 0) + 1);
    return names;
  }
  /**
   * The ways the Ruleset reads an item's name in a pack: with a space or a hyphen between its words or none, and in
   * four kinds of capitals. An item written as one word says its two `words` too ("Battleaxe", "battle axe").
   * @param {JsonRecord} item
   */
  function itemSpellings(item) {
    const label = String(item.label || panelIdentifierLabel(item.id));
    const plain = label.toLowerCase();
    const words = String(item.words || plain);
    const title = (/** @type {string} */ text) => text.replace(/\b[a-z]/g, (letter) => letter.toUpperCase());
    const cased = (/** @type {string} */ text) => [
      text,
      title(text),
      text.toUpperCase(),
      text[0].toUpperCase() + text.slice(1),
    ];
    const [first, last] = plain.split(' ');
    const turned = last ? [`${last}, ${first}`, title(`${last}, ${first}`), first + last] : [];
    return new Set([
      String(item.id),
      label,
      ...[plain, words, words.replace(' ', '-')].flatMap(cased),
      title(words).replace(' ', ''),
      ...turned,
    ]);
  }
  /**
   * The carried names that say a weapon and one of the policy's marks, in either order ("+1 longsword"), which the
   * Ruleset turns into that weapon when it's equipped. A name it wouldn't read isn't offered. `weapon` is the
   * policy's weapon.
   * @param {JsonRecord} policy @param {unknown[]} inventory
   */
  function namedWeapons(policy, inventory) {
    return namedItems(policy, policy.weapons, inventory).map(({ id, item, label }) => ({ id, weapon: item, label }));
  }
  /**
   * What to call the Shield a player has: the worn one, or the best of the carried ones, which is the one the Ruleset
   * puts on. Null without one. A plus in its name or on the worn Shield is part of what it's called. A Shield with a
   * name of its own is called that; the Ruleset keeps the last one taken off as `last_shield`.
   * @param {JsonRecord} policy @param {JsonRecord} entity @param {unknown[]} inventory
   */
  function shownShield(policy, entity, inventory) {
    const item = policy.shield_inventory_item;
    if (!item) return null;
    const label = policy.shield_label || 'Shield';
    const marks = policy.weapon_marks || [];
    const known = (/** @type {unknown[]} */ names) => namedItems(policy, [{ id: item, label }], names);
    const called = (/** @type {JsonRecord} */ shield) => {
      const name = shield.inventory_item;
      if (name && name !== item && !known([name]).length) return panelIdentifierLabel(name);
      return Number(shield.magic_bonus) > 0 ? `+${Number(shield.magic_bonus)} ${label}` : label;
    };
    if (entity.worn_shield) return called(entity.worn_shield);
    const best = known(inventory)
      .filter(({ id }) => carriedCount(entity, id) > 0)
      .sort((a, b) => marks.indexOf(b.mark) - marks.indexOf(a.mark))[0];
    const last = entity.last_shield;
    if (
      last &&
      inventory.includes(last.inventory_item) &&
      carriedCount(entity, last.inventory_item) > 0 &&
      Number(last.magic_bonus) >= Number(best?.mark || 0)
    )
      return called(last);
    return best?.label || (inventory.includes(item) ? label : null);
  }
  /**
   * The carried names that say one of `items` and one of the policy's marks, in either order.
   * @param {JsonRecord} policy @param {JsonRecord[]} items @param {unknown[]} inventory
   */
  function namedItems(policy, items, inventory) {
    const marks = Array.isArray(policy.weapon_marks) ? policy.weapon_marks : [];
    return inventory.flatMap((id) => {
      if (typeof id !== 'string') return [];
      const mark = marks.find(
        (/** @type {string} */ text) => id.startsWith(text) || id.replace(/\)$/, '').endsWith(text),
      );
      if (!mark) return [];
      const named = id.startsWith(mark)
        ? id.slice(mark.length).replace(/^[ _]/, '')
        : id.endsWith(` (${mark})`)
          ? id.slice(0, -mark.length - 3)
          : id.endsWith(mark)
            ? id.slice(0, -mark.length).replace(/(, | |_)$/, '')
            : '';
      const item = items.find((/** @type {JsonRecord} */ known) => {
        const spellings = itemSpellings(known);
        return spellings.has(named) || spellings.has(named.replace(/s$/i, ''));
      });
      return item ? [{ id, mark, item, label: `${mark} ${item.label || panelIdentifierLabel(item.id)}` }] : [];
    });
  }
  /**
   * How a carried item reads, wherever a pack is listed. A declared name with a place for the count reads as an
   * amount, as a purse of coins does.
   * @param {string} name @param {number | null} quantity
   */
  function carriedItemText(name, quantity) {
    if (name.includes('{count}')) return { amount: true, text: name.replace('{count}', String(quantity ?? 1)) };
    return { amount: false, text: quantity !== null && quantity > 1 ? `${name} × ${quantity}` : name };
  }
  // What a carried item is doing, as data attributes a panel look can draw: held in the active weapon set's hands or
  // worn, or one of the equipment policy's weapons. Presentation only; the chip's text is unchanged.
  // A pack that lists a weapon's magic copies by name passes each chip's `copyName`, null for the plain ones, so only
  // the chip of the copy in hand says so.
  /** @param {JsonRecord} item @param {JsonRecord} entity @param {JsonRecord} surface @param {string | null} [copyName] */
  function inventoryItemMarks(item, entity, surface, copyName) {
    const id = typeof item === 'string' ? item : item?.item_id || item?.id || '';
    const activeSet = entity.weapon_sets?.active_set;
    const active = activeSet ? entity.weapon_sets[activeSet] : null;
    const refs = entity.weapon_copy_refs?.[activeSet] || {};
    const inHand = ['main_hand', 'off_hand'].some(
      (hand) =>
        active?.[hand] === id &&
        (copyName === undefined || (magicCopy(entity, id, refs[hand] || 1)?.name ?? null) === copyName),
    );
    const held =
      id && inHand
        ? 'hand'
        : id && [entity.worn_armor?.inventory_item, entity.worn_shield?.inventory_item].includes(id)
          ? 'worn'
          : '';
    const weapon = surface?.data?.equipment?.weapons?.some?.(
      (/** @type {JsonRecord} */ candidate) => candidate.id === id,
    );
    return (held ? ` data-inventory-held="${held}"` : '') + (weapon ? ' data-inventory-kind="weapon"' : '');
  }
  /** @param {JsonRecord} data @param {JsonRecord} surface */
  function renderInventoryPanel(data, surface) {
    const participants = data && Array.isArray(data.participants) ? data.participants : [];
    const entities = data && data.entities && typeof data.entities === 'object' ? data.entities : {};
    const selected = characterInspection().id;
    if (!selected)
      return characterPickerMarkup() + '<div class="panel-empty">Choose a character to inspect equipment.</div>';
    const controlled = state.panelProjection?.player_control?.actors || [];
    const participant = participants.find((/** @type {JsonRecord} */ item) => item.id === selected);
    const knownEntity = controlled.find((/** @type {JsonRecord} */ item) => item.id === selected) && entities[selected];
    if (selected && !participant && !knownEntity)
      return characterPickerMarkup() + '<div class="panel-empty">Selected character equipment is unavailable.</div>';
    const displayed = selected
      ? [
          participant || {
            id: selected,
            data: {
              name:
                knownEntity.name ||
                controlled.find((/** @type {JsonRecord} */ item) => item.id === selected)?.name ||
                selected,
            },
          },
        ]
      : participants;
    const owners = displayed
      .map((/** @type {JsonRecord} */ participant) => {
        const entity = entities[participant.id] || {};
        const inventory = Array.isArray(entity.inventory) ? entity.inventory : [];
        const weapon = entity.weapon && typeof entity.weapon === 'object' ? entity.weapon : null;
        const reserves = Array.isArray(entity.reserve_weapons)
          ? entity.reserve_weapons.filter((/** @type {JsonRecord} */ item) => item && typeof item === 'object')
          : [];
        if (!inventory.length && !weapon && !reserves.length) return '';
        const name = (participant.data && participant.data.name) || participant.id;
        // Both slots project the same carried objects that the Ruleset's switch action moves.
        const weapons = [weapon, ...reserves]
          .filter(Boolean)
          .map((carried) => {
            const weaponName = carried.label || carried.name || carried.profile || carried.id || 'Firearm';
            const ammunition = [
              Number.isFinite(carried.magazine?.rounds)
                ? `Magazine: ${carried.magazine.rounds}${Number.isFinite(carried.magazine.capacity) ? ` / ${carried.magazine.capacity}` : ''}`
                : '',
              carried.chamber != null
                ? `Chamber: ${typeof carried.chamber === 'object' ? (carried.chamber.loaded ? 'Loaded' : 'Empty') : panelIdentifierLabel(String(carried.chamber).toLowerCase())}`
                : '',
              typeof carried.location === 'string' ? panelIdentifierLabel(carried.location.toLowerCase()) : '',
              typeof carried.owner_id === 'string'
                ? `Owner: ${participants.find((/** @type {JsonRecord} */ item) => item.id === carried.owner_id)?.data?.name || panelIdentifierLabel(carried.owner_id)}`
                : '',
            ]
              .filter(Boolean)
              .map(escapeHtml)
              .join(' · ');
            const spares = Array.isArray(carried.spare_magazines)
              ? carried.spare_magazines.filter((/** @type {JsonRecord} */ magazine) =>
                  Number.isFinite(magazine?.rounds),
                )
              : [];
            return (
              `<div class="loadout-weapon"><div class="panel-unit-meta"><strong>${escapeHtml(panelIdentifierLabel(weaponName))}</strong></div>` +
              `<div class="panel-unit-meta">${ammunition}</div>` +
              (spares.length
                ? `<div class="weapon-spares"><span>Spare magazines</span>${spares
                    .map(
                      (/** @type {JsonRecord} */ magazine) =>
                        `<span class="spare-chip">${escapeHtml(magazine.rounds)}</span>`,
                    )
                    .join('')}</div>`
                : '') +
              '</div>'
            );
          })
          .join('');
        return (
          `<div class="panel-unit"><div class="panel-unit-heading"><strong>${escapeHtml(name)}</strong></div>` +
          renderPreparedEquipment(participant, entity, surface) +
          weapons +
          (state.panelProjection?.surfaces
            .filter(
              (/** @type {JsonRecord} */ item) =>
                item.renderer === 'unit_list' && item.data?.entities?.[participant.id],
            )
            .map((/** @type {JsonRecord} */ owner) => characterActionMarkup(owner, participant.id, true))
            .join('') || '') +
          `<div class="panel-inventory-list">${inventory
            .flatMap((/** @type {JsonRecord} */ item) => {
              const id = typeof item === 'string' ? item : item?.item_id || item?.id || 'Item';
              const stacked = typeof item === 'string' ? entity?.inventory_quantities?.[item] : item?.quantity;
              const quantity = Number.isFinite(stacked) ? stacked : null;
              const name = String(item?.name || inventoryItemLabel(id, data?.item_names));
              // Magic copies are listed by their own names, and the rest of the count stays with the plain ones.
              const magic = magicNames(entity, id);
              const magicCount = [...magic.values()].reduce((sum, count) => sum + count, 0);
              const plain = quantity === null ? (magicCount ? 0 : null) : quantity - magicCount;
              /** @type {[string | null, number | null][]} */
              const listed = [...magic];
              if (plain === null || plain > 0 || !magicCount) listed.unshift([null, plain]);
              return listed.map(([copyName, count]) => {
                const { amount, text } = carriedItemText(copyName ?? name, count);
                const marks = inventoryItemMarks(item, entity, surface, listed.length > 1 ? copyName : undefined);
                return (
                  `<span class="panel-inventory-item"${marks}${amount ? ' data-inventory-counted=""' : ''}>` +
                  `${escapeHtml(text)}</span>`
                );
              });
            })
            .join('')}</div></div>`
        );
      })
      .filter(Boolean);
    return owners.join('') || '<div class="panel-empty inventory-empty">No recorded equipment yet.</div>';
  }
  // Inventory is a projection of committed holdings; selection never changes campaign state.
  /** @param {JsonRecord} surface */
  function renderGenericInventoryPanel(surface) {
    const characters = surface.data?.characters || [];
    const chosen = characterInspection().id;
    const character = characters.find((/** @type {JsonRecord} */ item) => item.id === chosen);
    if (!character)
      return characterPickerMarkup() + '<div class="panel-empty">Selected character inventory is unavailable.</div>';
    const selector = characterPickerMarkup();
    const rows = character.items
      .map(
        (/** @type {JsonRecord} */ item) =>
          `<div class="panel-unit">` +
          `<div class="panel-unit-heading"><strong>${escapeHtml(
            item.item_id === item.name ? panelIdentifierLabel(item.item_id) : item.name,
          )}</strong>` +
          `<span>${escapeHtml(item.quantity)}</span></div>` +
          `<div class="panel-unit-meta">${item.kind === 'currency' ? 'Currency · ' : ''}` +
          `${item.carried ? 'Carried' : 'Held/stored'}: ${escapeHtml(item.holder)}` +
          `${item.owned ? '' : ` · Owner: ${escapeHtml(item.owner)}`}</div></div>`,
      )
      .join('');
    return selector + (rows || '<div class="panel-empty">No recorded items or currency.</div>');
  }
  /** @param {unknown} data */
  function renderGenericPanel(data) {
    if (data == null) return '<div class="panel-empty">No current data.</div>';
    if (typeof data === 'string') return `<div class="panel-objective-detail">${escapeHtml(data)}</div>`;
    const rows = Array.isArray(data) ? data.map((value, index) => [String(index + 1), value]) : Object.entries(data);
    if (!rows.length || rows.every(([, value]) => value == null || value === '')) {
      return '<div class="panel-empty">No current status yet.</div>';
    }
    const displayValue = (/** @type {unknown} */ value) => {
      if (value == null || value === '') return 'Not available yet';
      if (typeof value === 'boolean') return value ? 'Yes' : 'No';
      if (typeof value === 'object') return JSON.stringify(value);
      return /^[A-Z][A-Z0-9_]+$/.test(String(value)) && String(value).includes('_')
        ? panelIdentifierLabel(String(value).toLowerCase())
        : panelIdentifierLabel(value);
    };
    return rows
      .map(
        ([name, value]) =>
          `<div class="panel-unit">` +
          `<div class="panel-unit-heading"><strong>${escapeHtml(panelIdentifierLabel(name))}</strong></div>` +
          `<div class="panel-unit-meta">${escapeHtml(displayValue(value))}</div></div>`,
      )
      .join('');
  }

  // ---- Public API ----
  window.SylviaPanelCards = {
    carriedItemText,
    foldedActions,
    inventoryEquipmentSelection,
    inventoryItemLabel,
    personalResourceMarkup,
    placeAnsweredActions,
    projectedSpellSummaries,
    renderCharacterPanel,
    renderEncounterPanel,
    renderGenericInventoryPanel,
    renderGenericPanel,
    renderInventoryPanel,
    renderObjectivesPanel,
    renderPartyPanel,
  };
})();
