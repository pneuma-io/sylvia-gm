// @ts-check
/* Sylvia GM — the game panel host, panel layout, shared panel pieces and the panel projection (window.SylviaGamePanels). */
(() => {
  'use strict';
  // ---- Imports ----
  const { PANEL_LAYOUT_KEY, controllers, lateBound, state } = window.SylviaState;
  const { $, escapeHtml, friendlyCommandError, ownerErrorText } = window.SylviaDom;
  const {
    ensureSessionActivity,
    selectedActivity,
    selectedActivityMatches,
    selectedSessionIsWorking,
    selectedStatus,
    sessionStillOpen,
    setInlineStatus,
  } = window.SylviaSessionActivity;
  const { bodyName, creatureName } = window.SylviaCreatureNames;
  // Defined in scripts that load after this one: looked up when called.
  const { cancelRigRuns, playCommittedRigMotion } = lateBound('SylviaRigMotion', [
    'cancelRigRuns',
    'playCommittedRigMotion',
  ]);
  const {
    foldedActions,
    inventoryEquipmentSelection,
    personalResourceMarkup,
    placeAnsweredActions,
    renderCharacterPanel,
    renderEncounterPanel,
    renderGenericInventoryPanel,
    renderGenericPanel,
    renderInventoryPanel,
    renderObjectivesPanel,
    renderPartyPanel,
  } = lateBound('SylviaPanelCards', [
    'foldedActions',
    'inventoryEquipmentSelection',
    'personalResourceMarkup',
    'placeAnsweredActions',
    'renderCharacterPanel',
    'renderEncounterPanel',
    'renderGenericInventoryPanel',
    'renderGenericPanel',
    'renderInventoryPanel',
    'renderObjectivesPanel',
    'renderPartyPanel',
  ]);
  const { controlPicks, keepPick, pickRowsMarkup } = lateBound('SylviaControlPicks', [
    'controlPicks',
    'keepPick',
    'pickRowsMarkup',
  ]);
  const {
    captureTacticalPreviewHeights,
    castTemplate,
    disconnectTacticalObservers,
    renderTacticalGridPanel,
    tacticalActionSelection,
    tacticalActorChoice,
    tacticalCastChoice,
    tacticalCastChoices,
    tacticalDimensions,
    tacticalPreviewState,
    tacticalSelection,
    tacticalSelectionGuidance,
    lostTargetNote,
    tacticalWorldPoint,
    updateTacticalPreviewDisplay,
    wireTacticalGrid,
  } = lateBound('SylviaTacticalMap', [
    'captureTacticalPreviewHeights',
    'castTemplate',
    'disconnectTacticalObservers',
    'renderTacticalGridPanel',
    'tacticalActionSelection',
    'tacticalActorChoice',
    'tacticalCastChoice',
    'tacticalCastChoices',
    'tacticalDimensions',
    'tacticalPreviewState',
    'tacticalSelection',
    'tacticalSelectionGuidance',
    'lostTargetNote',
    'tacticalWorldPoint',
    'updateTacticalPreviewDisplay',
    'wireTacticalGrid',
  ]);
  const {
    networkAccessPreview,
    networkActionSelection,
    networkControlsActor,
    networkSelection,
    renderNetworkGraphPanel,
    wireNetworkGraph,
  } = lateBound('SylviaNetworkGraph', [
    'networkAccessPreview',
    'networkActionSelection',
    'networkControlsActor',
    'networkSelection',
    'renderNetworkGraphPanel',
    'wireNetworkGraph',
  ]);
  const {
    appendQueuedAction,
    nativePanelProjection,
    queueOperation,
    queueProjection,
    queueView,
    queueWeaponReload,
    queueWeaponReloadSteps,
    sequenceMarkup,
    sequenceModeActive,
    wireSequence,
  } = lateBound('SylviaActionQueue', [
    'appendQueuedAction',
    'nativePanelProjection',
    'queueOperation',
    'queueProjection',
    'queueView',
    'queueWeaponReload',
    'queueWeaponReloadSteps',
    'sequenceMarkup',
    'sequenceModeActive',
    'wireSequence',
  ]);
  const { campaignDisplayPending, panelsReadAgain, panelsUnread, selectedCampaignOpening } = lateBound(
    'SylviaSessionView',
    ['campaignDisplayPending', 'panelsReadAgain', 'panelsUnread', 'selectedCampaignOpening'],
  );
  const { renderCampaignRecordsPanel } = lateBound('SylviaCampaignRecords', ['renderCampaignRecordsPanel']);
  const { rulesetCardMarkup } = lateBound('SylviaResultCards', ['rulesetCardMarkup']);
  const { refreshSelectedCampaign } = lateBound('SylviaCampaignActions', ['refreshSelectedCampaign']);
  const { respondToPlayerAction, submitInput } = lateBound('SylviaPlayLoop', ['respondToPlayerAction', 'submitInput']);
  const { applySidebarWidth } = lateBound('SylviaShell', ['applySidebarWidth']);
  const { openChoicesCard } = lateBound('SylviaLevelUpCard', ['openChoicesCard']);
  // ---- End of imports ----
  /**
   * An element of the rendered panels: a section, details, select, input or button the markup below writes, with the
   * data attributes it sets. The elements found from it are panel elements too.
   * @typedef {{ dataset: Record<string, string>, open: boolean, checked: boolean,
   *   querySelector(selectors: string): PanelElement | null,
   *   querySelectorAll(selectors: string): NodeListOf<PanelElement>,
   *   closest(selectors: string): PanelElement | null } & HTMLElement} PanelElement
   * @typedef {{ campaignId: string, sessionId: string, rulesetId: string | null }} RenderScope
   * @typedef {{ summary?: boolean, attribute?: string, value?: string | null }} MapToolFocus
   * @typedef {{ attribute: string, value: string | null }} AttributeFocus
   * A panel action button on screen, with its declared action and its check key.
   * @typedef {{ button: PanelElement, surface: JsonRecord, action: JsonRecord, actor: string, piece: string, key: string }} ActionButton
   * @typedef {{ card: PanelElement, surface: JsonRecord, action: JsonRecord, selection: JsonRecord, key: string }} SpellCardCheck
   * @typedef {{ label?: string, value?: string, match?: string }} AskField
   */

  /** @type {any} */
  let panelHost = null;
  /** @type {number | null} */
  let shotFrame = null;
  /** @type {RenderScope | null} */
  let panelRenderContext = null;
  const ACTION_QUEUE_PANEL_ID = 'sylvia.action-queue';
  const queueProjectionSources = new WeakMap();
  function gamePanels() {
    if (!panelHost)
      panelHost = window.SylviaPanelHost.create({
        state,
        renderPanel: panelMarkup,
        render: (projection = state.panelProjection) => renderRulesetPanelProjection(projection),
        dispatch: dispatchPanelWindowRequest,
        selection: applyPanelSelection,
        visible: (/** @type {JsonRecord} */ surface) =>
          !['encounter', 'inventory'].includes(surface.renderer) || Boolean(panelContent(surface)),
        busy: () => selectedSessionIsWorking() || campaignDisplayPending(),
        // A rejected panel request arrives as the host's error; show only the owner's words.
        status: (/** @type {unknown} */ text) => {
          setInlineStatus(ownerErrorText(text), 'panels');
        },
      });
    return panelHost;
  }
  // The panel host once gamePanels() has made it, or null; never makes one.
  function existingPanelHost() {
    return panelHost;
  }
  function publishPanelWorkspace() {
    if (panelHost && !panelHost.isChild) void panelHost.publish().catch(() => {});
  }
  function currentPanelRenderContext() {
    return panelRenderContext;
  }
  // Redraw the current timeline into whichever map DOM exists after layout or camera changes.
  function animateShots() {
    if (shotFrame !== null) return;
    const draw = () => {
      shotFrame = null;
      const effects = gamePanels().effects;
      document.querySelectorAll?.('[data-shot-overlay]').forEach((overlay) => {
        const surfaceId = overlay.closest('[data-panel-id]')?.dataset.panelId;
        const surface = state.panelProjection?.surfaces.find((/** @type {JsonRecord} */ item) => item.id === surfaceId);
        const dimensions = surface && tacticalDimensions(surface.data);
        overlay.innerHTML = dimensions
          ? effects.frame(surface.data.map.id, (/** @type {unknown} */ point) => tacticalWorldPoint(point, dimensions))
          : '';
      });
      if (effects.snapshot().active.length && window.requestAnimationFrame) {
        shotFrame = window.requestAnimationFrame(draw);
      }
    };
    draw();
  }
  function shotControlsMarkup() {
    const settings = gamePanels().effects.preferences();
    return (
      `<details class="shot-controls"><summary>Effects</summary>` +
      `<label>Visuals <select data-shot-visual aria-label="Shot visual effects">` +
      [
        ['motion', 'Moving tracers'],
        ['static', 'Static lines'],
        ['off', 'Off'],
      ]
        .map(
          ([value, label]) =>
            `<option value="${value}" ${settings.visual === value ? 'selected' : ''}>${label}</option>`,
        )
        .join('') +
      `</select></label>` +
      `<label>Volume <input data-shot-volume type="range" min="0" max="100" ` +
      `value="${Math.round(settings.volume * 100)}" aria-label="Effects volume"></label>` +
      `<label><input data-shot-muted type="checkbox" ${settings.muted ? 'checked' : ''}>Mute effects</label>` +
      `<button type="button" class="btn btn-secondary btn-sm" data-shot-skip>Skip current effects</button></details>`
    );
  }
  /**
   * @param {JsonRecord | null | undefined} projection
   * @returns {RenderScope | null}
   */
  function panelRenderScope(projection) {
    return projection?.campaign_id && state.activeSessionId
      ? {
          campaignId: projection.campaign_id,
          sessionId: state.activeSessionId,
          rulesetId: projection.ruleset_id || null,
        }
      : null;
  }
  // Owner replies can redraw a detached inspection control after its local event has finished.
  /** @param {PanelElement} container */
  function captureCharacterFocus(container) {
    const active = document.activeElement;
    if (!active || !container.contains(active)) return null;
    const surfaceId = active.closest('[data-panel-id]')?.dataset.panelId;
    if (!surfaceId) return null;
    const attribute = [
      'data-party-select-actor',
      'data-character-actor',
      'data-inventory-character',
      'data-tactical-cell',
      'data-control-pick',
    ].find((name) => active.hasAttribute(name));
    if (attribute)
      return {
        surfaceId,
        selector: `[${attribute}="${CSS.escape(/** @type {string} */ (active.getAttribute(attribute)))}"]`,
      };
    const details = active.parentElement;
    if (active.tagName === 'SUMMARY' && details?.hasAttribute('data-character-expansion')) {
      return {
        surfaceId,
        selector: `[data-character-expansion="${CSS.escape(/** @type {string} */ (details.dataset.characterExpansion))}"] > summary`,
      };
    }
    return null;
  }
  // Keep transient Effects UI state when the same panel DOM is replaced.
  /** @param {PanelElement} container */
  function captureShotControls(container) {
    if (!panelRenderContext) return null;
    const active = document.activeElement;
    // The filter drops panels with nothing to keep.
    const controls = /** @type {{ panelId: string, open: boolean, focused: string | null }[]} */ (
      Array.from(container.querySelectorAll('.shot-controls'))
        .map((details) => {
          const panelId = details.closest('[data-panel-id]')?.dataset.panelId;
          if (!panelId) return null;
          const focused = details.contains(active)
            ? ['visual', 'volume', 'muted', 'skip'].find((name) => active?.hasAttribute?.(`data-shot-${name}`)) || null
            : null;
          return details.open || focused ? { panelId, open: details.open, focused } : null;
        })
        .filter(Boolean)
    );
    return controls.length ? { scope: { ...panelRenderContext }, controls } : null;
  }
  // Restore disclosure and keyboard focus only inside the same session and panel.
  /**
   * @param {PanelElement} container
   * @param {ReturnType<typeof captureShotControls>} saved
   * @param {RenderScope | null} nextScope
   */
  function restoreShotControls(container, saved, nextScope) {
    if (
      !saved ||
      !nextScope ||
      saved.scope.campaignId !== nextScope.campaignId ||
      saved.scope.sessionId !== nextScope.sessionId
    )
      return;
    const panels = Array.from(container.querySelectorAll('[data-panel-id]'));
    saved.controls.forEach((entry) => {
      const panel = panels.find((item) => item.dataset.panelId === entry.panelId);
      const details = panel?.querySelector('.shot-controls');
      if (!details) return;
      if (entry.open || entry.focused) details.open = true;
      if (entry.focused) {
        /** @type {PanelElement} */ (panel)
          .querySelector(`[data-shot-${entry.focused}]`)
          ?.focus({ preventScroll: true });
      }
    });
  }
  // Map tools are local interaction state, scoped like the Effects disclosure above.
  /** @param {PanelElement} container */
  function captureMapTools(container) {
    if (!panelRenderContext) return null;
    const active = document.activeElement;
    const attributes = ['data-coordinate-axis', 'data-tactical-actor', 'data-tactical-target', 'data-network-entity'];
    // The filter drops panels with nothing to keep.
    const controls = /** @type {{ panelId: string, open: boolean, focused: MapToolFocus | null }[]} */ (
      Array.from(container.querySelectorAll('.map-detail-controls'))
        .map((details) => {
          const panelId = details.closest('[data-panel-id]')?.dataset.panelId;
          if (!panelId) return null;
          /** @type {MapToolFocus | null} */
          let focused = null;
          if (details.contains(active)) {
            if (active === details.querySelector('summary')) focused = { summary: true };
            else {
              const attribute = attributes.find((name) => active?.hasAttribute?.(name));
              if (attribute) focused = { attribute, value: /** @type {Element} */ (active).getAttribute(attribute) };
            }
          }
          return details.open || focused ? { panelId, open: details.open, focused } : null;
        })
        .filter(Boolean)
    );
    return controls.length ? { scope: { ...panelRenderContext }, controls } : null;
  }
  /**
   * @param {PanelElement} container
   * @param {ReturnType<typeof captureMapTools>} saved
   * @param {RenderScope | null} nextScope
   */
  function restoreMapTools(container, saved, nextScope) {
    if (
      !saved ||
      !nextScope ||
      saved.scope.campaignId !== nextScope.campaignId ||
      saved.scope.sessionId !== nextScope.sessionId
    )
      return;
    const panels = Array.from(container.querySelectorAll('[data-panel-id]'));
    saved.controls.forEach((entry) => {
      const panel = panels.find((item) => item.dataset.panelId === entry.panelId);
      const details = panel?.querySelector('.map-detail-controls');
      if (!details) return;
      details.open = entry.open;
      if (entry.focused) {
        const field = entry.focused.summary
          ? details.querySelector('summary')
          : Array.from(details.querySelectorAll('[' + entry.focused.attribute + ']')).find(
              (item) =>
                item.getAttribute(/** @type {AttributeFocus} */ (entry.focused).attribute) ===
                /** @type {AttributeFocus} */ (entry.focused).value,
            );
        field?.focus({ preventScroll: true });
      }
    });
  }
  // Extra windows submit the same declared panel commands through the currently selected main session.
  /** @param {string} method @param {JsonRecord} args @param {JsonRecord} scope */
  async function dispatchPanelWindowRequest(method, args, scope) {
    const current = () =>
      scope.current() &&
      state.activeCampaignId === scope.campaign_id &&
      state.activeSessionId === scope.session_id &&
      state.activeSessionRole === 'dm';
    if (!current()) throw new Error('This campaign session is no longer selected.');
    if (method === 'snapshot') {
      const snapshot = await state.bridge.snapshot(scope.campaign_id);
      return { revision: snapshot.revision };
    }
    if (method === 'campaign_panels') return state.panelProjection;
    if (method === 'player_options') return state.panelOptions;
    if (method === 'application_info') return state.applicationInfo;
    // Portraits are read for the window's campaign only; an image is asked for by its art id.
    if (method === 'campaign_portraits') return state.bridge.campaign_portraits?.(scope.campaign_id) ?? null;
    if (method === 'portrait_image') return state.bridge.portrait_image?.(String(args.art_id || '')) ?? null;
    if (method === 'refresh') {
      await refreshSelectedCampaign();
      return null;
    }
    if (method === 'respond') {
      if (campaignDisplayPending()) throw new Error('Game state is still loading.');
      if (args.automatic) void respondToPlayerAction(scope.campaign_id, scope.session_id, args.actionId);
      else
        void submitInput('', {
          playerAction: {
            campaignId: scope.campaign_id,
            sessionId: scope.session_id,
            actionId: args.actionId,
            automatic: false,
          },
        });
      return null;
    }
    if (method === 'queue_sequence_operation') {
      const allowed = [
        'campaign_id',
        'session_id',
        'surface_id',
        'operation',
        'sequence_id',
        'expected_version',
        'step_id',
        'response_action_id',
      ];
      if (
        !args ||
        typeof args !== 'object' ||
        Array.isArray(args) ||
        Object.keys(args).some((key) => !allowed.includes(key)) ||
        args.campaign_id !== scope.campaign_id ||
        args.session_id !== scope.session_id ||
        args.surface_id !== ACTION_QUEUE_PANEL_ID ||
        !scope.owns(ACTION_QUEUE_PANEL_ID) ||
        !['execute', 'remove', 'review', 'clear', 'move-up', 'move-down'].includes(args.operation) ||
        !(
          (typeof args.sequence_id === 'string' && args.sequence_id && args.sequence_id.length <= 512) ||
          (args.operation === 'execute' && args.sequence_id === null && args.expected_version === 0)
        ) ||
        (args.operation !== 'execute' && args.response_action_id !== undefined) ||
        (args.response_action_id !== undefined &&
          args.response_action_id !== null &&
          (args.operation !== 'execute' ||
            typeof args.response_action_id !== 'string' ||
            !args.response_action_id ||
            args.response_action_id.length > 512)) ||
        !Number.isSafeInteger(args.expected_version) ||
        args.expected_version < 0 ||
        (['remove', 'move-up', 'move-down'].includes(args.operation)
          ? typeof args.step_id !== 'string' || !args.step_id || args.step_id.length > 512
          : args.step_id !== undefined)
      ) {
        throw new Error('This queued-action panel request is invalid or the panel has moved.');
      }
      const result = await queueOperation(args.operation, args.step_id, {
        current: () => current() && scope.owns(ACTION_QUEUE_PANEL_ID),
        expected: { sequence_id: args.sequence_id, version: args.expected_version },
        responseActionId: args.response_action_id || null,
      });
      return queueView(result);
    }
    if (
      ![
        'player_action_availability',
        'preview_panel_action',
        'queue_panel_action',
        'queue_weapon_reload',
        'panel_action_receipt',
      ].includes(method)
    ) {
      throw new Error('This operation is unavailable in a panel window.');
    }
    if (args.campaign_id !== scope.campaign_id || (args.session_id && args.session_id !== scope.session_id)) {
      throw new Error('The action belongs to another session.');
    }
    if (method === 'queue_weapon_reload') {
      if (
        args.campaign_id !== scope.campaign_id ||
        args.session_id !== scope.session_id ||
        !scope.owns(args.surface_id)
      )
        throw new Error('The action panel has moved or is unavailable.');
      return queueWeaponReloadSteps(args.surface_id, args.actor, {
        current: () => current() && scope.owns(args.surface_id),
      });
    }
    const sources =
      method === 'player_action_availability'
        ? args.requests?.map((/** @type {JsonRecord} */ request) => request.source)
        : [{ kind: 'panel', surface_id: args.surface_id }];
    if (
      !Array.isArray(sources) ||
      !sources.length ||
      sources.some((source) => source?.kind !== 'panel' || !scope.owns(source.surface_id))
    ) {
      throw new Error('The action panel has moved or is unavailable.');
    }
    if (campaignDisplayPending()) throw new Error('Game state is still loading.');
    if (selectedSessionIsWorking()) throw new Error('Sylvia is working. Wait for her response to finish.');
    if (['preview_panel_action', 'queue_panel_action'].includes(method) && panelIntentPending()) {
      throw new Error('Finish the pending panel action before starting another.');
    }
    if (method === 'queue_panel_action') {
      const surface = state.panelProjection?.surfaces.find(
        (/** @type {JsonRecord} */ surface) => surface.id === args.surface_id,
      );
      const action = surface?.actions?.find((/** @type {JsonRecord} */ action) => action.id === args.panel_action_id);
      if (!action || notOffered(surface, action, args.selection?.actor || null))
        throw new Error('This declared panel action is unavailable.');
      return appendQueuedAction(
        {
          operation_id: args.operation_id,
          source: { kind: 'panel', surface_id: args.surface_id, action_id: args.panel_action_id },
          selection: args.selection,
        },
        { flush: action.response_policy === 'automatic', current: () => current() && scope.owns(args.surface_id) },
      );
    }
    if (method === 'player_action_availability') {
      // The window's view of the queue leaves parts of each step out: the steps ahead are this window's own.
      const queued = queuedAhead();
      return state.bridge[method]({ ...args, queued: queued.length ? queued : undefined });
    }
    return state.bridge[method](args);
  }
  function panelWindowBridge() {
    const request = (/** @type {string} */ method, /** @type {JsonRecord} */ args) =>
      gamePanels().request(method, args);
    return {
      snapshot: () => request('snapshot', {}),
      campaign_panels: () => request('campaign_panels', {}),
      player_options: () => request('player_options', {}),
      application_info: () => request('application_info', {}),
      campaign_portraits: () => request('campaign_portraits', {}),
      portrait_image: (/** @type {string} */ artId) => request('portrait_image', { art_id: artId }),
      player_action_availability: (/** @type {JsonRecord} */ command) => request('player_action_availability', command),
      preview_panel_action: (/** @type {JsonRecord} */ command) => request('preview_panel_action', command),
      queue_panel_action: (/** @type {JsonRecord} */ command) => request('queue_panel_action', command),
      queue_weapon_reload: (/** @type {JsonRecord} */ command) => request('queue_weapon_reload', command),
      queue_sequence_operation: (/** @type {JsonRecord} */ command) => request('queue_sequence_operation', command),
      panel_action_receipt: (/** @type {JsonRecord} */ command) => request('panel_action_receipt', command),
    };
  }
  // Inspection uses only admitted player-visible records and never grants action control.
  function inspectableCharacters() {
    const choices = new Map();
    for (const surface of state.panelProjection?.surfaces || []) {
      if (['party', 'unit_list', 'inventory'].includes(surface.renderer)) {
        for (const member of surface.data?.participants || []) {
          choices.set(member.id, {
            id: member.id,
            name: creatureName(member.id) || member.id,
          });
        }
        for (const actor of state.panelProjection?.player_control?.actors || []) {
          if (surface.data?.entities?.[actor.id] && !choices.has(actor.id)) {
            choices.set(actor.id, {
              id: actor.id,
              name: creatureName(actor.id) || actor.name || actor.id,
            });
          }
        }
      } else if (surface.renderer === 'generic_inventory') {
        for (const character of surface.data?.characters || []) choices.set(character.id, character);
      }
    }
    return Array.from(choices.values());
  }
  /** The current fight turn's key and creature, or null outside a fight. */
  function fightTurn() {
    const combat = state.panelProjection?.surfaces?.find(
      (/** @type {JsonRecord} */ surface) => surface.renderer === 'encounter',
    )?.data?.combat;
    if (!combat?.encounter_active) return null;
    const actor = combat.current_actor || combat.active_actor || null;
    return { key: JSON.stringify(['turn', combat.round ?? null, actor]), actor };
  }
  // With no focused actor, the player's own character, before companions the GM plays.
  /** @param {{ id: string }[]} choices */
  function ownCharacter(choices) {
    const roles = new Map(
      (state.panelProjection?.surfaces || []).flatMap((/** @type {JsonRecord} */ surface) =>
        (surface.data?.participants || []).map((/** @type {JsonRecord} */ member) => [
          member.id,
          member.data?.party_role,
        ]),
      ),
    );
    return (choices.find((item) => roles.get(item.id) === 'player_character') || choices[0])?.id;
  }
  // One campaign/Ruleset inspection context survives panel placement, never stale roster identity.
  function characterInspection() {
    const campaignId = state.panelProjection?.campaign_id || state.activeCampaignId;
    const rulesetId = state.panelProjection?.ruleset_id || null;
    const choices = inspectableCharacters();
    let inspection = state.characterInspection;
    if (!inspection || inspection.campaignId !== campaignId || inspection.rulesetId !== rulesetId) {
      const prior = inspection
        ? null
        : state.panelProjection?.surfaces
            .filter((/** @type {JsonRecord} */ surface) => ['unit_list', 'inventory'].includes(surface.renderer))
            .map((/** @type {JsonRecord} */ surface) => state.tacticalSelections[surface.id]?.actor)
            .find(Boolean) ||
          state.panelProjection?.surfaces
            .filter((/** @type {JsonRecord} */ surface) =>
              ['tactical_grid', 'coordinate_map'].includes(surface.renderer),
            )
            .map((/** @type {JsonRecord} */ surface) =>
              tacticalActorId(surface, state.tacticalSelections[surface.id]?.actor),
            )
            .find(Boolean);
      const focused = state.panelProjection?.player_control?.focused_actor_id;
      inspection = state.characterInspection = {
        campaignId,
        rulesetId,
        id: prior || (choices.some((item) => item.id === focused) ? focused : ownCharacter(choices)) || null,
        unavailableId: null,
        expanded: [],
      };
    }
    // In a fight the panel opens on the player's creature whose turn begins; a choice lasts for the turn.
    const turn = fightTurn();
    if (turn && inspection.turn !== turn.key && choices.length) {
      inspection.turn = turn.key;
      if (turn.actor && playerControlsActor(turn.actor) && choices.some((item) => item.id === turn.actor)) {
        inspection.id = turn.actor;
        inspection.unavailableId = null;
      }
    }
    if (inspection.id && !choices.some((item) => item.id === inspection.id)) {
      inspection.unavailableId = inspection.id;
      inspection.id = null;
    }
    inspection.expanded = (inspection.expanded || []).filter((/** @type {string} */ id) =>
      choices.some((item) => item.id === id),
    );
    return inspection;
  }
  /** @param {string | null} characterId */
  function inspectCharacter(characterId) {
    if (characterId !== null && !inspectableCharacters().some((item) => item.id === characterId)) return;
    const inspection = characterInspection();
    inspection.id = characterId;
    inspection.unavailableId = null;
  }
  // Party is the shared picker; Rulesets without a roster retain an accessible common picker.
  function characterPickerMarkup() {
    const party = state.panelProjection?.surfaces.find(
      (/** @type {JsonRecord} */ surface) => surface.renderer === 'party',
    );
    if (party) return '';
    const inspection = characterInspection();
    return (
      `<label class="character-picker">Inspect character <select data-character-actor>` +
      '<option value="">Choose a character</option>' +
      inspectableCharacters()
        .map(
          (item) =>
            `<option value="${escapeHtml(item.id)}"${item.id === inspection.id ? ' selected' : ''}>${escapeHtml(item.name)}</option>`,
        )
        .join('') +
      '</select></label>'
    );
  }
  // Acting-character/target choices and inspection are distinct presentation requests.
  /** @param {string | undefined} surfaceId @param {JsonRecord} patch */
  function applyPanelSelection(surfaceId, patch) {
    const surface = state.panelProjection?.surfaces.find((/** @type {JsonRecord} */ item) => item.id === surfaceId);
    if (!surface || !patch || typeof patch !== 'object') return;
    if ('character' in patch) {
      inspectCharacter(patch.character);
      return;
    }
    if (
      patch.expansion &&
      surface.renderer === 'party' &&
      (surface.data?.participants?.some((/** @type {JsonRecord} */ member) => member.id === patch.expansion.id) ||
        (surface.data?.entities?.[patch.expansion.id] && playerControlsActor(patch.expansion.id))) &&
      typeof patch.expansion.open === 'boolean'
    ) {
      const inspection = characterInspection();
      inspection.expanded = inspection.expanded.filter((/** @type {string} */ id) => id !== patch.expansion.id);
      if (patch.expansion.open) inspection.expanded.push(patch.expansion.id);
      return;
    }
    if (['party', 'unit_list', 'inventory', 'generic_inventory'].includes(surface.renderer)) {
      if ('actor' in patch) inspectCharacter(patch.actor);
      return;
    }
    if (surface.renderer === 'network_graph') {
      const allowed = ['node', 'link', 'remote_function', 'route_step'];
      const chosen = Object.fromEntries(Object.entries(patch).filter(([key]) => allowed.includes(key)));
      if (
        'actor' in patch &&
        (patch.actor === null || (typeof patch.actor === 'string' && networkControlsActor(patch.actor)))
      ) {
        chosen.actor = patch.actor;
      }
      Object.assign(networkSelection(surface), chosen);
      if ('actor' in chosen) synchronizePanelActor(chosen.actor);
      return;
    }
    const actorRef = ['tactical_grid', 'coordinate_map'].includes(surface.renderer)
      ? tacticalActorId(surface, patch.actor)
      : patch.actor;
    if ('actor' in patch && (patch.actor === null || playerControlsActor(actorRef))) synchronizePanelActor(actorRef);
    const maps = state.panelProjection.surfaces.filter((/** @type {JsonRecord} */ item) =>
      ['tactical_grid', 'coordinate_map'].includes(item.renderer),
    );
    maps.forEach((/** @type {JsonRecord} */ map) => {
      /** @type {JsonRecord} */
      const shared = {};
      for (const key of ['actor', 'target']) {
        if (!(key in patch)) continue;
        let value = patch[key];
        if (key === 'actor' && value !== null) {
          value = map.data.entities.find(
            (/** @type {JsonRecord} */ item) => tacticalActorId(map, item.id) === actorRef,
          )?.id;
        }
        if (
          value === null ||
          (typeof value === 'string' &&
            map.data.entities.some((/** @type {JsonRecord} */ item) => item.id === value) &&
            (key !== 'actor' || tacticalControlsActor(map, value)))
        )
          shared[key] = value;
      }
      if ('actor' in shared && typeof patch.actor_turn === 'string') shared.actor_turn = patch.actor_turn;
      if (map.id === surfaceId) {
        for (const key of ['destination', 'aim_point', 'area', 'orientation', 'targets']) {
          if (key in patch) shared[key] = patch[key];
        }
        for (const [key, records] of [
          ['zone', map.data.zones],
          ['device', map.data.entities],
        ]) {
          if (
            key in patch &&
            (patch[key] === null || records?.some((/** @type {JsonRecord} */ item) => item.id === patch[key]))
          ) {
            shared[key] = patch[key];
          }
        }
      }
      Object.assign(tacticalSelection(map), shared);
    });
  }
  // Share valid actor identities across views without moving a camera or writing campaign state.
  /** @param {string | null} actorId */
  function synchronizePanelActor(actorId) {
    inspectCharacter(actorId);
    for (const panel of state.panelProjection?.surfaces || []) {
      if (panel.renderer === 'network_graph' && (actorId === null || networkControlsActor(actorId))) {
        networkSelection(panel).actor = actorId;
      } else if (['tactical_grid', 'coordinate_map'].includes(panel.renderer)) {
        const body = panel.data?.entities?.find(
          (/** @type {JsonRecord} */ item) => tacticalActorId(panel, item.id) === actorId,
        );
        if (actorId === null || body)
          Object.assign(tacticalSelection(panel), tacticalActorChoice(panel, body?.id || null));
      }
    }
  }
  function panelLayout() {
    const current = panelHost?.snapshot();
    if (current) return current;
    try {
      const value = JSON.parse(localStorage.getItem(PANEL_LAYOUT_KEY) || '{}');
      return value && typeof value === 'object' ? value : {};
    } catch {
      return {};
    }
  }
  /** @param {JsonRecord} patch */
  function savePanelLayout(patch) {
    if (panelHost?.snapshot()) {
      if (patch.sidebar_width != null) void panelHost.changed({ type: 'sidebar-width', width: patch.sidebar_width });
      for (const [panelId, height] of Object.entries(patch.panel_sizes || {})) {
        void panelHost.changed({ type: 'size', panelId, height });
      }
      return;
    }
    const next = { ...panelLayout(), ...patch };
    localStorage.setItem(PANEL_LAYOUT_KEY, JSON.stringify(next));
  }
  // Resolve a panel's saved height within its declared package bounds.
  /** @param {JsonRecord} surface */
  function panelSize(surface) {
    const minimum = Number.isInteger(surface.minimum_size) ? surface.minimum_size : 96;
    const declared = Number.isInteger(surface.default_size) ? surface.default_size : 180;
    const rosterCount = new Set([
      ...(surface.data?.participants || []).map((/** @type {JsonRecord} */ item) => item.id),
      ...(state.panelProjection?.player_control?.actors || [])
        .filter((/** @type {JsonRecord} */ item) => surface.data?.entities?.[item.id])
        .map((/** @type {JsonRecord} */ item) => item.id),
    ]).size;
    const preferred = ['tactical_grid', 'coordinate_map'].includes(surface.renderer)
      ? Math.max(declared, 520)
      : surface.renderer === 'unit_list'
        ? Math.max(declared, 300)
        : surface.renderer === 'party' && rosterCount
          ? Math.min(declared, Math.max(minimum, rosterCount * 90 + 30))
          : declared;
    const savedSizes = panelLayout().panel_sizes;
    const saved = savedSizes && Number(savedSizes[surface.id]);
    return Math.max(minimum, Math.min(2000, Number.isFinite(saved) ? saved : preferred));
  }
  /** @param {JsonRecord} entity */
  function hpPanelMarkup(entity) {
    const hp = Number.isFinite(entity && entity.hp) ? entity.hp : null;
    const maxHp = Number.isFinite(entity && entity.max_hp) ? entity.max_hp : null;
    if (hp == null) return '';
    if (maxHp == null || maxHp <= 0) return `<div class="hp-meter"><div class="panel-unit-meta">HP ${hp}</div></div>`;
    const percent = Math.max(0, Math.min(100, (hp / maxHp) * 100));
    return (
      `<div class="hp-meter"><div class="panel-unit-meta">HP ${hp} / ${maxHp}</div>` +
      `<div class="panel-hp-bar"><div class="panel-hp-fill"${percent <= 35 ? ' data-level="low"' : ''} ` +
      `style="width:${percent.toFixed(1)}%"></div></div></div>`
    );
  }
  /** @param {JsonRecord} entity */
  function conditionPanelMarkup(entity) {
    const conditions = entity && Array.isArray(entity.conditions) ? entity.conditions : [];
    if (!conditions.length) return '';
    // Unconscious because the character lay down to sleep reads as asleep, not as a wound.
    const asleep = entity.rest_added_unconscious === true;
    return `<div class="panel-condition-list">${conditions
      .map((condition) =>
        asleep && condition === 'unconscious'
          ? '<span class="panel-condition" data-condition-rest>asleep</span>'
          : `<span class="panel-condition">${escapeHtml(condition)}</span>`,
      )
      .join('')}</div>`;
  }
  /** @param {JsonRecord} action */
  function actionBindsActor(action) {
    return Boolean(
      action &&
      action.bindings &&
      typeof action.bindings === 'object' &&
      Object.values(action.bindings).includes('actor'),
    );
  }
  // The owner projects the Ruleset's current control scope; absent declarations retain legacy use.
  /** @param {string | null} actorId */
  function playerControlsActor(actorId) {
    const scope = state.panelProjection && state.panelProjection.player_control;
    return (
      !scope ||
      (scope.available === true &&
        Array.isArray(scope.actors) &&
        scope.actors.some((/** @type {JsonRecord} */ actor) => actor.id === actorId))
    );
  }
  // Keep body IDs in map intent; use the owner's declared reference for character controls.
  /** @param {JsonRecord} surface @param {string | null | undefined} bodyId */
  function tacticalActorId(surface, bodyId) {
    const body = surface.data?.entities?.find((/** @type {JsonRecord} */ item) => item.id === bodyId);
    if (!body) return null;
    return surface.data.actor_reference ? body.actor_ref : body.id;
  }
  /** @param {JsonRecord} surface @param {string | null | undefined} bodyId */
  function tacticalControlsActor(surface, bodyId) {
    const actorId = tacticalActorId(surface, bodyId);
    return Boolean(actorId) && playerControlsActor(actorId);
  }
  function panelRecoveryKey() {
    return `sylvia-panel-recovery-v1:${state.activeCampaignId}:${state.activeSessionId}`;
  }
  function pendingPanelCommand() {
    try {
      const value = JSON.parse(localStorage.getItem(panelRecoveryKey()) || 'null');
      return value?.campaign_id === state.activeCampaignId &&
        value.session_id === state.activeSessionId &&
        typeof value.operation_id === 'string'
        ? value
        : null;
    } catch {
      return null;
    }
  }
  function clearPanelRecovery() {
    localStorage.removeItem(panelRecoveryKey());
    state.panelRecoveryAbsent = null;
  }
  async function recoverPanelAction(retry = false, dismiss = false) {
    const command = pendingPanelCommand(),
      activity = selectedActivity();
    if (!command || state.panelCommitPending || selectedSessionIsWorking()) return;
    state.panelCommitPending = true;
    try {
      const receipt = retry
        ? await state.bridge.execute_panel_action(command)
        : await state.bridge.panel_action_receipt(command);
      if (!selectedActivityMatches(activity)) return;
      if (receipt) {
        clearPanelRecovery();
        selectedStatus(
          activity,
          receipt.status === 'awaiting_choice'
            ? 'Action saved; resolve the pending choice.'
            : 'Recovered the saved action.',
          'panels',
        );
        await refreshSelectedCampaign();
      } else if (dismiss) {
        clearPanelRecovery();
        selectedStatus(activity, 'No saved result was found. The pending send was dismissed.', 'panels');
      } else {
        state.panelRecoveryAbsent = command.operation_id;
        selectedStatus(activity, 'No saved result was found. Retry the original action or dismiss it.', 'panels');
      }
    } catch (error) {
      selectedStatus(activity, friendlyCommandError('Action recovery could not finish', error), 'panels');
    } finally {
      state.panelCommitPending = false;
      if (sessionStillOpen(command.campaign_id, command.session_id))
        await renderRulesetPanels(command.campaign_id, true);
    }
  }
  // Why no panel action can be taken now, whatever it is, or '' when the page allows actions.
  function panelGateReason() {
    if (!state.activeSessionId) return 'Open the campaign’s play chat to act.';
    const unfinished = unfinishedCreatureTurnReason();
    if (unfinished) return unfinished;
    // The press that started a reply waits for all of it, other creatures' turns included, long after it was sent.
    if (selectedSessionIsWorking())
      return otherTurnReason() || 'Sylvia is responding. Actions return when the reply ends.';
    // Execute can be pressed while the press that queued its last step is still finishing.
    if (state.sequencePending) return 'Sylvia is running your queued actions.';
    if (state.panelCommitPending || panelIntentPending()) return 'Sending your last action…';
    if (pendingPanelCommand()) return 'An earlier action is still being confirmed. Retry or dismiss it first.';
    if (campaignDisplayPending()) return 'The campaign is still loading.';
    return '';
  }
  // The player's queue while its pending steps still run: the session's own, or the queue panel's copy.
  function liveQueue() {
    const queue =
      state.actionSequence ||
      state.panelProjection?.surfaces?.find((/** @type {JsonRecord} */ item) => item.id === ACTION_QUEUE_PANEL_ID)?.data
        ?.queue;
    if (!Array.isArray(queue?.steps) || ['completed', 'failed', 'stale'].includes(queue.status)) return null;
    return queue;
  }
  // The queued steps that have not run for a creature, by any of its identities (map body and own).
  /** @param {(string | null | undefined)[]} actorIds */
  function queuedStepsFor(actorIds) {
    const ids = actorIds.filter(Boolean);
    const queue = liveQueue();
    if (!ids.length || !queue) return [];
    return queue.steps.filter(
      (/** @type {JsonRecord} */ step) =>
        ['pending', 'executing', 'awaiting_choice'].includes(step.status) && ids.includes(step.actor),
    );
  }
  // A queued step that changes which weapon set is in hand: a set's Use or Equip action.
  /** @param {JsonRecord} step */
  function queuedSetSwitch(step) {
    const id = step?.source?.kind === 'panel' ? step.source.action_id : null;
    return (
      typeof id === 'string' &&
      (state.panelProjection?.surfaces || []).some((/** @type {JsonRecord} */ surface) =>
        (surface.data?.equipment?.sets || []).some(
          (/** @type {JsonRecord} */ set) => set.switch_action === id || set.prepare_action === id,
        ),
      )
    );
  }
  // The panel action a queued step runs.
  /** @param {JsonRecord} step @returns {JsonRecord | null} */
  function queuedStepAction(step) {
    const source = step?.source;
    if (!source || source.kind !== 'panel') return null;
    const surface = state.panelProjection?.surfaces?.find(
      (/** @type {JsonRecord} */ item) => item.id === source.surface_id,
    );
    return (surface?.actions || []).find((/** @type {JsonRecord} */ item) => item.id === source.action_id) || null;
  }
  /** @param {JsonRecord | null | undefined} action */
  function actionEndsTurn(action) {
    return /end\w*turn/i.test(String(action?.intent || '')) || /end.*turn/i.test(String(action?.id || ''));
  }
  // Same keys in the same order, so two selections compare by content.
  /** @param {unknown} value @returns {unknown} */
  function sortedKeys(value) {
    if (Array.isArray(value)) return value.map(sortedKeys);
    if (!value || typeof value !== 'object') return value;
    return Object.fromEntries(
      Object.keys(value)
        .sort()
        .map((key) => [key, sortedKeys(/** @type {JsonRecord} */ (value)[key])]),
    );
  }
  // A Party or Inventory button whose exact step already waits in this session's queue: pressing it again
  // would only queue the same change twice. Map actions can repeat (two attacks), and the Character panel's
  // plans add only their missing steps themselves, so neither counts here.
  /**
   * @param {JsonRecord} surface @param {JsonRecord} action
   * @param {string | null} [partyActorId] @param {string | null} [pieceId]
   */
  function panelStepQueued(surface, action, partyActorId = null, pieceId = null) {
    if (!['party', 'inventory'].includes(surface.renderer) || !sequenceModeActive()) return false;
    const queue = state.actionSequence;
    if (
      !Array.isArray(queue?.steps) ||
      queue.session_id !== state.activeSessionId ||
      ['completed', 'failed', 'stale'].includes(queue.status)
    )
      return false;
    const wanted = JSON.stringify(sortedKeys(panelActionSelection(surface, action, partyActorId, pieceId)));
    return queue.steps.some(
      (/** @type {JsonRecord} */ step) =>
        step.status === 'pending' &&
        step.source?.kind === 'panel' &&
        step.source.surface_id === surface.id &&
        step.source.action_id === action.id &&
        JSON.stringify(sortedKeys(step.selection)) === wanted,
    );
  }
  // ---- The owner's options: who has each control, whether it can be used now, and why not ----
  // The queue's steps that haven't run, as the owner takes them ahead of what it is asked about.
  /** @param {JsonRecord | null} [queue] @returns {{ source: JsonRecord, selection: unknown }[]} */
  function queuedAhead(queue = liveQueue()) {
    return (queue?.steps || [])
      .filter(
        (/** @type {JsonRecord} */ step) =>
          ['pending', 'executing', 'awaiting_choice'].includes(step.status) && step.source?.kind === 'panel',
      )
      .map((/** @type {JsonRecord} */ step) => ({ source: step.source, selection: step.selection ?? null }));
  }
  // The queue the owner's answers are asked about, to tell whether they answer for the one now waiting.
  // A panel window's view of the queue leaves parts of each step out, so the view says it itself.
  /** @param {JsonRecord | null} [queue] @returns {string} */
  function queueAsked(queue = liveQueue()) {
    return queue?.asked ?? JSON.stringify(sortedKeys(queuedAhead(queue)));
  }
  /**
   * The owner's answer for one control of a character, or of no one. `granted` is true when the
   * character has it, false when it doesn't and null when no rules say. Answers read at another
   * revision than the panels, or asked about another queue than the one now waiting, still say who
   * has a control; using it waits for the next panel read, which is on its way.
   * @param {JsonRecord} surface @param {JsonRecord} action @param {string | null} actorId
   * @returns {JsonRecord}
   */
  function ownerOption(surface, action, actorId) {
    const options = state.panelOptions;
    if (!options || options.campaign_id !== state.panelProjection?.campaign_id) return { granted: null };
    const own = options.characters.find((/** @type {JsonRecord} */ item) => item.id === actorId);
    const found = [...(own?.options || []), ...options.shared].find(
      (/** @type {JsonRecord} */ item) => item.surface === surface.id && item.action === action.id,
    );
    if (!found) return { granted: own || !(actionBindsActor(action) || messageAction(action)) ? false : null };
    if (options.revision === state.panelProjection.revision && options.queue_asked === queueAsked()) return found;
    const { granted, asks_gm, cost_declared, choices } = found;
    const reason = 'Checking whether this action is available…';
    return { granted, asks_gm, cost_declared, choices, available: false, reason };
  }
  // The character a control's answer is read for: the map's or network's acting creature, or the
  // panel's character.
  /** @param {JsonRecord} surface @param {string | null} [partyActorId] */
  function optionActorId(surface, partyActorId = null) {
    if (surface.renderer === 'network_graph') return networkSelection(surface).actor || null;
    return panelCostActorId(surface, partyActorId);
  }
  // Whether a control is drawn at all: not for a character the rules say doesn't have it.
  /** @param {JsonRecord} surface @param {JsonRecord} action @param {string | null} [partyActorId] */
  function controlOffered(surface, action, partyActorId = null) {
    return ownerOption(surface, action, optionActorId(surface, partyActorId)).granted !== false;
  }
  // Whether a control's tool is off offer: not when the owner says the steps already queued bring it back.
  /** @param {JsonRecord} surface @param {JsonRecord} action @param {string | null} actorId */
  function notOffered(surface, action, actorId) {
    return action.available === false && ownerOption(surface, action, actorId).available !== true;
  }
  // The owner's reason a control can't be used now, or ''.
  /** @param {JsonRecord} answer */
  function ownerReason(answer) {
    return answer.available === false ? panelPlayerReason(answer.reason) || 'Not available right now.' : '';
  }
  // Why no control can be used at this moment: another creature's turn, or the owner's own reason.
  function momentReason() {
    const options = state.panelOptions;
    const closed = options?.campaign_id === state.panelProjection?.campaign_id ? options?.closed : '';
    return otherTurnReason() || panelPlayerReason(closed);
  }
  /**
   * Why a character the player doesn't control takes nothing from them. While the player controls
   * no one, as on another creature's turn, the rules' own reason comes first.
   * @param {JsonRecord} answer
   */
  function uncontrolledReason(answer) {
    const nobody = state.panelProjection?.player_control?.available === false;
    const waiting = nobody && (ownerReason(answer) || momentReason());
    return waiting || 'You don’t control this character.';
  }
  // Why words for the Game Master can't be used here: the host has none, and says so itself.
  function noGameMasterReason() {
    const note = state.applicationInfo?.no_game_master_note;
    return typeof note === 'string' ? note : '';
  }
  // ---- The panels' own hints, for a control whose Ruleset declares no cost ----
  // The owner can't say what such a control spends, so what its hint and the queue say still turns
  // it off. A hint never turns a control on, and never draws one the character doesn't have.
  /** @param {JsonRecord} answer */
  function hintsRefuse(answer) {
    return answer.cost_declared !== true;
  }
  // Whether the owner opened this behind the queue having run every queued step, what each spends and
  // gives: then there is nothing left for the page to add up.
  /** @param {JsonRecord} answer */
  function queueAnswered(answer) {
    return answer.available === true && state.panelOptions?.queue_counted === true && queuedAhead().length > 0;
  }
  /**
   * What an action spends on its creature's turn: the economy it declares in `cost`, or the one its
   * intent implies when it declares none, and the spell slot a cast uses (none for a cantrip).
   * @param {JsonRecord | null | undefined} action @param {JsonRecord | null | undefined} selection
   * @returns {{ economy: string, slot: string | null }}
   */
  function panelActionCost(action, selection) {
    const declared = action?.cost && typeof action.cost === 'object' ? action.cost.economy : null;
    const intent = String(action?.intent || '').toLowerCase();
    const economy =
      typeof declared === 'string'
        ? declared
        : actionEndsTurn(action)
          ? 'none'
          : /(^|_)(move|movement)(_|$)/.test(intent)
            ? 'movement'
            : /attack|cast|dash|dodge|disengage|help|hide|search/.test(intent)
              ? 'action'
              : 'none';
    const slot = typeof selection?.slot === 'string' && !/^cantrips?$/i.test(selection.slot) ? selection.slot : null;
    // A spell spends what its casting time does: a bonus-action spell leaves the action free.
    const spell = typeof selection?.spell === 'string' ? selection.spell : '';
    if (typeof declared !== 'string' && spell && /cast/.test(intent)) {
      const time = spellCastingTime(spell);
      if (time === 'bonus_action' || time === 'reaction') return { economy: time, slot };
    }
    return { economy, slot };
  }
  // A spell's casting time as the Ruleset's panels give it; a spell they don't list takes an action.
  /** @param {string} spell */
  function spellCastingTime(spell) {
    const times = (state.panelProjection?.surfaces || []).find(
      (/** @type {JsonRecord} */ item) =>
        item?.data?.spell_casting_times &&
        typeof item.data.spell_casting_times === 'object' &&
        !Array.isArray(item.data.spell_casting_times),
    )?.data.spell_casting_times;
    const time = times?.[spell];
    return typeof time === 'string' ? time : 'action';
  }
  const ECONOMY_NAMES = /** @type {Record<string, string>} */ ({
    action: 'action',
    bonus_action: 'bonus action',
    reaction: 'reaction',
  });
  /**
   * The movement left to the creature whose turn it is. Rules that charge a turn's costs keep it on
   * the creature; older ones kept it on the fight. A creature whose Speed is 0 has none, whatever its
   * count says: the count waits for when it can move again. The rules name the condition that stops it,
   * or say only that something does.
   * @param {JsonRecord | null | undefined} combat @returns {number | undefined}
   */
  function movementLeft(combat) {
    if (combat?.active_actor_speed_zero) return 0;
    const own = combat?.active_actor ? projectedActorEntity(combat.active_actor)?.movement_remaining : undefined;
    return [own, combat?.movement_remaining].find((left) => Number.isFinite(left));
  }
  // The movement a queued move will spend, from its preview.
  /** @param {JsonRecord} step */
  function queuedMovement(step) {
    const row = (step.preview?.summary || []).find((/** @type {{ label?: string }} */ item) =>
      /movement spent|cost/i.test(item.label || ''),
    );
    const value = Number.parseFloat(String(row?.value ?? ''));
    return Number.isFinite(value) ? value : 0;
  }
  /** @param {JsonRecord} step @param {JsonRecord | null} action */
  function queuedStepName(step, action) {
    const spell = step.selection?.spell;
    if (typeof spell === 'string' && spell) return `Cast ${panelIdentifierLabel(spell)}`;
    return step.label || action?.label || action?.id || 'an earlier action';
  }
  /**
   * Why the steps already queued for this creature leave nothing for this action: its turn's end
   * queued, the action, bonus action or reaction it needs already spoken for, its spell slot used
   * up, or its movement spent. '' when they leave room. Moving and then attacking spend different
   * things, so that order stays open.
   * @param {(string | null | undefined)[]} actorIds @param {JsonRecord} action
   * @param {JsonRecord | null | undefined} selection @param {JsonRecord | null | undefined} [entity]
   */
  function queuedSpendReason(actorIds, action, selection, entity = null) {
    const steps = queuedStepsFor(actorIds);
    if (!steps.length && !selection?.spell) return '';
    const cost = panelActionCost(action, selection);
    const combat = state.panelProjection?.surfaces?.find(
      (/** @type {JsonRecord} */ item) => item.renderer === 'encounter',
    )?.data?.combat;
    // Moving can change range, but never restores a spell's spent action. Check the
    // actual turn before considering what the player has queued for it.
    if (selection?.spell && combat?.encounter_active && combat.turn_active && actorIds.includes(combat.active_actor)) {
      if (cost.economy === 'action' && combat.action_available === false) return 'Your action is spent.';
      if (cost.economy === 'bonus_action' && entity?.bonus_action_available === false)
        return 'Your bonus action is spent.';
    }
    if (!steps.length) return '';
    const attacking = (/** @type {JsonRecord | null} */ item) => /attack/i.test(String(item?.intent || ''));
    // An Attack action already under way may have attacks left (Extra Attack); each queued attack uses one.
    let attacksLeft = attacking(action) && Number.isInteger(combat?.attacks_remaining) ? combat.attacks_remaining : 0;
    let slots = 0;
    let movement = 0;
    let dash = false;
    for (const step of steps) {
      const queued = queuedStepAction(step);
      if (!queued) continue;
      const name = queuedStepName(step, queued);
      if (actionEndsTurn(queued)) return `Your turn’s end is already queued (${name}).`;
      const spent = panelActionCost(queued, step.selection);
      if (attacking(queued) && attacksLeft > 0) {
        attacksLeft -= 1;
        continue;
      }
      if (ECONOMY_NAMES[cost.economy] && spent.economy === cost.economy)
        return `Your ${ECONOMY_NAMES[cost.economy]} is already queued (${name}).`;
      if (cost.slot && spent.slot === cost.slot) slots += 1;
      if (spent.economy === 'movement') movement += queuedMovement(step);
      if (/dash/i.test(String(queued.intent || queued.id || ''))) dash = true;
    }
    const left = entity?.resources?.[/** @type {string} */ (cost.slot)];
    if (cost.slot && Number.isInteger(left) && left - slots <= 0)
      return `No ${panelIdentifierLabel(cost.slot).toLowerCase()} left after the spells already queued.`;
    if (cost.economy === 'movement' && movement > 0 && !dash) {
      const remaining = movementLeft(combat);
      if (remaining !== undefined && movement >= remaining) return 'Your movement is already queued.';
    }
    return '';
  }
  // What a map action still needs chosen on the map before it can go: a target or a destination.
  /** @param {JsonRecord} surface @param {JsonRecord} action */
  function mapSelectionNeeded(surface, action) {
    const sources = Object.values(action.bindings || {});
    const selection = tacticalSelection(surface);
    const lost = sources.includes('target') ? lostTargetNote(surface) : '';
    if (sources.includes('spell')) {
      const guidance = tacticalSelectionGuidance(surface, action);
      return guidance ? `${lost}${guidance}` : '';
    }
    if (sources.includes('target') && !selection.target) return `${lost}Choose a target on the map.`;
    if (sources.includes('aim_point') && !Array.isArray(selection.aim_point))
      return mapActionGroup(action) === 'move' ? 'Choose a destination on the map.' : 'Choose a point on the map.';
    return '';
  }
  /**
   * Why the player can't take this action now, or '' when they can: the owner's answer for the
   * control, then its answer for what is chosen. Both count the steps already queued. A control whose
   * Ruleset declares no cost is also held to its panel's hints.
   * @param {JsonRecord} surface @param {JsonRecord} action
   * @param {string | null} [partyActorId] @param {string | null} [pieceId]
   */
  function panelActionBlockedReason(surface, action, partyActorId = null, pieceId = null) {
    const gate = panelGateReason();
    if (gate) return gate;
    const answer = ownerOption(surface, action, optionActorId(surface, partyActorId));
    const hinted = hintsRefuse(answer) && !queueAnswered(answer);
    const costReason = () => (hinted ? panelActionCostReason(action, panelCostActorId(surface, partyActorId)) : '');
    if (answer.granted === false) return 'Not available right now.';
    // A message action runs no rules, so nothing refuses it.
    if (messageAction(action)) return noGameMasterReason() || costReason();
    if (action.available === false && answer.available == null) {
      // The catalogue can withdraw an action while its exact selection still has a refusal.
      // Use that explanation for this revision, but never let a cached check re-enable it.
      const check = state.panelActionChecks.get(panelActionCheckKey(surface, action, partyActorId, pieceId));
      if (check?.available === false && !check.pending && check.reason) {
        return panelPlayerReason(check.reason) || 'Not available right now.';
      }
      return costReason() || momentReason() || 'Not available right now.';
    }
    const bindings = action.bindings || {};
    if (
      surface.renderer === 'piece_table' &&
      Object.values(bindings).includes('piece') &&
      !window.SylviaPieceTable.selection(surface.data, action, pieceId)
    )
      return 'Choose a piece first.';
    const actorParameter = action.actor_parameter || Object.keys(bindings).find((key) => bindings[key] === 'actor');
    const mapActor = ['tactical_grid', 'coordinate_map'].includes(surface.renderer);
    let actorId = null;
    if (actorParameter) {
      actorId =
        bindings[actorParameter] === 'actor'
          ? ['party', 'unit_list', 'inventory'].includes(surface.renderer)
            ? partyActorId
            : mapActor
              ? tacticalSelection(surface).actor
              : surface.renderer === 'network_graph'
                ? networkSelection(surface).actor
                : null
          : action.params && action.params[actorParameter];
      if (!actorId) return noActorReason(mapActor);
      const controls =
        mapActor && bindings[actorParameter] === 'actor'
          ? tacticalControlsActor(surface, actorId)
          : playerControlsActor(actorId);
      if (!controls) return uncontrolledReason(answer);
    }
    if (panelStepQueued(surface, action, partyActorId, pieceId))
      return 'Already in the queue. It runs when you press Execute.';
    if (hinted && actorId) {
      const actorIds = [actorId, mapActor ? tacticalActorId(surface, actorId) : null];
      const queued = queuedStepsFor(actorIds);
      const spent = queuedSpendReason(
        actorIds,
        action,
        mapActor ? tacticalActionSelection(surface, action) : null,
        mapActor ? surface.data?.entities?.find((/** @type {JsonRecord} */ item) => item.id === actorId) : null,
      );
      if (spent) return spent;
      // On the creature's own turn, with nothing queued for it yet, its declared cost already says
      // what the turn has spent.
      const turn = fightTurn();
      const cost = turn && actorIds.includes(turn.actor) && !queued.length ? costReason() : '';
      if (cost) return cost;
      const means = mapActor
        ? mapActionMeansReason(
            action,
            projectedActorEntity(tacticalActorId(surface, actorId)),
            queued.some(queuedSetSwitch),
          )
        : '';
      if (means) return means;
    }
    const refused = ownerReason(answer);
    if (refused) return costReason() || refused;
    if (mapActor) {
      const needed = mapSelectionNeeded(surface, action);
      if (needed) return needed;
    }
    const selection = panelSelection(surface, action, partyActorId, pieceId);
    const unpicked = controlPicks(surface, action, partyActorId, selection)?.reason;
    if (unpicked) return unpicked;
    if (action.checks_required) {
      const check = state.panelActionChecks.get(panelActionCheckKey(surface, action, partyActorId, pieceId));
      const queueing = sequenceModeActive() && surface.renderer !== 'piece_table';
      if (!queueing && !check) return 'Checking whether this action is available…';
      if (!queueing && check?.pending) return panelPlayerReason(check.reason) || 'Checking…';
      if (check && !check.pending && check.available === false)
        return costReason() || panelPlayerReason(check.reason) || 'Sylvia’s rules don’t allow this action now.';
    }
    return '';
  }
  /**
   * Why the acting creature's saved record rules out a map move or attack before anything is
   * chosen, or ''. Only facts the record carries count: Fly with a Speed but no Fly Speed, Climb
   * with a Speed but no Climb Speed and no Spider Climb, a ranged attack with saved weapon sets that hold nothing in the ranged pair, a ranged attack
   * while another set is in hand (the attack uses the weapon in hand; a ranged weapon only goes in
   * the ranged set), unless a set switch is already queued for the creature, and an action that
   * spends a resource the record has neither a maximum nor any uses of (a fighter's Bardic Inspiration).
   * @param {JsonRecord} action @param {JsonRecord} entity @param {boolean} [switchQueued]
   */
  function mapActionMeansReason(action, entity, switchQueued = false) {
    const params = action.params || {};
    if (params.mode === 'fly' && Number.isFinite(entity.speed)) {
      const fly = [entity.flying_speed, entity.spell_flying_speed];
      if (!fly.some((value) => Number.isFinite(value) && value > 0)) return 'No Fly Speed.';
    }
    if (params.mode === 'climb' && Number.isFinite(entity.speed)) {
      const climbs = Number.isFinite(entity.climb_speed) && entity.climb_speed > 0;
      if (!climbs && entity.spell_spider_climb !== true) return 'No Climb Speed.';
    }
    const sets = entity.weapon_sets;
    const ranged = sets?.ranged;
    if (params.attack_mode === 'ranged' && ranged && typeof ranged === 'object') {
      if (!ranged.main_hand && !ranged.off_hand) return 'No ranged weapon ready.';
      if (typeof sets.active_set === 'string' && sets.active_set !== 'ranged' && !switchQueued)
        return `${capitalized(panelIdentifierLabel(ranged.main_hand || ranged.off_hand))} isn’t in hand. Use its weapon set first.`;
    }
    const resource = action.cost?.resource;
    const maxima = entity.resource_maxima;
    if (
      typeof resource === 'string' &&
      resource &&
      maxima &&
      typeof maxima === 'object' &&
      !(Number(maxima[resource]) > 0) &&
      !(Number(entity.resources?.[resource]) > 0)
    )
      return `No ${panelIdentifierLabel(resource)}.`;
    return '';
  }
  // An action that only offers the player words for the GM: it runs no rules of its own.
  /** @param {JsonRecord | null | undefined} action */
  function messageAction(action) {
    return Boolean(action && typeof action.say === 'string' && !action.intent);
  }
  // The character a declared cost is read for: the map's acting creature, or the panel's character.
  /** @param {JsonRecord} surface @param {string | null} partyActorId */
  function panelCostActorId(surface, partyActorId) {
    if (['tactical_grid', 'coordinate_map'].includes(surface.renderer)) {
      const body = tacticalSelection(surface).actor;
      return body ? tacticalActorId(surface, body) : null;
    }
    return partyActorId || null;
  }
  /**
   * Why the action's declared cost rules it out now, in the player's words, or ''. The cost only
   * words a refusal the rules make; it turns off nothing by itself, except a message action.
   * @param {JsonRecord} action @param {string | null} actorId
   */
  function panelActionCostReason(action, actorId) {
    const cost = action.cost;
    if (!cost || typeof cost !== 'object') return '';
    const combat =
      state.panelProjection?.surfaces?.find((/** @type {JsonRecord} */ item) => item.renderer === 'encounter')?.data
        ?.combat || {};
    const fighting = combat.encounter_active === true;
    const when = cost.when || 'any';
    if (when === 'outside_combat' && fighting) return 'Not during a fight.';
    if ((when === 'own_turn' || when === 'in_combat') && !fighting) return 'Only in a fight.';
    const entity = actorId ? projectedActorEntity(actorId) : {};
    const uses = cost.resource ? entity.resources?.[cost.resource] : null;
    if (Number.isFinite(uses) && uses <= 0) return 'No uses left.';
    if (cost.item && actorId) {
      if (!(carriedCount(entity, cost.item) >= 1))
        return `No ${action.label || panelIdentifierLabel(cost.item)} carried.`;
      if (entity[`${cost.item}_uses`] === 0) return 'No uses left.';
    }
    const economy = cost.economy || 'none';
    if (fighting && actorId && (when === 'own_turn' || ['action', 'bonus_action', 'movement'].includes(economy))) {
      if (!(combat.turn_active && combat.active_actor === actorId)) return 'Not your turn.';
      if (economy === 'action' && combat.action_available === false) return 'Action used.';
      if (economy === 'bonus_action' && entity.bonus_action_available === false) return 'Bonus action used.';
      const stopped = combat.active_actor_speed_zero;
      if (economy === 'movement' && stopped) {
        return typeof stopped === 'string' ? `${stopped}: Speed is 0.` : 'Speed is 0.';
      }
      if (economy === 'movement' && (movementLeft(combat) ?? 1) <= 0) return 'No movement left.';
    }
    if (fighting && actorId && economy === 'reaction' && entity.reaction_available === false) return 'Reaction used.';
    return '';
  }
  /**
   * Why a feature tile on a character's sheet can't start its action for that character now, or ''.
   * The tile names its character, so this reads the cost for them, not for the map's selection.
   * @param {JsonRecord} surface @param {JsonRecord} action @param {string} actorId
   */
  function panelFeatureReason(surface, action, actorId) {
    const gate = panelGateReason();
    if (gate) return gate;
    const answer = ownerOption(surface, action, actorId);
    if (!playerControlsActor(actorId)) return uncontrolledReason(answer);
    if (answer.granted === false) return 'Not available right now.';
    if (messageAction(action)) return wordsReason(surface, action, actorId);
    const cost = hintsRefuse(answer) ? panelActionCostReason(action, actorId) : '';
    if (cost) return cost;
    if (action.available === false && answer.available == null) return 'Not available right now.';
    return ownerReason(answer);
  }
  /**
   * Why a character's button that only offers words for the Game Master is off, or ''. Words run no
   * rules, so the owner's answer for using the control doesn't refuse them.
   * @param {JsonRecord} surface @param {JsonRecord} action @param {string} actorId
   */
  function wordsReason(surface, action, actorId) {
    const gate = panelGateReason();
    if (gate) return gate;
    const answer = ownerOption(surface, action, actorId);
    if (!playerControlsActor(actorId)) return uncontrolledReason(answer);
    if (answer.granted === false) return 'Not available right now.';
    return noGameMasterReason() || (hintsRefuse(answer) ? panelActionCostReason(action, actorId) : '');
  }
  /**
   * Ready a map action for one map body, as choosing it on the map would: that body acts and the
   * action waits for its target there.
   * @param {JsonRecord} surface @param {string | null} bodyId @param {string} actionId
   * @param {{ castChoice?: JsonRecord }} [extra]
   */
  function readyMapAction(surface, bodyId, actionId, extra = {}) {
    const view = (state.tacticalViews[surface.id] ||= {
      zoom: 1,
      scrollLeft: 0,
      scrollTop: 0,
      coverInfo: false,
      selectedGeometry: null,
      initialFocus: true,
    });
    Object.assign(tacticalSelection(surface), tacticalActorChoice(surface, bodyId));
    gamePanels().choose(surface.id, tacticalActorChoice(surface, bodyId));
    view.previewActionId = actionId;
    if (extra.castChoice) view.castChoice = extra.castChoice;
  }
  /**
   * Put a message action's words in the player's message box for the GM, without sending it.
   * @param {string} text
   */
  function sayToGm(text) {
    const input = /** @type {HTMLTextAreaElement | null} */ (document.getElementById('player-input'));
    const activity = selectedActivity();
    if (!input) {
      selectedStatus(activity, 'Open the play chat to tell the GM.', 'panels');
      return;
    }
    const current = input.value.replace(/\s+$/, '');
    input.value = current ? `${current} ${text}` : text;
    input.dispatchEvent(new Event('input', { bubbles: true }));
    if (input.disabled) {
      selectedStatus(
        activity,
        `“${text.trim()}” is waiting in the message box; finish it once Sylvia has replied.`,
        'panels',
      );
      return;
    }
    input.focus();
    input.setSelectionRange(input.value.length, input.value.length);
    selectedStatus(activity, 'Added to your message for the GM. Finish it and send when ready.', 'panels');
  }
  /**
   * @param {JsonRecord} surface @param {JsonRecord} action
   * @param {string | null} [partyActorId] @param {string | null} [pieceId]
   */
  function panelActionAvailable(surface, action, partyActorId = null, pieceId = null) {
    return !panelActionBlockedReason(surface, action, partyActorId, pieceId);
  }
  /**
   * Whether `reason` waits for choices on the character's own card, which this window's story can show.
   * @param {JsonRecord} surface @param {JsonRecord} action @param {string | null | undefined} actorId
   * @param {string | null | undefined} pieceId @param {string} reason
   */
  function waitsForChoices(surface, action, actorId, pieceId, reason) {
    if (!reason || !actorId || window.__sylviaPanelContext) return false;
    const check = state.panelActionChecks.get(panelActionCheckKey(surface, action, actorId, pieceId));
    return check?.opens === 'between_levels' && reason === panelPlayerReason(check.reason);
  }
  /**
   * What an equipment button says when the change it makes takes more than what the turn gives for
   * free, or ''. What it takes is the rules' own answer for this exact change; the words are the policy's.
   * @param {JsonRecord} surface @param {JsonRecord} action @param {string | null} [partyActorId]
   * @returns {string}
   */
  function paidChangeNote(surface, action, partyActorId = null) {
    const { paid_change_note: note, changes_resource: free } = surface.data?.equipment || {};
    const check = state.panelActionChecks.get(panelActionCheckKey(surface, action, partyActorId));
    if (!note || !free || check?.available !== true) return '';
    const taken = (check.cost?.spends || []).flatMap((/** @type {JsonRecord} */ entry) => entry.takes || []);
    const paid = taken.some((/** @type {JsonRecord} */ price) => price.resource !== free && price.amount > 0);
    return paid ? String(note) : '';
  }
  // A panel action button's state: off with its reason, or nothing. One off for want of a choice can
  // be pressed: it opens the card.
  /**
   * @param {JsonRecord} surface @param {JsonRecord} action
   * @param {string | null} [partyActorId] @param {string | null} [pieceId]
   */
  function panelActionState(surface, action, partyActorId = null, pieceId = null) {
    const reason = panelActionBlockedReason(surface, action, partyActorId, pieceId);
    if (!reason) return '';
    const off = waitsForChoices(surface, action, partyActorId, pieceId, reason) ? 'data-opens-choices' : 'disabled';
    return `${off} title="${escapeHtml(reason)}" aria-description="${escapeHtml(reason)}"`;
  }
  function panelIntentPending() {
    return (
      state.panelIntentPending?.campaignId === state.activeCampaignId &&
      state.panelIntentPending?.sessionId === state.activeSessionId
    );
  }
  // A delayed preview retains its captured binding only while its original context is valid.
  /** @param {JsonRecord} command @param {number} projectionRevision */
  function panelActionStillCurrent(command, projectionRevision) {
    if (command.campaign_id !== state.activeCampaignId || command.session_id !== state.activeSessionId) return false;
    const surface = state.panelProjection?.surfaces.find(
      (/** @type {JsonRecord} */ item) => item.id === command.surface_id,
    );
    const action = surface?.actions?.find((/** @type {JsonRecord} */ item) => item.id === command.panel_action_id);
    if (!action || action.available === false) return false;
    if (state.panelProjection.revision !== projectionRevision) return false;
    if (surface.renderer === 'piece_table' && Object.values(action.bindings || {}).includes('piece')) {
      return Boolean(window.SylviaPieceTable.selection(surface.data, action, command.selection?.piece));
    }
    if (['tactical_grid', 'coordinate_map'].includes(surface.renderer)) {
      if (command.selection?.map_revision !== surface.data.map_revision) return false;
      if (
        command.selection?.targets?.some(
          (/** @type {string} */ id) =>
            !surface.data.entities?.some((/** @type {JsonRecord} */ item) => item.id === id),
        )
      )
        return false;
      if (
        command.selection?.target &&
        !surface.data.entities?.some((/** @type {JsonRecord} */ item) => item.id === command.selection.target)
      )
        return false;
      return (
        !actionBindsActor(action) ||
        (tacticalControlsActor(surface, command.selection?.actor) &&
          surface.data.entities?.some((/** @type {JsonRecord} */ item) => item.id === command.selection?.actor))
      );
    }
    if (surface.renderer === 'network_graph') {
      if (command.selection?.graph_revision !== surface.data.graph_revision) return false;
      if (
        command.selection?.node &&
        !surface.data.nodes?.some((/** @type {JsonRecord} */ item) => item.id === command.selection.node)
      )
        return false;
      if (
        command.selection?.link &&
        !surface.data.links?.some((/** @type {JsonRecord} */ item) => item.id === command.selection.link)
      )
        return false;
      return !actionBindsActor(action) || networkControlsActor(command.selection?.actor);
    }
    if (!actionBindsActor(action)) return true;
    const actor = command.selection?.actor;
    return (
      playerControlsActor(actor) &&
      (surface.data?.participants?.some((/** @type {JsonRecord} */ item) => item.id === actor) ||
        Boolean(surface.data?.entities?.[actor]))
    );
  }
  /**
   * @param {JsonRecord} surface @param {JsonRecord} action
   * @param {string | null} [partyActorId] @param {string | null} [pieceId]
   */
  function panelActionSelection(surface, action, partyActorId = null, pieceId = null) {
    const selection = panelSelection(surface, action, partyActorId, pieceId);
    if (!selection && Object.keys(action.bindings || {}).length) return selection;
    const picked = controlPicks(surface, action, partyActorId, selection);
    return picked ? { ...selection, choices: picked.values } : selection;
  }
  // What the panel itself gives a control: its character, and what is selected on it.
  /**
   * @param {JsonRecord} surface @param {JsonRecord} action
   * @param {string | null} [partyActorId] @param {string | null} [pieceId]
   */
  function panelSelection(surface, action, partyActorId = null, pieceId = null) {
    if (surface.renderer === 'piece_table') return window.SylviaPieceTable.selection(surface.data, action, pieceId);
    if (['party', 'unit_list'].includes(surface.renderer) && partyActorId) return { actor: partyActorId };
    if (['tactical_grid', 'coordinate_map'].includes(surface.renderer)) return tacticalActionSelection(surface, action);
    if (surface.renderer === 'network_graph') return networkActionSelection(surface, action);
    if (surface.renderer === 'inventory' && partyActorId)
      return inventoryEquipmentSelection(surface, action, partyActorId);
    return null;
  }
  /**
   * @param {JsonRecord} surface @param {JsonRecord} action
   * @param {string | null} [partyActorId] @param {string | null} [pieceId]
   */
  function panelActionCheckKey(surface, action, partyActorId = null, pieceId = null) {
    return selectionCheckKey(surface, action, panelActionSelection(surface, action, partyActorId, pieceId));
  }
  /** @param {JsonRecord} surface @param {JsonRecord} action @param {JsonRecord | null} selection */
  function selectionCheckKey(surface, action, selection) {
    return JSON.stringify([
      state.activeCampaignId,
      state.activeSessionId,
      state.panelProjection?.revision,
      surface.id,
      action.id,
      selection,
      ...(queuedAhead().length ? [liveQueue().sequence_id, liveQueue().version] : []),
    ]);
  }
  // A Character panel spell card's selection: the map's own, with the card's character, spell and slot.
  // Null while there is something still to pick.
  /**
   * @param {JsonRecord} map @param {JsonRecord} action @param {string | null | undefined} bodyId
   * @param {{ spell?: string, slot?: string } | null} choice
   */
  function spellCardSelection(map, action, bodyId, choice) {
    const selection = tacticalActionSelection(map, action);
    if (!selection) return null;
    const sources = Object.values(action.bindings || {});
    if (
      sources.some((key) => ['targets', 'aim_point', 'orientation'].includes(key)) &&
      (selection.actor !== bodyId || selection.spell !== choice?.spell)
    )
      return null;
    if (sources.includes('actor')) selection.actor = bodyId || null;
    if (choice?.spell && sources.includes('spell')) selection.spell = choice.spell;
    if (choice?.slot && sources.includes('slot')) selection.slot = choice.slot;
    // What the spell asks is picked after its card readies it, beside the button that casts it.
    const picked = controlPicks(map, action, bodyId && tacticalActorId(map, bodyId), selection);
    if (picked?.reason) return null;
    return picked ? { ...selection, choices: picked.values } : selection;
  }
  /**
   * @param {JsonRecord} action @param {JsonRecord | null} selection
   */
  function spellSelectionReady(action, selection) {
    return (
      selection &&
      Object.values(action.bindings || {}).every(
        (key) => key === 'path' || (selection[key] != null && (key !== 'targets' || selection.targets.length)),
      )
    );
  }
  /**
   * Why a spell card is off for a character by the panels' own hints: whose turn it is, what the
   * turn and the queue have spent, and the slots left. '' when they leave room.
   * @param {JsonRecord} map @param {JsonRecord} action @param {string} bodyId
   * @param {{ spell?: string, slot?: string } | null} choice
   */
  function spellHintReason(map, action, bodyId, choice) {
    const actorRef = tacticalActorId(map, bodyId);
    const entity = projectedActorEntity(actorRef);
    const encounter = state.panelProjection?.surfaces?.find(
      (/** @type {JsonRecord} */ item) => item.renderer === 'encounter',
    )?.data;
    const combat = encounter?.combat;
    const nameOf = (/** @type {string} */ id) => creatureName(id) || 'this character';
    if (combat?.encounter_active) {
      const current = combat.current_actor || combat.active_actor;
      if (current && current !== actorRef) return `Waiting for ${nameOf(actorRef)}’s turn.`;
      if (
        combat.turn_active &&
        combat.active_actor === actorRef &&
        combat.action_available === false &&
        entity.bonus_action_available === false
      )
        return `${nameOf(actorRef)} has no action or bonus action left this turn.`;
    }
    const slot = choice?.slot;
    if (slot && Number.isInteger(entity.resources?.[slot]) && entity.resources[slot] <= 0)
      return `No ${panelIdentifierLabel(slot).toLowerCase()} left.`;
    return queuedSpendReason([bodyId, actorRef], action, { spell: choice?.spell, slot }, entity);
  }
  /**
   * Why a Character panel spell card can't ready its spell now, or ''. The card readies the spell
   * for its own character, so it is judged for that character, not the map's acting selection.
   * @param {JsonRecord} map @param {JsonRecord} action @param {string | null | undefined} bodyId
   * @param {{ spell?: string, slot?: string } | null} choice
   */
  function spellCardBlockedReason(map, action, bodyId, choice) {
    const gate = panelGateReason();
    if (gate) return gate;
    const actorRef = bodyId ? tacticalActorId(map, bodyId) : null;
    const answer = ownerOption(map, action, actorRef);
    if (answer.granted === false) return 'Not available right now.';
    if (action.available === false && answer.available == null) return momentReason() || 'Not available right now.';
    if (!bodyId) return 'This character isn’t on the map.';
    if (!tacticalControlsActor(map, bodyId)) return uncontrolledReason(answer);
    const own = spellCast(answer, choice) || answer;
    const hint = hintsRefuse(answer) && !queueAnswered(own) ? spellHintReason(map, action, bodyId, choice) : '';
    const refused = hint || ownerReason(own);
    if (refused) return refused;
    if (action.checks_required) {
      const selection = spellCardSelection(map, action, bodyId, choice);
      const check = spellSelectionReady(action, selection)
        ? state.panelActionChecks.get(selectionCheckKey(map, action, selection))
        : null;
      if (check && !check.pending && check.available === false && check.reason !== SELECTIONS_REASON)
        return panelPlayerReason(check.reason) || 'Sylvia’s rules don’t allow this spell now.';
    }
    return '';
  }
  // The owner's answer for one spell and slot of a map's cast, if it gave one.
  /** @param {JsonRecord} answer @param {{ spell?: string, slot?: string } | null | undefined} choice */
  function spellCast(answer, choice) {
    return answer.casts?.find(
      (/** @type {JsonRecord} */ cast) => cast.spell === choice?.spell && cast.slot === choice?.slot,
    );
  }
  /**
   * The slot a spell is readied with: its lowest listed slot it can be cast with now, or its lowest.
   * @param {JsonRecord} map @param {JsonRecord} action @param {string | null | undefined} bodyId
   * @param {JsonRecord} choice
   */
  function readySlot(map, action, bodyId, choice) {
    const slots = Array.isArray(choice?.slots) ? choice.slots : [];
    const actorRef = bodyId ? tacticalActorId(map, bodyId) : null;
    const answer = ownerOption(map, action, actorRef);
    const counts = (hintsRefuse(answer) && projectedActorEntity(actorRef).resources) || {};
    return (
      slots.find(
        (/** @type {string} */ slot) =>
          counts[slot] !== 0 && spellCast(answer, { spell: choice.spell, slot })?.available !== false,
      ) || slots[0]
    );
  }
  // A short status line about the panels, such as why a control is off.
  /** @param {string} text */
  function panelStatus(text) {
    if (text) selectedStatus(selectedActivity(), text, 'panels');
  }
  // A spell's level from the slot it is readied with: a cantrip, or the number its slot family ends
  // with ("spell_slot_2" is level 2); any other slot reads as its own name.
  /** @param {string | undefined} slot */
  function spellLevelLabel(slot) {
    if (!slot) return '';
    if (/^cantrips?$/i.test(slot)) return 'Cantrip';
    const number = /_(\d+)$/.exec(slot);
    return number ? `Level ${Number(number[1])}` : panelIdentifierLabel(slot);
  }
  /**
   * One spell card, the same in the Character panel and on the Combat map: the spell's full name
   * (never cut short), its level and school, and how many of the slots it spends are left. A card
   * that can't be readied now is marked off and says why, unless the list says it once.
   * @param {{ attributes: string, icon: string, label: string, level: string, school: string,
   *   left: number | null, reason: string, summary?: string, sharedReason?: string, compact?: boolean, active?: boolean }} card
   */
  function spellCardMarkup(card) {
    const subline = [card.level, card.school].filter(Boolean).join(' · ');
    const left = Number.isInteger(card.left)
      ? `<span class="grim-spell-cost" aria-label="${escapeHtml(`${card.left} left`)}">` +
        (card.compact
          ? ''
          : `<span class="grim-crystals">${'<i class="on"></i>'.repeat(Math.max(0, Math.min(Number(card.left), 6)))}</span>`) +
        `<small>${escapeHtml(card.left)} left</small></span>`
      : '<span class="grim-spell-cost"></span>';
    return (
      `<button type="button" class="grim-spell${card.compact ? ' grim-spell-compact' : ''}${card.active ? ' active' : ''}${card.reason ? ' is-off' : ''}" ` +
      `${card.attributes} ` +
      (card.reason
        ? `aria-disabled="true" title="${escapeHtml(card.reason)}" aria-description="${escapeHtml(card.reason)}" `
        : '') +
      `>${card.icon}` +
      `<span class="grim-spell-main"><b>${escapeHtml(card.label)}</b>${subline ? `<small>${escapeHtml(subline)}</small>` : ''}` +
      (card.summary ? `<small class="grim-spell-summary">${escapeHtml(card.summary)}</small>` : '') +
      `<small class="grim-spell-why" data-grimoire-why ${card.reason && card.reason !== card.sharedReason ? '' : 'hidden'}>${escapeHtml(card.reason)}</small></span>` +
      `${left}</button>`
    );
  }
  // The owner's answer when the selections, not the rules, are what is missing.
  const SELECTIONS_REASON = 'Choose the required action selections';
  // A spell card that can't be used looks off and says why, on the card and to assistive technology.
  /** @param {PanelElement} card @param {string} reason */
  function markSpellCard(card, reason) {
    card.classList.toggle('is-off', Boolean(reason));
    if (reason) card.setAttribute('aria-disabled', 'true');
    else card.removeAttribute('aria-disabled');
    card.title = reason;
    card.setAttribute('aria-description', reason);
    const why = card.querySelector('[data-grimoire-why]');
    if (why) {
      why.textContent = reason;
      // A reason every card shares is said once, above the list.
      const shared = /** @type {HTMLElement | null} */ (card.closest('[data-grimoire-shared-why]'))?.dataset
        .grimoireSharedWhy;
      /** @type {HTMLElement} */ (why).hidden = !reason || reason === shared;
    }
  }
  // The reason the map strip shows beside an off Queue or Commit. While the action's check is on its
  // way the preview card says so, and the strip waits for the answer rather than add a line meanwhile.
  /** @param {JsonRecord} surface @param {JsonRecord} action */
  function stripReason(surface, action) {
    const reason = panelActionBlockedReason(surface, action);
    const check = state.panelActionChecks.get(panelActionCheckKey(surface, action));
    return (!check || check.pending) && /^Checking/.test(reason) ? '' : reason;
  }
  // The map strip says why its Queue or Commit is off beside it, also when a check answers after the draw.
  /** @param {Element} strip @param {string} reason */
  function showStripReason(strip, reason) {
    const text = strip.querySelector(':scope > span');
    let why = strip.querySelector('.map-commit-reason');
    const detail = text?.querySelector('small:not(.map-commit-reason)')?.textContent || '';
    if (!text || !reason || reason === detail) {
      why?.remove();
      return;
    }
    if (!why) {
      why = document.createElement('small');
      why.className = 'map-commit-reason';
      text.append(why);
    }
    why.textContent = reason;
  }
  // Turns a control's button off with its reason, or on. One that `opens` the character's card of
  // choices can still be pressed. A feature button says why in words on the button itself; true when
  // this one did.
  /** @param {PanelElement} button @param {string} reason @param {boolean} opens */
  function showActionReason(button, reason, opens) {
    /** @type {any} */ (button).disabled = Boolean(reason) && !opens;
    if (opens) button.dataset.opensChoices = '';
    else delete button.dataset.opensChoices;
    button.title = reason;
    button.setAttribute('aria-description', reason);
    const why = button.querySelector?.('[data-action-why]');
    if (!why) return false;
    why.textContent = reason || why.dataset.actionWhy || '';
    button.classList.toggle('is-off', Boolean(reason));
    return true;
  }
  // How long typing in a pick rests before the owner is asked about it.
  const TYPING_PAUSE_MS = 300;

  /**
   * Puts what each control asks the player to pick beside its button, wherever a panel draws it.
   * @param {JsonRecord | null} projection @param {PanelElement} container
   */
  function placeControlPicks(projection, container) {
    container.querySelectorAll('[data-panel-action-id]').forEach((button) => {
      const { panelActionId, panelActorId, panelPieceId } = button.dataset;
      const surface = projection?.surfaces.find(
        (/** @type {JsonRecord} */ item) => item.id === button.closest('[data-panel-id]')?.dataset.panelId,
      );
      const action = surface?.actions?.find((/** @type {JsonRecord} */ item) => item.id === panelActionId);
      if (!action) return;
      const asked = () =>
        controlPicks(surface, action, panelActorId, panelSelection(surface, action, panelActorId, panelPieceId));
      const control = asked();
      const rows = control ? pickRowsMarkup(control.picks, control.id) : '';
      if (!rows) return;
      const holder = document.createElement('div');
      holder.className = 'control-with-picks';
      button.replaceWith(holder);
      holder.append(button);
      holder.insertAdjacentHTML('beforeend', rows);
      holder.querySelectorAll('[data-control-pick]').forEach((element) => {
        const field = /** @type {any} */ (element);
        const [, input] = JSON.parse(field.dataset.controlPick);
        /** @type {ReturnType<typeof setTimeout> | undefined} */
        let typing;
        field.addEventListener('input', () => {
          const now = asked();
          if (now) keepPick(now, input, field.value);
          const reason = panelActionBlockedReason(surface, action, panelActorId, panelPieceId);
          showActionReason(button, reason, waitsForChoices(surface, action, panelActorId, panelPieceId, reason));
          // The button waits for the answer on what is typed, so it is asked without leaving the field.
          clearTimeout(typing);
          if (field.tagName !== 'SELECT')
            typing = setTimeout(() => void refreshPanelActionChecks(projection, container), TYPING_PAUSE_MS);
        });
        // Another input can follow a list's value, so its rows are drawn again; the rest are only checked.
        field.addEventListener('change', () => {
          if (field.tagName === 'SELECT') renderRulesetPanelProjection(projection);
          else void refreshPanelActionChecks(projection, container);
        });
      });
    });
  }
  /** @param {JsonRecord | null} projection @param {PanelElement} container */
  async function refreshPanelActionChecks(projection, container) {
    if (!projection || !state.bridge?.player_action_availability || selectedSessionIsWorking()) return;
    const sessionId = state.activeSessionId;
    // Buttons without a checked or previewed action drop out.
    const currentButtons = () =>
      /** @type {ActionButton[]} */ (
        Array.from(container.querySelectorAll('[data-panel-action-id]'))
          .map((button) => {
            const surface = projection.surfaces.find(
              (/** @type {JsonRecord} */ item) => item.id === button.closest('[data-panel-id]')?.dataset.panelId,
            );
            const action = surface?.actions?.find(
              (/** @type {JsonRecord} */ item) => item.id === button.dataset.panelActionId,
            );
            if (!action || (!action.checks_required && !action.map_preview_enabled)) return null;
            return {
              button,
              surface,
              action,
              actor: button.dataset.panelActorId,
              piece: button.dataset.panelPieceId,
              key: panelActionCheckKey(surface, action, button.dataset.panelActorId, button.dataset.panelPieceId),
            };
          })
          .filter(Boolean)
      );
    const apply = () =>
      currentButtons().forEach(({ button, surface, action, actor, piece, key }) => {
        const reason = panelActionBlockedReason(surface, action, actor, piece);
        if (showActionReason(button, reason, waitsForChoices(surface, action, actor, piece, reason))) return;
        const paid = button.querySelector?.('[data-paid-change]');
        if (paid) paid.textContent = paidChangeNote(surface, action, actor);
        const strip = button.closest('.map-commit-strip');
        if (strip) showStripReason(strip, stripReason(surface, action));
        // Show only a current owner-derived price; keep native no-confirmation policy unchanged.
        if (surface.renderer === 'unit_list' && actionBindsActor(action)) {
          const baseLabel = button.dataset.priceBaseLabel || button.textContent;
          button.dataset.priceBaseLabel = baseLabel;
          const check = state.panelActionChecks.get(key);
          const prices = (check?.preview?.summary || []).filter(
            (/** @type {JsonRecord} */ row) =>
              row.label === 'AP cost' && typeof row.value === 'number' && Number.isFinite(row.value),
          );
          button.textContent =
            check?.available === true && prices.length === 1
              ? baseLabel.replace(/\s*·\s*\d+(?:\.\d+)?\s+AP$/, '') + ` · ${prices[0].value} AP`
              : baseLabel;
        }
      });
    // Spell cards are checked for their own character, against the map's current target.
    const currentCards = () =>
      /** @type {SpellCardCheck[]} */ (
        Array.from(container.querySelectorAll('[data-grimoire-cast]'))
          .map((card) => {
            const surface = projection.surfaces.find(
              (/** @type {JsonRecord} */ item) => item.id === card.dataset.grimoireMap,
            );
            const action = surface?.actions?.find(
              (/** @type {JsonRecord} */ item) => item.id === card.dataset.grimoireCast,
            );
            if (!surface || !action) return null;
            const selection = spellCardSelection(surface, action, card.dataset.grimoireActor, {
              spell: card.dataset.grimoireSpell,
              slot: card.dataset.grimoireSlot,
            });
            return { card, surface, action, selection, key: selectionCheckKey(surface, action, selection) };
          })
          .filter(Boolean)
      );
    const applyCards = () =>
      currentCards().forEach(({ card, surface, action }) => {
        const reason = spellCardBlockedReason(surface, action, card.dataset.grimoireActor, {
          spell: card.dataset.grimoireSpell,
          slot: card.dataset.grimoireSlot,
        });
        markSpellCard(card, reason);
      });
    const applyAll = () => {
      // Read first: some browsers let go of a button that is switched off.
      const keyboardOn = document.activeElement;
      apply();
      placeAnsweredActions(container, projection, keyboardOn);
      applyCards();
    };
    const cardRequests = currentCards().filter(
      ({ action, selection }) => action.checks_required && spellSelectionReady(action, selection) && !panelGateReason(),
    );
    /** @type {{ key: string, surface: JsonRecord, action: JsonRecord, selection: JsonRecord | null }[]} */
    const pending = [];
    for (const item of [
      ...currentButtons().map((entry) => ({
        key: entry.key,
        surface: entry.surface,
        action: entry.action,
        selection: panelActionSelection(entry.surface, entry.action, entry.actor, entry.piece),
      })),
      ...cardRequests,
    ]) {
      if (!state.panelActionChecks.has(item.key) && !pending.some((entry) => entry.key === item.key))
        pending.push(item);
    }
    // Once queued steps have run, the queue is at a later revision than the panels drawn here. The
    // next panel read is on its way and asks then; a check at this revision would be refused.
    const queue = state.actionSequence;
    const behind = queue?.campaign_id === projection.campaign_id && queue.expected_revision > projection.revision;
    if (!pending.length || behind) {
      applyAll();
      return;
    }
    /** @type {Map<string, JsonRecord>} */
    const pendingEntries = new Map();
    pending.forEach(({ key }) => {
      const entry = { available: false, pending: true, reason: 'Checking action availability…' };
      pendingEntries.set(key, entry);
      state.panelActionChecks.set(key, entry);
    });
    const projectionIsCurrent = () =>
      state.activeSessionId === sessionId &&
      state.activeCampaignId === projection.campaign_id &&
      state.panelProjection?.campaign_id === projection.campaign_id &&
      state.panelProjection?.revision === projection.revision;
    const releasePending = () =>
      pendingEntries.forEach((entry, key) => {
        if (state.panelActionChecks.get(key) === entry) state.panelActionChecks.delete(key);
      });
    applyAll();
    try {
      const response = await state.bridge.player_action_availability({
        campaign_id: projection.campaign_id,
        expected_revision: projection.revision,
        requests: pending.map(({ surface, action, selection }) => ({
          source: { kind: 'panel', surface_id: surface.id, action_id: action.id },
          selection,
        })),
        ...(queuedAhead().length ? { queued: queuedAhead() } : {}),
      });
      if (!projectionIsCurrent()) {
        releasePending();
        return;
      }
      if (
        response.campaign_id !== projection.campaign_id ||
        response.revision !== projection.revision ||
        !Array.isArray(response.results) ||
        response.results.length !== pending.length
      ) {
        throw new Error('Action availability changed; refresh the campaign.');
      }
      pending.forEach(({ key }, index) => {
        if (state.panelActionChecks.get(key) !== pendingEntries.get(key)) return;
        state.panelActionChecks.set(key, {
          available: response.results[index].available === true,
          reason: typeof response.results[index].reason === 'string' ? response.results[index].reason : '',
          opens: response.results[index].opens || null,
          preview: response.results[index].preview || null,
          map_preview: response.results[index].map_preview || null,
          cost: response.results[index].cost || null,
        });
      });
    } catch {
      if (!projectionIsCurrent()) {
        releasePending();
        return;
      }
      pending.forEach(({ key }) => {
        if (state.panelActionChecks.get(key) === pendingEntries.get(key)) {
          state.panelActionChecks.set(key, {
            available: false,
            failed: true,
            reason: 'Could not check this action. Refresh the campaign to try again.',
          });
        }
      });
    }
    applyAll();
    projection.surfaces
      .filter((/** @type {JsonRecord} */ surface) => ['tactical_grid', 'coordinate_map'].includes(surface.renderer))
      .forEach((/** @type {JsonRecord} */ surface) => {
        const panel = container.querySelector(`[data-panel-id="${CSS.escape(surface.id)}"]`);
        if (panel) updateTacticalPreviewDisplay(panel, surface);
      });
    projection.surfaces
      .filter((/** @type {JsonRecord} */ surface) => surface.renderer === 'network_graph')
      .forEach((/** @type {JsonRecord} */ surface) => {
        const panel = container.querySelector(`[data-panel-id="${CSS.escape(surface.id)}"]`);
        const preview = panel?.querySelector('[data-network-access-preview]');
        if (preview) preview.innerHTML = networkAccessPreview(surface);
      });
  }
  // Humanize identifier-only fallbacks; authored labels and ordinary names stay verbatim.
  /** @param {unknown} value */
  function panelPlayerReason(value) {
    const reason = String(value || '');
    if (reason.startsWith('Required Ruleset decision:')) {
      return 'Paused for a rules decision. Resolve it before continuing.';
    }
    if (/^Campaign changed outside this sequence\.?$/.test(reason))
      return 'The campaign changed after you queued this.';
    // The owner refuses with these when the Ruleset doesn't offer the action at this point in play.
    if (/^Panel (?:action|mechanic) is unavailable\.?$/.test(reason)) {
      return 'This action isn’t available at this point in play.';
    }
    // A choice outside the action's own declared limits (a target beyond its reach) is refused in
    // schema words. The page hasn't measured which limit it broke, so the words don't name one.
    if (/^Tool parameters do not match the exposed operation schema\.?$/.test(reason)) {
      return 'This action can’t be used on that target from where you are.';
    }
    // A Ruleset refusal can end with a hint for the GM model naming the input to fix.
    return reason
      .replace(/\s*Check input '[^']*'\.?\s*$/, '')
      .replace(/\bactor\b/gi, (word) => (word[0] === 'A' ? 'Character' : 'character'));
  }
  // Display an upper-case engine value such as SEMI_AUTO as words; authored names keep their text.
  /** @param {unknown} value */
  function displayIdentifier(value) {
    const text = String(value ?? '');
    return /^[A-Z0-9]+(?:[_-][A-Z0-9]+)*$/.test(text)
      ? text
          .toLowerCase()
          .replace(/[_-]/g, ' ')
          .replace(/\b\w/g, (letter) => letter.toUpperCase())
      : panelIdentifierLabel(text);
  }
  /** @param {unknown} value */
  function panelIdentifierLabel(value) {
    const text = String(value ?? '');
    return /^[a-z0-9]+(?:[_-][a-z0-9]+)+$/.test(text)
      ? text.replace(/[_-]/g, ' ').replace(/\b\w/g, (letter) => letter.toUpperCase())
      : text;
  }
  // Present only the selected actor's saved values; selection never runs mechanics.
  /** @param {JsonRecord} surface @param {JsonRecord} selection */
  function selectedMapActorMarkup(surface, selection) {
    const actorId = tacticalActorId(surface, selection.actor);
    const body = surface.data.entities.find((/** @type {JsonRecord} */ item) => item.id === selection.actor);
    if (!body)
      return (
        `<div class="map-turn-strip panel-empty"><span>${escapeHtml(
          noActorReason(true).startsWith('Choose')
            ? 'Choose an acting character on the map. Inspect characters in Party.'
            : noActorReason(true),
        )}</span>` +
        mapTurnLabelMarkup() +
        '<!--map-turn-end--></div>'
      );
    const source = state.panelProjection?.surfaces.find(
      (/** @type {JsonRecord} */ item) =>
        ['party', 'unit_list'].includes(item.renderer) && item.data?.entities?.[actorId],
    );
    const entity = source?.data.entities[actorId] || {};
    const actingName = bodyName(body);
    return (
      `<div class="map-turn-strip" data-selected-actor="${escapeHtml(actorId)}">${actorTokenMarkup(actorId, actingName)}` +
      // Only the creature whose turn it is acts; on anyone else's turn the selection is just a selection.
      `<strong>${mapTurnHolder() && mapTurnHolder()?.id !== actorId ? 'Selected' : 'Acting'}: ${escapeHtml(actingName)}</strong>` +
      personalResourceMarkup(entity) +
      actionReadinessMarkup(entity, actorId) +
      mapTurnLabelMarkup() +
      '<!--map-turn-end--></div>'
    );
  }
  // Labels reflect admitted actions and the selected saved loadout, never prototype mechanics.
  /** @param {JsonRecord} surface @param {JsonRecord} action */
  function mapActionLabel(surface, action) {
    const selection = tacticalSelection(surface);
    const actorId = tacticalActorId(surface, selection.actor);
    const entity = state.panelProjection?.surfaces.find(
      (/** @type {JsonRecord} */ item) =>
        ['party', 'unit_list'].includes(item.renderer) && item.data?.entities?.[actorId],
    )?.data.entities[actorId];
    if (['fire', 'burst', 'full-auto'].includes(action.id) && entity?.weapon?.id) {
      return `${action.label || action.id} · ${panelIdentifierLabel(entity.weapon.id)}`;
    }
    const set = entity?.weapon_sets?.[entity.weapon_sets.active_set];
    if (
      action.id.startsWith('attack-') &&
      set?.main_hand &&
      ((action.params?.attack_mode === 'ranged' && entity.weapon_sets.active_set === 'ranged') ||
        (action.params?.attack_mode === 'melee' && entity.weapon_sets.active_set !== 'ranged'))
    ) {
      // The weapon in hand names the attack; the ability stays beside it when the mode has two.
      const weapon = capitalized(panelIdentifierLabel(set.main_hand));
      const ability = /\((Str|Dex)\)/.exec(action.label || '')?.[1];
      return ability ? `${weapon} (${ability})` : weapon;
    }
    return action.id === 'end-turn' ? 'End turn' : action.label || action.id;
  }
  // What the commit strip offers to run: the chosen spell by name, or the map bar's attack or move.
  /** @param {JsonRecord} surface @param {JsonRecord} action */
  function mapCommitLabel(surface, action) {
    if (castTemplate(action)) {
      const choice = tacticalCastChoice(surface);
      const listed = tacticalCastChoices(surface, tacticalSelection(surface).actor).find(
        (/** @type {JsonRecord} */ item) => item.spell === choice?.spell,
      );
      if (listed?.label) return `Cast ${listed.label}`;
    }
    return mapActionLabel(surface, action);
  }
  // The radius of the circle a creature controls on the map, or 0 when its rules declare none.
  /** @param {JsonRecord | undefined} entity @returns {number} */
  function mapCircle(entity) {
    const { occupied_space: space, footprint } = entity || {};
    const drawn = footprint?.kind === 'circle' ? footprint.radius : 0;
    if (space?.status !== 'declared') return drawn;
    return Math.max(space.diameter / 2, drawn, ...(footprint?.half_extents || []));
  }
  /**
   * How far `point` is from a creature that stands at `from`, with a height between them, to a tenth. A move goes
   * with its middle; anything else is measured from the edge of its circle.
   * @param {JsonRecord | undefined} entity @param {number[]} from @param {number[]} point @param {boolean} moving
   * @returns {number}
   */
  function mapSpan(entity, from, point, moving) {
    const across = Math.hypot(point[0] - from[0], point[1] - from[1]) - (moving ? 0 : mapCircle(entity));
    const up = (point[2] || 0) - (from[2] || 0);
    const climbed = moving ? up : Math.max(0, -up, up - (entity?.height || 0));
    return Math.round(Math.hypot(Math.max(0, across), climbed) * 10) / 10;
  }
  /**
   * How far apart two creatures on the map are, from the edge of one circle to the edge of the other's and with a
   * height between them, to a tenth. Null when their rules declare no circles.
   * @param {JsonRecord | undefined} one @param {JsonRecord | undefined} other @returns {number | null}
   */
  function mapGap(one, other) {
    if (one?.occupied_space?.status !== 'declared' || other?.occupied_space?.status !== 'declared') return null;
    const [a, b] = [one.position, other.position];
    const across = Math.hypot(a[0] - b[0], a[1] - b[1]) - mapCircle(one) - mapCircle(other);
    const up = Math.max(a[2] - b[2] - (other.height || 0), b[2] - a[2] - (one.height || 0));
    const gap = Math.hypot(Math.max(0, across), Math.max(0, up || 0));
    return Math.round(gap * 10) / 10;
  }
  /**
   * How far the commit strip's line says it is to what is chosen, for whatever stands beside it to leave out.
   * Null when the line gives no distance.
   * @param {JsonRecord} surface @param {JsonRecord} action @returns {string | null}
   */
  function mapSaidDistance(surface, action) {
    const { actor: actorId, target: targetId, aim_point: point } = panelActionSelection(surface, action) || {};
    const body = (/** @type {string} */ id) =>
      surface.data.entities.find((/** @type {JsonRecord} */ item) => item.id === id);
    const actor = body(actorId);
    const aims = Object.values(action.bindings || {}).includes('aim_point');
    const said = targetId
      ? targetId === actorId
        ? null
        : mapGap(actor, body(targetId))
      : aims && Array.isArray(point) && Array.isArray(actor?.position)
        ? mapSpan(actor, actor.position, point, /^move-|^move$/.test(action.id))
        : null;
    return said === null ? null : `${said}${surface.data.map?.grid?.unit === 'ft' ? ' ft' : ''}`;
  }
  // The commit strip's line under the action: the target by name, or how far a move goes.
  /** @param {JsonRecord} surface @param {JsonRecord} action */
  function mapCommitDetail(surface, action) {
    const selection = tacticalSelection(surface);
    const named = (/** @type {string} */ id) => {
      const entity = surface.data.entities.find((/** @type {JsonRecord} */ item) => item.id === id);
      return bodyName(entity) || panelIdentifierLabel(id);
    };
    if (!selection.actor) return noActorReason(true);
    if (Object.values(action.bindings || {}).includes('targets') && selection.targets?.length)
      return `${selection.targets.length} selected`;
    const guidance = tacticalSelectionGuidance(surface, action);
    if (guidance) return guidance;
    const said = mapSaidDistance(surface, action);
    if (selection.target) {
      const away = said && Number.parseFloat(said) ? `${said} from` : 'beside';
      return `Target: ${named(selection.target)}${said === null ? '' : `, ${away} ${named(selection.actor)}`}`;
    }
    if (said !== null)
      return `${/^move-|^move$/.test(action.id) ? 'Moves' : 'Aimed'} ${said} from ${named(selection.actor)}`;
    return 'Review the preview before committing.';
  }
  /** @param {string} text */
  function capitalized(text) {
    return text ? text.charAt(0).toUpperCase() + text.slice(1) : text;
  }
  // What the last Queue press added, in the panel where the player pressed it, while the queue
  // still holds steps that haven't run, with a way to the queue wherever it sits.
  /** @param {string} surfaceId */
  function queueNoteMarkup(surfaceId) {
    const note = state.queueNote;
    const waiting = (state.actionSequence?.steps || []).filter(
      (/** @type {JsonRecord} */ step) => step.status === 'pending',
    ).length;
    if (
      !note ||
      note.sessionId !== state.activeSessionId ||
      note.surfaceId !== surfaceId ||
      !waiting ||
      window.__sylviaPanelContext
    )
      return '';
    return (
      `<div class="map-queue-note" role="status"><span>${escapeHtml(note.text)} · ${waiting} waiting in the queue.</span>` +
      `<button type="button" class="btn btn-secondary btn-sm" data-show-queue>Show queue</button></div>`
    );
  }
  // A key-value status surface the layout hides stays readable as compact map-bar chips.
  function mapStatusMarkup() {
    const hidden = gamePanels().snapshot?.()?.hidden || [];
    const rows = (state.panelProjection?.surfaces || [])
      .filter(
        (/** @type {JsonRecord} */ surface) =>
          surface.renderer === 'key_value' &&
          hidden.includes(surface.id) &&
          surface.data &&
          typeof surface.data === 'object' &&
          !Array.isArray(surface.data),
      )
      .flatMap((/** @type {JsonRecord} */ surface) => Object.entries(surface.data))
      .filter((/** @type {[string, unknown]} */ [, value]) => ['string', 'number', 'boolean'].includes(typeof value))
      .slice(0, 6);
    return rows.length
      ? `<div class="map-status-chips" role="group" aria-label="Status">${rows
          .map(
            (/** @type {[string, unknown]} */ [label, value]) =>
              `<span class="panel-tag"><small>${escapeHtml(label)}</small> ${escapeHtml(panelIdentifierLabel(String(value).toLowerCase()))}</span>`,
          )
          .join('')}</div>`
      : '';
  }
  // Group a declared map action by what it binds; this is ruleset-neutral presentation only.
  /** @param {JsonRecord} action */
  function mapActionGroup(action) {
    const bindings = action.bindings || {};
    const keys = Object.keys(bindings),
      values = Object.values(bindings);
    if (values.includes('device')) return 'devices';
    if (values.includes('zone')) return 'area';
    if (keys.includes('destination') || values.includes('destination')) return 'move';
    if (values.includes('target') || values.includes('aim_point')) return 'target';
    return 'self';
  }
  /** @param {JsonRecord} surface */
  function mapActionPalette(surface) {
    const selected = tacticalPreviewState(surface, state.tacticalViews[surface.id] || {});
    const actor = tacticalSelection(surface).actor;
    const entity = actor ? projectedActorEntity(tacticalActorId(surface, actor)) : {};
    const switchQueued = actor ? queuedStepsFor([actor, tacticalActorId(surface, actor)]).some(queuedSetSwitch) : false;
    const single = (/** @type {JsonRecord} */ action) => {
      // A choice the acting creature has no means for is off, and says why.
      const answer = ownerOption(surface, action, actor ? tacticalActorId(surface, actor) : null);
      const means = actor && hintsRefuse(answer) ? mapActionMeansReason(action, entity, switchQueued) : '';
      // One that can't be used now looks off and says why, and can still be picked to look at.
      const mine = !actionBindsActor(action) || !actor || tacticalControlsActor(surface, actor);
      const off = means ? '' : (mine ? '' : otherTurnReason()) || ownerReason(answer) || momentReason();
      const label = mapActionLabel(surface, action);
      return (
        `<button type="button" class="map-action-choice${action.id === selected.action?.id ? ' active' : ''}${off ? ' is-off' : ''}" ` +
        `data-tactical-action="${escapeHtml(action.id)}" aria-pressed="${action.id === selected.action?.id}" ` +
        `title="${escapeHtml(means || off ? `${label}: ${means || off}` : label)}"` +
        (means ? ' disabled' : '') +
        (means || off ? ` aria-description="${escapeHtml(means || off)}"` : '') +
        `>${suiteIcon(suiteActionIcon(action))}<span class="map-action-name" aria-hidden="true">${escapeHtml(label)}</span>` +
        `<span class="visually-hidden">${escapeHtml(label)}</span></button>`
      );
    };
    // A message action (Hide) puts its words in the message box for the GM rather than running rules.
    const sayButton = (/** @type {JsonRecord} */ action) => {
      const reason = panelActionBlockedReason(surface, action);
      const label = `${action.label || action.id}: tell the GM`;
      return (
        `<button type="button" class="map-action-choice map-action-say" data-say-action="${escapeHtml(action.id)}" ` +
        `data-say-surface="${escapeHtml(surface.id)}" title="${escapeHtml(reason || label)}" ` +
        (reason ? `disabled aria-description="${escapeHtml(reason)}" ` : '') +
        `>${suiteIcon(suiteActionIcon(action))}<span class="map-action-name" aria-hidden="true">${escapeHtml(action.label || action.id)}</span>` +
        `<span class="visually-hidden">${escapeHtml(label)}</span></button>`
      );
    };
    const sayActions = (surface.actions || []).filter(
      (/** @type {JsonRecord} */ action) => messageAction(action) && controlOffered(surface, action),
    );
    const groups = [
      ['self', 'Self'],
      ['move', 'Move'],
      ['target', 'Target'],
      ['area', 'Area'],
      ['devices', 'Devices'],
    ]
      .map(([id, label]) => [
        id,
        label,
        selected.actions.filter(
          (/** @type {JsonRecord} */ action) => mapActionGroup(action) === id && !castTemplate(action),
        ),
        id === 'self' ? sayActions : [],
      ])
      .filter(([, , actions, said]) => actions.length || said.length);
    return (
      `<div class="map-action-palette" aria-label="Choose an action">` +
      groups
        .map(
          ([id, label, actions, said]) =>
            `<div class="map-action-group" role="group" aria-label="${label} actions" data-action-group="${id}">` +
            `<span class="map-action-group-label" aria-hidden="true">${label}</span><div class="map-action-group-buttons">` +
            actions.map(single).join('') +
            said.map(sayButton).join('') +
            '</div></div>',
        )
        .join('') +
      '</div>'
    );
  }
  // The spells the acting character can cast, as their own row of spell cards apart from movement
  // and attacks, in the Character panel's design: full names, level, school and slots left.
  /** @param {JsonRecord} surface */
  function mapSpellRow(surface) {
    const selected = tacticalPreviewState(surface, state.tacticalViews[surface.id] || {});
    const chosen = tacticalCastChoice(surface);
    const actor = tacticalSelection(surface).actor;
    const entity = projectedActorEntity(tacticalActorId(surface, actor) || '');
    const categories =
      (state.panelProjection?.surfaces || []).find(
        (/** @type {JsonRecord} */ item) =>
          item?.data?.spell_categories &&
          typeof item.data.spell_categories === 'object' &&
          !Array.isArray(item.data.spell_categories),
      )?.data.spell_categories || {};
    /** @type {Parameters<typeof spellCardMarkup>[0][]} */
    const spellChoices = selected.actions.filter(castTemplate).flatMap((/** @type {JsonRecord} */ action) =>
      tacticalCastChoices(surface, actor, action).map((/** @type {JsonRecord} */ choice) => {
        const active = action.id === selected.action?.id && chosen?.spell === choice.spell;
        const slot = readySlot(surface, action, actor, choice);
        const count = entity.resources?.[slot];
        const school = typeof categories[choice.spell] === 'string' ? categories[choice.spell].trim() : '';
        return {
          attributes:
            `data-tactical-action="${escapeHtml(action.id)}" data-cast-spell="${escapeHtml(choice.spell)}" ` +
            `data-cast-slot="${escapeHtml(slot)}" aria-pressed="${active}" aria-label="${escapeHtml(`Cast ${choice.label}`)}"`,
          icon: suiteIcon(suiteActionIcon(action) || 'burstarea'),
          label: choice.label,
          level: spellLevelLabel(slot),
          school: school ? panelIdentifierLabel(school).replace(/\b\w/g, (letter) => letter.toUpperCase()) : '',
          left: Number.isInteger(count) ? count : null,
          reason: spellCardBlockedReason(surface, action, actor, { spell: choice.spell, slot }),
          compact: true,
          active,
        };
      }),
    );
    // A reason every card shares is said once, above the cards, as in the Character panel, unless
    // the commit strip beside Queue already says it.
    const sharedReason =
      spellChoices.length > 1 && spellChoices.every((card) => card.reason && card.reason === spellChoices[0].reason)
        ? spellChoices[0].reason
        : '';
    const commitSaysIt = Boolean(
      sharedReason && selected.action && panelActionBlockedReason(surface, selected.action) === sharedReason,
    );
    return spellChoices.length
      ? `<div class="map-spell-group" role="group" aria-label="Spells" data-action-group="spells" ` +
          `${sharedReason ? `data-grimoire-shared-why="${escapeHtml(sharedReason)}"` : ''}>` +
          `<span class="map-action-group-label" aria-hidden="true">Spells</span>` +
          (sharedReason && !commitSaysIt
            ? `<p class="grim-book-why map-spell-why" role="note">${escapeHtml(sharedReason)}</p>`
            : '') +
          `<div class="map-spell-row">${spellChoices.map((card) => spellCardMarkup({ ...card, sharedReason })).join('')}</div></div>`
      : '';
  }
  // How many of an item a character carries: its recorded count, or one for an item in the pack without a count.
  /** @param {JsonRecord} entity @param {string} item @returns {number} */
  function carriedCount(entity, item) {
    const recorded = entity.inventory_quantities?.[item];
    if (Number.isFinite(recorded)) return recorded;
    return Array.isArray(entity.inventory) && entity.inventory.includes(item) ? 1 : 0;
  }
  // The projected record for a map body's actor (party/character surfaces), or {}.
  /** @param {string} actorId */
  function projectedActorEntity(actorId) {
    return (
      state.panelProjection?.surfaces.find(
        (/** @type {JsonRecord} */ item) =>
          ['party', 'unit_list'].includes(item.renderer) && item.data?.entities?.[actorId],
      )?.data.entities[actorId] || {}
    );
  }
  // Token dressing from projected values only: an AP ring when AP and its maximum are projected, and a facing mark
  // from the body's projected facing vector.
  /** @param {JsonRecord} surface @param {JsonRecord} item */
  function mapTokenDecorations(surface, item) {
    if (!surface) return '';
    const entity = projectedActorEntity(tacticalActorId(surface, item.id));
    const parts = [];
    if (Number.isInteger(entity.ap) && Number.isInteger(entity.max_ap) && entity.max_ap > 0 && entity.max_ap <= 12) {
      const r = 21,
        arcs = Array.from({ length: entity.max_ap }, (_, index) => {
          const a0 = -Math.PI / 2 + index * ((Math.PI * 2) / entity.max_ap) + 0.1,
            a1 = a0 + (Math.PI * 2) / entity.max_ap - 0.2;
          const point = (/** @type {number} */ angle) =>
            `${(Math.cos(angle) * r).toFixed(2)} ${(Math.sin(angle) * r).toFixed(2)}`;
          return `<path class="${index < entity.ap ? 'on' : ''}" d="M${point(a0)} A${r} ${r} 0 0 1 ${point(a1)}"/>`;
        }).join('');
      parts.push(`<svg class="map-token-ap" viewBox="-25 -25 50 50" aria-hidden="true">${arcs}</svg>`);
    }
    if (Array.isArray(item.facing) && item.facing.length >= 2 && (item.facing[0] || item.facing[1])) {
      const angle = (Math.atan2(item.facing[1], item.facing[0]) * 180) / Math.PI;
      parts.push(`<span class="map-token-facing" style="--facing:${angle.toFixed(1)}deg" aria-hidden="true"></span>`);
    }
    return parts.join('');
  }
  // A key for what this map draws: the tones of its bodies and the kinds of its geometry.
  /** @param {JsonRecord} data @param {boolean} continuous */
  function mapLegendMarkup(data, continuous) {
    const tones = new Set(
      (data.entities || []).map((/** @type {JsonRecord} */ item) => entityTone(item.id, item.display)),
    );
    const kinds = new Set(
      (data.geometry || [])
        .filter((/** @type {JsonRecord} */ item) => item.active)
        .map((/** @type {JsonRecord} */ item) => String(item.display?.kind || '').toLowerCase()),
    );
    const items = /** @type {string[][]} */ (
      [
        tones.has('ally') && ['ally', continuous ? 'Party' : 'Squad'],
        tones.has('hostile') && ['hostile', 'Hostile'],
        tones.has('device') && ['device', 'Device'],
        kinds.has('cover') && ['cover', 'Cover'],
        kinds.has('wall') && ['wall', 'Wall'],
        kinds.has('door') && ['door', 'Door'],
      ].filter(Boolean)
    );
    return items.length
      ? `<span class="map-legend" aria-hidden="true">${items
          .map(([kind, label]) => `<span class="map-legend-item" data-legend="${kind}">${label}</span>`)
          .join('')}</span>`
      : '';
  }
  // Whose turn the fight is on, from the encounter panel, or null outside a fight.
  /** @returns {{ id: string, name: string | null } | null} */
  function mapTurnHolder() {
    const encounter = state.panelProjection?.surfaces.find(
      (/** @type {JsonRecord} */ item) => item.renderer === 'encounter',
    )?.data;
    const combat = encounter?.combat;
    const id = combat?.encounter_active ? combat.current_actor || combat.active_actor : null;
    if (typeof id !== 'string' || !id) return null;
    return { id, name: creatureName(id) || null };
  }
  // The GM-controlled creature whose turn it is in a fight (an enemy or a companion), or null.
  function gmCreatureTurn() {
    const holder = mapTurnHolder();
    return holder && !playerControlsActor(holder.id) ? { id: holder.id, name: holder.name || 'this creature' } : null;
  }
  /**
   * While Sylvia couldn't finish a GM-controlled creature's turn and the Story waits on the
   * player's choice, what the panel controls say instead of a send in progress; '' otherwise.
   */
  function unfinishedCreatureTurnReason() {
    const turn = gmCreatureTurn();
    const activity = selectedActivity();
    if (!turn || !activity?.retryBasis?.interruption_id || selectedSessionIsWorking()) return '';
    const lead = `The GM didn’t finish ${turn.name}’s turn.`;
    const choice = activity.interruptChoice;
    // Stop here belongs to the interruption it was chosen on, not to a later one.
    if (choice?.kind === 'left' && choice.interruptionId === activity.retryBasis.interruption_id)
      return `${lead} It ends when you send your next message.`;
    if (choice?.kind === 'held') return `${lead} Use Retry or End its turn and send in the Story.`;
    if (activity.retryBasis.needs_player) return `${lead} Use Keep trying or Stop here in the Story.`;
    return `${lead} Use Manual Retry in the Story.`;
  }
  // What the player reads while a creature they don't control has its turn in a fight, or ''.
  function otherTurnReason() {
    const holder = mapTurnHolder();
    return holder && !playerControlsActor(holder.id)
      ? `It’s ${holder.name || 'another creature'}’s turn. Your actions return on your turn.`
      : '';
  }
  // Why the player has no acting character: another creature's turn, or no choice made yet.
  /** @param {boolean} mapActor */
  function noActorReason(mapActor) {
    const waiting = otherTurnReason();
    if (waiting) return waiting;
    return mapActor ? 'Choose an acting character on the map.' : 'Choose a character first.';
  }
  // Whose turn, read from projected status/encounter values only.
  function mapTurnLabelMarkup() {
    const projection = state.panelProjection;
    const status = (projection?.surfaces || [])
      .filter(
        (/** @type {JsonRecord} */ item) => item.renderer === 'key_value' && item.data && typeof item.data === 'object',
      )
      .reduce((/** @type {JsonRecord} */ all, /** @type {JsonRecord} */ item) => Object.assign(all, item.data), {});
    const combat = projection?.surfaces.find((/** @type {JsonRecord} */ item) => item.renderer === 'encounter')?.data
      ?.combat;
    const side = typeof status['Active side'] === 'string' ? status['Active side'] : '';
    const currentName = mapTurnHolder()?.name || null;
    const label = currentName
      ? `${currentName}’s turn`
      : side
        ? `${side.charAt(0).toUpperCase()}${side.slice(1)}’ turn`
        : '';
    const round = Number.isFinite(combat?.round) ? `Round ${combat.round}` : '';
    const lead = label || round;
    // The saved revision stays on the element for diagnosis; players aren't shown engine counters.
    return (
      `<span class="map-turn-label"${Number.isFinite(projection?.revision) ? ` data-game-revision="${escapeHtml(projection.revision)}"` : ''}>${lead ? `<b data-side="${escapeHtml(side.toLowerCase())}">${escapeHtml(lead)}</b>${label && round ? ` · ${escapeHtml(round)}` : ''}` : ''}` +
      '</span>'
    );
  }
  // Hide calculation residue in presentation; authoritative values stay untouched. Near-integers show
  // as whole numbers, short exact fractions (up to three decimals, such as 2.125 or 1/8) as they are,
  // and longer values at most two decimals (a diagonal 7.95649… ft move reads 7.96).
  /** @param {number} value */
  function presentNumber(value) {
    if (!Number.isFinite(value)) return value;
    if (Math.abs(value - Math.round(value)) < 1e-9) return Math.round(value);
    if (Math.abs(value * 1000 - Math.round(value * 1000)) < 1e-6) return Math.round(value * 1000) / 1000;
    return Number(value.toFixed(2));
  }
  // A remaining budget never reads as more than is left: as presentNumber, except that longer
  // values floor to two decimals (4.9964 ft left reads 4.99, not 5). The small guard keeps a value
  // whose cents land a hair under a whole cent from being knocked down one.
  /** @param {number} value */
  function presentBudget(value) {
    if (!Number.isFinite(value)) return value;
    if (Math.abs(value - Math.round(value)) < 1e-9) return Math.round(value);
    if (Math.abs(value * 1000 - Math.round(value * 1000)) < 1e-6) return Math.round(value * 1000) / 1000;
    return Math.floor(value * 100 + 1e-9) / 100;
  }
  // True when the fight's map measures distance in feet.
  function mapFeet() {
    return (state.panelProjection?.surfaces || []).some(
      (/** @type {JsonRecord} */ item) => item.data?.map?.grid?.unit === 'ft',
    );
  }
  /** @param {string} field */
  function turnFieldOn(field) {
    return /ready|remaining|to move$|: [1-9]\d* left$/i.test(field);
  }
  /**
   * What the Ruleset's turn gives a character and what is left of it, in the Ruleset's own words.
   * Things with one name count as one; what a turn doesn't start with is said only while it is held.
   * @param {string | null} actorId @returns {string[]}
   */
  function turnFields(actorId) {
    /** @type {Map<string, { left: number, full: number }>} */
    const counts = new Map();
    const options = state.panelOptions?.campaign_id === state.panelProjection?.campaign_id ? state.panelOptions : null;
    const own = options?.characters.find((/** @type {JsonRecord} */ item) => item.id === actorId);
    for (const { label, left, full } of own?.turn || []) {
      const count = counts.get(label) || { left: 0, full: 0 };
      counts.set(label, { left: count.left + left, full: count.full + full });
    }
    return [...counts]
      .filter(([, { left, full }]) => left > 0 || full > 0)
      .map(([label, { left, full }]) =>
        left > 1 || full > 1 ? `${label}: ${left} left` : `${label} ${left > 0 ? 'ready' : 'spent'}`,
      );
  }
  /** @param {JsonRecord} entity @param {string | null} actorId */
  function actionReadinessMarkup(entity, actorId) {
    const combat = state.panelProjection?.surfaces.find(
      (/** @type {JsonRecord} */ item) => item.renderer === 'encounter',
    )?.data?.combat;
    if (!combat?.encounter_active) return '';
    // A creature that is down or dead has nothing ready, whatever its turn still holds.
    if (actorId && (creatureDefeated(actorId) || creatureDownText(actorId))) return '';
    const active = combat.turn_active && combat.active_actor === actorId;
    const turn = turnFields(actorId);
    const movement = active ? movementLeft(combat) : undefined;
    const fields = [
      ...(turn.length
        ? active
          ? turn
          : ['Waiting for turn']
        : [
            active ? `Action ${combat.action_available ? 'ready' : 'spent'}` : 'Waiting for turn',
            typeof entity.bonus_action_available === 'boolean'
              ? `Bonus ${entity.bonus_action_available ? 'ready' : 'spent'}`
              : '',
          ]),
      typeof entity.reaction_available === 'boolean' ? `Reaction ${entity.reaction_available ? 'ready' : 'spent'}` : '',
      movement !== undefined
        ? // On a map in feet the budget reads to a tenth, rounded down, so it never promises more than
          // there is. It stays short enough for the narrowest panel column.
          mapFeet()
          ? `${Math.floor(movement * 10 + 1e-6) / 10} ft to move`
          : `Move remaining ${presentBudget(movement)}`
        : '',
    ].filter(Boolean);
    return `<span class="panel-unit-meta" data-action-readiness="${escapeHtml(actorId)}">${fields
      .map(
        (field) =>
          `<span class="panel-tag" data-tone="${turnFieldOn(field) ? 'good' : 'neutral'}" ` +
          `data-econ="${/^Action/.test(field) ? 'action' : /^Bonus/.test(field) ? 'bonus' : /^Reaction/.test(field) ? 'reaction' : /^Move|to move$/.test(field) ? 'move' : 'wait'}" ` +
          `data-econ-state="${turnFieldOn(field) ? 'on' : 'off'}">${escapeHtml(field)}</span>`,
      )
      .join(' ')}</span>`;
  }
  /**
   * Which copy of its weapon the off hand holds. With no copies recorded, a weapon that takes or allows both hands
   * is the main hand's own; any other weapon is a second one.
   * @param {JsonRecord} saved @param {JsonRecord} refs @param {JsonRecord | undefined} weapon
   */
  function offHandCopy(saved, refs, weapon) {
    return refs.off_hand || (saved.main_hand === saved.off_hand && !weapon?.versatile && weapon?.hands !== 2 ? 2 : 1);
  }
  /**
   * The magic item one carried copy of a weapon is, or null. The Ruleset saves them as `magic_items`.
   * @param {JsonRecord} entity @param {string} weapon @param {number} serial
   * @returns {JsonRecord | null}
   */
  function magicCopy(entity, weapon, serial) {
    const items = Array.isArray(entity.magic_items) ? entity.magic_items : [];
    return items.find((/** @type {JsonRecord} */ item) => item?.weapon === weapon && item.copy === serial) || null;
  }
  /**
   * The weapons a set holds by the names a player reads, main hand first. A weapon held in both hands is saved in
   * each and is one weapon here; two copies of the same weapon are two.
   * @param {JsonRecord} entity @param {string} setId
   */
  function heldWeapons(entity, setId) {
    const saved = entity.weapon_sets?.[setId] || {};
    const refs = entity.weapon_copy_refs?.[setId] || {};
    const held = [saved.main_hand, saved.off_hand].filter(Boolean);
    const names = [
      [saved.main_hand, refs.main_hand],
      [saved.off_hand, refs.off_hand],
    ]
      .filter(([weapon]) => weapon)
      .map(([weapon, copy]) => magicCopy(entity, weapon, copy)?.name || panelIdentifierLabel(weapon));
    if (held.length < 2 || held[0] !== held[1]) return names;
    const weapon = (state.panelProjection?.surfaces || [])
      .flatMap((/** @type {JsonRecord} */ surface) => surface.data?.equipment?.weapons || [])
      .find((/** @type {JsonRecord} */ item) => item.id === held[0]);
    const onlyOne = !refs.off_hand && carriedCount(entity, held[0]) === 1;
    return onlyOne || offHandCopy(saved, refs, weapon) === (refs.main_hand || 1) ? [names[0]] : names;
  }
  // The active weapon set as "Set: main / off", or a plain note when no set or no held item is selected.
  /** @param {JsonRecord | undefined} entity */
  function weaponSetMarkup(entity) {
    const sets = entity?.weapon_sets;
    if (!sets || typeof sets !== 'object') return '';
    const active = sets.active_set;
    const held = active ? heldWeapons(entity, active) : [];
    if (!active || !held.length) return '<div class="weapon-set-line panel-unit-meta">No weapon set in hand</div>';
    return `<div class="weapon-set-line"><span>${escapeHtml(panelIdentifierLabel(active))}</span> ${escapeHtml(held.join(' / '))}</div>`;
  }
  /** @param {JsonRecord} entity */
  function weaponReadinessMarkup(entity) {
    const weapon = entity.weapon;
    if (!weapon || typeof weapon !== 'object') return '';
    const fields = [
      Number.isFinite(weapon.magazine?.rounds) ? `Rounds ${weapon.magazine.rounds}` : '',
      typeof weapon.chamber === 'string' ? `Chamber ${panelIdentifierLabel(weapon.chamber.toLowerCase())}` : '',
      Number.isFinite(weapon.current_recoil) ? `Recoil ${weapon.current_recoil}` : '',
      weapon.needs_cycle === true ? 'Cycle required' : '',
    ].filter(Boolean);
    return fields.length ? `<span class="panel-unit-meta">${fields.map(escapeHtml).join(' · ')}</span>` : '';
  }
  /** @param {string | undefined} name */
  function actorInitials(name) {
    return String(name || '?')
      .trim()
      .split(/\s+/)
      .slice(0, 2)
      .map((word) => Array.from(word)[0])
      .join('')
      .toUpperCase();
  }
  /**
   * A saved character's picture, or its initials. The name is always beside it, so it is decoration.
   * @param {string | undefined} name
   * @param {string | null | undefined} art the art id of the picture it came with
   */
  function characterFace(name, art) {
    return (
      `<span class="character-face" data-portrait-art="${escapeHtml(art || '')}" aria-hidden="true">` +
      `<b>${escapeHtml(actorInitials(name))}</b></span>`
    );
  }
  // The importer's placeholder for a card without a line about itself (sylvia-app's IMPORTED_SUMMARY).
  // It is written for models, so a player never sees it.
  const IMPORTED_CARD_SUMMARY = 'Imported character source; explicit target adaptation required.';
  /**
   * A saved character's line about itself, or nothing.
   * @param {{ summary?: string }} card
   */
  function characterSummary(card) {
    return card.summary && card.summary !== IMPORTED_CARD_SUMMARY ? card.summary : '';
  }
  /** The most choices that show whole, without a box to find one. */
  const SHORT_CHOICES = 12;
  /** The finder above each list that has needed one. @type {WeakMap<HTMLElement, HTMLElement>} */
  const finders = new WeakMap();
  /**
   * A long list of characters scrolls and has a box above it to find one; a short list has neither.
   * Call it after the list is drawn, and after a choice is hidden or shown.
   * @param {HTMLElement} list
   */
  function offerFinder(list) {
    const long = list.querySelectorAll('.companion-choice').length > SHORT_CHOICES;
    list.classList.toggle('choices-long', long);
    let finder = finders.get(list);
    if (!finder) {
      if (!long) return;
      finder = document.createElement('div');
      finder.className = 'choice-finder';
      finder.innerHTML =
        '<input type="search" class="records-filter" placeholder="Find a character" aria-label="Find a character" ' +
        'autocomplete="off" /><p class="construction-summary" role="status" hidden>No character matches.</p>';
      finder.addEventListener('input', () => findChoices(list));
      finders.set(list, finder);
      list.before(finder);
    }
    finder.hidden = !long;
    if (!long) /** @type {HTMLInputElement} */ (finder.firstElementChild).value = '';
    findChoices(list);
  }
  /** Show the choices that hold every word in the list's finder. A ticked one always shows. @param {HTMLElement} list */
  function findChoices(list) {
    const finder = /** @type {HTMLElement} */ (finders.get(list));
    const words = /** @type {HTMLInputElement} */ (finder.firstElementChild).value.toLowerCase().split(/\s+/);
    let found = 0;
    for (const choice of list.querySelectorAll('.companion-choice')) {
      const text = [...choice.querySelectorAll('strong, small')].map((part) => part.textContent).join(' ');
      const matches = words.every((word) => text.toLowerCase().includes(word));
      // One hidden for another reason (the character the player plays) can't be found here.
      if (matches && !(/** @type {HTMLElement} */ (choice).hidden)) found += 1;
      choice.toggleAttribute('data-missed', !matches && !choice.querySelector('input:checked'));
    }
    /** @type {HTMLElement} */ (finder.lastElementChild).hidden = found > 0;
  }
  /** @param {string | null} actorId */
  function mapBodyForActor(actorId) {
    for (const surface of state.panelProjection?.surfaces || []) {
      if (!['tactical_grid', 'coordinate_map'].includes(surface.renderer) || !Array.isArray(surface.data?.entities))
        continue;
      const body = surface.data.entities.find(
        (/** @type {JsonRecord} */ item) => tacticalActorId(surface, item.id) === actorId,
      );
      if (body) return body;
    }
    return null;
  }
  // The creature a map body stands for: its actor, or the id itself when no map names one.
  /** @param {string} id */
  function creatureIdFor(id) {
    for (const surface of state.panelProjection?.surfaces || []) {
      if (!['tactical_grid', 'coordinate_map'].includes(surface.renderer) || !Array.isArray(surface.data?.entities))
        continue;
      if (surface.data.entities.some((/** @type {JsonRecord} */ item) => item.id === id))
        return tacticalActorId(surface, id) || id;
    }
    return id;
  }
  // The fight's record of a creature, when the encounter lists it.
  /** @param {string} id @returns {JsonRecord | null} */
  function encounterRecord(id) {
    const surface = state.panelProjection?.surfaces?.find(
      (/** @type {JsonRecord} */ item) => item.renderer === 'encounter',
    );
    const record = surface?.data?.entities?.[creatureIdFor(id)];
    return record && typeof record === 'object' ? record : null;
  }
  /** @param {string} id */
  function partyMember(id) {
    const creature = creatureIdFor(id);
    return (state.panelProjection?.surfaces || []).some(
      (/** @type {JsonRecord} */ surface) =>
        surface.renderer === 'party' &&
        (surface.data?.participants || []).some((/** @type {JsonRecord} */ member) => member.id === creature),
    );
  }
  // A creature the fight has put down: dead, or a monster at 0 hit points.
  /** @param {string} id */
  function creatureDefeated(id) {
    const record = encounterRecord(id);
    if (!record) return false;
    return record.is_alive === false || (record.creature_kind === 'monster' && Number(record.hp) <= 0);
  }
  // What the map says of a living creature that is out of action: at 0 hit points, or unconscious. Empty for one
  // that stands, one the fight has defeated, and one whose record shows neither.
  /** @param {string} id */
  function creatureDownText(id) {
    const record = encounterRecord(id) || projectedActorEntity(creatureIdFor(id));
    if (record.is_alive === false || creatureDefeated(id)) return '';
    if (Number.isFinite(record.hp) && record.hp <= 0) return 'down at 0 HP';
    if (!Array.isArray(record.conditions) || !record.conditions.includes('unconscious')) return '';
    return record.rest_added_unconscious === true ? 'asleep' : 'unconscious';
  }
  // Presentation tone from the projected side/kind, the party and player control; a monster outside
  // the party fights against it; anything else unknown stays neutral.
  /** @param {string} id */
  function entityTone(id, display = mapBodyForActor(id)?.display) {
    const kind = String(display?.kind || '').toLowerCase();
    const side = String(display?.side || '').toLowerCase();
    if (kind === 'device') return 'device';
    if (/hostile|enem|oppos/.test(side)) return 'hostile';
    const creature = creatureIdFor(id);
    if (
      /^all|party|friend|player/.test(side) ||
      state.panelProjection?.player_control?.actors?.some(
        (/** @type {JsonRecord} */ actor) => actor.id === id || actor.id === creature,
      ) ||
      partyMember(id)
    )
      return 'ally';
    if (!side && encounterRecord(id)?.creature_kind === 'monster') return 'hostile';
    return 'neutral';
  }
  /** @param {string} id @param {string | undefined} name */
  function actorTokenMarkup(id, name) {
    const display = mapBodyForActor(id)?.display;
    return (
      `<span class="panel-actor-token" data-tone="${entityTone(id, display)}" data-portrait-actor="${escapeHtml(id)}"` +
      `${display?.kind === 'drone' ? ' data-token-kind="drone"' : ''} aria-hidden="true">${escapeHtml(actorInitials(name || id))}</span>`
    );
  }
  // ---- Game panel suite: shared presentation pieces. Every value comes from the
  // projection; an absent maximum shows the number alone and never becomes a guessed bar. ----
  /** @type {Record<string, string>} */
  const SUITE_ICON = {
    stand:
      '<svg viewBox="0 0 20 20"><circle cx="10" cy="3.5" r="2.2"/><path d="M10 6v7M10 13l-3 5M10 13l3 5M6 9h8"/></svg>',
    crouch:
      '<svg viewBox="0 0 20 20"><circle cx="9" cy="6" r="2.2"/><path d="M9 8.5l1.5 4.5M10.5 13l4 1M10.5 13l-3 4.5M14.5 14l-1 4M6 11h7"/></svg>',
    prone:
      '<svg viewBox="0 0 20 20"><circle cx="3.5" cy="12" r="2"/><path d="M6 12.5h10M10 12.5l3 3M16 12.5l2 2M7 10.5l4-1"/></svg>',
    move: '<svg viewBox="0 0 20 20"><path d="M3 15c3-1 4-6 8-6h5M13 6l3 3-3 3"/></svg>',
    aim: '<svg viewBox="0 0 20 20"><circle cx="10" cy="10" r="6"/><path d="M10 1v5M10 14v5M1 10h5M14 10h5"/></svg>',
    fire: '<svg viewBox="0 0 20 20"><path d="M2 10h9M13 7l5 3-5 3"/><circle cx="11" cy="10" r="1.4"/></svg>',
    burst: '<svg viewBox="0 0 20 20"><path d="M2 6h7M2 10h9M2 14h7M13 7l5 3-5 3"/></svg>',
    auto: '<svg viewBox="0 0 20 20"><path d="M1 5h6M1 8h7M1 11h8M1 14h7M12 6l6 4-6 4"/></svg>',
    drone:
      '<svg viewBox="0 0 20 20"><circle cx="4" cy="5" r="2.4"/><circle cx="16" cy="5" r="2.4"/><circle cx="4" cy="15" r="2.4"/><circle cx="16" cy="15" r="2.4"/><rect x="7" y="7.5" width="6" height="5" rx="1"/></svg>',
    eye: '<svg viewBox="0 0 20 20"><path d="M1 10s3.5-6 9-6 9 6 9 6-3.5 6-9 6-9-6-9-6z"/><circle cx="10" cy="10" r="2.5"/></svg>',
    wave: '<svg viewBox="0 0 20 20"><path d="M2 14c2-4 4-4 6 0s4 4 6 0 3-3 4-2M2 8c2-4 4-4 6 0s4 4 6 0 3-3 4-2"/></svg>',
    cycle:
      '<svg viewBox="0 0 20 20"><path d="M4 10a6 6 0 0 1 10.5-4M16 10a6 6 0 0 1-10.5 4M14 2.5v4h-4M6 17.5v-4h4"/></svg>',
    reload:
      '<svg viewBox="0 0 20 20"><rect x="7" y="2" width="6" height="12" rx="1"/><path d="M8 5h4M8 8h4M8 11h4M10 16v3M7 17l3 2 3-2"/></svg>',
    drop: '<svg viewBox="0 0 20 20"><rect x="7" y="2" width="6" height="10" rx="1" transform="rotate(18 10 7)"/><path d="M3 18h14"/></svg>',
    recoil: '<svg viewBox="0 0 20 20"><path d="M3 15l5-5 3 3 6-7M13 6h4v4"/></svg>',
    shell:
      '<svg viewBox="0 0 20 20"><rect x="5" y="4" width="10" height="5" rx="1.5"/><rect x="5" y="4" width="3" height="5"/><path d="M10 11v6M7 15l3 3 3-3"/></svg>',
    end: '<svg viewBox="0 0 20 20"><path d="M5 4v12M9 4l7 6-7 6z"/></svg>',
    dash: '<svg viewBox="0 0 20 20"><path d="M2 10h8M4 6h6M4 14h6M12 5l6 5-6 5"/></svg>',
    fly: '<svg viewBox="0 0 20 20"><path d="M2 12c4-1 6-6 8-6s4 5 8 6M10 6v10"/></svg>',
    climb: '<svg viewBox="0 0 20 20"><path d="M6 2v16M14 2v16M6 6h8M6 10h8M6 14h8"/></svg>',
    swim: '<svg viewBox="0 0 20 20"><path d="M1 14c2-2 4-2 6 0s4 2 6 0 4-2 6 0M8 9l4-3 3 3"/></svg>',
    sword: '<svg viewBox="0 0 20 20"><path d="M3 17l10-10M13 3h4v4L7 17M5 13l2 2M3 17l2-2"/></svg>',
    bow: '<svg viewBox="0 0 20 20"><path d="M4 2c8 3 8 13 0 16M4 2v16M4 10h13M14 7l3 3-3 3"/></svg>',
    flame:
      '<svg viewBox="0 0 20 20"><path d="M10 2c1 4 6 6 6 10a6 6 0 0 1-12 0c0-3 2-4 3-6 0 2 1 3 2 3 0-3 1-5 1-7z"/></svg>',
    frost: '<svg viewBox="0 0 20 20"><path d="M10 2v16M3 6l14 8M17 6L3 14M8 3l2 2 2-2M8 17l2-2 2 2"/></svg>',
    missile: '<svg viewBox="0 0 20 20"><path d="M2 16c4-2 8-8 14-12M2 11c3-1 6-4 9-7M6 18c4-1 7-4 11-9"/></svg>',
    burstarea:
      '<svg viewBox="0 0 20 20"><circle cx="10" cy="10" r="4"/><path d="M10 1v3M10 16v3M1 10h3M16 10h3M3.5 3.5l2 2M14.5 14.5l2 2M3.5 16.5l2-2M14.5 5.5l2-2"/></svg>',
    network:
      '<svg viewBox="0 0 20 20"><circle cx="4" cy="10" r="2.4"/><circle cx="16" cy="5" r="2.4"/><circle cx="16" cy="15" r="2.4"/><path d="M6.2 9l7.6-3.2M6.2 11l7.6 3.2"/></svg>',
    gear: '<svg viewBox="0 0 20 20"><path d="M4 7h12v10H4zM7 7V4h6v3M4 11h12"/></svg>',
  };
  // A declared action's icon, from its declared intent/params/id (never from mechanics).
  /** @param {JsonRecord} action */
  function suiteActionIcon(action) {
    const id = String(action?.id || ''),
      intent = String(action?.intent || ''),
      stance = String(action?.params?.stance || '').toLowerCase();
    if (/stand/.test(stance) || /stance-standing/.test(id)) return 'stand';
    if (/crouch/.test(stance) || /crouch/.test(id)) return 'crouch';
    if (/prone/.test(stance) || /prone/.test(id)) return 'prone';
    if (intent === 'cycle_weapon' || id === 'cycle') return 'cycle';
    if (intent === 'reload_weapon' || /^reload/.test(id)) return /drop/.test(id) ? 'drop' : 'reload';
    if (intent === 'recover_recoil' || /recoil/.test(id)) return 'recoil';
    if (/shell/.test(id)) return 'shell';
    if (/end.*turn/.test(id)) return 'end';
    if (/fly/.test(id)) return 'fly';
    if (/climb/.test(id)) return 'climb';
    if (/swim/.test(id)) return 'swim';
    if (/^dash$/.test(id)) return 'dash';
    if (/^move|walk/.test(id)) return 'move';
    if (/^aim/.test(id)) return 'aim';
    if (/burst/.test(id)) return 'burst';
    if (/full-auto|auto$/.test(id) && !/drone/.test(id)) return 'auto';
    if (/drone|fpv/.test(id)) return 'drone';
    if (/overwatch|watch/.test(id)) return 'eye';
    if (/suppress/.test(id)) return 'wave';
    if (/fire_bolt|fire-bolt/.test(id)) return 'flame';
    if (/frost/.test(id)) return 'frost';
    if (/missile/.test(id)) return 'missile';
    if (/fireball/.test(id)) return 'burstarea';
    if (/melee/.test(id)) return 'sword';
    if (/ranged|thrown/.test(id)) return /thrown/.test(id) ? 'sword' : 'bow';
    if (/fire$|^fire/.test(id)) return 'fire';
    return '';
  }
  /** @param {string} name */
  function suiteIcon(name) {
    return SUITE_ICON[name] ? `<span class="suite-ico" aria-hidden="true">${SUITE_ICON[name]}</span>` : '';
  }
  /** @param {number} value @param {number} maximum */
  function suitePips(value, maximum, extra = '') {
    if (!Number.isInteger(value) || !Number.isInteger(maximum) || maximum < 1 || maximum > 12) return '';
    return (
      `<span class="suite-pips ${extra}" role="img" aria-label="${value} of ${maximum}">` +
      Array.from({ length: maximum }, (_, index) => `<i${index < value ? ' class="on"' : ''}></i>`).join('') +
      '</span>'
    );
  }
  /** @param {number} value @param {number} maximum @param {string} tone @param {string} label */
  function suiteBar(value, maximum, tone, label) {
    if (!Number.isFinite(value) || !Number.isFinite(maximum) || maximum <= 0) return '';
    const segments = Math.max(1, Math.min(Math.round(maximum), 14));
    const lit = Math.round(Math.max(0, Math.min(1, value / maximum)) * segments);
    return (
      `<span class="suite-bar" data-tone="${tone}" role="meter" aria-valuemin="0" aria-valuemax="${maximum}" aria-valuenow="${value}" ` +
      `aria-label="${escapeHtml(label)} ${value} of ${maximum}">` +
      Array.from({ length: segments }, (_, index) => `<i${index < lit ? ' class="on"' : ''}></i>`).join('') +
      '</span>'
    );
  }
  // HP/RES/AP row: a bar or pips when a maximum is projected, otherwise the bare value.
  /** @param {string} label @param {JsonRecord} entity @param {string} field @param {string} tone */
  function suiteStatRow(label, entity, field, tone) {
    const value = entity?.[field];
    if (!Number.isFinite(value)) return '';
    const maximum = entity[`max_${field}`];
    const meter = field === 'ap' ? suitePips(value, maximum, 'big') : suiteBar(value, maximum, tone, label);
    return (
      `<div class="suite-stat" data-suite-stat="${field}"><span class="k">${label}</span>${meter || '<span class="suite-stat-gap"></span>'}` +
      `<span class="v">${escapeHtml(value)}${Number.isFinite(maximum) ? `<small>/${escapeHtml(maximum)}</small>` : ''}</span></div>`
    );
  }
  // A weapon line for roster cards: chamber light, label and rounds as projected.
  /** @param {JsonRecord} weapon */
  function suiteWeaponLine(weapon) {
    if (!weapon || typeof weapon !== 'object') return '';
    const chamber = typeof weapon.chamber === 'string' ? weapon.chamber.toLowerCase() : '';
    const rounds = weapon.magazine?.rounds;
    const capacity = weapon.feed === 'TUBE' ? weapon.tube_capacity : weapon.magazine?.capacity;
    const warn =
      weapon.needs_cycle === true
        ? '<span class="suite-tag" data-tone="intent">Needs cycle</span>'
        : weapon.chamber === 'EMPTY' && rounds === 0
          ? '<span class="suite-tag" data-tone="bad">Dry</span>'
          : '';
    return (
      `<span class="sq-weap">${chamber ? `<i class="cdot" data-chamber="${escapeHtml(chamber)}" title="Chamber ${escapeHtml(chamber)}"></i>` : ''}` +
      `${escapeHtml(panelIdentifierLabel(weapon.label || weapon.id || 'Weapon'))}` +
      `${Number.isFinite(rounds) ? ` · ${escapeHtml(rounds)}${Number.isFinite(capacity) ? `/${escapeHtml(capacity)}` : ''}` : ''} ${warn}</span>`
    );
  }
  /** @param {string} id @param {string | undefined} name @param {JsonRecord} entity @param {number} size */
  function suiteMedal(id, name, entity, size) {
    const fraction =
      Number.isFinite(entity?.hp) && Number.isFinite(entity?.max_hp) && entity.max_hp > 0
        ? Math.max(0, Math.min(1, entity.hp / entity.max_hp))
        : null;
    return (
      `<span class="suite-medal" data-tone="${entityTone(id)}" data-portrait-actor="${escapeHtml(id)}" style="--s:${size}px" aria-hidden="true">` +
      `<svg viewBox="0 0 40 40"><circle class="m-rim" cx="20" cy="20" r="18"/>` +
      (fraction === null
        ? ''
        : `<circle class="m-hp" cx="20" cy="20" r="18" style="stroke-dasharray:${(113.1 * fraction).toFixed(2)} 200"/>`) +
      `<circle class="m-face" cx="20" cy="20" r="14.5"/></svg><b>${escapeHtml(actorInitials(name || id))}</b></span>`
    );
  }
  // Pips only when the projection supplies a current value and a small declared maximum.
  /** @param {number} value @param {number} maximum */
  function resourcePipsMarkup(value, maximum) {
    if (!Number.isInteger(value) || !Number.isInteger(maximum) || maximum < 1 || maximum > 12) return '';
    return `<span class="resource-pips" aria-hidden="true">${Array.from(
      { length: maximum },
      (_, index) => `<i${index < value ? '' : ' class="off"'}></i>`,
    ).join('')}</span>`;
  }
  // The acting character chosen on the first map; a local presentation choice, not game state.
  function mapActingActorId() {
    const surface = state.panelProjection?.surfaces?.find((/** @type {JsonRecord} */ item) =>
      ['tactical_grid', 'coordinate_map'].includes(item.renderer),
    );
    const actor = surface?.data ? tacticalSelection(surface).actor : null;
    return actor ? tacticalActorId(surface, actor) : null;
  }
  // Ready-weapon card from the projected carried weapon; absent fields are omitted, never estimated.
  // A side-profile drawing of the ready weapon, built only from projected fields: the feed and mechanism pick the
  // silhouette, and the chamber and magazine/tube count draw the state. It shows authority; it never animates
  // manipulations the owner did not commit.
  /** @param {JsonRecord} weapon */
  function weaponRigMarkup(weapon) {
    if (!weapon || typeof weapon !== 'object' || !weapon.feed) return '';
    const kind = weapon.feed === 'TUBE' ? 'pump' : weapon.mechanism === 'SELF_LOADING' ? 'rifle' : 'bolt';
    const rounds = Number.isInteger(weapon.magazine?.rounds) ? weapon.magazine.rounds : null;
    const spares = Array.isArray(weapon.spare_magazines)
      ? weapon.spare_magazines.map((item) => item?.rounds).filter(Number.isInteger)
      : [];
    const capacityValue = weapon.feed === 'TUBE' ? weapon.tube_capacity : weapon.magazine?.capacity;
    const capacity =
      Number.isInteger(capacityValue) && capacityValue > 0 ? capacityValue : Math.max(rounds || 0, ...spares, 1);
    const slots = Math.min(capacity, 30);
    const filled = rounds === null ? 0 : Math.round((Math.min(rounds, capacity) / capacity) * slots);
    /** @param {number} x @param {number} y @param {number} w @param {number} h @param {boolean} [vertical] */
    const strip = (x, y, w, h, vertical) =>
      Array.from({ length: slots }, (_, index) => {
        const on = index < filled;
        if (vertical) {
          const step = (h - 2) / slots;
          return `<rect x="${x + 1}" y="${(y + h - 1 - (index + 1) * step + 0.4).toFixed(2)}" width="${w - 2}" height="${Math.max(0.6, step - 0.8).toFixed(2)}" rx="0.6" class="${on ? 'rig-brass' : 'rig-slot'}"/>`;
        }
        const step = (w - 2) / slots;
        return `<rect x="${(x + 1 + index * step + 0.4).toFixed(2)}" y="${y + 1}" width="${Math.max(0.6, step - 0.8).toFixed(2)}" height="${h - 2}" rx="0.6" class="${on ? 'rig-brass' : 'rig-slot'}"/>`;
      }).join('');
    const chamber = (/** @type {number} */ x, /** @type {number} */ y) =>
      weapon.chamber === 'LIVE'
        ? `<g data-rig-chamber="live"><rect x="${x}" y="${y}" width="16" height="6" rx="2" class="rig-brass"/><rect x="${x + 13}" y="${y + 0.5}" width="5" height="5" rx="2.4" class="rig-tip"/></g>`
        : weapon.chamber === 'SPENT'
          ? `<g data-rig-chamber="spent"><rect x="${x}" y="${y}" width="15" height="6" rx="1.4" class="rig-spent"/><circle cx="${x + 1.5}" cy="${y + 3}" r="1.2" class="rig-hole"/></g>`
          : '<g data-rig-chamber="empty"></g>';
    const body = {
      bolt:
        '<path class="rig-poly" d="M8 70 L58 63 L132 60 L136 88 L116 92 L98 98 L66 114 L20 118 L8 110 Z"/>' +
        '<rect class="rig-metal" x="134" y="56" width="114" height="26" rx="4"/><rect class="rig-metal" x="246" y="63" width="142" height="8" rx="2"/>' +
        '<rect class="rig-metal" x="384" y="59" width="26" height="16" rx="3"/><rect class="rig-optic" x="150" y="32" width="102" height="14" rx="7"/>' +
        '<path class="rig-optic" d="M252 30 h26 a4 4 0 0 1 4 4 v12 a4 4 0 0 1 -4 4 h-26 z"/><circle class="rig-lens" cx="279" cy="40" r="5"/>' +
        '<path class="rig-hi" d="M154 35 h94 M138 58 h106 M250 64.5 h132"/><rect class="rig-port" x="194" y="58" width="30" height="11" rx="2"/>' +
        chamber(201, 60.5) +
        '<g data-rig-part="bolt-handle" style="transform-origin:172px 64px"><rect class="rig-steel" x="176" y="60" width="20" height="7" rx="2"/><path class="rig-steel" d="M168 64 L176 64 L188 86 L182 89 Z"/>' +
        '<circle class="rig-knob" cx="186" cy="90" r="6"/></g><path class="rig-metal" d="M150 82 h28 v4 c0 10 -26 12 -28 0 z"/><path class="rig-trigger" d="M162 84 q4 6 0 10"/>' +
        `<g data-rig-feed><rect class="rig-mag" x="204" y="81" width="34" height="27" rx="3"/>${strip(208, 86, 26, 6)}</g>`,
      rifle:
        '<path class="rig-poly" d="M10 60 h70 l14 4 v26 l-14 6 h-58 l-12 -8 z"/><rect class="rig-metal" x="92" y="64" width="50" height="11" rx="3"/>' +
        '<rect class="rig-metal" x="140" y="50" width="132" height="27" rx="3"/><path class="rig-metal" d="M150 76 h104 l-6 15 h-90 z"/>' +
        '<rect class="rig-poly" x="270" y="53" width="92" height="22" rx="3"/><rect class="rig-metal" x="360" y="60" width="44" height="7" rx="2"/>' +
        '<rect class="rig-metal" x="400" y="57" width="16" height="13" rx="2"/><rect class="rig-optic" x="184" y="34" width="40" height="17" rx="3"/>' +
        '<circle class="rig-lens" cx="220" cy="42" r="4"/><path class="rig-hi" d="M142 52 h126 M362 61 h40"/><rect class="rig-port" x="210" y="57" width="30" height="11" rx="2"/>' +
        chamber(217, 59.5) +
        '<rect class="rig-steel" data-rig-part="charging" x="144" y="53" width="12" height="5" rx="1.5"/><path class="rig-poly" d="M168 88 l20 0 l6 34 l-16 2 z"/><path class="rig-metal" d="M156 88 h26 v3 c0 10 -24 10 -26 0 z"/><path class="rig-trigger" d="M168 90 q4 6 0 10"/>' +
        `<g data-rig-feed><path class="rig-mag" d="M222 88 h30 l10 46 l-28 6 z"/><g transform="rotate(-12 240 110)">${strip(234, 92, 7, 40, true)}</g></g>`,
      pump:
        '<path class="rig-poly" d="M8 66 L64 62 L120 60 L124 86 L104 92 L60 112 L18 116 L8 108 Z"/><rect class="rig-metal" x="120" y="56" width="100" height="30" rx="4"/>' +
        '<rect class="rig-metal" x="218" y="57" width="192" height="9" rx="2"/><rect class="rig-metal" x="218" y="68" width="160" height="9" rx="3"/>' +
        `<g data-rig-feed>${strip(222, 69, 152, 7)}</g><path class="rig-hi" d="M124 59 h92 M222 58.5 h184"/><rect class="rig-port" x="156" y="59" width="30" height="11" rx="2"/>` +
        chamber(163, 61.5) +
        '<rect class="rig-poly" data-rig-part="pump" x="256" y="64" width="78" height="19" rx="5"/><path class="rig-metal" d="M136 86 h28 v3 c0 10 -26 12 -28 0 z"/><path class="rig-trigger" d="M148 88 q4 6 0 10"/>',
    }[kind];
    const feedName = weapon.feed === 'TUBE' ? 'tube' : 'magazine';
    const chamberName = typeof weapon.chamber === 'string' ? weapon.chamber.toLowerCase() : 'unknown';
    const muzzle = { bolt: [412, 67], rifle: [418, 63.5], pump: [412, 61.5] }[kind];
    return (
      `<svg class="weapon-rig" viewBox="0 22 424 124" role="img" data-rig="${kind}" aria-label="Weapon: chamber ${escapeHtml(chamberName)}` +
      `${rounds === null ? '' : `, ${rounds} in ${feedName}`}"><g data-rig-part="body">${body}</g>` +
      `<g data-rig-part="flash" opacity="0" style="transform-origin:${muzzle[0]}px ${muzzle[1]}px"><ellipse class="rig-flash" cx="${muzzle[0] + 7}" cy="${muzzle[1]}" rx="8" ry="2.6"/>` +
      `<path class="rig-flash-prong" d="M${muzzle[0] + 2} ${muzzle[1]} l7 -5 M${muzzle[0] + 2} ${muzzle[1]} l7 5"/></g>` +
      `<circle data-rig-part="smoke" class="rig-smoke" cx="${muzzle[0] + 10}" cy="${muzzle[1] - 2}" r="5" opacity="0"/><g data-rig-part="fx"></g></svg>`
    );
  }
  // The active Ruleset's PanelSystem look (architecture contract §10.5.1): neutral when none is declared, and
  // neutral styles when the looks table is not loaded (the neutral styles share the tactical markup).
  /** @type {Record<string, string>} */
  const NEUTRAL_WIDGETS = {
    party: 'roster',
    unit_list: 'sheet',
    encounter: 'turn-list',
    coordinate_map: 'plain',
    tactical_grid: 'plain',
  };
  /** @type {{ key: string | null, look: unknown } | null} */
  let resolvedPanelLook = null;
  function panelLook() {
    const rulesetId = state.panelProjection?.ruleset_id || null;
    if (!globalThis.SylviaPanelLooks) return null;
    if (!resolvedPanelLook || resolvedPanelLook.key !== rulesetId)
      resolvedPanelLook = { key: rulesetId, look: globalThis.SylviaPanelLooks.resolve(rulesetId) };
    return resolvedPanelLook.look;
  }
  // The PanelWidget style (and its declared fields) a renderer draws with under the active look.
  /** @param {string} renderer */
  function panelWidget(renderer) {
    const look = panelLook();
    return look
      ? globalThis.SylviaPanelLooks.widget(look, renderer)
      : { style: NEUTRAL_WIDGETS[renderer] || 'plain', fields: {} };
  }
  /** @param {JsonRecord} surface */
  function panelContent(surface) {
    if (surface.renderer === 'piece_table') {
      return window.SylviaPieceTable.render(surface.data, surface.actions);
    }
    if (surface.id === ACTION_QUEUE_PANEL_ID && surface.renderer === 'action_queue')
      return sequenceMarkup(state.queuePreviousCards || new Set(), surface.data);
    if (surface.renderer === 'party') return renderPartyPanel(surface.data, surface);
    if (surface.renderer === 'unit_list' && Array.isArray(surface.data?.participants)) {
      return renderCharacterPanel(surface);
    }
    if (surface.renderer === 'encounter') return renderEncounterPanel(surface.data);
    if (surface.renderer === 'inventory') return renderInventoryPanel(surface.data, surface);
    if (surface.renderer === 'generic_inventory') return renderGenericInventoryPanel(surface);
    if (surface.renderer === 'campaign_records') return renderCampaignRecordsPanel(surface);
    if (surface.renderer === 'objectives') return renderObjectivesPanel(surface.data);
    if (['tactical_grid', 'coordinate_map'].includes(surface.renderer)) {
      return renderTacticalGridPanel(surface.data, surface.id);
    }
    if (surface.renderer === 'network_graph') {
      return renderNetworkGraphPanel(surface.data, surface.id);
    }
    return renderGenericPanel(surface.data);
  }
  // Confirmations and short text entry in the app's own dialog shell instead of the browser's prompt
  // boxes. Resolves true/false, or the entered text (null when cancelled). `match` keeps the confirm
  // button disabled until the exact text is typed.
  let askInAppCount = 0;
  /**
   * @param {{ title?: string, message?: string, confirmLabel?: string, cancelLabel?: string, danger?: boolean,
   *   field?: AskField | null }} [options]
   */
  function askInApp({
    title = '',
    message = '',
    confirmLabel = 'OK',
    cancelLabel = 'Cancel',
    danger = false,
    field = null,
  } = {}) {
    const id = `ask-dialog-${++askInAppCount}`;
    const dialog = document.createElement('dialog');
    dialog.className = 'app-dialog ask-dialog';
    if (title) dialog.setAttribute('aria-labelledby', `${id}-title`);
    else dialog.setAttribute('aria-label', confirmLabel);
    if (message) dialog.setAttribute('aria-describedby', `${id}-message`);
    const phrase = field?.match ? `<code class="ask-dialog-phrase">${escapeHtml(field.match)}</code>` : '';
    dialog.innerHTML =
      (title ? `<h2 id="${id}-title">${escapeHtml(title)}</h2>` : '') +
      (message
        ? `<p class="ask-dialog-message${title ? '' : ' ask-dialog-lead'}" id="${id}-message">` +
          `${escapeHtml(message)}</p>`
        : '') +
      phrase +
      (field
        ? (field.label ? `<label for="${id}-field">${escapeHtml(field.label)}</label>` : '') +
          `<input id="${id}-field" type="text" autocomplete="off" spellcheck="false">`
        : '') +
      '<form method="dialog" class="app-dialog-actions">' +
      (cancelLabel ? `<button class="btn btn-secondary" value="cancel">${escapeHtml(cancelLabel)}</button>` : '') +
      `<button class="btn ${danger ? 'btn-danger' : 'btn-primary'}" value="confirm">${escapeHtml(confirmLabel)}` +
      '</button></form>';
    const input = field ? dialog.querySelector('input') : null;
    const confirm = /** @type {HTMLButtonElement} */ (dialog.querySelector('button[value="confirm"]'));
    if (input) {
      // There is an input only when a field was asked for.
      const asked = /** @type {AskField} */ (field);
      input.value = asked.value || '';
      if (!asked.label) input.setAttribute('aria-label', asked.match ? `Type ${asked.match}` : message);
      const check = () => {
        confirm.disabled = asked.match ? input.value !== asked.match : !input.value.trim();
      };
      input.addEventListener('input', check);
      input.addEventListener('keydown', (event) => {
        if (event.key === 'Enter' && !confirm.disabled) {
          event.preventDefault();
          dialog.close('confirm');
        }
      });
      check();
    }
    document.body.appendChild(dialog);
    return new Promise((resolve) => {
      dialog.addEventListener(
        'close',
        () => {
          const accepted = dialog.returnValue === 'confirm';
          const value = input ? input.value : null;
          dialog.remove();
          resolve(input ? (accepted ? value : null) : accepted);
        },
        { once: true },
      );
      dialog.showModal();
      if (input) {
        input.focus();
        input.select();
      } else confirm.focus();
    });
  }
  // Show the Ruleset's proposal before authorizing the exact prepared request.
  /** @param {JsonRecord} proposal */
  function confirmPlayerAction(proposal) {
    if (!proposal.confirmation_required) return Promise.resolve(true);
    const dialog = document.createElement('dialog');
    dialog.className = 'player-action-dialog app-dialog';
    const actorName = proposal.actor?.name;
    const actor = actorName ? `<dl><dt>Actor</dt><dd>${escapeHtml(actorName)}</dd></dl>` : '';
    const fallback = Object.entries(proposal.selection || {})
      .filter(([key]) => !key.endsWith('_revision') && !(actorName && key === 'actor'))
      .map(
        ([key, value]) =>
          `<dt>${escapeHtml(key.replace(/_/g, ' '))}</dt>` +
          `<dd>${escapeHtml(typeof value === 'string' ? value : JSON.stringify(value))}</dd>`,
      )
      .join('');
    const preview = rulesetCardMarkup(proposal.preview, 'action-preview') || `<dl>${fallback}</dl>`;
    dialog.innerHTML =
      `<h2>${escapeHtml(proposal.label || 'Confirm action')}</h2>${actor}${preview}` +
      '<form method="dialog"><button class="btn btn-secondary" value="cancel">Cancel</button>' +
      '<button class="btn btn-primary" value="confirm">Confirm</button></form>';
    document.body.appendChild(dialog);
    return new Promise((resolve) => {
      dialog.addEventListener(
        'close',
        () => {
          const accepted = dialog.returnValue === 'confirm';
          dialog.remove();
          resolve(accepted);
        },
        { once: true },
      );
      dialog.showModal();
    });
  }
  /** @param {JsonRecord} surface */
  function panelMarkup(surface, includeHeader = true) {
    if (surface.loading)
      return (
        `<section class="ruleset-panel" data-panel-id="${escapeHtml(surface.id)}">` +
        `<p class="panel-empty" role="status">${
          surface.loading === 'error'
            ? 'Game panels could not be loaded. Retry loading in the campaign chat.'
            : 'Loading game panels…'
        }</p></section>`
      );
    const content = panelContent(surface);
    if (['encounter', 'inventory'].includes(surface.renderer) && !content) return '';
    const minimum = Number.isInteger(surface.minimum_size) ? surface.minimum_size : 96;
    const preferred = panelSize(surface);
    const header = includeHeader
      ? `<div class="ruleset-panel-header"><span class="ruleset-panel-icon">` +
        `${escapeHtml(surface.icon || '◆')}</span>${escapeHtml(surface.title || surface.id)}</div>`
      : '';
    const hidden = gamePanels().snapshot?.()?.hidden || [];
    const mapShown = (state.panelProjection?.surfaces || []).some(
      (/** @type {JsonRecord} */ item) =>
        ['tactical_grid', 'coordinate_map'].includes(item.renderer) && !hidden.includes(item.id),
    );
    const footerActions = Array.isArray(surface.actions)
      ? surface.actions.filter(
          (action) =>
            // A character sheet offers its own actor, party and message actions as feature tiles.
            (!['party', 'unit_list', 'inventory'].includes(surface.renderer) ||
              !(
                actionBindsActor(action) ||
                messageAction(action) ||
                Object.values(action.bindings || {}).includes('party')
              )) &&
            !(
              mapShown &&
              ['party', 'unit_list', 'encounter'].includes(surface.renderer) &&
              /end.*turn/i.test(action.label || action.id)
            ) &&
            !(surface.renderer === 'piece_table' && Object.values(action.bindings || {}).includes('piece')),
        )
      : [];
    const mapSurface = ['tactical_grid', 'coordinate_map'].includes(surface.renderer);
    const selectedAction = mapSurface
      ? tacticalPreviewState(surface, state.tacticalViews[surface.id] || {}).action
      : null;
    // The map's palette offers its message actions (Hide) as its own buttons.
    const shownActions = mapSurface
      ? footerActions.filter((action) => !actionBindsActor(action) && !messageAction(action))
      : footerActions;
    const contextual = mapSurface
      ? (state.panelProjection?.surfaces || [])
          .filter(
            (/** @type {JsonRecord} */ item) =>
              item.id !== surface.id && ['party', 'unit_list', 'encounter'].includes(item.renderer),
          )
          .flatMap((/** @type {JsonRecord} */ owner) =>
            (owner.actions || [])
              .filter(
                (/** @type {JsonRecord} */ action) =>
                  !actionBindsActor(action) && /end.*turn/i.test(action.label || action.id),
              )
              .map(
                (/** @type {JsonRecord} */ action) =>
                  `<span data-panel-id="${escapeHtml(owner.id)}"><button type="button" class="btn btn-secondary ruleset-panel-action map-end-turn" ` +
                  `data-panel-action-id="${escapeHtml(action.id)}" ${panelActionState(owner, action)}>` +
                  `${escapeHtml(action.label || action.id)}</button></span>`,
              ),
          )
          .join('')
      : '';
    const turnSlot = mapSurface && panelContent(surface).includes('<!--map-turn-end-->');
    const endTurns = turnSlot ? shownActions.filter((action) => /end.*turn/i.test(action.label || action.id)) : [];
    const actions = shownActions
      .filter((action) => !endTurns.includes(action))
      .map(
        (action) =>
          `<button class="btn btn-secondary ruleset-panel-action${mapSurface ? ' map-end-turn' : ''}" type="button" ` +
          `data-panel-action-id="${escapeHtml(action.id || '')}" ${panelActionState(surface, action)}>` +
          `${escapeHtml(mapSurface ? mapActionLabel(surface, action) : action.label || action.id || 'Action')}</button>`,
      )
      .join('');
    const commitDetail = mapSurface && selectedAction ? mapCommitDetail(surface, selectedAction) : '';
    // An off Queue or Commit button carries its reason in the strip itself, beside the button.
    const commitReason = mapSurface && selectedAction ? stripReason(surface, selectedAction) : '';
    const commit =
      mapSurface && selectedAction
        ? `<div class="map-commit-strip">` +
          `<span><strong>${escapeHtml(mapCommitLabel(surface, selectedAction))}</strong>` +
          `<small>${escapeHtml(commitDetail)}</small>` +
          (commitReason && commitReason !== commitDetail
            ? `<small class="map-commit-reason">${escapeHtml(commitReason)}</small>`
            : '') +
          `</span>` +
          `<button type="button" class="btn btn-primary ruleset-panel-action" data-panel-action-id="${escapeHtml(selectedAction.id)}" ` +
          `${panelActionState(surface, selectedAction)}>${sequenceModeActive() ? 'Queue' : 'Commit'} ${escapeHtml(mapCommitLabel(surface, selectedAction))}</button></div>` +
          queueNoteMarkup(surface.id)
        : '';
    return (
      `<section class="ruleset-panel ${surface.id === ACTION_QUEUE_PANEL_ID ? 'ruleset-queue-panel' : ''} ${['tactical_grid', 'coordinate_map'].includes(surface.renderer) ? 'ruleset-map-panel' : surface.renderer === 'party' ? 'ruleset-roster-panel' : surface.renderer === 'unit_list' ? 'ruleset-character-panel' : ''}" data-panel-id="${escapeHtml(surface.id)}" ` +
      `data-panel-widget="${escapeHtml(panelWidget(surface.renderer).style)}" style="min-height:${minimum}px"><div>${header}` +
      `<div class="ruleset-panel-content" data-panel-size-id="${escapeHtml(surface.id)}" ` +
      `style="height:${preferred}px;min-height:${minimum}px">${
        mapSurface
          ? content.replace(
              '<!--map-turn-end-->',
              contextual || endTurns.length
                ? `<span class="map-turn-end">${contextual}${endTurns
                    .map(
                      (action) =>
                        `<button class="btn btn-secondary ruleset-panel-action map-end-turn" type="button" ` +
                        `data-panel-action-id="${escapeHtml(action.id)}" ${panelActionState(surface, action)}>${escapeHtml(action.label || action.id)}</button>`,
                    )
                    .join('')}</span>`
                : '',
            )
          : content + queueNoteMarkup(surface.id)
      }</div>` +
      (mapSurface
        ? `<div class="map-command-deck">${mapSpellRow(surface)}<div class="map-command-row">${mapActionPalette(surface)}${actions}${content.includes('<!--map-turn-end-->') ? '' : contextual}</div>${commit}</div>`
        : actions
          ? `<div class="ruleset-panel-actions contextual-action-bar" aria-label="Available actions">${actions}</div>`
          : '') +
      `</div></section>`
    );
  }
  // Scroll positions a panel redraw would lose: every scrolled element around the panels (the panel column) and each
  // panel's content, by panel id.
  /** @param {PanelElement} container */
  function capturePanelScroll(container) {
    /** @type {{ node: HTMLElement, top: number, left: number }[]} */
    const around = [];
    for (let node = container.parentElement; node; node = node.parentElement) {
      if (node.scrollTop || node.scrollLeft) around.push({ node, top: node.scrollTop, left: node.scrollLeft });
    }
    const panels = new Map(
      /** @type {[string, { top: number, left: number }][]} */ (
        Array.from(container.querySelectorAll('[data-panel-id] .ruleset-panel-content'), (content) => [
          /** @type {PanelElement} */ (content.closest('[data-panel-id]')).dataset.panelId,
          { top: content.scrollTop, left: content.scrollLeft },
        ])
      ).filter(([, place]) => place.top || place.left),
    );
    return { around, panels };
  }
  /** @param {PanelElement} container @param {ReturnType<typeof capturePanelScroll>} saved */
  function restorePanelScroll(container, saved) {
    for (const [panelId, place] of saved.panels) {
      const content = container.querySelector(`[data-panel-id="${CSS.escape(panelId)}"] .ruleset-panel-content`);
      if (content) Object.assign(content, { scrollTop: place.top, scrollLeft: place.left });
    }
    for (const { node, top, left } of saved.around) {
      if (node.isConnected) Object.assign(node, { scrollTop: top, scrollLeft: left });
    }
  }
  // A redraw replaces every button, and the browser drops a click whose button went between the press
  // and its release. The same button drawn again takes the press; if it is off by then, it says why.
  // A touch presses whatever is there when it lifts, so only the mouse needs this.
  /** @type {{ button: HTMLButtonElement, key: string } | null} */
  let pressedControl = null;
  let pressesKept = false;
  /** @param {Element} container @param {HTMLButtonElement} button */
  function controlKey(container, button) {
    const key = (/** @type {HTMLButtonElement} */ item) =>
      JSON.stringify([
        item.closest('[data-panel-id]')?.getAttribute('data-panel-id'),
        Object.entries(item.dataset).sort(),
      ]);
    const own = key(button);
    const same = Array.from(container.querySelectorAll('button')).filter((item) => key(item) === own);
    return JSON.stringify([own, same.indexOf(button)]);
  }
  /** @param {PanelElement} container */
  function keepPressAcrossRedraw(container) {
    if (pressesKept || typeof container.addEventListener !== 'function') return;
    pressesKept = true;
    const under = (/** @type {Event} */ event) => {
      const button = /** @type {Element | null} */ (event.target)?.closest?.('button');
      return button && container.contains(button) ? button : null;
    };
    container.addEventListener('pointerdown', (/** @type {PointerEvent} */ event) => {
      const button = event.button === 0 && event.pointerType === 'mouse' ? under(event) : null;
      pressedControl = button && !button.disabled ? { button, key: controlKey(container, button) } : null;
    });
    container.addEventListener('pointerup', (/** @type {PointerEvent} */ event) => {
      const pressed = pressedControl;
      pressedControl = null;
      const button = under(event);
      if (!pressed || pressed.button.isConnected || !button || controlKey(container, button) !== pressed.key) return;
      if (button.disabled) setInlineStatus(button.title || 'That changed as you pressed it.', 'panels');
      else button.click();
    });
  }
  /** @param {JsonRecord | null} projection */
  function renderRulesetPanelProjection(projection) {
    projection = queueProjection(projection);
    if (window.__sylviaPanelContext && state.activeSessionId) ensureSessionActivity();
    const host = $('ruleset-panel-host');
    const container = /** @type {PanelElement} */ ($('ruleset-panels'));
    const savedShotControls = captureShotControls(container);
    const savedMapTools = captureMapTools(container);
    const savedPreviewHeights = captureTacticalPreviewHeights(container, projection);
    const nextPanelRenderContext = panelRenderScope(projection);
    const sameCharacterScope =
      panelRenderContext &&
      nextPanelRenderContext &&
      panelRenderContext.campaignId === nextPanelRenderContext.campaignId &&
      panelRenderContext.sessionId === nextPanelRenderContext.sessionId &&
      panelRenderContext.rulesetId === nextPanelRenderContext.rulesetId;
    const savedCharacterFocus = sameCharacterScope ? captureCharacterFocus(container) : null;
    // Native disclosure toggles can still be queued when another projection redraws the DOM.
    if (sameCharacterScope && !window.__sylviaPanelContext) {
      container.querySelectorAll('[data-character-expansion]').forEach((details) => {
        applyPanelSelection(details.closest('[data-panel-id]')?.dataset.panelId, {
          expansion: { id: details.dataset.characterExpansion, open: details.open },
        });
      });
    }
    const savedCharacterGroups = sameCharacterScope
      ? Array.from(container.querySelectorAll('[data-character-stat]'), (details) => ({
          surfaceId: details.closest('[data-panel-id]')?.dataset.panelId,
          stat: details.dataset.characterStat,
          open: details.open,
          focused: document.activeElement === details.querySelector('summary'),
        }))
      : [];
    // A redraw replaces every panel. Within the same campaign and session, keep where the player had scrolled: the
    // column the panels sit in and each panel's own content.
    const savedScroll = sameCharacterScope ? capturePanelScroll(container) : null;
    const nativeProjection = nativePanelProjection(projection);
    if (state.panelProjectionSource !== nativeProjection) state.panelActionChecks.clear();
    state.panelProjectionSource = nativeProjection;
    state.panelProjection = projection;
    // Who has a portrait is read again only when the campaign or its cast changes.
    const portraits = window.SylviaPortraits;
    if (portraits) {
      portraits.configure(() => state.bridge);
      void portraits.update(projection);
    }
    if (globalThis.SylviaPanelLooks) globalThis.SylviaPanelLooks.apply(document.documentElement, panelLook());
    state.foldedActions = sameCharacterScope ? foldedActions(container) : new Set();
    state.queuePreviousCards = new Set(
      Array.from(container.querySelectorAll('[data-sequence-step]'), (node) => node.dataset.sequenceStep),
    );
    const markup = gamePanels().markup(projection);
    applySidebarWidth();
    const effectsNotice = projection?.shot_effects?.some((/** @type {JsonRecord} */ record) => record.unavailable)
      ? '<p class="shot-effects-notice" role="status">Some shot effects are unavailable. The action result is saved.</p>'
      : '';
    const pendingCommand = pendingPanelCommand();
    const recovery =
      pendingCommand && state.bridge?.panel_action_receipt
        ? `<div class="panel-action-recovery" role="status"><span>The last action's reply was not confirmed.</span>` +
          `<button type="button" class="btn btn-secondary btn-sm" data-panel-recover ${state.panelCommitPending || selectedSessionIsWorking() ? 'disabled' : ''}>Recover action</button>` +
          (state.panelRecoveryAbsent === pendingCommand.operation_id
            ? '<button type="button" class="btn btn-secondary btn-sm" data-panel-retry-original>Retry original action</button><button type="button" class="btn btn-secondary btn-sm" data-panel-dismiss-recovery>Dismiss</button>'
            : '') +
          '</div>'
        : '';
    const queueIssueKey = (/** @type {PanelElement} */ issue) =>
      JSON.stringify([
        issue.closest('.action-sequence')?.dataset.sequenceId,
        issue.closest('.sequence-step')?.querySelector('[data-sequence-step]')?.dataset.sequenceStep || null,
        issue.querySelector('p')?.textContent,
      ]);
    const openQueueIssues = new Set(Array.from(container.querySelectorAll('.sequence-issue[open]'), queueIssueKey));
    const previousList = container.querySelector('.sequence-cards');
    const queueScroll = previousList
      ? {
          top: previousList.scrollTop,
          atEnd: previousList.scrollTop + previousList.clientHeight >= previousList.scrollHeight - 2,
        }
      : null;
    disconnectTacticalObservers();
    keepPressAcrossRedraw(container);
    container.innerHTML = recovery + markup + effectsNotice;
    placeControlPicks(projection, container);
    for (const saved of savedCharacterGroups) {
      const panel = container.querySelector(`[data-panel-id="${CSS.escape(/** @type {string} */ (saved.surfaceId))}"]`);
      const details = panel?.querySelector(`[data-character-stat="${CSS.escape(saved.stat)}"]`);
      if (details) {
        details.open = saved.open;
        if (saved.focused) details.querySelector('summary')?.focus({ preventScroll: true });
      }
    }
    if (savedCharacterFocus) {
      const focused = container
        .querySelector(`[data-panel-id="${CSS.escape(savedCharacterFocus.surfaceId)}"]`)
        ?.querySelector(savedCharacterFocus.selector);
      focused?.focus({ preventScroll: true });
      // Words being typed go on from their end.
      const field = /** @type {any} */ (focused);
      if (field?.type === 'text') field.setSelectionRange(field.value.length, field.value.length);
    }
    container.querySelectorAll('.sequence-issue').forEach((issue) => {
      issue.open = openQueueIssues.has(queueIssueKey(issue));
    });
    const nextList = container.querySelector('.sequence-cards');
    if (nextList && queueScroll) nextList.scrollTop = queueScroll.atEnd ? nextList.scrollHeight : queueScroll.top;
    wireSequence(container);
    container.querySelector('[data-panel-recover]')?.addEventListener('click', () => void recoverPanelAction());
    container
      .querySelector('[data-panel-retry-original]')
      ?.addEventListener('click', () => void recoverPanelAction(true));
    container
      .querySelector('[data-panel-dismiss-recovery]')
      ?.addEventListener('click', () => void recoverPanelAction(false, true));
    panelRenderContext = nextPanelRenderContext;
    restoreShotControls(container, savedShotControls, nextPanelRenderContext);
    restoreMapTools(container, savedMapTools, nextPanelRenderContext);
    host.hidden = !(markup || recovery || effectsNotice);
    gamePanels().wire(container);
    container.querySelectorAll('[data-equipment-slot]').forEach((select) => {
      select.addEventListener('change', () => {
        const surfaceId = select.closest('[data-panel-id]')?.dataset.panelId;
        const key = JSON.stringify([surfaceId, select.dataset.equipmentOwner, select.dataset.equipmentSet]);
        const draft = state.equipmentDrafts.get(key);
        if (!draft) return;
        const [item, serial] = select.value ? JSON.parse(select.value) : ['', null];
        draft[select.dataset.equipmentSlot] = item;
        draft[select.dataset.equipmentSlot === 'main_hand' ? 'main_copy' : 'off_copy'] = serial;
        if (
          select.dataset.equipmentSlot === 'main_hand' &&
          // Panel controls exist only when a projection drew them.
          /** @type {JsonRecord} */ (projection).surfaces
            .find((/** @type {JsonRecord} */ item) => item.id === surfaceId)
            ?.data?.equipment?.weapons?.find((/** @type {JsonRecord} */ weapon) => weapon.id === item)?.hands === 2
        ) {
          draft.off_hand = item;
          draft.off_copy = serial;
        }
        renderRulesetPanelProjection(projection);
      });
    });
    container.querySelectorAll('[data-inventory-character]').forEach((select) => {
      select.addEventListener('change', () => {
        const surfaceId = select.closest('[data-panel-id]')?.dataset.panelId;
        gamePanels().choose(surfaceId, { character: select.value });
        renderRulesetPanelProjection(projection);
      });
    });
    container.querySelectorAll('[data-shot-visual], [data-shot-volume], [data-shot-muted]').forEach((control) =>
      control.addEventListener('change', () => {
        const patch = control.hasAttribute('data-shot-visual')
          ? { visual: control.value }
          : control.hasAttribute('data-shot-volume')
            ? { volume: Number(control.value) / 100 }
            : { muted: control.checked };
        if (patch.visual && patch.visual !== 'motion') cancelRigRuns();
        void Promise.resolve(gamePanels().configureEffects(patch)).catch((error) => {
          setInlineStatus(friendlyCommandError('Effects settings could not be updated', error), 'panels');
        });
      }),
    );
    container.querySelectorAll('[data-shot-skip]').forEach((button) => {
      button.addEventListener('click', () => {
        cancelRigRuns();
        void Promise.resolve(gamePanels().skipEffects()).then(animateShots);
      });
    });
    container.querySelectorAll('[data-character-actor]').forEach((select) => {
      select.addEventListener('change', () => {
        const surfaceId = select.closest('[data-panel-id]')?.dataset.panelId;
        gamePanels().choose(surfaceId, { character: select.value || null });
        renderRulesetPanelProjection(projection);
        container.querySelector('[data-character-actor]')?.focus({ preventScroll: true });
      });
    });
    container.querySelectorAll('[data-party-select-actor]').forEach((button) => {
      button.addEventListener('click', () => {
        const surfaceId = button.closest('[data-panel-id]')?.dataset.panelId;
        gamePanels().choose(surfaceId, { character: button.dataset.partySelectActor });
        renderRulesetPanelProjection(projection);
        container
          .querySelector(`[data-party-select-actor="${CSS.escape(button.dataset.partySelectActor)}"]`)
          ?.focus({ preventScroll: true });
      });
    });
    container.querySelectorAll('[data-grimoire-cast]').forEach((button) => {
      button.addEventListener('click', () => {
        const surface = projection?.surfaces.find(
          (/** @type {JsonRecord} */ item) => item.id === button.dataset.grimoireMap,
        );
        if (!surface) return;
        const view = (state.tacticalViews[surface.id] ||= {
          zoom: 1,
          scrollLeft: 0,
          scrollTop: 0,
          coverInfo: false,
          selectedGeometry: null,
          initialFocus: true,
        });
        const action = surface.actions?.find(
          (/** @type {JsonRecord} */ item) => item.id === button.dataset.grimoireCast,
        );
        const bodyId = button.dataset.grimoireActor || null;
        const choice = button.dataset.grimoireSpell
          ? { spell: button.dataset.grimoireSpell, slot: button.dataset.grimoireSlot }
          : null;
        const reason = action
          ? spellCardBlockedReason(
              surface,
              action,
              bodyId,
              choice || { spell: action.params?.spell, slot: action.params?.slot_resource },
            )
          : 'This spell is no longer offered.';
        if (reason) {
          panelStatus(reason);
          return;
        }
        // Preserve a chosen creature only for single-recipient casts.
        const next = {
          ...tacticalActorChoice(surface, bodyId),
          targets: [],
          ...(Object.values(action.bindings || {}).includes('target') ? {} : { target: null, aim_point: null }),
        };
        Object.assign(tacticalSelection(surface), next);
        gamePanels().choose(surface.id, next);
        view.previewActionId = button.dataset.grimoireCast;
        if (choice) view.castChoice = choice;
        renderRulesetPanelProjection(projection);
        document
          .querySelector(
            `[data-panel-id="${CSS.escape(surface.id)}"] [data-tactical-action="${CSS.escape(button.dataset.grimoireCast)}"]` +
              (choice ? `[data-cast-spell="${CSS.escape(choice.spell)}"]` : ''),
          )
          ?.focus({ preventScroll: true });
      });
    });
    // A prepared spell the map can't cast starts the player's message: they add the target and send.
    container.querySelectorAll('[data-grimoire-ask]').forEach((button) => {
      button.addEventListener('click', () => {
        const input = /** @type {HTMLTextAreaElement | null} */ (document.getElementById('player-input'));
        if (!input) return;
        const line = `I cast ${button.dataset.grimoireAsk} on `;
        const kept = input.value.trimEnd();
        input.value = kept ? `${kept}\n${line}` : line;
        input.dispatchEvent(new Event('input', { bubbles: true }));
        if (input.disabled) {
          selectedStatus(
            selectedActivity(),
            `“${line.trim()}” is waiting in the message box; finish it once Sylvia has replied.`,
            'panels',
          );
          return;
        }
        input.focus();
        input.setSelectionRange(input.value.length, input.value.length);
      });
    });
    // A message action fills the player's message box; it never sends anything by itself.
    container.querySelectorAll('[data-say-action]').forEach((button) => {
      button.addEventListener('click', () => {
        const surface = projection?.surfaces.find(
          (/** @type {JsonRecord} */ item) => item.id === button.dataset.saySurface,
        );
        const action = surface?.actions?.find((/** @type {JsonRecord} */ item) => item.id === button.dataset.sayAction);
        if (!surface || typeof action?.say !== 'string') return;
        const actorId = button.dataset.sayActor;
        const reason = actorId ? wordsReason(surface, action, actorId) : panelActionBlockedReason(surface, action);
        if (reason) {
          selectedStatus(selectedActivity(), reason, 'panels');
          return;
        }
        sayToGm(action.say);
      });
    });
    // A feature tile whose action needs a target readies it on the map for its character.
    container.querySelectorAll('[data-ready-map-action]').forEach((button) => {
      button.addEventListener('click', () => {
        const surface = projection?.surfaces.find(
          (/** @type {JsonRecord} */ item) => item.id === button.dataset.readyMap,
        );
        const action = surface?.actions?.find(
          (/** @type {JsonRecord} */ item) => item.id === button.dataset.readyMapAction,
        );
        const actorId = button.dataset.readyActor || '';
        const reason =
          surface && action ? panelFeatureReason(surface, action, actorId) : 'This action is no longer offered.';
        if (reason || !surface || !action) {
          selectedStatus(selectedActivity(), reason, 'panels');
          return;
        }
        readyMapAction(surface, mapBodyForActor(actorId)?.id || null, action.id);
        void gamePanels().reveal(surface.id);
        renderRulesetPanelProjection(projection);
        document
          .querySelector(
            `[data-panel-id="${CSS.escape(surface.id)}"] [data-tactical-action="${CSS.escape(action.id)}"]`,
          )
          ?.focus({ preventScroll: true });
      });
    });
    container.querySelectorAll('[data-operator-pick]').forEach((button) => {
      button.addEventListener('click', () => {
        const surfaceId = button.closest('[data-panel-id]')?.dataset.panelId;
        gamePanels().choose(surfaceId, { character: button.dataset.operatorPick });
        renderRulesetPanelProjection(projection);
        container
          .querySelector(`[data-operator-pick="${CSS.escape(button.dataset.operatorPick)}"]`)
          ?.focus({ preventScroll: true });
      });
    });
    container.querySelectorAll('[data-character-action-panel]').forEach((button) => {
      button.addEventListener('click', () => void gamePanels().reveal(button.dataset.characterActionPanel));
    });
    container.querySelectorAll('[data-character-expansion]').forEach((details) => {
      details.addEventListener('toggle', () => {
        if (!details.isConnected) return;
        const id = details.dataset.characterExpansion;
        if (characterInspection().expanded.includes(id) === details.open) return;
        gamePanels().choose(details.closest('[data-panel-id]')?.dataset.panelId, {
          expansion: { id, open: details.open },
        });
      });
    });
    window.SylviaTileTable?.attach(
      container,
      () => {
        panelChecks = checkButtons();
        const { activeCampaignId, activeSessionId } = state;
        if (activeCampaignId && activeSessionId) void followButtons(activeCampaignId, activeSessionId);
      },
      () =>
        !state.panelCommitPending &&
        !panelIntentPending() &&
        !pendingPanelCommand() &&
        !selectedSessionIsWorking() &&
        !campaignDisplayPending(),
    );
    container
      .querySelectorAll('[data-show-queue]')
      .forEach((button) => button.addEventListener('click', () => window.SylviaShell?.revealQueuedActions?.()));
    new Set([
      ...container.querySelectorAll('[data-panel-action-id]'),
      ...container.querySelectorAll('[data-table-discard]'),
    ]).forEach((button) => {
      button.addEventListener('click', async () => {
        const blocked = panelGateReason();
        if ('opensChoices' in button.dataset) {
          if (!openChoicesCard(button.dataset.panelActorId)) setInlineStatus(button.title, 'panels');
          return;
        }
        if (blocked) setInlineStatus(blocked, 'panels');
        if (
          blocked ||
          button.disabled ||
          !state.activeCampaignId ||
          !state.activeSnapshot ||
          (!sequenceModeActive() && (!state.bridge.execute_panel_action || !state.bridge.preview_panel_action))
        )
          return;
        const activity = selectedActivity();
        const campaignId = state.activeCampaignId;
        const panel = /** @type {PanelElement} */ (button.closest('[data-panel-id]'));
        const sessionId = state.activeSessionId;
        // Panel controls exist only when a projection drew them.
        const surface = /** @type {JsonRecord} */ (projection).surfaces.find(
          (/** @type {JsonRecord} */ entry) => entry.id === panel.dataset.panelId,
        );
        const action =
          surface && Array.isArray(surface.actions)
            ? surface.actions.find((/** @type {JsonRecord} */ entry) => entry.id === button.dataset.panelActionId)
            : null;
        const refusal = action
          ? panelActionBlockedReason(surface, action, button.dataset.panelActorId, button.dataset.panelPieceId)
          : 'Not available right now.';
        if (refusal) {
          setInlineStatus(refusal, 'panels');
          return;
        }
        button.disabled = true;
        const selection = JSON.parse(
          JSON.stringify(
            panelActionSelection(surface, action, button.dataset.panelActorId, button.dataset.panelPieceId),
          ),
        );
        const projectionRevision = /** @type {JsonRecord} */ (projection).revision;
        const pendingIntent = { campaignId, sessionId };
        state.panelIntentPending = pendingIntent;
        try {
          if (sequenceModeActive()) {
            const command = {
              campaign_id: campaignId,
              session_id: sessionId,
              surface_id: surface.id,
              panel_action_id: action.id,
              operation_id: `panel-${crypto.randomUUID()}`,
              selection,
            };
            if (window.__sylviaPanelContext) await state.bridge.queue_panel_action(command);
            else
              await appendQueuedAction(
                {
                  operation_id: command.operation_id,
                  source: { kind: 'panel', surface_id: surface.id, action_id: action.id },
                  selection,
                },
                { flush: action.response_policy === 'automatic' },
              );
            // A feature tile is named by its name alone, not with the uses left beside it.
            const named = button.querySelector?.('.feature-name')?.textContent?.trim() || button.textContent?.trim();
            state.queueNote = {
              sessionId,
              surfaceId: surface.id,
              text: ['tactical_grid', 'coordinate_map'].includes(surface.renderer)
                ? `Queued ${mapCommitLabel(surface, action)}`
                : button.dataset.queueNote || `Queued ${named || action.label || action.id}`,
            };
            return;
          }
          // Streamed mechanics can advance after the last full campaign refresh.
          const actionSnapshot = await state.bridge.snapshot(campaignId);
          if (selectedActivityMatches(activity)) state.activeSnapshot = actionSnapshot;
          const command = {
            campaign_id: campaignId,
            surface_id: panel.dataset.panelId,
            panel_action_id: button.dataset.panelActionId,
            operation_id: `panel-${crypto.randomUUID()}`,
            expected_revision: actionSnapshot.revision,
            selection,
            session_id: sessionId,
          };
          if (!selectedActivityMatches(activity) || !panelActionStillCurrent(command, projectionRevision)) return;
          const proposal = await state.bridge.preview_panel_action(command);
          if (
            !selectedActivityMatches(activity) ||
            !panelActionStillCurrent(command, projectionRevision) ||
            !(await confirmPlayerAction(proposal))
          )
            return;
          if (
            !selectedActivityMatches(activity) ||
            selectedSessionIsWorking() ||
            !panelActionStillCurrent(command, projectionRevision)
          )
            return;
          const confirmedCommand = { ...command, confirmation: proposal.confirmation };
          localStorage.setItem(panelRecoveryKey(), JSON.stringify(confirmedCommand));
          state.panelCommitPending = true;
          const receipt = await state.bridge.execute_panel_action(confirmedCommand);
          if (receipt.status === 'committed') controllers.tutorials?.notify('action-committed', sessionId);
          if (selectedActivityMatches(activity)) clearPanelRecovery();
          if (receipt.status !== 'failed' && surface.renderer === 'inventory') state.equipmentDrafts?.clear();
          selectedStatus(
            activity,
            receipt.status === 'failed' ? 'Panel action failed' : 'Panel action completed',
            'panels',
          );
          if (selectedActivityMatches(activity)) {
            try {
              await refreshSelectedCampaign();
            } catch {
              selectedStatus(activity, 'Action saved; refresh the campaign display', 'panels');
            }
          }
          await respondToPlayerAction(campaignId, sessionId, command.operation_id);
        } catch (error) {
          // Said even where a newer reply has begun since the press: a press never fails in silence.
          if (sessionStillOpen(campaignId, sessionId))
            setInlineStatus(friendlyCommandError('Panel action could not be completed', error), 'panels');
        } finally {
          if (state.panelIntentPending === pendingIntent) state.panelIntentPending = null;
          state.panelCommitPending = false;
          button.disabled = false;
          // The controls were drawn off while this action was sending; draw them again for the session
          // even when the action ran the GM's turn and that turn is a newer activity.
          if (sessionStillOpen(campaignId, sessionId)) await renderRulesetPanels(campaignId, true);
        }
      });
    });
    container.querySelectorAll('[data-weapon-reload]').forEach((button) => {
      button.addEventListener('click', () => {
        void queueWeaponReload(button);
      });
    });
    wireTacticalGrid(container, projection, savedPreviewHeights);
    wireNetworkGraph(container, projection);
    checkButtons = () => refreshPanelActionChecks(projection, container).catch(() => {});
    panelChecks = checkButtons();
    container.querySelectorAll('[data-panel-size-id]').forEach((content) => {
      if (window.__sylviaPanelContext) return;
      /** @type {number | null} */
      let resizeStart = null;
      content.addEventListener('mousedown', (event) => {
        const rect = content.getBoundingClientRect();
        resizeStart =
          event.button === 0 &&
          getComputedStyle(content).resize !== 'none' &&
          event.clientX >= rect.right - 18 &&
          event.clientY >= rect.bottom - 18
            ? Math.round(rect.height)
            : null;
      });
      content.addEventListener('mouseup', () => {
        const previousHeight = resizeStart;
        resizeStart = null;
        if (previousHeight === null) return;
        const height = Math.round(content.getBoundingClientRect().height);
        if (height === previousHeight) return;
        void gamePanels().changed({ type: 'size', panelId: content.dataset.panelSizeId, height });
      });
    });
    if (savedScroll) restorePanelScroll(container, savedScroll);
    playCommittedRigMotion(projection, container);
    // Let replacement maps paint before the shared audio and visual timeline starts.
    if (!gamePanels().presentEffects(projection, animateShots)) animateShots();
  }
  // The rules' checks of the buttons drawn last.
  /** @type {Promise<void>} */
  let panelChecks = Promise.resolve();
  /** Asks for the rules' checks that the panels drawn last don't have yet. */
  let checkButtons = () => Promise.resolve();
  /** The chat whose buttons are being followed. @type {{ campaignId: string, sessionId: string } | null} */
  let buttonsFollowed = null;
  // The owner's count from before the panels now shown were read.
  /** @type {string | undefined} */
  let drawnAt;
  /**
   * While the reads of an open campaign's panels fail: which campaign, session and opening, and since when.
   * @type {{ scope: string, since: number, cleared: boolean } | null}
   */
  let panelsFailing = null;
  // How long the reads may fail before the player is told and can press Retry. They go on behind that.
  const PANELS_UNREAD_MS = 10_000;
  /**
   * The owner's count of the changes a page shows, and whether it holds the campaign for work of its own.
   * It reads nothing of the campaign for this. Null when it can't be asked. A panel window asks nothing: it
   * is given what the main window draws.
   * @param {string} campaignId @param {string | null | undefined} sessionId
   * @returns {Promise<{ count: string, busy: boolean } | null>}
   */
  async function ownerChanges(campaignId, sessionId) {
    if (!sessionId || window.__sylviaPanelContext) return null;
    try {
      const { epoch, campaign, gated, busy } = await state.bridge.display_changes(campaignId, sessionId);
      return { count: JSON.stringify([epoch, campaign, gated]), busy: busy === true };
    } catch {
      return null;
    }
  }
  /** Ask again for every check that was refused, here and in the panel windows. */
  function checkRefusedButtonsAgain() {
    for (const [key, check] of state.panelActionChecks)
      if (check.available === false && !check.pending) state.panelActionChecks.delete(key);
    panelChecks = checkButtons();
    state.panelChecksAgain += 1;
    publishPanelWorkspace();
  }
  /**
   * Follow the owner after the panels were drawn or their buttons checked, until it is free and nothing moved.
   * After a reply it can hold the campaign for work of its own, with every button off, for as long as that
   * takes, and it can begin that between the read of the panels and the checks of their buttons. Each time its
   * count moves the panels are read again. During a reply the poll reads them, so this only waits.
   * @param {string} campaignId @param {string} sessionId
   */
  async function followButtons(campaignId, sessionId) {
    if (window.__sylviaPanelContext || !state.bridge?.display_changes) return;
    if (buttonsFollowed?.campaignId === campaignId && buttonsFollowed.sessionId === sessionId) return;
    const mine = (buttonsFollowed = { campaignId, sessionId });
    const open = () =>
      buttonsFollowed === mine && state.activeCampaignId === campaignId && state.activeSessionId === sessionId;
    await panelChecks;
    while (open()) {
      const now = selectedSessionIsWorking() ? null : await ownerChanges(campaignId, sessionId);
      if ((now || panelsFailing) && open() && !selectedSessionIsWorking()) {
        // Panels that failed to load are read again even when the owner's count can't be asked.
        if (!now || now.count !== drawnAt) {
          drawnAt = now?.count;
          const drawn = await drawRulesetPanels(campaignId, false, null, readRulesetPanels(campaignId));
          // Work that began and ended since the last read leaves the panels as they were, but the checks of
          // their buttons may have been refused meanwhile.
          if (drawn === undefined && now && !now.busy && open()) checkRefusedButtonsAgain();
          await panelChecks;
        } else if (!now.busy) break;
      }
      await new Promise((resolve) => setTimeout(resolve, 500));
    }
    if (buttonsFollowed === mine) buttonsFollowed = null;
  }
  /**
   * @param {string} campaignId @param {boolean} [force] @param {string | null} [loadId]
   * @param {Promise<JsonRecord> | null} [read] a panel read already made, drawn in place of a new one
   * @returns {Promise<boolean | undefined>}
   */
  async function renderRulesetPanels(campaignId, force = false, loadId = null, read = null) {
    const sessionId = state.activeSessionId;
    if (read || !campaignId || !sessionId || !state.bridge?.campaign_panels || !state.bridge.display_changes)
      return drawRulesetPanels(campaignId, force, loadId, read);
    // Counted before the panels are read, so nothing that changes meanwhile is missed.
    const before = await ownerChanges(campaignId, sessionId);
    if (state.activeCampaignId !== campaignId || state.activeSessionId !== sessionId) return;
    const drawn = await drawRulesetPanels(campaignId, force, loadId);
    // Panels that weren't drawn keep the older count, so what moved since then is still followed up.
    if (drawn) drawnAt = before?.count;
    void followButtons(campaignId, sessionId);
    return drawn;
  }
  /**
   * The owner's panel projection for the campaign, read now.
   * @param {string} campaignId @param {string | null} [loadId]
   * @returns {Promise<JsonRecord>}
   */
  function readRulesetPanels(campaignId, loadId = null) {
    const read = state.bridge.campaign_panels(campaignId, gamePanels().effectRevision(), loadId);
    panelReadOrder.set(read, ++state.panelProjectionRequestId);
    return read;
  }
  // When each panel read began. A read made earlier and drawn later (the poll reads the panels
  // before the story) must never replace one begun after it: the earlier read can hold controls
  // captured while Sylvia was still responding, with every action off, at the same revision.
  /** @type {WeakMap<Promise<JsonRecord>, number>} */
  const panelReadOrder = new WeakMap();
  /**
   * The owner's options for the panels at `revision`, counting the queue's waiting steps. Null when
   * the host has none to give, or gave none: every control is then unanswered, and the panels draw
   * by their hints. An answer that failed to arrive is counted among the app's own faults.
   * @param {string} campaignId @param {number} revision @returns {Promise<JsonRecord | null>}
   */
  async function readPanelOptions(campaignId, revision) {
    if (typeof state.bridge.player_options !== 'function') return null;
    const [queued, asked] = [queuedAhead(), queueAsked()];
    const options = await state.bridge
      .player_options({ campaign_id: campaignId, ...(queued.length ? { queued } : {}) })
      .catch(() => null);
    if (options?.campaign_id !== campaignId || !Array.isArray(options.characters)) {
      window.SylviaLocalDiagnostics?.record('panel_options_unread');
      return null;
    }
    // Read at a later revision than the panels: the next panel read is on its way and draws again.
    // A panel window is given the main window's answers, which say which queue they were asked about.
    return options.revision >= revision ? { queue_asked: asked, ...options } : null;
  }
  /** @type {string | null} */
  let answersBehind = null;
  /**
   * Read the answers for panels already drawn at `revision`, and draw those panels again with them.
   * One read for each saved state: the draws of a long reply neither repeat it nor drop it.
   * @param {string} campaignId @param {number} revision
   */
  async function readAnswersBehind(campaignId, revision) {
    const wanted = JSON.stringify([campaignId, revision]);
    if (answersBehind === wanted) return;
    answersBehind = wanted;
    const answers = await readPanelOptions(campaignId, revision);
    if (answersBehind === wanted) answersBehind = null;
    const drawn = state.panelProjection;
    // The end of the run reads its own, and a newer state has its own read on the way.
    if (!answers || !state.sequencePending || drawn?.campaign_id !== campaignId || drawn.revision !== revision) return;
    state.panelOptions = answers;
    state.panelProjectionKey = null;
    renderRulesetPanelProjection(drawn);
  }
  /**
   * The newest read of the panels failed. They are read again until they are drawn, even if nothing moves.
   * An opening that waits for them says so at once; otherwise the panels are empty for a while first.
   * @param {string} campaignId @param {string | null} sessionId
   * @param {string | null} loadId the opening that asked for this read
   */
  function panelReadFailed(campaignId, sessionId, loadId) {
    state.panelProjectionKey = null;
    drawnAt = undefined;
    const opening = selectedCampaignOpening();
    const scope = JSON.stringify([campaignId, sessionId, opening?.id]);
    if (panelsFailing?.scope !== scope) panelsFailing = { scope, since: Date.now(), cleared: false };
    const waited = Date.now() - panelsFailing.since >= PANELS_UNREAD_MS;
    if (sessionId && (loadId ? opening?.id === loadId : waited || opening?.panels === 'error') && panelsUnread()) {
      if (state.panelProjection?.loading !== 'error')
        renderRulesetPanelProjection(gamePanels().loading(campaignId, sessionId, 'error'));
    } else if (!loadId && !panelsFailing.cleared) {
      panelsFailing.cleared = true;
      renderRulesetPanelProjection(null);
    }
    if (sessionId) void followButtons(campaignId, sessionId);
  }
  /**
   * @param {string} campaignId @param {boolean} [force] @param {string | null} [loadId]
   * @param {Promise<JsonRecord> | null} [read] a panel read already made, drawn in place of a new one
   * @returns {Promise<boolean | undefined>}
   */
  async function drawRulesetPanels(campaignId, force = false, loadId = null, read = null) {
    if (!campaignId || !state.bridge || !state.bridge.campaign_panels) {
      ++state.panelProjectionRequestId;
      renderRulesetPanelProjection(null);
      return true;
    }
    const selectedSession = state.activeSessionId;
    const pending = read || readRulesetPanels(campaignId, loadId);
    const requestId = panelReadOrder.get(pending) ?? ++state.panelProjectionRequestId;
    try {
      const projection = await pending;
      const sequence =
        selectedSession &&
        state.activeSessionRole === 'dm' &&
        state.bridge.action_sequence &&
        !window.__sylviaPanelContext
          ? await state.bridge.action_sequence({ session_id: selectedSession })
          : null;

      if (
        requestId !== state.panelProjectionRequestId ||
        state.activeCampaignId !== campaignId ||
        state.activeSessionId !== selectedSession
      )
        return;
      state.actionSequence = sequence;
      if (state.panelProjection?.campaign_id === campaignId && projection.revision < state.panelProjection.revision)
        return;
      // While the queue runs, and through the reply that tells it, every control is off: what a step
      // changed is drawn at once, over the answers of before it, and the new answers follow.
      const options = !projection
        ? null
        : state.sequencePending && state.panelOptions?.campaign_id === campaignId
          ? state.panelOptions
          : await readPanelOptions(campaignId, projection.revision);
      // A panel window shows what the main window was told about this host.
      if (window.__sylviaPanelContext) state.applicationInfo = await state.bridge.application_info();
      if (
        requestId !== state.panelProjectionRequestId ||
        state.activeCampaignId !== campaignId ||
        state.activeSessionId !== selectedSession
      )
        return;
      // Finishing a response changes control availability without changing saved game state.
      const key = JSON.stringify([
        campaignId,
        selectedSession,
        projection?.revision,
        selectedSessionIsWorking(),
        Boolean(state.sequencePending),
        sequence?.sequence_id,
        sequence?.version,
        sequence?.status,
        projection?.direct_actions_available,
        projection?.player_control,
        projection?.response_action,
        projection?.surfaces.map((/** @type {JsonRecord} */ surface) => [
          surface.id,
          surface.actions?.map((/** @type {JsonRecord} */ action) => [action.id, action.available]),
        ]),
        options,
        noGameMasterReason(),
      ]);
      if (!force && state.panelProjectionKey === key) return;
      state.panelProjectionKey = key;
      state.panelOptions = options;
      if (panelsFailing) {
        panelsFailing = null;
        panelsReadAgain();
      }
      renderRulesetPanelProjection(projection);
      if (projection && options && options.revision < projection.revision)
        void readAnswersBehind(campaignId, projection.revision);
      return true;
    } catch {
      if (
        requestId !== state.panelProjectionRequestId ||
        state.activeCampaignId !== campaignId ||
        state.activeSessionId !== selectedSession
      )
        return;
      panelReadFailed(campaignId, selectedSession, loadId);
      return false;
    }
  }

  // ---- Public API ----
  window.SylviaGamePanels = {
    ACTION_QUEUE_PANEL_ID,
    gmCreatureTurn,
    actionBindsActor,
    noActorReason,
    actionReadinessMarkup,
    actorInitials,
    characterFace,
    characterSummary,
    actorTokenMarkup,
    askInApp,
    carriedCount,
    characterInspection,
    characterPickerMarkup,
    conditionPanelMarkup,
    confirmPlayerAction,
    controlOffered,
    currentPanelRenderContext,
    displayIdentifier,
    entityTone,
    creatureDefeated,
    creatureDownText,
    existingPanelHost,
    gamePanels,
    hpPanelMarkup,
    inspectableCharacters,
    mapActionGroup,
    mapActingActorId,
    mapBodyForActor,
    offerFinder,
    mapLegendMarkup,
    mapStatusMarkup,
    mapTokenDecorations,
    messageAction,
    mapGap,
    mapSaidDistance,
    mapSpan,
    magicCopy,
    movementLeft,
    offHandCopy,
    notOffered,
    optionActorId,
    ownerOption,
    panelActionAvailable,
    panelActionBlockedReason,
    paidChangeNote,
    panelActionCheckKey,
    panelActionState,
    panelFeatureReason,
    panelGateReason,
    panelStatus,
    readySlot,
    spellCardBlockedReason,
    spellCardMarkup,
    spellLevelLabel,
    panelActionSelection,
    panelIdentifierLabel,
    panelLayout,
    panelPlayerReason,
    panelRenderScope,
    panelWidget,
    panelWindowBridge,
    pendingPanelCommand,
    playerControlsActor,
    presentNumber,
    projectedActorEntity,
    publishPanelWorkspace,
    queueAsked,
    queueProjectionSources,
    readRulesetPanels,
    renderRulesetPanelProjection,
    renderRulesetPanels,
    resourcePipsMarkup,
    savePanelLayout,
    selectedMapActorMarkup,
    shotControlsMarkup,
    suiteActionIcon,
    suiteBar,
    suiteIcon,
    suiteMedal,
    suitePips,
    suiteStatRow,
    suiteWeaponLine,
    tacticalActorId,
    tacticalControlsActor,
    weaponReadinessMarkup,
    weaponRigMarkup,
    weaponSetMarkup,
    wordsReason,
  };
})();
