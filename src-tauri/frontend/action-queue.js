// @ts-check
/* Sylvia GM — the action queue and action sequences (window.SylviaActionQueue). */
(() => {
  'use strict';
  // ---- Imports ----
  const { controllers, lateBound, state } = window.SylviaState;
  const { escapeHtml, friendlyCommandError } = window.SylviaDom;
  const {
    selectedActivity,
    selectedActivityMatches,
    selectedSessionIsWorking,
    selectedStatus,
    sessionStillOpen,
    setInlineStatus,
  } = window.SylviaSessionActivity;
  const {
    ACTION_QUEUE_PANEL_ID,
    askInApp,
    existingPanelHost,
    gamePanels,
    panelActionAvailable,
    panelActionSelection,
    panelIdentifierLabel,
    panelPlayerReason,
    pendingPanelCommand,
    queueAsked,
    queueProjectionSources,
    renderRulesetPanelProjection,
    renderRulesetPanels,
  } = window.SylviaGamePanels;
  const { weaponReloadPlan } = window.SylviaRigMotion;
  const { tacticalBodyName } = lateBound('SylviaTacticalMap', ['tacticalBodyName']);
  // Defined in scripts that load after this one: looked up when called.
  const { campaignDisplayPending } = lateBound('SylviaSessionView', ['campaignDisplayPending']);
  const { refreshSelectedCampaign } = lateBound('SylviaCampaignActions', ['refreshSelectedCampaign']);
  const { releaseQueuedSend, submitInput } = lateBound('SylviaPlayLoop', ['releaseQueuedSend', 'submitInput']);
  // ---- End of imports ----
  /**
   * @typedef {JsonRecord} QueueStep
   * @typedef {JsonRecord & { steps: QueueStep[] }} ActionQueue
   * @typedef {JsonRecord} PanelSurface
   * @typedef {JsonRecord} PanelAction
   * @typedef {{ step_id: string, source: unknown, selection: unknown }} IntendedStep
   * @typedef {{ sequence_id: string | null, version: number }} QueueExpected
   * @typedef {{ campaignId: string, sessionId: string, current: () => boolean, open?: () => boolean, check: () => void,
   *   renew?: () => QueueContext }} QueueContext
   * @typedef {{ tail: Promise<unknown>, flushing: boolean, operations: Map<string, Promise<any>>, pending: number,
   *   flushPromise?: Promise<any> }} SequenceLane
   * @typedef {{ current?: () => boolean, expected?: QueueExpected | null, operationId?: string | null,
   *   responseActionId?: string | null }} QueueControlOptions
   */

  // App-owned presentation participates in the same workspace as package panels.
  // Child windows receive this view, never the native confirmation or full receipts.
  function queueView(queue = state.actionSequence) {
    if (!queue || queue.session_id !== state.activeSessionId) return null;
    return {
      session_id: queue.session_id,
      sequence_id: queue.sequence_id,
      version: queue.version,
      status: queue.status,
      asked: queueAsked(queue),
      error: panelPlayerReason(queue.error),
      pause_summary: panelPlayerReason(queue.pause_summary),
      pause_reason: panelPlayerReason(queue.pause_reason),
      committed_action_ids: (queue.committed_action_ids || []).slice(0, 32),
      steps: (queue.steps || []).slice(0, 32).map((/** @type {QueueStep} */ step) => ({
        step_id: step.step_id,
        label: step.label,
        status: step.status,
        actor: step.actor,
        actor_name: step.actor_name,
        response_policy: step.response_policy,
        source:
          step.source?.kind === 'panel'
            ? { kind: 'panel', surface_id: step.source.surface_id, action_id: step.source.action_id }
            : null,
        selection: step.selection
          ? Object.fromEntries(
              ['target', 'destination', 'aim_point', 'spell', 'slot']
                .filter((key) => Object.hasOwn(step.selection, key))
                .map((key) => [key, step.selection[key]]),
            )
          : null,
        preview: step.preview
          ? {
              summary: (step.preview.summary || []).filter((/** @type {{ label?: string, value?: unknown }} */ row) =>
                /cost|distance|movement spent/i.test(row.label || ''),
              ),
            }
          : null,
        error: step.status === 'committed' ? null : panelPlayerReason(step.error),
        warning: step.status === 'committed' ? null : panelPlayerReason(step.warning),
      })),
    };
  }
  /** @param {JsonRecord | null | undefined} projection */
  function queueProjection(projection) {
    if (!projection || projection.loading) {
      state.actionSequence = null;
      return projection
        ? {
            ...projection,
            presentation_key: null,
            surfaces: projection.surfaces.map((/** @type {PanelSurface} */ surface) =>
              surface.id === ACTION_QUEUE_PANEL_ID ? { ...surface, data: undefined } : surface,
            ),
          }
        : null;
    }
    if (window.__sylviaPanelContext) return projection;
    const surfaces = projection.surfaces.filter(
      (/** @type {PanelSurface} */ surface) => surface.id !== ACTION_QUEUE_PANEL_ID,
    );
    if (
      state.activeSessionRole !== 'dm' ||
      !state.activeSessionId ||
      projection.campaign_id !== state.activeCampaignId ||
      !state.bridge?.compose_action_sequence ||
      !state.bridge?.action_sequence
    ) {
      const result = { ...projection, surfaces };
      queueProjectionSources.set(result, nativePanelProjection(projection));
      return result;
    }
    const lane = sequenceLanes.get(JSON.stringify([state.activeCampaignId, state.activeSessionId]));
    const data = {
      queue: queueView(),
      busy: Boolean(lane?.pending || state.sequencePending || selectedSessionIsWorking() || campaignDisplayPending()),
      note: droppedNote(),
    };
    surfaces.push({
      id: ACTION_QUEUE_PANEL_ID,
      title: 'Queued actions',
      renderer: 'action_queue',
      icon: '≡',
      order: 99,
      default_placement: 'docked',
      allowed_placements: ['docked', 'floating', 'window'],
      default_size: 220,
      minimum_size: 120,
      actions: [],
      data,
    });
    const result = {
      ...projection,
      surfaces,
      presentation_key: JSON.stringify([
        data,
        projection.response_action && [
          projection.response_action.action_id,
          projection.response_action.session_id,
          projection.response_action.available,
        ],
      ]),
    };
    queueProjectionSources.set(result, nativePanelProjection(projection));
    return result;
  }
  /** @param {JsonRecord | null | undefined} projection */
  function nativePanelProjection(projection) {
    return queueProjectionSources.get(projection) || projection;
  }
  function refreshQueuePresentation() {
    if (existingPanelHost() && state.panelProjection && !state.panelProjection.loading && !window.__sylviaPanelContext)
      renderRulesetPanelProjection(state.panelProjection);
  }
  // The step a queued entry stands for: same declared panel action, bound to the same actor.
  /**
   * @param {QueueStep} step @param {PanelSurface} surface @param {PanelAction} action
   * @param {string | undefined} actorId
   */
  function queuedStepFor(step, surface, action, actorId) {
    if (
      !['pending', 'executing', 'awaiting_choice'].includes(step?.status) ||
      step.source?.kind !== 'panel' ||
      step.source.surface_id !== surface.id ||
      step.source.action_id !== action.id
    )
      return false;
    const bound = step.actor ?? step.selection?.[action.actor_parameter || 'actor'];
    return bound === actorId;
  }
  // Queue the declared reload steps this actor's weapon needs, reading the owner's current queue first so a step
  // that is already pending is never added twice (after a retry, an unknown reply, an edit or switching actors).
  // All missing steps go in one owner compose request; the owner prices and checks them, and nothing is executed
  // unless the declared response policy already runs it automatically.
  /** @param {string} surfaceId @param {string | undefined} actorId */
  async function queueWeaponReloadSteps(surfaceId, actorId, { current = () => true } = {}) {
    const context = queueContext(current);
    return inSequenceLane(context, async () => {
      const surface = state.panelProjection?.surfaces.find(
        (/** @type {PanelSurface} */ entry) => entry.id === surfaceId,
      );
      const plan = weaponReloadPlan(
        surface?.data?.entities?.[/** @type {string} */ (actorId)]?.weapon,
        surface?.actions,
      );
      if (!surface || !plan.steps.length) return { queued: [], present: [], summary: plan.summary };
      let queue = await readQueuedActions(context);
      if (queue?.status === 'completed' || automaticQueueCommitted(queue)) queue = null;
      const present = plan.steps.filter((/** @type {PanelAction} */ action) =>
        (queue?.steps || []).some((step) => queuedStepFor(step, surface, action, actorId)),
      );
      const missing = plan.steps.filter((/** @type {PanelAction} */ action) => !present.includes(action));
      const blocked = missing.find(
        (/** @type {PanelAction} */ action) => !panelActionAvailable(surface, action, actorId),
      );
      if (blocked) throw new Error(`${blocked.label || blocked.id} is unavailable now.`);
      if (!missing.length)
        return {
          queued: [],
          present: present.map((/** @type {PanelAction} */ action) => action.label || action.id),
          summary: plan.summary,
        };
      const steps = intendedSteps(queue);
      missing.forEach((/** @type {PanelAction} */ action) =>
        steps.push({
          step_id: `panel-${crypto.randomUUID()}`,
          source: { kind: 'panel', surface_id: surface.id, action_id: action.id },
          selection: JSON.parse(JSON.stringify(panelActionSelection(surface, action, actorId))),
        }),
      );
      queue = await composeQueuedActions(context, queue, steps);
      if (queue?.steps.at(-1)?.response_policy === 'automatic') await executeQueuedActions(context, queue);
      return {
        queued: missing.map((/** @type {PanelAction} */ action) => action.label || action.id),
        present: present.map((/** @type {PanelAction} */ action) => action.label || action.id),
        summary: plan.summary,
      };
    });
  }
  // Reload click: one request in flight per session and actor; the owner queue decides what is already queued.
  /** @type {Set<string>} */
  const weaponReloadsInFlight = new Set();
  /** @param {Element} button */
  async function queueWeaponReload(button) {
    if (button.disabled || !sequenceModeActive() || !state.activeCampaignId || selectedSessionIsWorking()) return;
    const panel = button.closest('[data-panel-id]');
    const surfaceId = panel?.dataset.panelId,
      actorId = button.dataset.weaponReload;
    const activity = selectedActivity();
    const campaignId = state.activeCampaignId,
      sessionId = state.activeSessionId;
    const key = JSON.stringify([campaignId, sessionId, surfaceId, actorId]);
    if (!surfaceId || weaponReloadsInFlight.has(key)) return;
    weaponReloadsInFlight.add(key);
    button.disabled = true;
    try {
      const result = window.__sylviaPanelContext
        ? await state.bridge.queue_weapon_reload({
            campaign_id: campaignId,
            session_id: sessionId,
            surface_id: surfaceId,
            actor: actorId,
          })
        : await queueWeaponReloadSteps(surfaceId, actorId);
      const text =
        result.queued.length && result.present.length
          ? `Reload queued ${result.queued.join(' → ')}; ${result.present.join(' and ')} was already queued. Review and run the queue.`
          : result.queued.length
            ? `Reload queued: ${result.queued.join(' → ')}. Review and run the queue.`
            : result.present.length
              ? 'Reload is already queued for this character. Run or edit the queue.'
              : result.summary;
      selectedStatus(activity, text, 'panels');
    } catch (error) {
      selectedStatus(activity, friendlyCommandError('Reload could not be queued', error), 'panels');
    } finally {
      weaponReloadsInFlight.delete(key);
      if (sessionStillOpen(campaignId, sessionId)) await renderRulesetPanels(campaignId, true);
    }
  }
  function sequenceModeActive() {
    return (
      state.activeSessionRole === 'dm' &&
      Boolean(
        window.__sylviaPanelContext
          ? state.bridge?.queue_panel_action
          : state.bridge?.compose_action_sequence && state.bridge?.action_sequence,
      )
    );
  }
  /** @param {ActionQueue | null | undefined} queue */
  function automaticQueueCommitted(queue) {
    return Boolean(
      queue?.steps.length &&
      queue.steps.every((step) => step.status === 'committed') &&
      queue.steps.at(-1)?.response_policy === 'automatic',
    );
  }
  // The owner keeps a choice or recovered-commitment pause after it settles (a resolved choice is
  // read back as "Saved commitment recovered"); once every step is committed, that pause is
  // history, not a decision still to make. Turn-boundary and Ruleset-decision pauses still show.
  const SETTLED_PAUSE_REASONS = new Set([
    'Resolve the saved mechanics choice',
    'Saved commitment recovered; inspect the remaining intentions',
  ]);
  /** @param {ActionQueue | null | undefined} queue */
  function resolvedChoicePause(queue) {
    return (
      queue?.status === 'paused' &&
      SETTLED_PAUSE_REASONS.has(queue.pause_reason) &&
      Boolean(queue.steps.length) &&
      queue.steps.every((step) => step.status === 'committed')
    );
  }
  // The rules paused the run for a decision the GM makes (a Required Ruleset decision). The page
  // view words the reason for the player, so both forms count.
  /** @param {ActionQueue | null | undefined} queue */
  function decisionPause(queue) {
    const reason = String(queue?.pause_reason || '');
    return (
      queue?.status === 'paused' &&
      (reason.startsWith('Required Ruleset decision:') || reason === panelPlayerReason('Required Ruleset decision:'))
    );
  }
  function queueResponseAction(projection = state.panelProjection) {
    const offer = projection?.response_action;
    return state.activeSessionRole === 'dm' &&
      !projection?.loading &&
      projection?.campaign_id === state.activeCampaignId &&
      offer?.available === true &&
      typeof offer.action_id === 'string' &&
      offer.action_id.length > 0 &&
      (!offer.session_id || offer.session_id === state.activeSessionId)
      ? offer
      : null;
  }
  // What the last refused step stopped, for the selected session only.
  function droppedNote() {
    const note = state.queueDropNote;
    return note && note.sessionId === state.activeSessionId ? note.text : '';
  }
  // A step that hands the turn back to Sylvia: the package marks its response automatic.
  /** @param {QueueStep} step */
  function stepEndsTurn(step) {
    return step.response_policy === 'automatic' && step.source?.action_id === 'end-turn';
  }
  /** @param {QueueStep} step */
  function droppedStepName(step) {
    const spell = step.selection?.spell;
    return typeof spell === 'string' && spell
      ? `Cast ${spell.replace(/[_-]+/g, ' ').replace(/\b\w/g, (letter) => letter.toUpperCase())}`
      : step.label || 'an action';
  }
  /** @param {Set<string>} [previousSteps] @param {{ queue: ActionQueue | null, busy: boolean, note?: string } | null} [view] */
  function sequenceMarkup(previousSteps = new Set(), view = null) {
    if (
      state.activeSessionRole !== 'dm' ||
      !state.activeSessionId ||
      !(window.__sylviaPanelContext ? state.bridge?.queue_sequence_operation : state.bridge?.compose_action_sequence)
    )
      return '';
    /** @type {ActionQueue | null | undefined} */
    const value = view ? view.queue : state.actionSequence;
    const queue = value?.session_id === state.activeSessionId ? value : null;
    const busy = view?.busy || state.sequencePending || selectedSessionIsWorking() || campaignDisplayPending();
    const steps = queue?.steps || [];
    const pending = steps.filter((step) => step.status !== 'committed').length;
    const multipleActors = new Set(steps.map((step) => step.actor).filter(Boolean)).size > 1;
    const stepReason = (/** @type {QueueStep} */ step) =>
      step.status === 'committed' ? '' : panelPlayerReason(step.error || step.warning);
    // A decision the rules leave to the GM is not the player's to resolve: say who settles it.
    const gmDecision = decisionPause(queue) && steps.some((step) => step.status === 'pending');
    const queueReason = gmDecision
      ? busy
        ? 'The GM is settling a rules decision first, such as a Reaction to your move. The rest of the queue carries on after.'
        : 'Paused for a rules decision the GM settles, such as a Reaction to your move. Press Execute to carry on.'
      : panelPlayerReason(queue?.error || queue?.pause_summary || queue?.pause_reason);
    // A pause for the GM's decision with nothing left to run has nothing for the player to resolve.
    const settledForGm = decisionPause(queue) && !steps.some((step) => step.status !== 'committed');
    const showQueueReason =
      queueReason &&
      !automaticQueueCommitted(queue) &&
      !resolvedChoicePause(queue) &&
      !settledForGm &&
      !steps.some((step) => stepReason(step) === queueReason);
    const explanation = (/** @type {string} */ reason, /** @type {string} */ label) =>
      reason
        ? `<details class="sequence-issue"><summary>${escapeHtml(label)}</summary><p role="status">${escapeHtml(reason)}</p></details>`
        : '';
    // A target's name from the map, else from the campaign's creatures (after a fight the map is
    // gone), else its id in words: a player never reads a raw id.
    // A map body answers to its own id and to the actor it stands for, however the map names it.
    const bodyNames = (/** @type {JsonRecord} */ entity) =>
      [entity.id, entity.actor_ref, entity.participant_ref, entity.metadata?.participant_ref].filter(
        (/** @type {unknown} */ key) => typeof key === 'string' && key,
      );
    const targetLabel = (/** @type {string} */ id) => {
      const surfaces = state.panelProjection?.surfaces || [];
      const bodies = surfaces.flatMap((/** @type {PanelSurface} */ surface) =>
        Array.isArray(surface.data?.entities) ? surface.data.entities : [],
      );
      const target = bodies.find((/** @type {JsonRecord} */ entity) => bodyNames(entity).includes(id));
      const recorded = surfaces
        .map((/** @type {PanelSurface} */ surface) => surface.data?.entities)
        .find(
          (/** @type {JsonRecord | undefined} */ entities) =>
            entities && !Array.isArray(entities) && typeof entities[id]?.name === 'string',
        )?.[id];
      const body = target ? tacticalBodyName(target) : '';
      const named = body && body !== id && !/^participant-[0-9a-f]+$/i.test(body) ? body : '';
      return named || target?.name || recorded?.name || panelIdentifierLabel(id);
    };
    // A pending step in the player's words: the spell it casts, or how far a move goes from where the
    // character stands once the steps before it have run.
    const mapSurface = (state.panelProjection?.surfaces || []).find((/** @type {PanelSurface} */ surface) =>
      ['tactical_grid', 'coordinate_map'].includes(surface.renderer),
    );
    const unit = mapSurface?.data?.map?.grid?.unit === 'ft' ? ' ft' : '';
    // A step names its actor by map id or by the actor the body stands for; either finds the token.
    /** @type {Map<string, number[]>} */
    const places = new Map(
      (mapSurface?.data?.entities || [])
        .filter((/** @type {JsonRecord} */ entity) => Array.isArray(entity.position))
        .flatMap((/** @type {JsonRecord} */ entity) => bodyNames(entity).map((key) => [key, entity.position])),
    );
    const spellName = (/** @type {string} */ actor, /** @type {string} */ spell) =>
      (mapSurface?.data?.entities || [])
        .find((/** @type {JsonRecord} */ entity) => bodyNames(entity).includes(actor))
        ?.castable_spells?.find((/** @type {JsonRecord} */ choice) => choice.spell === spell)?.label ||
      spell.replace(/[_-]/g, ' ').replace(/\b\w/g, (letter) => letter.toUpperCase());
    /** @type {Map<string, { title: string, reach: string }>} */
    const words = new Map();
    for (const step of steps) {
      const selection = step.selection || {};
      // The queue panel's view keeps the actor on the step, not in its selection.
      const actor = selection.actor || step.actor;
      const point = Array.isArray(selection.aim_point) ? selection.aim_point : null;
      const from = places.get(actor);
      const span =
        step.status !== 'committed' && point && from
          ? `${Math.round(Math.hypot(point[0] - from[0], point[1] - from[1]))}${unit}`
          : '';
      const moving = /^move(?:-|$)/.test(step.source?.action_id || '');
      if (moving && point && step.status !== 'committed') places.set(actor, point);
      words.set(step.step_id, {
        title:
          typeof selection.spell === 'string' && selection.spell
            ? `Cast ${spellName(actor, selection.spell)}`
            : moving && span
              ? `${step.label} ${span}`
              : step.label,
        reach: span
          ? moving || selection.target
            ? ''
            : `Aimed ${span} away`
          : point
            ? `Map point: ${JSON.stringify(point)}`
            : '',
      });
    }
    // Pending steps can trade places with a pending neighbour; what has run stays where it ran.
    const pendingIds = steps.filter((step) => step.status === 'pending').map((step) => step.step_id);
    const moveButton = (
      /** @type {QueueStep} */ step,
      /** @type {'up' | 'down'} */ way,
      /** @type {string} */ title,
    ) => {
      const at = pendingIds.indexOf(step.step_id);
      const edge =
        way === 'up' ? at <= 0 || steps[steps.indexOf(step) - 1]?.status !== 'pending' : at === pendingIds.length - 1;
      return (
        `<button type="button" class="sequence-move" data-sequence-move="${way}" data-sequence-step-id="${escapeHtml(step.step_id)}" ` +
        `aria-label="Move ${escapeHtml(title)} ${way === 'up' ? 'earlier' : 'later'}" title="${way === 'up' ? 'Run earlier' : 'Run later'}" ` +
        `${busy || edge ? 'disabled' : ''}>${way === 'up' ? '↑' : '↓'}</button>`
      );
    };
    const rows = steps
      .map((step, index) => {
        const title = words.get(step.step_id)?.title || step.label;
        const status =
          step.status === 'committed'
            ? 'Committed'
            : step.status === 'awaiting_choice'
              ? 'Awaiting choice'
              : step.status === 'executing'
                ? 'Sending'
                : 'Pending';
        const detail = [
          multipleActors ? step.actor_name : null,
          step.selection?.target ? `Target: ${targetLabel(step.selection.target)}` : '',
          step.selection?.destination && !step.selection?.aim_point
            ? `Destination: ${JSON.stringify(step.selection.destination)}`
            : '',
          words.get(step.step_id)?.reach || '',
          ...(step.preview?.summary || [])
            .filter((/** @type {{ label?: string, value?: unknown }} */ row) => /cost|distance/i.test(row.label || ''))
            .map((/** @type {{ label?: string, value?: unknown }} */ row) => `${row.label}: ${row.value}`),
        ]
          .filter(Boolean)
          .join(' · ');
        return `<li class="sequence-step sequence-${step.status}">
        <span class="sequence-number" aria-label="Step ${index + 1}: ${status}" data-sequence-step="${escapeHtml(step.step_id)}" ${previousSteps.has(step.step_id) ? '' : 'data-sequence-enter'}>${index + 1}</span>
        <div class="sequence-card-copy"><div class="sequence-card-heading"><strong title="${escapeHtml(step.actor_name ? step.actor_name + ': ' + title : title)}">${escapeHtml(title)}</strong>${status === 'Pending' ? '' : `<span class="sequence-status">${status}</span>`}</div>
          <small title="${escapeHtml(detail)}">${detail ? `<span class="sequence-detail">${escapeHtml(detail)}</span>` : status}</small></div>
        ${
          step.status === 'pending'
            ? `<span class="sequence-step-controls">${moveButton(step, 'up', title)}${moveButton(step, 'down', title)}` +
              `<button type="button" class="sequence-remove" data-sequence-remove="${escapeHtml(step.step_id)}" aria-label="Remove ${escapeHtml(title)}" title="Remove pending action" ${busy ? 'disabled' : ''}>×</button></span>`
            : ''
        }
        ${explanation(stepReason(step), step.status === 'awaiting_choice' ? 'Resolve this choice to continue' : 'Review this action')}
      </li>`;
      })
      .join('');
    // Actions queued on a fight's map can't run once that fight is over.
    const surfaces = state.panelProjection?.surfaces || [];
    const fightOn = surfaces.some(
      (/** @type {PanelSurface} */ surface) =>
        surface.renderer === 'encounter' && surface.data?.combat?.encounter_active === true,
    );
    const fightOver =
      !fightOn &&
      steps.some(
        (step) =>
          step.status === 'pending' &&
          step.source?.kind === 'panel' &&
          !surfaces.some(
            (/** @type {PanelSurface} */ surface) =>
              surface.id === step.source?.surface_id && !['tactical_grid', 'coordinate_map'].includes(surface.renderer),
          ),
      );
    const clearable =
      steps.some((step) => step.status === 'pending') &&
      (fightOver || ['failed', 'paused', 'stale'].includes(queue?.status || ''));
    const canRun =
      (steps.some((step) => ['pending', 'executing'].includes(step.status)) &&
        ['ready', 'running'].includes(queue?.status)) ||
      Boolean(queueResponseAction()) ||
      (!window.__sylviaPanelContext &&
        (heldForGm(queue, state.activeSessionId) ||
          (decisionPause(queue) && steps.some((step) => step.status === 'pending'))));
    const dropNote = view ? view.note || '' : droppedNote();
    return `<section class="action-sequence" aria-label="Queued actions" tabindex="-1" data-sequence-id="${escapeHtml(queue?.sequence_id || '')}">
      ${dropNote ? `<p class="sequence-dropped" role="status">${escapeHtml(dropNote)}</p>` : ''}
      ${!steps.length ? '<p class="sequence-empty">Nothing queued. Choose an action on the map or a panel.</p>' : ''}
      <div class="sequence-heading"${steps.length ? '' : ' hidden'}><span class="sequence-count" aria-label="${pending} queued actions">${pending}</span><span>queued</span>${
        steps.some((step) => step.status === 'executing')
          ? '<small class="sequence-note">Sending · waiting for Sylvia’s confirmation</small>'
          : steps.some((step) => step.status === 'pending') && queue?.status === 'ready'
            ? '<small class="sequence-note">Not run yet. Sylvia checks each action again when you press Execute.</small>'
            : ''
      }</div>
      ${fightOver ? '<p class="sequence-stale" role="status">The fight is over, so these queued actions can’t run.</p>' : ''}
      <ol class="sequence-cards" aria-label="Actions in execution order" ${rows ? 'tabindex="0"' : ''}>${rows}</ol>
      ${explanation(showQueueReason ? queueReason : '', gmDecision ? 'Waiting for the GM' : queue?.status === 'paused' ? 'Resolve the decision to continue' : 'Review the stopped queue')}
      ${
        steps.some((step) => step.status === 'pending') && ['failed', 'paused', 'stale'].includes(queue?.status)
          ? `<button type="button" class="sequence-review btn btn-secondary btn-sm" data-sequence-reconfirm ${busy ? 'disabled' : ''}>Review remaining actions</button>`
          : ''
      }
      ${
        clearable
          ? `<button type="button" class="sequence-clear btn btn-secondary btn-sm" data-sequence-clear ${busy ? 'disabled' : ''}>Clear queue</button>`
          : ''
      }
      <button type="button" class="sequence-execute btn btn-primary btn-sm" data-sequence-execute ${canRun ? 'data-sequence-run' : ''} ${busy || !canRun ? 'disabled' : ''}>Execute</button>
    </section>`;
  }
  // One lane owns the selected session's intentions, including requests from detached panels.
  // Capture scope before awaiting: late replies cannot retarget another campaign or session.
  /** @type {Map<string, SequenceLane>} */
  const sequenceLanes = new Map();
  function queueContext(extraCurrent = () => true) {
    const campaignId = state.activeCampaignId,
      sessionId = state.activeSessionId;
    const activity = selectedActivity();
    const current = () =>
      state.activeCampaignId === campaignId &&
      state.activeSessionId === sessionId &&
      state.activeSessionRole === 'dm' &&
      !window.__sylviaPanelContext &&
      selectedActivityMatches(activity) &&
      extraCurrent();
    const check = () => {
      if (!campaignId || !sessionId || !current())
        throw new Error('This campaign session or action panel is no longer selected.');
      if (selectedSessionIsWorking() || campaignDisplayPending() || state.panelCommitPending || pendingPanelCommand())
        throw new Error('Finish the current session operation before editing queued actions.');
    };
    // Still this session's main window, though the queue's run may have begun a newer activity.
    const open = () =>
      sessionStillOpen(campaignId, sessionId) &&
      state.activeSessionRole === 'dm' &&
      !window.__sylviaPanelContext &&
      extraCurrent();
    check();
    // The same session's context for work after a GM's turn, which begins a newer activity.
    const renew = () => {
      if (!open()) throw new Error('This campaign session or action panel is no longer selected.');
      return queueContext(extraCurrent);
    };
    return { campaignId, sessionId, current, open, check, renew };
  }
  /** @param {QueueContext} context */
  function sequenceLane(context) {
    const key = JSON.stringify([context.campaignId, context.sessionId]);
    if (!sequenceLanes.has(key))
      sequenceLanes.set(
        key,
        /** @type {SequenceLane} */ ({ tail: Promise.resolve(), flushing: false, operations: new Map() }),
      );
    return /** @type {SequenceLane} */ (sequenceLanes.get(key));
  }
  /**
   * @param {QueueContext} context @param {(context: QueueContext) => Promise<any>} work
   * @param {{ flush?: boolean, operationId?: string | null }} [options]
   */
  function inSequenceLane(context, work, { flush = false, operationId = null } = {}) {
    const lane = sequenceLane(context);
    if (operationId && lane.operations.has(operationId)) return lane.operations.get(operationId);
    lane.pending = (lane.pending || 0) + 1;
    if (lane.flushing) {
      lane.pending -= 1;
      return flush
        ? lane.flushPromise
        : Promise.reject(new Error('Queued actions are executing. Wait for this sequence to finish.'));
    }
    if (flush) {
      lane.flushing = true;
      state.sequencePending = lane;
    }
    refreshQueuePresentation();
    const task = lane.tail.then(async () => {
      context.check();
      return work(context);
    });
    const result = task.finally(async () => {
      lane.pending -= 1;
      if (flush) {
        lane.flushing = false;
        if (state.sequencePending === lane) state.sequencePending = false;
      }
      // Narration starts a new activity object; publish the selected queue's idle state anyway.
      refreshQueuePresentation();
      if ((context.open || context.current)()) await renderRulesetPanels(context.campaignId, true);
      // A message the player sent while these actions saved goes now (G23).
      if (!lane.pending) releaseQueuedSend(context.sessionId);
    });
    lane.tail = result.catch(() => {});
    if (flush) lane.flushPromise = result;
    if (operationId) {
      lane.operations.set(operationId, result);
      void result.catch(() => {
        lane.operations.delete(operationId);
      });
    }
    return result;
  }
  /** @param {QueueContext} context @returns {Promise<ActionQueue | null>} */
  async function readQueuedActions(context) {
    const queue = await state.bridge.action_sequence({ session_id: context.sessionId });
    context.check();
    return queue;
  }
  /** @param {ActionQueue | null | undefined} queue @returns {IntendedStep[]} */
  function intendedSteps(queue) {
    return (queue?.steps || []).map(({ step_id, source, selection }) => ({ step_id, source, selection }));
  }
  /**
   * A step not yet run keeps its target or destination but is read against the map as it is now,
   * the way Sylvia rebinds it when it runs: a move earlier in the queue changes the map, and the
   * map it was chosen on is then out of date. Only a stopped queue, or one waiting for the GM, has
   * seen the map change since its steps were chosen. A committed step is sent exactly as it was saved.
   * @param {QueueContext} context @param {ActionQueue | null} queue @param {IntendedStep[]} steps
   * @param {boolean} [waitedForGm]
   * @returns {Promise<IntendedStep[]>}
   */
  async function currentMapSteps(context, queue, steps, waitedForGm = false) {
    if (!queue || (!waitedForGm && ['ready', 'running'].includes(queue.status))) return steps;
    const waiting = new Set(queue.steps.filter((step) => step.status !== 'committed').map((step) => step.step_id));
    const source = (/** @type {IntendedStep} */ step) => /** @type {JsonRecord | null} */ (step.source);
    const selection = (/** @type {IntendedStep} */ step) => /** @type {JsonRecord | null} */ (step.selection);
    const rebound = (/** @type {IntendedStep} */ step) => {
      const chosen = selection(step);
      return (
        waiting.has(step.step_id) &&
        source(step)?.kind === 'panel' &&
        chosen !== null &&
        typeof chosen === 'object' &&
        Object.hasOwn(chosen, 'map_revision')
      );
    };
    if (!steps.some(rebound)) return steps;
    const panels =
      typeof state.bridge.campaign_panels === 'function'
        ? await state.bridge.campaign_panels(context.campaignId)
        : state.panelProjection;
    context.check();
    const revision = (/** @type {unknown} */ surfaceId) =>
      (panels?.surfaces || []).find((/** @type {PanelSurface} */ surface) => surface.id === surfaceId)?.data
        ?.map_revision;
    return steps.map((step) => {
      const now = rebound(step) ? revision(source(step)?.surface_id) : undefined;
      return now === undefined || now === null
        ? step
        : { ...step, selection: { ...selection(step), map_revision: now } };
    });
  }
  /**
   * @param {QueueContext} context @param {ActionQueue | null} queue @param {IntendedStep[]} steps
   * @param {{ waitedForGm?: boolean }} [options]
   * @returns {Promise<ActionQueue>}
   */
  async function composeQueuedActions(context, queue, steps, { waitedForGm = false } = {}) {
    steps = await currentMapSteps(context, queue, steps, waitedForGm);
    const snapshot = await state.bridge.snapshot(context.campaignId);
    context.check();
    const result = await state.bridge.compose_action_sequence({
      campaign_id: context.campaignId,
      session_id: context.sessionId,
      sequence_id: queue?.sequence_id || `queue-${crypto.randomUUID()}`,
      expected_version: queue?.version || 0,
      expected_revision: snapshot.revision,
      steps,
    });
    context.check();
    state.actionSequence = result;
    refreshQueuePresentation();
    return result;
  }
  // The steps the player has said yes to: a run the rules paused carries on without asking again.
  /** @type {Set<string>} */
  const askedSteps = new Set();
  // How every control's operation id (queueOperation) begins.
  const QUEUE_CONTROL = '["queue-control"';
  /**
   * An action the rules offer only outside a fight that also runs the moment it is pressed changes the story for
   * everyone with no way back, such as hours that pass. It asks first. An End turn runs at once too, in a fight.
   * @param {PanelAction | null | undefined} action
   */
  function actionAsksFirst(action) {
    return action?.response_policy === 'automatic' && action.cost?.when === 'outside_combat';
  }
  /**
   * The question before such an action, in the rules' own words where they have some. An action whose rules need no
   * confirmation runs without it.
   * @param {PanelAction} action @param {JsonRecord | null} proposal  what the rules answered about it
   * @returns {Promise<boolean>}
   */
  async function askAboutAction(action, proposal) {
    if (proposal?.confirmation_required === false) return true;
    const effect = proposal?.preview?.subtitle;
    const name = action.label || panelIdentifierLabel(action.id);
    const message =
      typeof effect === 'string' && effect
        ? `${effect} This can’t be undone.`
        : 'This happens at once for the whole party and can’t be undone.';
    return Boolean(await askInApp({ title: name, message, confirmLabel: name }));
  }
  /**
   * The same question, once the rules have answered about the action where it stands.
   * @param {PanelAction} action
   * @param {{ campaignId: string, sessionId: string, surfaceId: string, operationId: string, selection: unknown }} request
   * @returns {Promise<boolean>}
   */
  async function askBeforeAction(action, { campaignId, sessionId, surfaceId, operationId, selection }) {
    /** @type {JsonRecord | null} */
    let proposal = null;
    try {
      const { revision } = await state.bridge.snapshot(campaignId);
      proposal = await state.bridge.preview_panel_action({
        campaign_id: campaignId,
        session_id: sessionId,
        surface_id: surfaceId,
        panel_action_id: action.id,
        operation_id: operationId,
        expected_revision: revision,
        selection,
      });
    } catch {
      // The question matters more than its details: it is asked without them.
    }
    return askAboutAction(action, proposal);
  }
  /** Whether the player said yes to every waiting step that asks first. @param {QueueContext} context @param {ActionQueue} queue */
  async function waitingStepsAnswered(context, queue) {
    for (const step of queue.steps) {
      if (step.status !== 'pending' || step.source?.kind !== 'panel' || askedSteps.has(step.step_id)) continue;
      const surface = state.panelProjection?.surfaces?.find(
        (/** @type {PanelSurface} */ entry) => entry.id === step.source.surface_id,
      );
      const action = surface?.actions?.find((/** @type {PanelAction} */ entry) => entry.id === step.source.action_id);
      if (!actionAsksFirst(action)) continue;
      const { campaignId, sessionId } = context;
      const request = {
        campaignId,
        sessionId,
        surfaceId: surface.id,
        operationId: step.step_id,
        selection: step.selection,
      };
      if (!(await askBeforeAction(action, request))) return false;
      askedSteps.add(step.step_id);
    }
    return true;
  }
  /** @param {QueueContext} context @param {ActionQueue | null} queue @returns {Promise<ActionQueue | null>} */
  async function executeQueuedActions(
    context,
    queue,
    { describeCommittedPrefix = false, endingTurn = false, holdForGm = false } = {},
  ) {
    if (!queue?.steps.some((step) => ['pending', 'executing'].includes(step.status))) return queue;
    const committedBefore = queue.steps.filter((step) => step.status === 'committed').length;
    if (!['ready', 'running'].includes(queue.status))
      throw new Error('Review the stopped sequence and resolve its saved decision before executing.');
    context.check();
    if (!(await waitingStepsAnswered(context, queue))) {
      // Nothing changed, so the next Execute is a new press, not this one repeated.
      const { operations } = sequenceLane(context);
      for (const id of operations.keys()) if (id.startsWith(QUEUE_CONTROL)) operations.delete(id);
      return queue;
    }
    context.check();
    /** @type {ActionQueue} */
    const result = await state.bridge.execute_action_sequence({
      campaign_id: context.campaignId,
      session_id: context.sessionId,
      sequence_id: queue.sequence_id,
      expected_version: queue.version,
      confirmation: queue.confirmation,
    });
    context.check();
    state.actionSequence = result;
    if (result.committed_action_ids?.length) controllers.tutorials?.notify('action-committed', context.sessionId);
    const committedNow = result.steps.filter((step) => step.status === 'committed').length;
    // Once a waiting step runs, the GM has settled the decision it waited for.
    if (
      committedNow > committedBefore &&
      state.queueDropNote?.gmHold &&
      state.queueDropNote.sessionId === context.sessionId
    )
      state.queueDropNote = null;
    refreshQueuePresentation();
    await refreshSelectedCampaign();
    context.check();
    // A refused step never blocks the turn: it and every unrun step after it leave the queue with one
    // note, and an End turn among them still ends the turn. An uncertain send or a choice keeps its steps.
    const dropped =
      result.status === 'failed' && !result.steps.some((step) => ['executing', 'awaiting_choice'].includes(step.status))
        ? result.steps.filter((step) => step.status !== 'committed')
        : [];
    /** @type {ActionQueue} */
    let shown = result;
    // After a pause for the GM's decision, steps the rules all refuse for one same reason, an End turn
    // among them, with nothing new done, mean the GM hasn't settled the decision yet: no action can run
    // until it is. The steps wait for it instead of leaving the queue. A step refused for its own
    // reason leaves the queue as any refused step does.
    const warning = dropped[0]?.warning || '';
    const gated = Boolean(warning) && dropped.some(stepEndsTurn) && dropped.every((step) => step.warning === warning);
    if (gated && holdForGm && committedNow === committedBefore) {
      state.queueDropNote = {
        sessionId: context.sessionId,
        gmHold: true,
        text: 'The GM hasn’t settled the rules decision yet, such as a Reaction to your move, so the rest of the queue waits. Ask the GM about it in the message box, then press Execute.',
      };
      return composeQueuedActions(context, result, intendedSteps(result));
    }
    if (dropped.length) {
      const [refused, ...after] = dropped;
      // An End turn the rules refused itself is not tried again.
      const endTurn = endingTurn ? null : after.find(stepEndsTurn);
      const others = after.filter((step) => step !== endTurn).map(droppedStepName);
      const reason = panelPlayerReason(refused.error || result.error) || 'The rules refused it.';
      const earlier = endingTurn && state.queueDropNote ? `${state.queueDropNote.text} ` : '';
      state.queueDropNote = {
        sessionId: context.sessionId,
        text:
          `${earlier}Not done: ${droppedStepName(refused)}. ${/[.!?]$/.test(reason) ? reason : `${reason}.`}` +
          (others.length ? ` Also not done: ${others.join(', ')}.` : ''),
      };
      shown = await composeQueuedActions(
        context,
        result,
        intendedSteps(result).filter((step) => !dropped.some((item) => item.step_id === step.step_id)),
      );
      if (endTurn) {
        const base = automaticQueueCommitted(shown) ? null : shown;
        const ending = await composeQueuedActions(context, base, [
          ...intendedSteps(base),
          { step_id: `end-turn-${crypto.randomUUID()}`, source: endTurn.source, selection: endTurn.selection },
        ]);
        const finished = await executeQueuedActions(context, ending, { describeCommittedPrefix, endingTurn: true });
        if (finished?.steps.at(-1)?.status === 'committed' && state.queueDropNote?.sessionId === context.sessionId) {
          state.queueDropNote.text += ' Your turn still ends.';
          refreshQueuePresentation();
        }
        return finished;
      }
    }
    // A turn boundary can pause the native executor after its final requested step.
    // A reaction, failed step or uncertain send must keep the suffix pending.
    const complete =
      result.status === 'completed' ||
      (result.status === 'paused' && result.steps.at(-1)?.response_policy === 'automatic');
    // An earlier run has already asked for the story of the steps it saved.
    const confirmedPrefix =
      describeCommittedPrefix &&
      result.status === 'failed' &&
      committedNow > committedBefore &&
      !result.steps.some((step) => ['executing', 'awaiting_choice'].includes(step.status));
    const confirmedBoundary =
      describeCommittedPrefix &&
      result.status === 'paused' &&
      result.pause_reason === 'Native action reached a control or turn boundary';
    if (
      (((complete || confirmedBoundary) && result.steps.every((step) => step.status === 'committed')) ||
        confirmedPrefix) &&
      result.committed_action_ids?.length
    ) {
      await submitInput('', {
        playerAction: {
          campaignId: context.campaignId,
          sessionId: context.sessionId,
          actionId: result.committed_action_ids.at(-1),
          automatic: false,
        },
      });
    } else if (decisionPause(result) && result.committed_action_ids?.length) {
      // The rules stopped the run for a decision only the GM makes, such as an enemy's Reaction to
      // a move. The GM makes it while answering the committed action, then the rest carries on.
      await submitInput('', {
        playerAction: {
          campaignId: context.campaignId,
          sessionId: context.sessionId,
          actionId: result.committed_action_ids.at(-1),
          automatic: false,
        },
      });
      return resumeQueuedActions(context, { describeCommittedPrefix, endingTurn });
    }
    return shown;
  }
  /**
   * Carry on a queue the rules paused for the GM's decision, once the GM has answered. The steps
   * still to run are read against the map as it is now; if they can't be, they are set aside with
   * one sentence, and an End turn among them still ends the turn.
   * @param {QueueContext} context
   * @param {{ describeCommittedPrefix?: boolean, endingTurn?: boolean }} [options]
   * @returns {Promise<ActionQueue | null>}
   */
  async function resumeQueuedActions(context, options = {}) {
    if (!(context.open || context.current)()) return null;
    const resumed = context.renew ? context.renew() : context;
    const queue = await readQueuedActions(resumed);
    if (!decisionPause(queue) || !queue?.steps.some((step) => step.status === 'pending')) return queue;
    return carryOnQueuedActions(resumed, queue, options);
  }
  /**
   * Run the steps that waited for the GM, read again against the campaign as it is now: the GM's
   * answer, and anything the player said to the GM meanwhile, changed it. Steps that can't be read
   * again are set aside with one sentence.
   * @param {QueueContext} context @param {ActionQueue} queue
   * @param {{ describeCommittedPrefix?: boolean, endingTurn?: boolean }} options
   * @returns {Promise<ActionQueue | null>}
   */
  async function carryOnQueuedActions(context, queue, options) {
    /** @type {ActionQueue} */
    let ready;
    try {
      ready = await composeQueuedActions(context, queue, intendedSteps(queue), { waitedForGm: true });
    } catch (error) {
      if (!(context.open || context.current)()) throw error;
      return setAsideQueuedActions(context, queue, options);
    }
    return executeQueuedActions(context, ready, { ...options, holdForGm: true });
  }
  // Steps kept waiting because the GM hadn't settled a rules decision, for the selected session.
  /** @param {ActionQueue | null | undefined} queue @param {string | null} sessionId */
  function heldForGm(queue, sessionId) {
    return Boolean(
      state.queueDropNote?.gmHold &&
      state.queueDropNote.sessionId === sessionId &&
      queue?.steps.some((step) => step.status === 'pending'),
    );
  }
  /**
   * Take the steps a paused queue can't run now out of it with one sentence; an End turn among
   * them still ends the turn.
   * @param {QueueContext} context @param {ActionQueue} queue
   * @param {{ describeCommittedPrefix?: boolean, endingTurn?: boolean }} options
   */
  async function setAsideQueuedActions(context, queue, options) {
    const waiting = queue.steps.filter((step) => step.status !== 'committed');
    const endTurn = waiting.find(stepEndsTurn);
    const names = waiting.filter((step) => step !== endTurn).map(droppedStepName);
    if (names.length)
      state.queueDropNote = {
        sessionId: context.sessionId,
        text: `Not done: ${names.join(', ')}. The fight changed while the GM resolved the reaction, so choose ${
          names.length > 1 ? 'them' : 'it'
        } again.`,
      };
    const kept = await composeQueuedActions(
      context,
      queue,
      intendedSteps(queue).filter((step) => !waiting.some((item) => item.step_id === step.step_id)),
    );
    refreshQueuePresentation();
    if (!endTurn) return kept;
    const ending = await composeQueuedActions(context, automaticQueueCommitted(kept) ? null : kept, [
      ...intendedSteps(automaticQueueCommitted(kept) ? null : kept),
      { step_id: `end-turn-${crypto.randomUUID()}`, source: endTurn.source, selection: endTurn.selection },
    ]);
    const finished = await executeQueuedActions(context, ending, { ...options, endingTurn: true, holdForGm: true });
    if (
      names.length &&
      finished?.steps.at(-1)?.status === 'committed' &&
      state.queueDropNote?.sessionId === context.sessionId
    ) {
      state.queueDropNote.text += ' Your turn still ends.';
      refreshQueuePresentation();
    }
    return finished;
  }
  /**
   * `asked`: the player has already said yes to this action where they pressed it.
   * @param {{ operation_id: string, source: unknown, selection: unknown }} command
   */
  async function appendQueuedAction(command, { flush = false, current = () => true, asked = false } = {}) {
    const context = queueContext(current);
    if (asked) askedSteps.add(command.operation_id);
    return inSequenceLane(
      context,
      async () => {
        let queue = await readQueuedActions(context);
        if (state.queueDropNote?.sessionId === context.sessionId) state.queueDropNote = null;
        // A detached RPC timeout does not prove failure. Its stable operation identifies the intention.
        if (!queue?.steps.some((step) => step.step_id === command.operation_id)) {
          if (queue?.status === 'completed' || automaticQueueCommitted(queue)) queue = null;
          const steps = intendedSteps(queue);
          steps.push({ step_id: command.operation_id, source: command.source, selection: command.selection });
          queue = await composeQueuedActions(context, queue, steps);
        }
        return flush || queue.steps.at(-1)?.response_policy === 'automatic'
          ? executeQueuedActions(context, queue)
          : queue;
      },
      { flush, operationId: command.operation_id },
    );
  }
  /** @param {ActionQueue | null} queue @param {QueueExpected | null | undefined} expected */
  function checkQueueVersion(queue, expected) {
    if (
      expected &&
      ((queue?.sequence_id || null) !== expected.sequence_id || (queue?.version || 0) !== expected.version)
    )
      throw new Error('The queued actions changed. Wait for the current queue before trying again.');
  }
  /** @param {QueueControlOptions} [options] */
  async function flushQueuedActions({
    current = () => true,
    expected = null,
    operationId = null,
    responseActionId = null,
  } = {}) {
    const context = queueContext(current);
    return inSequenceLane(
      context,
      async () => {
        const queue = await readQueuedActions(context);
        checkQueueVersion(queue, expected);
        if (!responseActionId && queue && heldForGm(queue, context.sessionId))
          return carryOnQueuedActions(context, queue, { describeCommittedPrefix: true });
        if (
          queue?.steps.some((step) => ['pending', 'executing'].includes(step.status)) &&
          ['ready', 'running'].includes(queue.status)
        )
          return executeQueuedActions(context, queue, { describeCommittedPrefix: true });
        // A queue the rules paused for the GM's decision, already answered: the rest carries on.
        if (!responseActionId && decisionPause(queue) && queue?.steps.some((step) => step.status === 'pending'))
          return resumeQueuedActions(context, { describeCommittedPrefix: true });
        if (!responseActionId) return executeQueuedActions(context, queue, { describeCommittedPrefix: true });
        const projection = await state.bridge.campaign_panels(context.campaignId);
        context.check();
        const offer = queueResponseAction(projection);
        if (!offer || offer.action_id !== responseActionId)
          throw new Error('The saved action response changed. Wait for the current game state before trying again.');
        await submitInput('', {
          playerAction: {
            campaignId: context.campaignId,
            sessionId: context.sessionId,
            actionId: offer.action_id,
            automatic: false,
          },
        });
        return decisionPause(queue) ? resumeQueuedActions(context, { describeCommittedPrefix: true }) : queue;
      },
      { flush: true, operationId },
    );
  }
  /**
   * @param {(steps: IntendedStep[], queue: ActionQueue | null) => IntendedStep[]} transform
   * @param {QueueControlOptions} [options]
   */
  async function editQueuedActions(transform, { current = () => true, expected = null, operationId = null } = {}) {
    const context = queueContext(current);
    return inSequenceLane(
      context,
      async () => {
        const queue = await readQueuedActions(context);
        checkQueueVersion(queue, expected);
        return composeQueuedActions(context, queue, transform(intendedSteps(queue), queue));
      },
      { operationId },
    );
  }
  /** @param {string} operation @param {string | null | undefined} stepId @param {QueueControlOptions} [options] */
  function queueOperation(operation, stepId, { current = () => true, expected = null, responseActionId = null } = {}) {
    const operationId = expected
      ? JSON.stringify([
          'queue-control',
          expected.sequence_id,
          expected.version,
          operation,
          stepId || null,
          responseActionId,
        ])
      : null;
    const options = { current, expected, operationId, responseActionId };
    if (operation === 'execute') return flushQueuedActions(options);
    return editQueuedActions((steps, queue) => {
      if (operation === 'review') return steps;
      if (operation === 'move-up' || operation === 'move-down') {
        const pending = new Set(
          (queue?.steps || []).filter((step) => step.status === 'pending').map((step) => step.step_id),
        );
        const at = steps.findIndex((step) => step.step_id === stepId);
        const other = operation === 'move-up' ? at - 1 : at + 1;
        if (at < 0 || !pending.has(stepId) || !pending.has(steps[other]?.step_id))
          throw new Error('Only a pending queued action can move past another pending action.');
        const moved = [...steps];
        [moved[at], moved[other]] = [moved[other], moved[at]];
        return moved;
      }
      if (operation === 'clear') {
        const pending = new Set(
          (queue?.steps || []).filter((step) => step.status === 'pending').map((step) => step.step_id),
        );
        if (!pending.size) throw new Error('Nothing queued is waiting to run.');
        return steps.filter((step) => !pending.has(step.step_id));
      }
      if (operation !== 'remove' || !queue?.steps.some((step) => step.step_id === stepId && step.status === 'pending'))
        throw new Error('Only a pending queued action can be removed.');
      return steps.filter((step) => step.step_id !== stepId);
    }, options);
  }
  /** @param {Element} container */
  function wireSequence(container) {
    const campaignId = state.activeCampaignId,
      sessionId = state.activeSessionId;
    const view = state.panelProjection?.surfaces.find(
      (/** @type {PanelSurface} */ surface) => surface.id === ACTION_QUEUE_PANEL_ID,
    )?.data;
    const queue = view?.queue || state.actionSequence;
    const expected = { sequence_id: queue?.sequence_id || null, version: queue?.version || 0 };
    const responseActionId = queueResponseAction()?.action_id || null;
    const current = () =>
      state.activeCampaignId === campaignId &&
      state.activeSessionId === sessionId &&
      state.activeSessionRole === 'dm' &&
      gamePanels().ownsPanel(ACTION_QUEUE_PANEL_ID);
    /** @param {string} operation @param {string} [stepId] */
    const run = async (operation, stepId) => {
      try {
        if (!current()) throw new Error('This queued-action panel is no longer current.');
        if (window.__sylviaPanelContext) {
          await state.bridge.queue_sequence_operation({
            campaign_id: campaignId,
            session_id: sessionId,
            surface_id: ACTION_QUEUE_PANEL_ID,
            operation,
            sequence_id: expected.sequence_id,
            expected_version: expected.version,
            ...(operation === 'execute' ? { response_action_id: responseActionId } : {}),
            ...(['remove', 'move-up', 'move-down'].includes(operation) ? { step_id: stepId } : {}),
          });
        } else await queueOperation(operation, stepId, { current, expected, responseActionId });
      } catch (error) {
        setInlineStatus(friendlyCommandError('Queued actions could not be updated', error), 'panels');
      }
    };
    container
      .querySelectorAll('[data-sequence-remove]')
      .forEach((button) => button.addEventListener('click', () => void run('remove', button.dataset.sequenceRemove)));
    container
      .querySelectorAll('[data-sequence-move]')
      .forEach((button) =>
        button.addEventListener(
          'click',
          () => void run(`move-${button.dataset.sequenceMove}`, button.dataset.sequenceStepId),
        ),
      );
    container.querySelector('[data-sequence-reconfirm]')?.addEventListener('click', () => void run('review'));
    container.querySelector('[data-sequence-clear]')?.addEventListener('click', () => void run('clear'));
    container.querySelector('[data-sequence-run]')?.addEventListener('click', () => void run('execute'));
  }

  // ---- Public API ----
  window.SylviaActionQueue = {
    actionAsksFirst,
    appendQueuedAction,
    askAboutAction,
    askBeforeAction,
    nativePanelProjection,
    queueOperation,
    queueProjection,
    queueView,
    queueWeaponReload,
    queueWeaponReloadSteps,
    refreshQueuePresentation,
    sequenceLanes,
    sequenceMarkup,
    sequenceModeActive,
    wireSequence,
  };
})();
