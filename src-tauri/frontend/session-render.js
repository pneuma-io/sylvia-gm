// @ts-check
/* Sylvia GM — rendering a session's history and live projection (window.SylviaSessionRender). */
(() => {
  'use strict';
  // ---- Imports ----
  const { lateBound, state } = window.SylviaState;
  const {
    $,
    escapeHtml,
    friendlyCommandError,
    narrationProjectionIdentity,
    renderNarrationMarkdown,
    retryWaitText,
    whenText,
  } = window.SylviaDom;
  const {
    activityIsWorking,
    ensureSessionActivity,
    reconcileBuilderActivity,
    selectedActivity,
    selectedActivityMatches,
    selectedSessionIsWorking,
    selectedStatus,
    setInlineStatus,
  } = window.SylviaSessionActivity;
  const { refreshBuilderChats, showHome } = window.SylviaCampaignIndex;
  const { refreshQueuePresentation } = window.SylviaActionQueue;
  const { gmCreatureTurn, panelPlayerReason, readRulesetPanels, renderRulesetPanelProjection, renderRulesetPanels } =
    window.SylviaGamePanels;
  const {
    builderQuestionCardMarkup,
    builderQuestionFallbackMarkup,
    builderQuestionFormMarkup,
    builderQuestionFromEvidence,
    chronologyKeyAttribute,
    forgetDrawnMarkup,
    openCampaign,
    readStoryFrom,
    renderSessionModelState,
    replaceClickHandler,
    selectedCampaignOpening,
    updateCampaignOpening,
    updateChronology,
    wireBuilderQuestionForms,
  } = window.SylviaSessionView;
  const {
    groupedResultCardMarkup,
    packageActivityLabel,
    partNotWorkedOut,
    resultCardGroupMember,
    storyResultMarkup,
    supersededCheckFailures,
    toolResultMarkup,
    wireBuilderResultActions,
    wireResultCardActions,
  } = window.SylviaResultCards;
  // Defined in scripts that load after this one: looked up when called.
  const { returnCreationSubflow, updateCampaignReturnControl } = lateBound('SylviaCampaignConstruction', [
    'returnCreationSubflow',
    'updateCampaignReturnControl',
  ]);
  const {
    checkWaitingStart,
    pendingCampaignStart,
    refreshSessionInputAdmission,
    selectedSessionEntry,
    settlePendingCampaignStart,
    startPendingCampaign,
    waitingSmallWindow,
  } = lateBound('SylviaCampaignActions', [
    'checkWaitingStart',
    'pendingCampaignStart',
    'refreshSessionInputAdmission',
    'selectedSessionEntry',
    'settlePendingCampaignStart',
    'startPendingCampaign',
    'waitingSmallWindow',
  ]);
  const { openConnectionSettings, openSettings } = lateBound('SylviaSettingsProviders', [
    'openConnectionSettings',
    'openSettings',
  ]);
  const { projectedSpellSummaries } = lateBound('SylviaPanelCards', ['projectedSpellSummaries']);
  const { clearAcceptedInput, renderResponseBlocks, respondToPlayerAction, retry, submitInput } = lateBound(
    'SylviaPlayLoop',
    ['clearAcceptedInput', 'renderResponseBlocks', 'respondToPlayerAction', 'retry', 'submitInput'],
  );
  // ---- End of imports ----
  /**
   * An element of the rendered chronology, with the data attributes its markup writes. The elements found from it
   * are chronology elements too.
   * @typedef {{ dataset: Record<string, string>, open: boolean,
   *   querySelector(selectors: string): SessionElement | null,
   *   querySelectorAll(selectors: string): NodeListOf<SessionElement> } & HTMLElement} SessionElement
   */

  // ---- Render the authoritative selected-session projection ----
  // Display pages never replace model context; completion invalidates pre-terminal reads.
  /** @param {string} sessionId */
  async function readDisplayHistory(sessionId, liveRefresh = false) {
    if (!state.bridge.session_history_page) return state.bridge.session_context(sessionId);
    let history = state.displayHistory;
    if (!history || history.sessionId !== sessionId) {
      history = { sessionId, context: null, cursor: null, loadingOlder: false, error: false, generation: 0 };
      state.displayHistory = history;
    }
    if (history.refresh) return history.refresh;
    const current = () => state.displayHistory === history && state.activeSessionId === sessionId;
    const initialGeneration = history.generation;
    const loadPage = async () => {
      // During one live attempt the page already has the earlier messages. Read the recent
      // changes first. A burst still fills every gap, and an invalidated read starts over in full.
      const tail = liveRefresh && history.generation === initialGeneration && history.context?.messages?.length;
      let page = tail
        ? await state.bridge.session_history_page(sessionId, null, 12)
        : await state.bridge.session_history_page(sessionId);
      if (!current()) return null;
      let incoming = page.messages || [];
      let cursor = page.next_before_sequence;
      // A gap read can report a later head than the messages it actually returned.
      const previousLatest = history.context?.messages?.at(-1)?.sequence ?? history.context?.latest_sequence;
      // A long-running turn may add more than one page between display refreshes.
      while (previousLatest != null && cursor != null && incoming.length && incoming[0].sequence > previousLatest + 1) {
        const gap = await state.bridge.session_history_page(sessionId, cursor);
        if (!current()) return null;
        // A gap read can observe a newer reply that closed the projected form.
        if ((gap.latest_sequence ?? 0) > (page.latest_sequence ?? 0)) {
          page = { ...page, ...gap, messages: page.messages, next_before_sequence: page.next_before_sequence };
        }
        incoming = [...(gap.messages || []), ...incoming];
        cursor = gap.next_before_sequence;
      }
      return { page, incoming, cursor };
    };
    history.refresh = (async () => {
      while (current()) {
        const generation = history.generation;
        let loaded;
        try {
          loaded = await loadPage();
        } catch (error) {
          if (!current()) return null;
          if (generation !== history.generation) continue;
          throw error;
        }
        if (!current()) return null;
        // All joined renderers wait for the replacement read, including a poll already in flight.
        if (generation !== history.generation) continue;
        // loadPage returns null only when this history is not current, and that case returned above.
        const { page, incoming, cursor } = /** @type {JsonRecord} */ (loaded);
        const messages = new Map(
          (history.context?.messages || []).map((/** @type {JsonRecord} */ m) => [m.sequence, m]),
        );
        incoming.forEach((/** @type {JsonRecord} */ m) => messages.set(m.sequence, m));
        if (!history.context) history.cursor = cursor;
        history.context = { ...page, messages: [...messages.values()].sort((a, b) => a.sequence - b.sequence) };
        return history.context;
      }
      return null;
    })();
    try {
      return await history.refresh;
    } finally {
      history.refresh = null;
    }
  }
  function historyLoaderMarkup() {
    const history = state.displayHistory;
    if (!history || history.sessionId !== state.activeSessionId || history.cursor == null) return '';
    return (
      '<div class="panel-empty" data-chronology-key="older-history" role="status">' +
      (history.loadingOlder
        ? 'Loading older messages…'
        : `<button type="button" class="btn btn-secondary btn-sm" data-load-older>${
            history.error ? 'Could not load older messages. Retry' : 'Load older messages'
          }</button>`) +
      '</div>'
    );
  }
  // One reply can save dozens of messages (tool calls, rolls, bookkeeping), so a press counts replies.
  const OLDER_REPLIES = 10;
  const OLDER_PAGE_MESSAGES = 200;
  const OLDER_PAGES_AT_MOST = 10;
  // The messages that ask for a reply: the player's words, an action's result, the campaign's start.
  /** @param {JsonRecord} message */
  const asksForReply = (message) =>
    message.kind === 'user' ||
    (message.kind === 'evidence' && ['campaign_start', 'player_action_response'].includes(message.content?.kind));
  /** Older messages before `cursor`, enough for OLDER_REPLIES replies, or null once `current` says no.
   * @param {string} sessionId @param {number} cursor @param {() => boolean} current
   * @returns {Promise<{ messages: JsonRecord[], cursor: number | null } | null>} */
  async function readOlderMessages(sessionId, cursor, current) {
    /** @type {JsonRecord[]} */
    let messages = [];
    /** @type {number | null} */
    let before = cursor;
    for (let pages = 0; before != null && pages < OLDER_PAGES_AT_MOST; pages++) {
      /** @type {JsonRecord} */
      const page = await state.bridge.session_history_page(sessionId, before, OLDER_PAGE_MESSAGES);
      if (!current()) return null;
      messages = [...(page.messages || []), ...messages];
      const next = page.next_before_sequence ?? null;
      before = next != null && next < before ? next : null;
      if (messages.filter(asksForReply).length >= OLDER_REPLIES) break;
    }
    return { messages, cursor: before };
  }
  // Restore the viewport after prepending, rather than jumping to the newest message.
  /**
   * @param {(context: JsonRecord) => void} redraw  Redraws the loaded history; older pages load only after the first.
   * @param {((context: JsonRecord) => Promise<void>) | null} [enrich]
   */
  function wireHistoryLoader(redraw, enrich = null) {
    const history = state.displayHistory;
    const container = $('chronology');
    if (!history || history.sessionId !== state.activeSessionId) return;
    history.redraw = redraw;
    const repaint = () => {
      const top = container.scrollTop;
      const height = container.scrollHeight;
      history.redraw(history.context);
      container.scrollTop = top + container.scrollHeight - height;
    };
    const load = async () => {
      if (state.displayHistory !== history || history.loadingOlder || history.cursor == null) return;
      history.loadingOlder = true;
      history.error = false;
      repaint();
      try {
        const older = await readOlderMessages(
          history.sessionId,
          history.cursor,
          () => state.displayHistory === history,
        );
        if (!older) return;
        const merged = new Map(history.context.messages.map((/** @type {JsonRecord} */ m) => [m.sequence, m]));
        older.messages.forEach((/** @type {JsonRecord} */ m) => {
          if (!merged.has(m.sequence)) merged.set(m.sequence, m);
        });
        const nextContext = {
          ...history.context,
          messages: [...merged.values()].sort((a, b) => a.sequence - b.sequence),
        };
        if (enrich) await enrich(nextContext);
        if (state.displayHistory !== history) return;
        history.context = nextContext;
        history.cursor = older.cursor;
      } catch {
        history.error = true;
      } finally {
        history.loadingOlder = false;
        if (state.displayHistory === history) {
          repaint();
        }
      }
    };
    if (container.sylviaHistoryScroll) container.removeEventListener('scroll', container.sylviaHistoryScroll);
    container.sylviaHistoryScroll = () => {
      if (container.scrollTop <= 48 && !history.error) void load();
    };
    container.addEventListener('scroll', container.sylviaHistoryScroll);
    // Keyed chronology preserves this button across polls; replace its captured history loader.
    const olderButton = container.querySelector('[data-load-older]');
    if (olderButton)
      replaceClickHandler(olderButton, () => {
        void load();
      });
  }
  async function renderBuilderSession(sessionId = state.activeSessionId) {
    if (!state.bridge || !state.bridge.session_context || !sessionId || state.activeSessionId !== sessionId) return;
    const activity = ensureSessionActivity({ sessionId, sessionRole: 'builder' });
    let context;
    try {
      context = await readDisplayHistory(sessionId);
    } catch {
      context = null;
    }
    if (!selectedActivityMatches(activity) || state.activeSessionRole !== 'builder') return;
    if (!context) return false;
    renderBuilderHistory(activity, context);
  }
  // Only known routine operations are folded away; meaningful or unknown Builder outputs stay visible.
  /** @param {string | null | undefined} name */
  function routineActivityLabel(name) {
    // Hosted providers identify package tools with this stable alias prefix.
    if (typeof name !== 'string') return null;
    name = name.replace(/^tool_[a-f0-9]{12}_/, '');
    if (
      [
        'read_file',
        'list_files',
        'search_files',
        'read_reference',
        'search_knowledge',
        'read_campaign_file',
        'read_campaign_reference',
        'search_campaign_knowledge',
        'read_session_history',
        'list_directory',
        'search_library',
        'discover_library',
        'get_library_item',
        'get_content_definition',
        'inspect_builder_references',
      ].includes(name)
    )
      return 'Read campaign data';
    if (['write_file', 'edit_file', 'create_file', 'copy_builder_reference'].includes(name)) return 'Write to file';
    if (
      [
        'update_character',
        'update_character_state',
        'update_campaign_state',
        'commit_campaign_file',
        'update_campaign_file',
      ].includes(name)
    )
      return 'Update campaign records';
    if (name === 'set_question_aside') return 'Set a question aside';
    return null;
  }
  /**
   * Same-kind record cards about different creatures, with nothing shown between them, read as one
   * card: a party's rest is one card, not one for each of them.
   * @param {(JsonRecord | null)[]} contents  the saved result behind each rendered entry, if any
   * @param {string[]} rendered  each message's markup, '' where it shows nothing
   * @param {(index: number) => string} keyFor  the chronology key attribute of an entry
   */
  function mergeResultCardRuns(contents, rendered, keyFor) {
    const merged = [...rendered];
    let index = 0;
    while (index < merged.length) {
      const member = merged[index] ? resultCardGroupMember(contents[index]) : null;
      if (!member) {
        index += 1;
        continue;
      }
      const run = [index];
      const names = new Set([member.name]);
      let next = index + 1;
      for (; next < merged.length; next += 1) {
        if (!merged[next]) continue;
        const candidate = resultCardGroupMember(contents[next]);
        if (!candidate || candidate.kind !== member.kind || names.has(candidate.name)) break;
        run.push(next);
        names.add(candidate.name);
      }
      if (run.length > 1) {
        const markup = groupedResultCardMarkup(
          run.map((position) => /** @type {JsonRecord} */ (contents[position])),
          keyFor(index),
        );
        if (markup) {
          merged[index] = markup;
          for (const position of run.slice(1)) merged[position] = '';
        }
      }
      index = run.length > 1 ? run[run.length - 1] + 1 : index + 1;
    }
    return merged;
  }
  /** @param {string} name */
  function builderProgressStage(name) {
    if (['get_content_definition', 'inspect_builder_references', 'read_file'].includes(name))
      return 'Reviewed references';
    if (['write_file', 'edit_file', 'copy_builder_reference'].includes(name)) return 'Updated draft';
    if (['check_participant_draft', 'check_participant_draft_file', 'check_character_profile_draft'].includes(name))
      return 'Checked character';
    if (
      ['publish_participant_artifact', 'publish_participant_artifact_file', 'publish_character_profile'].includes(name)
    )
      return 'Saved character';
    return null;
  }
  /** @param {JsonRecord} content */
  function activityTerminal(content) {
    if (content.kind === 'gm_turn_activity') return 'completed';
    if (!['builder_attempt_terminal', 'session_attempt_terminal'].includes(content.kind)) return null;
    if (content.status === 'completed') return 'completed';
    if (content.status === 'stopped' || content.failure_category === 'user_cancelled') return 'stopped';
    return content.activity_timing?.phase === 'failed' || content.failure_category || content.reason_code
      ? 'failed'
      : 'interrupted';
  }
  /**
   * @param {JsonRecord} result
   * @param {JsonRecord} [outer]
   */
  function activityResultStatus(result, outer = {}) {
    const status = outer.status || result.status;
    if (status === 'pending') return 'Waiting';
    if (status === 'rejected') return 'Rejected';
    const error = result.error ?? outer.error;
    const hasError = typeof error === 'string' ? Boolean(error.trim()) : Boolean(error);
    if (['failed', 'error', 'action_failed'].includes(status) || result.success === false || hasError) return 'Failed';
    if (['skipped', 'cancelled', 'stopped'].includes(status)) return 'Stopped';
    if (status === 'awaiting_choice') return 'Needs input';
    if (status === 'action_committed') return 'Committed';
    return result.success === true || ['completed', 'committed', 'success', 'ok', 'ingested'].includes(status)
      ? 'Done'
      : 'Returned';
  }
  /** @param {number} milliseconds */
  function activityDuration(milliseconds) {
    if (!Number.isFinite(milliseconds) || milliseconds < 0) return '';
    const seconds = Math.floor(milliseconds / 1000);
    return seconds < 60 ? `${seconds}s` : `${Math.floor(seconds / 60)}m ${String(seconds % 60).padStart(2, '0')}s`;
  }
  // Correlation comes from saved ingress metadata, never arrival timing or narration text.
  // A connection's display name, or undefined: provider IDs are internal.
  /** @param {string | null | undefined} providerId */
  function providerName(providerId) {
    const choice = state.modelChoices.find(
      (/** @type {JsonRecord} */ candidate) => candidate.provider_id === providerId,
    );
    return choice?.provider_name;
  }
  /**
   * @param {JsonRecord[]} messages
   * @param {string[]} cards
   * @param {JsonRecord | null} context
   * @param {string} role
   * @param {JsonRecord | null} [liveActivity]
   */
  function groupedAgentActivity(messages, cards, context, role, liveActivity = null) {
    const groups = new Map();
    const hidden = new Set();
    const calls = new Map();
    const routineActions = new Set(
      messages
        .filter(
          (message) =>
            message.content?.activity?.attempt_id &&
            message.content?.action_id &&
            packageActivityLabel(message.content),
        )
        .map((message) => `${message.content.activity.attempt_id}:${message.content.action_id}`),
    );
    const groupFor = (/** @type {unknown} */ attempt, /** @type {unknown} */ basis, /** @type {number} */ position) => {
      if (typeof attempt !== 'string' || !attempt) return null;
      const basisIndex = messages.findIndex((message) => message.message_id === basis);
      if (!groups.has(attempt))
        groups.set(attempt, {
          attempt,
          position: basisIndex >= 0 ? basisIndex + 1 : position,
          entries: [],
          thinking: [],
          status: null,
        });
      else if (basisIndex >= 0) groups.get(attempt).position = basisIndex + 1;
      return groups.get(attempt);
    };
    messages.forEach((message, index) => {
      const content = message.content || {};
      const correlation = typeof content.activity === 'object' ? content.activity : null;
      const attempt = correlation?.attempt_id || content.attempt_id;
      const terminalBasis = content.kind === 'session_attempt_terminal' ? content.message_id : null;
      const group = groupFor(
        attempt,
        correlation?.basis_message_id || content.basis_message_id || terminalBasis,
        message.kind === 'user' ? index + 1 : index,
      );
      if (!group) return;
      if (content.kind === 'provider_tool_calls') {
        for (const call of content.assistant?.tool_calls || []) {
          const key = `${attempt}:${content.inference_id || ''}:${call.id}`;
          const entry = {
            key,
            label: routineActivityLabel(call.function?.name) || 'Resolve game action',
            status: 'Waiting',
            order: correlation?.source_order ?? index,
          };
          calls.set(key, entry);
          group.entries.push(entry);
        }
      } else if (activityTerminal(content)) {
        group.status = activityTerminal(content);
        group.timing = content.activity_timing;
        group.reason = failureReason(content);
        if (content.kind === 'gm_turn_activity') hidden.add(index);
      } else if (content.kind === 'provider_tool_results') {
        for (const result of content.results || []) {
          /** @type {JsonRecord} */
          let recorded = {};
          try {
            recorded = JSON.parse(result.content || '{}') || {};
          } catch {
            /* Older opaque receipt. */
          }
          const key = `${attempt}:${content.inference_id || ''}:${result.tool_call_id}`;
          const entry = calls.get(key);
          if (routineActions.has(`${attempt}:${recorded.action_id}`)) {
            if (entry) entry.hidden = true;
            continue;
          }
          const label =
            packageActivityLabel(recorded) ||
            routineActivityLabel(result.name) ||
            entry?.label ||
            'Resolve game action';
          if (entry) Object.assign(entry, { label, status: activityResultStatus(recorded) });
          else
            group.entries.push({
              key,
              label,
              status: activityResultStatus(recorded),
              order: correlation?.source_order ?? index,
            });
        }
      } else {
        const routine = packageActivityLabel(content) || routineActivityLabel(content.tool_name);
        const stage = role === 'builder' ? builderProgressStage(content.tool_name) : null;
        // A null stage reads the missing "null" entry.
        const label =
          routine ||
          /** @type {Record<string, string>} */ ({
            'Checked character': 'Check character',
            'Saved character': 'Save character',
          })[/** @type {string} */ (stage)];
        const result = content.result || {};
        const status = activityResultStatus(result, content);
        const failed = ['Failed', 'Rejected', 'Stopped', 'Waiting'].includes(status);
        if (stage && status === 'Done') group.lastStage = stage;
        if (label) {
          group.entries.push({ key: message.message_id, label, status, order: correlation?.source_order ?? index });
          if (routine && !failed && result.result_card == null && !partNotWorkedOut(content)) hidden.add(index);
        }
      }
    });
    const observed = context?.activity_progress;
    if (liveActivity?.attemptId && activityIsWorking(liveActivity)) {
      const basis =
        observed?.attempt_id === liveActivity.attemptId
          ? observed.basis_message_id
          : liveActivity.pendingInput?.messageId;
      groupFor(liveActivity.attemptId, basis, messages.length);
    }
    const saved = context?.activity;
    if (
      saved &&
      groups.has(saved.attempt_id) &&
      !groups.get(saved.attempt_id).status &&
      ['completed', 'stopped', 'interrupted'].includes(saved.status)
    ) {
      groups.get(saved.attempt_id).status = saved.status;
    }
    for (const thinking of context?.thinking || []) {
      const basisIndex = messages.findIndex((message) => message.message_id === thinking.basis_message_id);
      if (basisIndex < 0 && !groups.has(thinking.attempt_id)) continue;
      const group = groupFor(thinking.attempt_id, thinking.basis_message_id, basisIndex + 1);
      group.thinking.push(thinking);
    }
    const additions = new Map();
    /** @type {Record<string, string>} */
    const operations = {
      read: 'Reading campaign data',
      write: 'Writing a file',
      validate: 'Checking content',
      save: 'Saving content',
      question: 'Preparing a question',
      action: 'Running a tool',
    };
    // The GM's live work in the game's words: whose turn is being played, or what kind of
    // thing is happening, never what happens. A creature's name shows only once the fight has been
    // shown; until then its turn reads as the GM deciding what happens next. Once the GM's
    // decisions are done, its closing round reads as writing the scene and the Campaign File.
    /**
     * @param {string} phase
     * @param {JsonRecord | null} progress
     */
    const gmActivityStatus = (phase, progress) => {
      if (typeof progress?.actor === 'string')
        return progress.actor ? `${progress.actor}'s turn…` : 'The GM is deciding what happens next…';
      const closing = progress?.closing === true;
      if (phase === 'tool' && progress?.operation === 'read') return 'The GM is checking their notes…';
      if (closing && ['provider', 'working', 'tool'].includes(phase))
        return 'The GM is writing the scene and saving the Campaign File…';
      if (phase === 'provider') return 'The GM is thinking…';
      if (phase === 'compacting') return 'The GM is gathering their notes…';
      if (phase !== 'tool') return null;
      return 'The GM is rolling and checking the rules…';
    };
    /** @type {Record<string, string>} */
    const phases = {
      queued: 'Starting',
      working: 'Working',
      provider: 'Waiting for model',
      tool: 'Waiting for tool',
      retrying: 'Retrying',
      waiting_to_retry: 'Retrying',
      compacting: 'Gathering notes',
      stopping: 'Stopping',
    };
    for (const group of groups.values()) {
      const live = liveActivity?.attemptId === group.attempt && activityIsWorking(liveActivity) && !group.status;
      const progress = live && observed?.attempt_id === group.attempt ? observed : null;
      const livePhase = phases[progress?.phase] ? progress.phase : liveActivity?.activityPhase || 'working';
      const phase = live ? livePhase : group.status || 'recorded';
      const terminal = ['completed', 'stopped', 'interrupted', 'failed'].includes(phase);
      let status =
        phases[phase] ||
        /** @type {Record<string, string>} */ ({
          completed: 'Response complete',
          stopped: 'Stopped',
          failed: 'Failed',
          interrupted: 'Interrupted',
          recorded: 'Recorded',
        })[phase] ||
        'Working';
      if (live && phase === 'tool') status = operations[progress?.operation] || phases.tool;
      if (live && role === 'dm') status = gmActivityStatus(phase, progress) || status;
      if (live && phase === 'waiting_to_retry') {
        // Stop stays available throughout the wait.
        const provider = providerName(context?.session?.provider_id) || 'the model provider';
        status = retryWaitText(provider, progress?.operation, progress?.again_at);
      }
      if (live && role === 'builder' && group.lastStage) status += ` · Last: ${group.lastStage}`;
      const timing = progress || group.timing;
      // A running turn's time is never less than the time since the player sent it, whatever
      // the last snapshot read.
      const startedAt = live && typeof liveActivity?.startedAt === 'number' ? liveActivity.startedAt : null;
      const elapsed = activityDuration(
        startedAt == null
          ? timing?.elapsed_ms
          : Math.max(Number.isFinite(timing?.elapsed_ms) ? timing.elapsed_ms : 0, Date.now() - startedAt),
      );
      const quiet = live && timing?.quiet_ms >= 1000 ? activityDuration(timing.quiet_ms) : '';
      const entries = group.entries
        .filter((/** @type {JsonRecord} */ entry) => !entry.hidden)
        .map((/** @type {JsonRecord} */ entry) => ({
          order: entry.order,
          html:
            `<div class="agent-operation" data-activity-entry="${escapeHtml(entry.key || '')}">` +
            `<span>${escapeHtml(entry.label)}</span><span>${escapeHtml(
              terminal && entry.status === 'Waiting' ? 'Incomplete' : entry.status,
            )}</span></div>`,
        }));
      for (const thinking of group.thinking) {
        const identity = `thinking-${group.attempt}-${thinking.response_id}`;
        entries.push({
          order: thinking.source_order,
          html:
            `<details class="agent-thinking" data-disclosure-key="${escapeHtml(identity)}" ` +
            `data-activity-entry="${escapeHtml(identity)}" data-thinking-attempt="${escapeHtml(group.attempt)}" ` +
            `data-thinking-version="${Number(thinking.chunk_count) || 0}" ` +
            `data-thinking-response="${escapeHtml(thinking.response_id)}">` +
            '<summary>Thinking <span class="thinking-warning">May contain spoilers</span></summary>' +
            '<div class="thinking-body"></div></details>',
        });
      }
      if (!entries.length && !group.status && !live) continue;
      const actor = role === 'builder' ? 'Builder activity' : 'GM activity';
      const html =
        `<details class="agent-activity" data-activity-phase="${escapeHtml(phase)}" ` +
        `data-chronology-key="activity-${escapeHtml(group.attempt)}" ` +
        `data-disclosure-key="activity-${escapeHtml(group.attempt)}">` +
        `<summary>${terminal ? 'View activity' : actor}` +
        `<span class="activity-motion" aria-hidden="true"><i></i><i></i><i></i></span>` +
        `<span data-activity-status role="status" aria-live="${live ? 'polite' : 'off'}" aria-atomic="true" ` +
        `class="agent-activity-status">${escapeHtml(status)}</span>` +
        `<span class="activity-time" data-activity-time${startedAt == null ? '' : ` data-activity-started="${startedAt}"`}>` +
        `${elapsed ? escapeHtml(elapsed) : ''}</span></summary>` +
        `<span class="activity-actor">${actor}</span>` +
        `<div class="agent-activity-trail">` +
        `<p class="activity-observation" data-activity-observation>${
          quiet
            ? `No new activity for ${escapeHtml(quiet)}. Last observed: ${escapeHtml(
                operations[progress?.last_operation] || phases[phase] || 'Working',
              )}.`
            : escapeHtml((phase === 'failed' && group.reason) || '')
        }</p>` +
        `${entries
          .sort((/** @type {JsonRecord} */ a, /** @type {JsonRecord} */ b) => a.order - b.order)
          .map((/** @type {JsonRecord} */ entry) => entry.html)
          .join('')}` +
        '</div></details>';
      additions.set(group.position, (additions.get(group.position) || '') + html);
    }
    return [
      ...cards.map((card, index) => (additions.get(index) || '') + (hidden.has(index) ? '' : card)),
      additions.get(cards.length) || '',
    ];
  }
  // Fetch private text only for a deliberately opened control, and never paint a different session.
  /** @param {SessionElement} container */
  function wireThinkingInspection(container) {
    const sessionId = state.activeSessionId;
    container.querySelectorAll('details[data-thinking-response]').forEach((element) => {
      const inspect = async () => {
        const body = element.querySelector('.thinking-body');
        if (!element.open || !body || body.dataset.loaded || body.dataset.loading) return;
        body.dataset.loading = 'true';
        body.textContent = 'Loading thinking…';
        try {
          const response = await state.bridge.inspect_provider_thinking(
            sessionId,
            element.dataset.thinkingAttempt,
            element.dataset.thinkingResponse,
          );
          if (state.activeSessionId !== sessionId || !element.isConnected) return;
          body.textContent = typeof response?.text === 'string' ? response.text : 'Thinking unavailable.';
          body.dataset.loaded = 'true';
        } catch {
          if (state.activeSessionId === sessionId && element.isConnected) {
            body.textContent = 'Could not load thinking. Close and reopen to retry.';
          }
        } finally {
          delete body.dataset.loading;
        }
      };
      element.ontoggle = inspect;
      if (element.open) void inspect();
    });
  }
  // The Builder stops that ask the player whether to keep going, and what Keep trying sends.
  /** @type {Record<string, { said: string, keepTrying: string }>} */
  const BUILDER_STOP_QUESTIONS = {
    repeated_tool_failure: {
      said: 'Builder kept hitting the same tool failure.',
      keepTrying: 'Keep trying, with a different approach.',
    },
    repeated_step: {
      said: 'Builder kept repeating the same step without making progress.',
      keepTrying: 'Keep trying, with a different approach.',
    },
    output_limit: {
      said: "Builder's replies kept reaching the model's response limit. You can also raise the Builder output token limit in Settings.",
      keepTrying: 'Keep going, in smaller steps.',
    },
    provider_paused: { said: "The model's web search kept pausing.", keepTrying: 'Keep going.' },
  };
  // Stops saved before Builder asked, and stops it doesn't ask about.
  /** @type {Record<string, string>} */
  const BUILDER_STOP_EXPLANATIONS = {
    tool_limit:
      'Builder reached its work limit after automatic continuation. Saved work is retained. Send a message to continue.',
    required_reference_unavailable:
      'Builder stopped because a selected source could not be read. Saved work is retained. Check the selected source content before continuing.',
    repeated_reference_failure:
      'Builder stopped after repeated attempts to read the same source. Saved work is retained. Review the source error before continuing.',
  };
  /**
   * A Builder turn's stop. On the latest turn, a loop or limit stop asks: keep trying, or stop here?
   * @param {JsonRecord} content
   * @param {string} key
   * @param {{ current: boolean, stoppedHere: boolean }} where
   */
  function builderStopMarkup(content, key, { current, stoppedHere }) {
    const question = content.status === 'interrupted' ? BUILDER_STOP_QUESTIONS[content.reason_code] : null;
    if (!question) {
      const explanation =
        (content.status === 'interrupted' && BUILDER_STOP_EXPLANATIONS[content.reason_code]) ||
        'Saved work is retained. Send a message when you are ready to continue.';
      return (
        `<div class="story-card builder-interruption"${key}>` +
        `<div class="story-header">${content.status === 'stopped' ? 'Stopped' : 'Interrupted'}</div>` +
        `<div class="story-text">${explanation}</div></div>`
      );
    }
    const asking = current && !stoppedHere;
    const text = stoppedHere
      ? 'Stopped here. Everything already saved stays saved. Your next message continues the work.'
      : `${question.said} Everything already saved stays saved.${asking ? ' Keep trying, or stop here?' : ''}`;
    const buttons = asking
      ? `<div class="retry-card-choices">` +
        `<button type="button" class="btn btn-primary btn-sm" data-action="builder-keep-trying" ` +
        `data-message="${escapeHtml(question.keepTrying)}">Keep trying</button>` +
        `<button type="button" class="btn btn-secondary btn-sm" data-action="builder-stop-here" ` +
        `data-attempt-id="${escapeHtml(content.attempt_id || '')}">Stop here</button></div>`
      : '';
    return (
      `<div class="story-card builder-interruption"${key}>` +
      `<div class="story-header">${stoppedHere ? 'Stopped' : 'Builder is struggling'}</div>` +
      `<div class="story-text">${escapeHtml(text)}</div>${buttons}</div>`
    );
  }
  /**
   * Keep trying sends Builder its message; Stop here closes the question and leaves the box open.
   * @param {SessionElement} container
   * @param {JsonRecord} activity
   * @param {JsonRecord} context
   */
  function wireBuilderStopCard(container, activity, context) {
    container.querySelectorAll('[data-action="builder-keep-trying"]').forEach((button) => {
      replaceClickHandler(button, () => {
        if (activityIsWorking(activity)) return;
        void submitInput(button.dataset.message || '');
      });
    });
    container.querySelectorAll('[data-action="builder-stop-here"]').forEach((button) => {
      replaceClickHandler(button, () => {
        activity.builderStoppedAttemptId = button.dataset.attemptId || null;
        renderBuilderHistory(activity, context);
        if (selectedActivityMatches(activity)) $('player-input').focus();
      });
    });
  }
  /**
   * The run's progress hint while the owner reports one. Once the owner clears it, the composer
   * says what the turn is doing again rather than keeping a finished hint.
   * @param {JsonRecord} activity @param {JsonRecord | null} context
   */
  function showContextHint(activity, context) {
    const hint = typeof context?.context_status_hint === 'string' ? context.context_status_hint : '';
    if (hint) {
      activity.shownStatusHint = hint;
      selectedStatus(activity, hint);
    } else if (activity.shownStatusHint) {
      activity.shownStatusHint = null;
      if (activityIsWorking(activity))
        selectedStatus(
          activity,
          activity.contextCompaction ? 'Compacting context · saved conversation is kept' : 'Streaming…',
        );
    }
  }
  const PARTICIPANT_PUBLISH_TOOLS = ['publish_participant_artifact', 'publish_participant_artifact_file'];
  /**
   * The Interview a campaign-free Builder chat was started from, and the newest character it saved
   * for that Interview's party; null for any other chat.
   * @param {string} sessionId
   * @param {JsonRecord[]} launchMessages
   * @param {JsonRecord[]} messages
   * @param {JsonRecord | null} context
   */
  function interviewReturn(sessionId, launchMessages, messages, context) {
    if (context?.session?.campaign_id != null) return null;
    const launch = launchMessages.find(
      (message) => message.kind === 'evidence' && message.content?.kind === 'builder_launch_context',
    )?.content;
    const request = launch?.launch_request;
    if (!request?.campaign_id || !request.parent_session_id) return null;
    const saved = [...messages]
      .reverse()
      .map((message) => message.content || {})
      .find(
        (content) =>
          PARTICIPANT_PUBLISH_TOOLS.includes(String(content.tool_name || '')) &&
          content.result?.status === 'published' &&
          content.result.kind === launch.purpose &&
          typeof content.result.id === 'string',
      )?.result;
    return {
      sessionId,
      campaignId: String(request.campaign_id),
      parentSessionId: String(request.parent_session_id),
      character: saved ? { id: saved.id, name: String(saved.name || saved.title || ''), kind: saved.kind } : null,
    };
  }
  /** @param {JsonRecord} activity @param {JsonRecord} context */
  function renderBuilderHistory(activity, context) {
    const sessionId = activity.sessionId;
    const container = $('chronology');
    reconcileBuilderActivity(activity, context && context.activity);
    showContextHint(activity, context);
    renderSessionModelState(context);
    const constructionPanel = $('construction-panel');
    // The attached Interview owns this area while loading as well as when its form is visible.
    if (constructionPanel.parentElement === container) return;
    const messages = context && Array.isArray(context.messages) ? [...context.messages] : [];
    // Current form evidence stays available without expanding the loaded history pages.
    const currentQuestions = Array.isArray(context?.builder_question_messages)
      ? context.builder_question_messages.filter((message) => !message.session_id || message.session_id === sessionId)
      : null;
    if (currentQuestions) {
      const loaded = new Set(messages.map((message) => message.message_id));
      currentQuestions.forEach((message) => {
        if (!loaded.has(message.message_id)) {
          messages.push(message);
          loaded.add(message.message_id);
        }
      });
      messages.sort((left, right) => left.sequence - right.sequence);
    }
    if (activity.pendingInput && messages.some((message) => message.message_id === activity.pendingInput.messageId)) {
      clearAcceptedInput(activity);
      // The owner saves the opening title before inference; refresh it once on input acceptance.
      if (
        !activity.campaignId &&
        state.builderChats.some(
          (/** @type {JsonRecord} */ chat) =>
            chat.session?.session_id === sessionId && chat.display_name === 'New chat',
        )
      ) {
        void refreshBuilderChats();
      }
    }
    const launchMessages = context.launch_messages || messages;
    const subflowLink = launchMessages.find(
      (/** @type {JsonRecord} */ message) =>
        message.kind === 'evidence' && message.content && message.content.kind === 'creation_subflow_link',
    );
    const hasIndependentLaunch = launchMessages.some(
      (/** @type {JsonRecord} */ message) =>
        message.kind === 'evidence' && message.content && message.content.kind === 'builder_launch_context',
    );
    const hasActiveCampaignLink = context?.session?.campaign_id != null || !hasIndependentLaunch;
    state.builderCampaignReturn = interviewReturn(sessionId, launchMessages, messages, context);
    updateCampaignReturnControl();
    state.activeCreationSubflow =
      subflowLink && hasActiveCampaignLink
        ? {
            campaign_id: subflowLink.content.campaign_id,
            parent_session_id: subflowLink.content.parent_session_id,
            child_session_id: sessionId,
            purpose: subflowLink.content.purpose,
            resume_step: subflowLink.content.resume_step,
          }
        : null;
    const provisional = context && Array.isArray(context.provisional) ? context.provisional : [];
    if (!messages.length && !provisional.length) {
      updateChronology(
        container,
        '<div class="empty-state" data-chronology-key="empty-builder">' +
          '<div class="empty-icon">◆</div><div>The Builder is ready.</div></div>',
        () => {},
      );
      return;
    }
    let lastUserIndex = -1;
    messages.forEach((message, index) => {
      if (message.kind === 'user') lastUserIndex = index;
    });
    const builderQuestions = messages.map((message, index) =>
      message.kind === 'evidence'
        ? builderQuestionFromEvidence(message.content || {}, message.message_id, index)
        : null,
    );
    // Only explicit durable answer events complete a widget or replace its chat bubble.
    const savedAnswers = new Map();
    messages.forEach((message, messageIndex) => {
      const content = message.content || {};
      if (
        message.kind !== 'user' ||
        content.kind !== 'builder_question_answer' ||
        !Array.isArray(content.answers) ||
        !content.answers.length
      )
        return;
      const seen = new Set();
      const valid = content.answers.every((/** @type {JsonRecord} */ answer) => {
        if (
          !answer ||
          ['question_message_id', 'tool_call_id', 'widget_id', 'question', 'value', 'label'].some(
            (field) => typeof answer[field] !== 'string' || !answer[field].length,
          ) ||
          !['text', 'select', 'cascade', 'confirm'].includes(answer.type) ||
          typeof answer.custom !== 'boolean' ||
          seen.has(answer.question_message_id)
        )
          return false;
        seen.add(answer.question_message_id);
        const question = builderQuestions.find((item) => item?.key === answer.question_message_id);
        return (
          !question ||
          (question.toolCallId === answer.tool_call_id &&
            question.id === answer.widget_id &&
            question.type === answer.type &&
            question.question === answer.question &&
            question.index < messageIndex)
        );
      });
      if (!valid) return;
      savedAnswers.set(message, content.answers);
      content.answers.forEach((/** @type {JsonRecord} */ answer) => {
        const question = builderQuestions.find((item) => item?.key === answer.question_message_id);
        if (question && !question.answer) question.answer = answer;
      });
    });
    const activeQuestions = builderQuestions.filter(
      (question) =>
        question &&
        !question.answer &&
        question.awaiting &&
        (!currentQuestions || currentQuestions.some((message) => message.message_id === question.key)) &&
        (context.latest_user_sequence != null
          ? messages[question.index].sequence > context.latest_user_sequence
          : question.index > lastUserIndex),
    );
    if (context !== null && !activeQuestions.length && lastUserIndex >= 0) {
      if (state.builderQuestionDrafts.delete(sessionId)) state.desktopDrafts?.changed();
    }
    const questionGroupId = `builder-question-form-${sessionId}`;
    const fixedChecks = supersededCheckFailures(
      messages.map((message) => (message.kind === 'evidence' ? message.content : null)),
    );
    const questionBusy = selectedSessionIsWorking() || state.deletingBuilderChats.has(sessionId);
    const committed = messages.map((message, messageIndex) => {
      const content = message.content || {};
      const key = chronologyKeyAttribute(
        message.message_id || `${message.kind}-${message.canonical_sequence ?? ''}-${content.text || ''}`,
      );
      if (message.kind === 'user') {
        if (savedAnswers.has(message)) {
          const detached = savedAnswers
            .get(message)
            .filter(
              (/** @type {JsonRecord} */ answer) =>
                !builderQuestions.some((question) => question?.key === answer.question_message_id),
            );
          return detached.length
            ? `<div class="builder-answered-questions"${key}>` +
                detached
                  .map((/** @type {JsonRecord} */ answer) =>
                    builderQuestionCardMarkup(
                      {
                        question: answer.question,
                        answer,
                      },
                      '',
                      {},
                    ),
                  )
                  .join('') +
                `</div>`
            : '';
        }
        return (
          `<div class="story-card talk"${key}><div class="story-header">You</div>` +
          `<div class="story-text">${escapeHtml(content.text || '')}</div></div>`
        );
      }
      if (message.kind === 'talk') {
        return (
          `<div class="story-card talk"${key}><div class="story-header">Builder</div>` +
          `<div class="story-text">${renderNarrationMarkdown(content.text || '')}</div></div>`
        );
      }
      if (message.kind === 'evidence') {
        const question = builderQuestions[messageIndex];
        if (question) {
          return builderQuestionCardMarkup(question, key, {
            sessionId,
            groupId: questionGroupId,
            active: activeQuestions.includes(question),
            busy: questionBusy,
          });
        }
        if (String(content.tool_name || '') === 'ask_question') {
          return builderQuestionFallbackMarkup(content, key);
        }
        if (content.kind === 'builder_title_preference') return '';
        if (content.kind === 'builder_attempt_terminal') {
          if (content.status === 'completed') return '';
          return builderStopMarkup(content, key, {
            current: messageIndex > lastUserIndex && !activityIsWorking(activity),
            stoppedHere: activity.builderStoppedAttemptId === content.attempt_id,
          });
        }
        if (
          content.kind === 'creation_subflow_link' ||
          content.kind === 'creation_subflow_return' ||
          content.kind === 'builder_launch_context' ||
          content.kind === 'builder_start'
        )
          return '';
        if (content.kind === 'campaign_construction_brief') {
          const premise =
            content.input && content.input.premise ? content.input.premise : 'No starting premise was supplied.';
          return (
            `<div class="story-card talk"${key}><div class="story-header">Campaign brief</div>` +
            `<div class="story-text">${escapeHtml(premise)}</div></div>`
          );
        }
        if (fixedChecks.has(messageIndex)) return '';
        return toolResultMarkup(content, key);
      }
      return '';
    });
    const subflowActions = state.activeCreationSubflow
      ? `<div class="story-card creation-subflow-card" data-chronology-key="creation-subflow-actions">` +
        `<div class="story-header">Campaign setup is waiting</div>` +
        `<div class="story-text">Build and check this ${escapeHtml(
          String(state.activeCreationSubflow.purpose || '').replaceAll('_', ' '),
        )}, then choose what goes back to campaign setup.</div>` +
        `<div class="result-actions">` +
        `<button type="button" class="btn btn-primary btn-sm" data-subflow-return="use">Use in Campaign &amp; Return</button>` +
        `<button type="button" class="btn btn-secondary btn-sm" data-subflow-return="discard">Return Without Using</button>` +
        `<button type="button" class="btn btn-secondary btn-sm" data-subflow-return="stay">Keep Building</button>` +
        `</div></div>`
      : '';
    const live = provisional.map((projection) => renderProjection(projection, activity));
    const questionForm = activeQuestions.length
      ? builderQuestionFormMarkup(sessionId, questionGroupId, questionBusy)
      : '';
    const unfinished =
      context &&
      context.activity &&
      context.activity.status === 'interrupted' &&
      !messages.some(
        (message) =>
          message.content &&
          message.content.kind === 'builder_attempt_terminal' &&
          message.content.attempt_id === context.activity.attempt_id,
      )
        ? '<div class="story-card builder-interruption" data-chronology-key="builder-restart-interruption">' +
          '<div class="story-header">Generation interrupted</div>' +
          '<div class="story-text">The previous response did not finish. Saved work is retained. ' +
          'Send a message when you are ready to continue.</div></div>'
        : '';
    updateChronology(
      container,
      [
        historyLoaderMarkup(),
        ...groupedAgentActivity(messages, committed, context, 'builder', activity),
        questionForm,
        ...live,
        unfinished,
        // Last, where a long build can't scroll it out of sight.
        subflowActions,
      ]
        .filter(Boolean)
        .join(''),
      () => {
        wireBuilderResultActions(container);
        wireBuilderQuestionForms(container);
        wireBuilderStopCard(container, activity, context);
        container.querySelectorAll('[data-subflow-return]').forEach((/** @type {SessionElement} */ button) => {
          replaceClickHandler(button, () => {
            if (button.dataset.subflowReturn === 'stay') {
              $('player-input').focus();
              return;
            }
            void returnCreationSubflow(button.dataset.subflowReturn === 'use');
          });
        });
      },
    );
    wireHistoryLoader((next) => renderBuilderHistory(activity, next));
  }
  /**
   * @param {string} campaignId
   * @param {JsonRecord | null} context
   * @param {string | null} [loadId]
   */
  function readDMProjection(campaignId, context, loadId = null) {
    if (!state.bridge.player_projection_page)
      return state.bridge.player_projection ? state.bridge.player_projection(campaignId, loadId) : [];
    return state.bridge.player_projection_page(campaignId, projectionAfter(context), loadId);
  }
  /** @param {JsonRecord | null} context */
  function projectionAfter(context) {
    const sequences = (context?.messages || [])
      .map((/** @type {JsonRecord} */ m) => m.canonical_sequence)
      .filter(Number.isInteger);
    return sequences.length ? Math.min(...sequences) - 1 : null;
  }
  /**
   * The kept tool cards whose buttons the owner checks again: each card with buttons, once.
   * @param {JsonRecord[]} items
   * @returns {string[]}
   */
  function keptProjectionCards(items) {
    const ids = items
      .filter(
        (item) =>
          item.kind === 'tool_card' &&
          typeof item.action_id === 'string' &&
          Array.isArray(item.safe_payload?.result_card_action_availability) &&
          item.safe_payload.result_card_action_availability.length > 0,
      )
      .map((item) => /** @type {string} */ (item.action_id));
    return [...new Set(ids)];
  }
  /**
   * The page a whole read of the window would give: the kept chronology with its cards'
   * buttons as they are now, then the update's later items and its pending choice, live prose and
   * Retries. Kept items without a sequence (the last read's pending choice, live prose and Retries)
   * are replaced, since the update gives them as they are now.
   * @param {JsonRecord[]} kept
   * @param {JsonRecord} update
   * @returns {JsonRecord[]}
   */
  function mergeProjectionUpdate(kept, update) {
    const cards = new Map((update.cards || []).map((/** @type {JsonRecord} */ card) => [card.action_id, card]));
    const chronology = kept
      .filter((item) => Number.isInteger(item.sequence))
      .map((item) => {
        const card = item.kind === 'tool_card' ? cards.get(item.action_id) : null;
        if (!card) return item;
        return {
          ...item,
          safe_payload: {
            ...item.safe_payload,
            result_card_action_availability: card.result_card_action_availability,
            result_card_action_reasons: card.result_card_action_reasons,
          },
        };
      });
    return [...chronology, ...(update.items || [])];
  }
  /**
   * The projection page the last DM read returned, for a poll that only needs the history again,
   * and for an owner that reads only what follows it: the newest event it covers and the
   * key the owner gave with it.
   * @type {{
   *   campaignId: string, sessionId: string, after: number | null, value: JsonRecord[],
   *   through?: number, key?: string,
   * } | null}
   */
  let readProjection = null;
  /** The number of the newest projection read started: only its page is kept. */
  let projectionReadsStarted = 0;
  /**
   * Returns true once it has shown what it read, false when a read failed.
   * @param {string} campaignId
   * @param {string} [sessionId]
   * @param {{ opening?: JsonRecord | null, reuseProjection?: boolean, liveRefresh?: boolean }} [options]
   *   reuseProjection: the campaign's projection has not changed since the last read, so its page
   *   is shown again unless the history now starts it elsewhere.
   */
  async function renderDMSession(
    campaignId,
    sessionId = state.activeSessionId,
    { opening = null, reuseProjection = false, liveRefresh = false } = {},
  ) {
    if (!state.bridge || !state.bridge.session_context || !sessionId || state.activeSessionId !== sessionId) return;
    const activity = ensureSessionActivity({ sessionId, sessionRole: 'dm', campaignId });
    /** @type {(promise: any) => Promise<{ value?: any, error?: any }>} */
    const settle = (promise) =>
      Promise.resolve(promise).then(
        (value) => ({ value }),
        (error) => ({ error }),
      );
    const contextRequest = settle(readDisplayHistory(sessionId, liveRefresh));
    // The read's own promise, so the render waits only for the read itself; the page it returns
    // is kept for a poll that only needs the history again.
    /** @param {JsonRecord | null} context */
    const readProjectionFor = (context) => {
      const after = projectionAfter(context);
      const kept = readProjection;
      if (
        reuseProjection &&
        state.bridge.player_projection_page &&
        kept?.campaignId === campaignId &&
        kept.sessionId === sessionId &&
        kept.after === after
      )
        return kept.value;
      // A read that started before a newer one never replaces the newer one's page, whichever
      // resolves last: the poll has already recorded the counters the newer read answered.
      const started = ++projectionReadsStarted;
      if (state.bridge.player_projection_update) {
        // The owner reads only what follows the kept page, unless the page's window moved (a
        // reload, another chat, older history) or the owner finds the kept page stale.
        const base =
          kept?.campaignId === campaignId &&
          kept.sessionId === sessionId &&
          kept.after === after &&
          typeof kept.key === 'string' &&
          Number.isInteger(kept.through)
            ? kept
            : null;
        const full = () => state.bridge.player_projection_update(campaignId, after, null, [], opening?.id);
        const read = (async () => {
          if (base) {
            const update = await state.bridge.player_projection_update(
              campaignId,
              base.through,
              base.key,
              keptProjectionCards(base.value),
              opening?.id,
            );
            if (!update.stale) return { update, value: mergeProjectionUpdate(base.value, update) };
          }
          const update = await full();
          return { update, value: update.items };
        })();
        void read.then(
          ({ update, value }) => {
            if (started === projectionReadsStarted)
              readProjection = { campaignId, sessionId, after, value, through: update.through, key: update.key };
          },
          () => {},
        );
        return read.then(({ value }) => value);
      }
      const value = readDMProjection(campaignId, context, opening?.id);
      if (state.bridge.player_projection_page)
        Promise.resolve(value).then(
          (items) => {
            if (started === projectionReadsStarted) readProjection = { campaignId, sessionId, after, value: items };
          },
          () => {},
        );
      return value;
    };
    const projectionRequest = settle(
      state.bridge.player_projection_page
        ? contextRequest.then((loaded) =>
            state.activeSessionId === sessionId && !loaded.error ? readProjectionFor(loaded.value) : [],
          )
        : readDMProjection(campaignId, null, opening?.id),
    );
    const loadedContext = await contextRequest;
    const stillSelected = () =>
      selectedActivityMatches(activity) &&
      state.activeSessionRole === 'dm' &&
      state.activeCampaignId === campaignId &&
      (!opening || selectedCampaignOpening() === opening);
    if (opening && stillSelected() && !loadedContext.error)
      renderDMHistory(activity, loadedContext.value, [], 'loading');
    let loadedProjection = await projectionRequest;
    if (!stillSelected()) return;
    const currentContext = () =>
      state.displayHistory?.sessionId === sessionId ? state.displayHistory.context : loadedContext.value;
    if (state.bridge.player_projection_page && currentContext() !== loadedContext.value) {
      loadedProjection = await settle(readProjectionFor(currentContext()));
      if (!stillSelected()) return;
    }
    const failed = Boolean(loadedContext.error || loadedProjection.error);
    if (failed) readProjection = null;
    updateCampaignOpening(opening, 'history', failed ? 'error' : 'ready');
    if (opening && !failed)
      // Older messages may have been loaded since, with the details saved for them.
      opening.refreshHistory = () => {
        const shown = state.displayHistory?.sessionId === sessionId ? state.displayHistory.projections : null;
        renderDMHistory(activity, currentContext(), shown || loadedProjection.value || []);
      };
    renderDMHistory(activity, currentContext(), loadedProjection.value || [], failed ? 'error' : null);
    return !failed;
  }
  // ---- While a GM response runs: read again only what can have changed ----
  // Each poll first asks the owner whether anything the reads show can have changed: its change
  // counters (saved session messages only the history shows; campaign changes; mechanics a held
  // presentation point keeps from the player) and the response's live parts. Saved changes read
  // again only what they reach; with none, the page shows the live parts on what it already has.
  /**
   * The counters the last poll's reads followed, and for which campaign and session.
   * @type {{ key: string, changes: JsonRecord } | null}
   */
  let polledChanges = null;
  /**
   * The poll's render of the selected DM chat: the owner's display check, then only the reads it
   * calls for. An owner without the check, or a failed check, reads everything.
   * @param {string} campaignId
   * @param {string} [sessionId]
   */
  async function renderChangedPlayerProjection(campaignId, sessionId = state.activeSessionId) {
    if (!sessionId || state.activeSessionId !== sessionId) return;
    if (state.activeSessionRole !== 'dm' || !state.bridge?.display_changes || !state.bridge.player_projection_page)
      return renderPlayerProjection(campaignId, sessionId);
    /** @type {JsonRecord} */
    let changes;
    try {
      changes = await state.bridge.display_changes(campaignId, sessionId);
    } catch {
      polledChanges = null;
      return renderPlayerProjection(campaignId, sessionId);
    }
    if (state.activeSessionId !== sessionId || state.activeCampaignId !== campaignId) return;
    const key = JSON.stringify([campaignId, sessionId]);
    const last =
      polledChanges?.key === key && polledChanges.changes.epoch === changes.epoch ? polledChanges.changes : null;
    const moved = (/** @type {string} */ name) => !last || last[name] !== changes[name];
    const live = changes.live || {};
    // Mechanics behind a held point stay hidden from every read but the history.
    const campaignMoved = moved('campaign') || (moved('gated') && !changes.held);
    const historyMoved =
      campaignMoved ||
      moved('messages') ||
      moved('gated') ||
      JSON.stringify(last?.live?.run) !== JSON.stringify(live.run);
    const history = state.displayHistory?.sessionId === sessionId ? state.displayHistory : null;
    const activity = ensureSessionActivity({ sessionId, sessionRole: 'dm', campaignId });
    let shown;
    if (
      !historyMoved &&
      history?.context &&
      readProjection?.campaignId === campaignId &&
      readProjection.sessionId === sessionId
    ) {
      history.context = {
        ...history.context,
        activity_progress: live.activity_progress ?? null,
        context_status_hint: live.context_status_hint ?? null,
        provisional: live.provisional || [],
      };
      renderDMHistory(activity, history.context, readProjection.value);
      shown = true;
    } else {
      // The panels are read before the story and drawn after it, so a presentation point moving
      // between the reads can only put the story ahead of the panels, never behind.
      const panels = campaignMoved && state.bridge.campaign_panels ? readRulesetPanels(campaignId) : null;
      if (panels) await panels.catch(() => {});
      // A history read already under way may have begun before these counters: read again.
      if (history) history.generation++;
      const liveRefresh = Boolean(live.run?.active && live.run.active === last?.live?.run?.active);
      shown = (await renderDMSession(campaignId, sessionId, { reuseProjection: !campaignMoved, liveRefresh })) === true;
      if (shown && campaignMoved && state.activeSessionId === sessionId && state.activeCampaignId === campaignId)
        shown = (await renderRulesetPanels(campaignId, false, null, panels)) !== false;
    }
    polledChanges = shown ? { key, changes } : null;
  }
  // Narration requests for already-committed queue actions that the owner refused or left
  // unconfirmed, keyed by session and action. Display only: nothing here is ever resent.
  const narrationNotices = new Map();
  const narrationNoticeKey = (/** @type {string} */ sessionId, /** @type {string} */ actionId) =>
    JSON.stringify([sessionId, actionId]);
  /**
   * The labels of the buttons the player pressed, by the id each pressed action was carried out under.
   * A step that was saved without its button's label carries the action's id there, which is no name.
   * @param {JsonRecord[]} messages
   * @returns {Map<string, string>}
   */
  function pressedLabels(messages) {
    const labels = new Map();
    for (const { kind, content } of messages) {
      if (kind !== 'evidence' || content?.kind !== 'action_sequence' || !Array.isArray(content.steps)) continue;
      for (const step of content.steps)
        if (step.operation_id && step.label && step.label !== step.source?.action_id)
          labels.set(step.operation_id, String(step.label));
    }
    return labels;
  }
  // Turn saved queue snapshots into durable Story outcomes. Commits accumulate through a run and
  // are reported once when it stops; a failed/stale run reports the owner's reason; a step still
  // `executing` in the newest snapshot is unconfirmed. Nothing here sends or repeats an action.
  /** @param {JsonRecord[]} messages */
  function actionSequenceOutcomes(messages) {
    const queueAt = (/** @type {JsonRecord} */ message) =>
      message.kind === 'evidence' && message.content?.kind === 'action_sequence' && message.content.sequence_id
        ? message.content
        : null;
    const latest = new Map();
    messages.forEach((message, index) => {
      const queue = queueAt(message);
      if (queue) latest.set(queue.sequence_id, index);
    });
    const runs = new Map();
    const outcomes = new Map();
    messages.forEach((message, index) => {
      const queue = queueAt(message);
      if (!queue) return;
      const steps = Array.isArray(queue.steps) ? queue.steps : [];
      const run = runs.get(queue.sequence_id) || { status: null, statuses: new Map(), committed: [] };
      run.committed.push(
        ...steps.filter(
          (/** @type {JsonRecord} */ step) =>
            step.status === 'committed' && run.statuses.get(step.step_id) !== 'committed',
        ),
      );
      const newest = latest.get(queue.sequence_id) === index;
      const refused = ['failed', 'stale'].includes(queue.status) && run.status !== queue.status;
      if (queue.status !== 'running' || newest) {
        outcomes.set(index, {
          status: queue.status,
          committed: run.committed,
          refused: refused
            ? {
                reason: String(queue.error || ''),
                steps: steps.filter((/** @type {JsonRecord} */ step) => step.error),
              }
            : null,
          unconfirmed: newest ? steps.filter((/** @type {JsonRecord} */ step) => step.status === 'executing') : [],
        });
        run.committed = [];
      }
      run.status = queue.status;
      run.statuses = new Map(steps.map((/** @type {JsonRecord} */ step) => [step.step_id, step.status]));
      runs.set(queue.sequence_id, run);
    });
    return outcomes;
  }
  /**
   * @param {JsonRecord | undefined} outcome @param {string} key @param {string} sessionId
   * @param {Set<unknown>} told the attempts with words in the story
   */
  function actionOutcomeMarkup(outcome, key, sessionId, told) {
    if (!outcome) return '';
    const card = (
      /** @type {string} */ tone,
      /** @type {string} */ title,
      /** @type {JsonRecord[]} */ steps,
      /** @type {string} */ detail,
    ) =>
      `<div class="story-card action-outcome" ` +
      `data-action-outcome="${tone}" role="status"><div class="action-outcome-title">${escapeHtml(title)}</div>` +
      (steps.length
        ? '<ul class="action-outcome-steps">' +
          steps
            .map(
              (step) =>
                `<li>${escapeHtml(
                  [step.actor_name || step.actor, step.label || step.tool].filter(Boolean).join(' · '),
                )}</li>`,
            )
            .join('') +
          '</ul>'
        : '') +
      (detail ? `<div class="action-outcome-detail">${escapeHtml(detail)}</div>` : '') +
      '</div>';
    const cards = [];
    if (outcome.committed.length) {
      cards.push(
        card('committed', outcome.committed.length === 1 ? 'Action saved' : 'Actions saved', outcome.committed, ''),
      );
      const notice = outcome.committed
        .map((/** @type {JsonRecord} */ step) =>
          narrationNotices.get(narrationNoticeKey(sessionId, step.receipt?.action_id || step.operation_id)),
        )
        .find(Boolean);
      // A reply cut off after some of its words stands below, and its own card says so.
      if (notice && !told.has(notice.attemptId))
        cards.push(
          card(
            'narration',
            notice.uncertain
              ? 'Narration request unconfirmed'
              : `Narration unavailable · ${notice.reason || 'Sylvia could not narrate this result'}`,
            [],
            notice.uncertain
              ? 'The saved action stands and was not repeated. Reload to see any narration Sylvia saved.'
              : 'The saved action stands and was not repeated. No narration was written for it.',
          ),
        );
    }
    if (outcome.refused)
      cards.push(
        card(
          'refused',
          'Not done',
          outcome.refused.steps,
          `${(panelPlayerReason(outcome.refused.reason) || 'Sylvia’s rules did not accept this queued action').replace(/([^.!?])$/, '$1.')} ` +
            (outcome.status === 'stale' ? 'The queued actions were not run.' : 'This step was not saved.'),
        ),
      );
    if (outcome.unconfirmed.length)
      cards.push(
        card(
          'unconfirmed',
          'Awaiting confirmation',
          outcome.unconfirmed,
          'Sylvia has not confirmed whether this was saved. It has not been sent again.',
        ),
      );
    return cards.length ? `<div class="action-outcomes"${key}>${cards.join('')}</div>` : '';
  }
  /**
   * The words of this reply that the story does not hold yet, though they are written: saved ones the
   * chat's history has still to be given, and ones that were on the page as they came in and are being
   * saved now. They stay where they are until the history has them.
   * @param {SessionActivity} activity
   * @param {JsonRecord[]} messages
   * @param {JsonRecord[]} projections
   * @param {Map<unknown, JsonRecord>} projectionsBySequence
   * @returns {JsonRecord[]}
   */
  function wordsBeingSaved(activity, messages, projections, projectionsBySequence) {
    const words = (/** @type {JsonRecord | string | null | undefined} */ of) =>
      String((typeof of === 'string' ? of : of?.text) || '')
        .replace(/\s+/g, ' ')
        .trim();
    const talk = projections.filter((projection) => projection.kind === 'talk');
    const live = talk.filter((projection) => projection.provisional);
    const held = (activity.liveWords || []).filter((shown) => shown.attempt_id === activity.attemptId);
    for (const shown of live) {
      // Words still coming in are the ones already held, with more after them.
      const latest = held.at(-1);
      if (latest && words(shown).startsWith(words(latest))) held.pop();
      if (words(shown)) held.push(shown);
    }
    const inHistory = messages
      .filter((message) => message.kind === 'canonical_reference' && message.content?.event_type === 'talk')
      .map((message) => ({ sequence: message.canonical_sequence, text: words(message.content.safe_payload) }));
    const waiting = talk.filter(
      (projection) =>
        !projection.provisional &&
        activity.attemptId &&
        projection.attempt_id === activity.attemptId &&
        projection.sequence > activity.acknowledgedSequence &&
        !inHistory.some((saved) => saved.sequence === projection.sequence),
    );
    const saved = [...inHistory.map((message) => message.text), ...waiting.map(words)];
    // A reply that was stopped or cut off is shown as what was saved of it.
    activity.liveWords = ['working', 'completed'].includes(activity.phase)
      ? held.filter((shown) => live.includes(shown) || !saved.some((text) => text.includes(words(shown))))
      : [];
    const repeated = repeatedReplies(
      [
        ...messages,
        ...waiting.map((projection) => ({
          kind: 'canonical_reference',
          canonical_sequence: projection.sequence,
          content: { event_type: 'talk', safe_payload: { text: projection.text } },
        })),
      ],
      projectionsBySequence,
    );
    return [
      ...waiting.filter((projection) => !repeated.has(projection.sequence)),
      ...activity.liveWords.filter((shown) => !live.includes(shown)),
    ];
  }
  // Stopgap: the owner can save a GM reply's words a second time under the same attempt, straight
  // after them: the words its narrate calls showed, again when the turn settles, either as one reply
  // repeated or as the turn's earlier replies joined into one. A saved reply that is, apart from the
  // whitespace between them, the same attempt's earlier replies in order, ending with the reply
  // saved immediately before it, with nothing left over, is that second copy and is not drawn. It
  // stays in the history, so whatever follows it still has its place. Any other words and it is
  // drawn in full. This goes when the owner saves each reply once.
  /**
   * @param {JsonRecord[]} messages
   * @param {Map<unknown, JsonRecord>} projectionsBySequence
   * @returns {Set<number>} the sequences of the saved replies that are not drawn
   */
  function repeatedReplies(messages, projectionsBySequence) {
    /** @type {Set<number>} */
    const repeated = new Set();
    /** @type {Map<string, string[]>} */
    const repliesByAttempt = new Map();
    /** @type {{ sequence: number, attempt: string } | null} */
    let previous = null;
    for (const message of messages) {
      if (message.kind !== 'user' && message.kind !== 'canonical_reference') continue;
      const sequence = message.canonical_sequence;
      const text = message.content?.safe_payload?.text;
      const attempt = projectionsBySequence.get(sequence)?.attempt_id;
      if (
        message.kind !== 'canonical_reference' ||
        message.content?.event_type !== 'talk' ||
        !Number.isInteger(sequence) ||
        typeof text !== 'string' ||
        !text.trim() ||
        typeof attempt !== 'string' ||
        !attempt
      ) {
        previous = null;
        continue;
      }
      const earlier = repliesByAttempt.get(attempt) || [];
      if (previous && previous.sequence + 1 === sequence && previous.attempt === attempt) {
        // Take the earlier replies off the end, latest first, until nothing is left.
        let rest = text.trimEnd();
        for (let index = earlier.length - 1; index >= 0; index -= 1) {
          const words = earlier[index].trim();
          if (!rest.endsWith(words)) break;
          rest = rest.slice(0, rest.length - words.length);
          if (!rest.trim()) {
            repeated.add(sequence);
            break;
          }
          if (!/\s$/.test(rest)) break;
          rest = rest.trimEnd();
        }
      }
      repliesByAttempt.set(attempt, [...earlier, text]);
      previous = { sequence, attempt };
    }
    return repeated;
  }
  /**
   * @param {JsonRecord} activity
   * @param {JsonRecord | null} context
   * @param {JsonRecord[]} projections
   * @param {string | null} [displayStatus]
   */
  function renderDMHistory(activity, context, projections, displayStatus = null) {
    const campaignId = activity.campaignId;
    const container = $('chronology');
    if (!selectedActivityMatches(activity) || state.activeSessionRole !== 'dm' || state.activeCampaignId !== campaignId)
      return;
    // From the press of Stop until the stop is saved, the story stays as the player saw it: a read
    // that comes back meanwhile may carry more of the reply.
    if (activity.phase === 'stopping' && activity.drawn) ({ context, projections } = activity.drawn);
    else activity.drawn = { context, projections };
    showContextHint(activity, context);
    renderSessionModelState(context);
    let messages = context && Array.isArray(context.messages) ? context.messages : [];
    const terminalsByAttempt = new Map(
      messages
        .filter(
          (message) =>
            message.kind === 'evidence' && message.content && message.content.kind === 'session_attempt_terminal',
        )
        .map((message) => [message.content.attempt_id, message.content]),
    );
    const pressed = pressedLabels(messages);
    projections = (Array.isArray(projections) ? projections : []).map((projection) => {
      const pressed_label = projection.safe_payload?.player_action && pressed.get(projection.safe_payload.action_id);
      if (pressed_label) return { ...projection, safe_payload: { ...projection.safe_payload, pressed_label } };
      if (projection.kind !== 'retry') return projection;
      const terminal =
        terminalsByAttempt.get(projection.safe_payload && projection.safe_payload.failed_attempt_id) || {};
      return {
        ...projection,
        safe_payload: { ...terminal, ...(projection.safe_payload || {}) },
      };
    });
    const projectionsBySequence = new Map(
      (Array.isArray(projections) ? projections : [])
        .filter((projection) => !projection.provisional && Number.isInteger(projection.sequence))
        .map((projection) => [projection.sequence, projection]),
    );
    const activityByAction = new Map();
    for (const message of messages) {
      const content = message.content || {};
      if (
        content.kind === 'mechanics_activity' &&
        content.action_id &&
        content.activity?.attempt_id &&
        !activityByAction.has(content.action_id)
      ) {
        activityByAction.set(content.action_id, content.activity);
      }
    }
    // Enrich only from the saved event projection; do not correlate by arrival order.
    messages = messages.map((message) => {
      const projection =
        message.kind === 'canonical_reference' ? projectionsBySequence.get(message.canonical_sequence) : null;
      if (!projection || message.content?.event_type !== 'tool_result') return message;
      return {
        ...message,
        content: {
          ...message.content,
          ...(projection.safe_payload || {}),
          activity:
            message.content.activity ||
            activityByAction.get(projection.action_id || projection.safe_payload?.action_id) ||
            (projection.attempt_id ? { attempt_id: projection.attempt_id } : null),
        },
      };
    });
    const canonicalSequences = messages
      .filter((message) => Number.isInteger(message.canonical_sequence))
      .map((message) => message.canonical_sequence);
    activity.acknowledgedSequence =
      context?.latest_canonical_sequence ?? (canonicalSequences.length ? Math.max(...canonicalSequences) : 0);
    if (!displayStatus) activity.retryBasis = null;
    const notDrawn = repeatedReplies(messages, projectionsBySequence);
    const told = new Set(
      messages
        .filter((message) => message.kind === 'canonical_reference' && message.content?.event_type === 'talk')
        .map((message) => projectionsBySequence.get(message.canonical_sequence)?.attempt_id)
        .filter(Boolean),
    );

    const sequenceOutcomes = actionSequenceOutcomes(messages);
    /** @type {(JsonRecord | null)[]} */
    const cardContents = messages.map(() => null);
    const rendered = messages.map((message, messageIndex) => {
      const content = message.content || {};
      const key = chronologyKeyAttribute(
        message.message_id || `${message.kind}-${message.canonical_sequence ?? ''}-${content.text || ''}`,
      );
      if (message.kind === 'user') {
        return (
          `<div class="story-card talk"${key}><div class="story-header">You</div>` +
          (content.text ? `<div class="story-text player-message-text">${escapeHtml(content.text)}</div>` : '') +
          (content.ooc_text
            ? `<div class="ooc-message response-block">` +
              `<div class="response-label">OOC · You</div>` +
              `<div class="story-text">${escapeHtml(content.ooc_text)}</div></div>`
            : '') +
          '</div>'
        );
      }
      if (message.kind === 'evidence') {
        if (content.kind === 'campaign_start' || content.kind === 'player_action_response') return '';
        if (
          content.kind === 'gm_system_contract' ||
          content.kind === 'mechanics_activity' ||
          content.kind === 'ready_to_begin_reference' ||
          String(content.kind || '').startsWith('provider_')
        )
          return '';
        // The projections own these notices; the evidence only enriches them.
        if (['session_attempt_terminal', 'reply_records_unsaved', 'reply_records_saved'].includes(content.kind))
          return '';
        if (content.kind === 'action_sequence') {
          return actionOutcomeMarkup(sequenceOutcomes.get(messageIndex), key, activity.sessionId, told);
        }
        cardContents[messageIndex] = content;
        return storyResultMarkup(content, key);
      }
      if (message.kind === 'canonical_reference') {
        const eventType = String(content.event_type || '');
        if (!['talk', 'think', 'tool_result'].includes(eventType)) return '';
        if (eventType === 'talk' && notDrawn.has(message.canonical_sequence)) return '';
        const canonicalProjection = projectionsBySequence.get(message.canonical_sequence);
        const projectedPayload =
          canonicalProjection && canonicalProjection.safe_payload ? canonicalProjection.safe_payload : {};
        if (eventType === 'tool_result')
          cardContents[messageIndex] = { ...(content.safe_payload || {}), ...projectedPayload };
        return renderProjection({
          kind: eventType === 'tool_result' ? 'tool_card' : eventType,
          sequence: message.canonical_sequence,
          text: content.safe_payload && content.safe_payload.text,
          safe_payload: { ...(content.safe_payload || {}), ...projectedPayload },
          collapsed_by_default: eventType !== 'talk',
          provisional: false,
          attempt_id: canonicalProjection && canonicalProjection.attempt_id,
        });
      }
      return '';
    });
    const committed = mergeResultCardRuns(cardContents, rendered, (index) =>
      chronologyKeyAttribute(
        messages[index].message_id ||
          `${messages[index].kind}-${messages[index].canonical_sequence ?? ''}-${messages[index].content?.text || ''}`,
      ),
    );
    const live = [
      ...(displayStatus === 'error'
        ? []
        : wordsBeingSaved(/** @type {SessionActivity} */ (activity), messages, projections, projectionsBySequence)),
      ...(Array.isArray(projections) ? projections : []).filter(
        (projection) =>
          projection.provisional || ['retry', 'mechanics_choice', 'unsaved_records'].includes(projection.kind),
      ),
    ].map((projection) => renderProjection(projection, activity));
    if (activity.pendingInput && messages.some((message) => message.message_id === activity.pendingInput.messageId)) {
      clearAcceptedInput(activity);
    }
    // Before the message box reads it: a waiting start the saved story has moved past.
    if (!activityIsWorking(activity) && displayStatus !== 'error')
      settlePendingCampaignStart(activity.sessionId, messages, context);
    refreshSessionInputAdmission();
    const notice =
      displayStatus === 'error' && selectedCampaignOpening()?.history !== 'error'
        ? '<div class="story-card" data-chronology-key="loading-error" role="status">' +
          'Some campaign data could not be loaded. Saved history is kept. ' +
          '<button type="button" class="btn btn-secondary btn-sm" data-retry-display>Retry loading</button></div>'
        : '';
    const busy = activityIsWorking(activity) || Boolean(activity.retryBasis);
    const choicePending = (Array.isArray(projections) ? projections : []).some(
      (projection) => projection.kind === 'mechanics_choice',
    );
    const levelUpOffers = Array.isArray(context?.level_up_offers) ? context.level_up_offers : [];
    const cards = [
      levelUpOffers.length ? levelUpJumpMarkup() : '',
      historyLoaderMarkup(),
      notice,
      ...withLevelUpCards(
        messages,
        withCampaignEnding(
          messages,
          withActMarkers(
            messages,
            groupedAgentActivity(messages, committed, context, 'dm', activity),
            (context?.act_markers || []).filter(
              (/** @type {JsonRecord} */ marker) =>
                !context?.campaign_ending ||
                marker.status !== 'complete' ||
                marker.act_number !== context.campaign_ending.act_number,
            ),
          ),
          context?.campaign_endings?.length ? context.campaign_endings : context?.campaign_ending,
          busy,
        ),
        levelUpOffers,
        {
          sessionId: activity.sessionId,
          busy,
          choicePending,
        },
      ),
      ...live,
      busy || choicePending || (context?.campaign_ending && context.campaign_ending.choice !== 'continue')
        ? ''
        : whatsNextMarkup(context?.whats_next),
    ].filter(Boolean);
    if (!cards.length) {
      const message =
        displayStatus === 'loading' ? '<div>Loading saved game controls…</div>' : '<div>The DM is ready.</div>';
      updateChronology(
        container,
        `<div class="empty-state" data-chronology-key="empty-dm"><div class="empty-icon">◆</div>${message}</div>`,
        () => {},
      );
      return;
    }
    updateChronology(container, cards.join(''), () => {
      container.querySelector('[data-retry-display]')?.addEventListener('click', () => {
        if (selectedActivityMatches(activity)) void openCampaign(campaignId, activity.sessionId);
      });
      wireRetryCard(container, activity, campaignId);
      wireMechanicsChoiceControls(container);
      wireWhatsNext(container);
      container.querySelectorAll('[data-campaign-ending-choice]').forEach((/** @type {SessionElement} */ button) => {
        replaceClickHandler(button, () => {
          if (!button.disabled)
            void submitInput('', {
              campaignEndingChoice: {
                ending_id: button.dataset.endingId,
                choice: button.dataset.campaignEndingChoice,
              },
            });
        });
      });
      wireResultCardActions(container);
      wireLevelUpCards(container);
      wireSmallWindowCard(container);
    });
    const history = state.displayHistory;
    if (history?.sessionId === activity.sessionId) history.projections = projections;
    wireHistoryLoader(
      (next) => renderDMHistory(activity, next, history?.projections || projections, displayStatus),
      async (next) => {
        const enriched = await readDMProjection(campaignId, next, selectedCampaignOpening()?.id);
        if (state.displayHistory === history) history.projections = enriched;
      },
    );
  }
  // The saved ending offers one real user choice after its closing narration, never private prose.
  /**
   * @param {JsonRecord[]} messages
   * @param {string[]} cards
   * @param {JsonRecord | JsonRecord[] | null | undefined} ending
   * @param {boolean} [busy]
   * @returns {string[]}
   */
  function withCampaignEnding(messages, cards, ending, busy = false) {
    if (Array.isArray(ending))
      return ending.reduce(
        (/** @type {string[]} */ result, /** @type {JsonRecord} */ item) =>
          withCampaignEnding(messages, result, item, busy),
        cards,
      );
    const result = [...cards];
    if (
      !ending ||
      (ending.act_number !== null && (!Number.isInteger(ending.act_number) || ending.act_number < 1)) ||
      typeof ending.ending_id !== 'string'
    )
      return result;
    const position = messages.findIndex((message) => message.message_id === ending.after_message_id);
    if (position < 0) return result;
    const key = chronologyKeyAttribute(`campaign-ending-${ending.after_message_id}`);
    let markup;
    if (ending.choice || ending.historical) {
      markup =
        `<div class="campaign-ending-marker"${key} aria-label="Campaign complete">` +
        `<span>✓ ${escapeHtml(ending.plan_title || 'Campaign')} · Complete</span></div>`;
    } else {
      const disabled = busy ? ' disabled' : '';
      const id = escapeHtml(ending.ending_id);
      const continuing =
        ending.open_world === true
          ? '<div class="campaign-ending-option">' +
            `<button type="button" class="btn btn-primary" data-campaign-ending-choice="continue" data-ending-id="${id}"${disabled}>` +
            'Continue adventuring <span aria-hidden="true">→</span></button>' +
            '<p>Keep playing in this world.</p></div>'
          : '';
      markup =
        `<section class="campaign-ending-card"${key} aria-label="Campaign complete">` +
        (ending.act_number === null
          ? ''
          : `<div class="campaign-ending-kicker">✓ Act ${ending.act_number} complete</div>`) +
        '<h2>Campaign complete</h2>' +
        `<p class="campaign-ending-summary">${
          ending.open_world === true
            ? `${escapeHtml(ending.plan_title || 'Your campaign')} has reached its conclusion.`
            : 'This ending brings your adventures here to a close.'
        }</p>` +
        `<div class="campaign-ending-options${continuing ? '' : ' single'}">${continuing}` +
        '<div class="campaign-ending-option">' +
        `<button type="button" class="btn ${continuing ? 'btn-secondary' : 'btn-primary'}" data-campaign-ending-choice="finish" data-ending-id="${id}"${disabled}>Finish the story</button>` +
        `<p>${ending.has_after_story ? 'Discover what the years ahead hold.' : 'Leave your adventure here.'}</p>` +
        '</div></div></section>';
    }
    result[position] = (result[position] || '') + markup;
    return result;
  }
  // Separate beginnings introduce their saved narration; endings and combined transitions follow it.
  /** @param {JsonRecord[]} messages @param {string[]} cards @param {JsonRecord[]} markers */
  function withActMarkers(messages, cards, markers) {
    const result = [...cards];
    const anchors = new Map();
    const seen = new Set();
    for (const marker of Array.isArray(markers) ? markers : []) {
      if (
        !Number.isInteger(marker.act_number) ||
        marker.act_number < 1 ||
        !['complete', 'begins'].includes(marker.status)
      )
        continue;
      const id = `act-${marker.act_number}-${marker.status}`;
      if (seen.has(id)) continue;
      const position = messages.findIndex((message) => message.message_id === marker.after_message_id);
      if (position < 0) continue;
      seen.add(id);
      if (!anchors.has(position)) anchors.set(position, []);
      anchors.get(position).push({ ...marker, id });
    }
    for (const [position, group] of anchors) {
      group.sort(
        (/** @type {JsonRecord} */ a, /** @type {JsonRecord} */ b) =>
          a.act_number - b.act_number || (a.status === 'complete' ? -1 : 1),
      );
      const labels = group.map((/** @type {JsonRecord} */ marker) => `Act ${marker.act_number} ${marker.status}`);
      const key = chronologyKeyAttribute(group.map((/** @type {JsonRecord} */ marker) => marker.id).join('-'));
      const lines = labels
        .map((/** @type {string} */ label, /** @type {number} */ index) =>
          index === labels.length - 1 ? `<h3>${label}</h3>` : `<div class="act-transition-previous">${label}</div>`,
        )
        .join('');
      const chapter =
        `<section class="act-transition"${key} aria-label="${labels.join('. ')}">` +
        '<div class="act-transition-ornament" aria-hidden="true">◆</div>' +
        lines +
        '</section>';
      const narration = result[position] || '';
      result[position] = group.every((/** @type {JsonRecord} */ marker) => marker.status === 'begins')
        ? chapter + narration
        : narration + chapter;
    }
    return result;
  }
  // TALK → chronological card; THINK → collapsed card; TOOL_CARD → collapsed
  // outcome card. RETRY → retry pill. Provisional → streaming card.
  /**
   * @param {string} campaignId
   * @param {string} [sessionId]
   * @param {{ loadPanels?: boolean, opening?: JsonRecord | null }} [options]
   */
  async function renderPlayerProjection(
    campaignId,
    sessionId = state.activeSessionId,
    { loadPanels = true, opening = null } = {},
  ) {
    if (!sessionId || state.activeSessionId !== sessionId) return;
    const sessionRole = state.activeSessionRole;
    if (sessionRole === 'builder') {
      const loaded = await renderBuilderSession(sessionId);
      updateCampaignOpening(opening, 'history', loaded === false ? 'error' : 'ready');
      if (state.activeSessionId !== sessionId || state.activeSessionRole !== sessionRole) return;
      renderRulesetPanelProjection(null);
      return;
    }
    if (sessionRole === 'dm') {
      await renderDMSession(campaignId, sessionId, { opening });
      if (state.activeSessionId !== sessionId || state.activeCampaignId !== campaignId) return;
      if (loadPanels) await renderRulesetPanels(campaignId);
      return;
    }
    if (!state.bridge || !state.bridge.player_projection) return;
    let projections;
    try {
      projections = (await state.bridge.player_projection(campaignId)) || [];
    } catch {
      projections = [];
    }
    if (state.activeSessionId !== sessionId || state.activeCampaignId !== campaignId) return;
    const canonicalSequences = projections
      .filter(
        (/** @type {JsonRecord} */ projection) => !projection.provisional && Number.isInteger(projection.sequence),
      )
      .map((/** @type {JsonRecord} */ projection) => projection.sequence);
    const activity = ensureSessionActivity({ sessionId, sessionRole, campaignId });
    activity.acknowledgedSequence = canonicalSequences.length ? Math.max(...canonicalSequences) : 0;
    activity.retryBasis = null;
    const container = $('chronology');
    if (!projections.length) {
      updateChronology(
        container,
        '<div class="empty-state" data-chronology-key="empty-campaign">' +
          '<div class="empty-icon">◆</div>' +
          '<div>The chronology is empty. The campaign is ready for its first beat.</div>' +
          '</div>',
        () => {},
      );
      return;
    }
    updateChronology(
      container,
      projections.map((/** @type {JsonRecord} */ projection) => renderProjection(projection, activity)).join(''),
      () => {
        // Wire controls explicitly so the CSP never depends on inline handlers.
        wireRetryCard(container, activity, campaignId);
        wireMechanicsChoiceControls(container);
        wireResultCardActions(container);
      },
    );
    await renderRulesetPanels(campaignId);
  }
  // The open question's card: an answer, or the question set aside instead of answered.
  /** @param {SessionElement} container */
  function wireMechanicsChoiceControls(container) {
    const controls = '[data-action="resolve-mechanics-choice"], [data-action="set-mechanics-choice-aside"]';
    container.querySelectorAll(controls).forEach((button) => {
      replaceClickHandler(button, async () => {
        const aside = button.dataset.action === 'set-mechanics-choice-aside';
        const send = aside ? state.bridge?.set_mechanics_choice_aside : state.bridge?.resolve_mechanics_choice;
        if (!send || !state.activeCampaignId) return;
        const sequence = button.dataset.choiceSequence || '0';
        const question = {
          campaignId: state.activeCampaignId,
          actionId: button.dataset.actionId,
          choiceId: button.dataset.choiceId,
          choiceSequence: Number(sequence),
          sessionId: state.activeSessionId || null,
        };
        const command = aside
          ? { ...question, requestId: `aside-${question.actionId}-${sequence}` }
          : {
              ...question,
              resolutionId: `choice-${question.actionId}-${sequence}-${button.dataset.optionId}`,
              expectedRevision: Number(button.dataset.basisRevision),
              optionId: button.dataset.optionId,
            };
        // Held while the choice is sent. A redraw draws the card again only when the saved choice
        // changed it, so every way out lets go of the buttons still on screen.
        const held = Array.from(container.querySelectorAll(controls)).filter((item) => !item.disabled);
        held.forEach((item) => {
          item.disabled = true;
        });
        const selected = () =>
          state.activeCampaignId === command.campaignId && state.activeSessionId === command.sessionId;
        try {
          const resolved = await send(command);
          if (selected()) {
            await readSavedQueue(command.sessionId);
            if (selected()) await renderPlayerProjection(command.campaignId, command.sessionId);
          }
          // An action dropped with its question has no outcome to tell: the player goes on.
          if (resolved?.status !== 'awaiting_choice' && resolved?.status !== 'failed') {
            await respondToPlayerAction(command.campaignId, command.sessionId, command.actionId);
          }
        } catch (/** @type {any} */ error) {
          if (!selected()) return;
          // An answer the rules refuse brings the card's "Set aside" button, in case none works.
          if (error?.code !== 'outcome_unknown') state.refusedQuestion = aside ? null : questionKey(question);
          // The repaint shows the saved result: possibly this choice, possibly another window's.
          await readSavedQueue(command.sessionId);
          if (!selected()) return;
          await renderPlayerProjection(command.campaignId, command.sessionId);
          if (!selected()) return;
          // A lost reply does not prove the choice failed; only an owner rejection does. Nothing is resent.
          const refused = aside ? 'The question was not set aside' : 'Your choice was not applied';
          setInlineStatus(
            error?.code === 'outcome_unknown'
              ? `Sylvia did not confirm ${aside ? 'that the question was set aside' : 'your choice'} before the connection was lost. It was not sent again; the saved result is shown.`
              : `${friendlyCommandError(refused, error)}. The saved result is shown.`,
          );
        } finally {
          held.forEach((item) => {
            item.disabled = false;
          });
        }
      });
    });
  }
  // The owner records a queued step's resolved choice in the session history when it reads that
  // queue; read it before repainting Story. A read never commits, resolves or resends anything.
  /** @param {string} sessionId */
  async function readSavedQueue(sessionId) {
    if (!state.bridge?.action_sequence) return;
    try {
      await state.bridge.action_sequence({ session_id: sessionId });
    } catch {
      /* Story still repaints saved history; the panels read the queue on their next refresh. */
    }
  }
  // The model's last mistake before a turn stopped to ask the player, in the player's words.
  /** @type {Record<string, string>} */
  const MISTAKES = {
    empty_reply: 'it replied with nothing',
    repeated_response: 'it repeated its previous answer',
    prose_instead_of_tool_call: 'it wrote prose where the rules needed a tool call',
    private_planning: 'it wrote its private planning instead of the scene',
    campaign_file_unsettled: 'it did not update the Campaign File',
    rejected_call: 'the rules rejected its tool call',
    ruleset_failure: 'the Ruleset could not complete its tool call, which may be a fault in the Ruleset',
    abandoned_correction: 'it did not correct a rejected tool call',
    tool_syntax_as_text: 'it wrote a tool call as text instead of making it',
  };
  // What ended a turn and what the player can do about it, by the `failure_category` its end is saved with.
  /** @type {Record<string, string>} */
  const FAILURE_REASONS = {
    // Only a turn whose end doesn't say which connection it was.
    auth_failure:
      'The provider didn’t accept this connection’s sign-in or API key. ' +
      'Sign in again or check the key in Settings, then retry.',
    rate_limit:
      'The provider reported a rate or usage limit. Wait a little or choose another model for this chat, then retry.',
    output_limit: 'The model’s reply reached its length limit. Retry, or choose another model for this chat.',
    provider_unavailable:
      'The provider couldn’t be reached or couldn’t finish the reply. ' +
      'Retry, or choose another model for this chat.',
    transient: 'The provider took too long to answer. Retry, or choose another model for this chat.',
    invalid_request:
      'The provider refused the request or its answer couldn’t be used. ' +
      'Retry; if it happens again, choose another model for this chat.',
  };
  /**
   * Why a saved turn ended and what to do about it, from its terminal; empty when that says nothing more.
   * @param {JsonRecord | null | undefined} terminal
   */
  function failureReason(terminal) {
    const used = terminal?.allowance_used;
    // The owner's own words for a connection that needs a sign-in or a new key, or one refused request.
    const told = terminal?.sign_in || terminal?.request_refused;
    if (told) return told.says;
    const asked = terminal?.asked_to_wait;
    if (asked)
      return [
        `${providerName(asked.provider_id) || 'The model provider'} asked for a wait of ${asked.wait}.`,
        'Try again later, or choose another model.',
        asked.also_check,
      ]
        .filter(Boolean)
        .join(' ');
    if (!used) return [FAILURE_REASONS[terminal?.failure_category], terminal?.also_check].filter(Boolean).join(' ');
    const spent = 'Your allowance with this provider is used up.';
    const another = 'or choose another model for this chat to play on now.';
    if (!Number.isFinite(used.resets_at))
      return (
        `${spent} The provider didn’t say when it resets; your account page with the provider can show it. ` +
        `Retry after that, ${another}`
      );
    if (used.resets_at * 1000 <= Date.now()) return `${spent} It should have reset by now, so you can retry.`;
    return `${spent} It resets ${whenText(used.resets_at * 1000)}. Retry then, ${another}`;
  }
  /**
   * The interrupted turn's own question and choices.
   * @param {JsonRecord} payload
   * @param {string | null | undefined} interruptionId
   * @param {JsonRecord | null | undefined} activity
   */
  function retryCardContent(payload, interruptionId, activity) {
    /** @type {(action: string, label: string, primary?: boolean) => string} */
    const button = (action, label, primary = false) =>
      `<button class="btn ${primary ? 'btn-primary' : 'btn-secondary'} btn-sm" data-action="${action}">${label}</button>`;
    const saved = 'Everything already saved stays saved.';
    const choice = activity?.interruptChoice;
    // On a GM-controlled creature's turn in a fight, leaving the turn ends that creature's turn
    // when the player's next message is sent, so the words say so before the click.
    const creature = payload.recovery_kind === 'opening' ? null : gmCreatureTurn()?.name;
    if (interruptionId && choice?.kind === 'left' && choice.interruptionId === interruptionId)
      return {
        message: creature
          ? `Stopped here. When you send your next message, ${creature} takes no new action, its turn ends and the game goes on. ${saved}`
          : `Stopped here. ${saved} Your next message continues the game.`,
        buttons: button('manual-retry', 'Retry instead'),
      };
    const unfinished = creature ? `${creature}’s turn` : null;
    const reason = failureReason(payload);
    const settings =
      payload.failure_category === 'auth_failure'
        ? `<button class="btn btn-secondary btn-sm" data-action="open-connection-settings" ` +
          `data-provider-id="${escapeHtml(payload.sign_in?.provider_id)}">Open Settings</button>`
        : '';
    const ended =
      payload.recovery_kind === 'opening'
        ? 'Campaign opening narration was interrupted. The campaign is saved; retry the opening.'
        : payload.failure_category === 'user_cancelled'
          ? 'You stopped this reply. Everything up to here is saved.'
          : payload.saved_changes === true
            ? `Game changes were saved, but Sylvia couldn't finish ${unfinished || 'the narration'}.`
            : `No game changes were saved for this turn. Sylvia couldn't finish ${unfinished || 'the response'}.`;
    const interrupted = reason ? `${ended} ${reason}` : ended;
    if (choice?.kind === 'held')
      return creature
        ? {
            message: `${interrupted} Your message is waiting: retry the turn, or end ${creature}’s turn here and send your message.`,
            buttons:
              button('manual-retry', 'Retry') + button('discard-and-send', 'End its turn and send', true) + settings,
          }
        : {
            message: `${interrupted} Your message is waiting: retry this turn first, or discard it and send your message.`,
            buttons: button('manual-retry', 'Retry') + button('discard-and-send', 'Discard and send', true) + settings,
          };
    if (payload.failure_category === 'provider_turn_needs_player') {
      const mistake = MISTAKES[payload.mistake];
      const last = mistake ? `, the last time because ${mistake}` : '';
      const ruleset =
        payload.mistake === 'ruleset_failure' ? ' Trying again may fail the same way, so you may prefer to stop.' : '';
      const stop = creature
        ? ` If you stop, ${creature} takes no new action and its turn ends when you send your next message.`
        : '';
      return {
        message:
          `The Game Master is struggling with ${unfinished || 'this turn'}: the model made 3 mistakes in a row${last}.${ruleset} ` +
          `Keep trying, or stop here?${stop} ${saved}`,
        buttons: button('manual-retry', 'Keep trying') + button('leave-interrupted-turn', 'Stop here'),
      };
    }
    return { message: interrupted, buttons: button('manual-retry', 'Manual Retry') + settings };
  }
  /**
   * Retry, stop at, or discard the interrupted turn from its card.
   * @param {SessionElement} container
   * @param {JsonRecord} activity
   * @param {string} campaignId
   */
  function wireRetryCard(container, activity, campaignId) {
    container.querySelectorAll('[data-action="manual-retry"]').forEach((button) => {
      replaceClickHandler(button, () => {
        if (activity?.interruptChoice?.kind === 'held') activity.interruptChoice = null;
        void retry();
      });
    });
    container.querySelectorAll('[data-action="open-connection-settings"]').forEach((button) => {
      const providerId = button.dataset.providerId;
      replaceClickHandler(button, () => (providerId ? openConnectionSettings(providerId) : openSettings('models')));
    });
    container.querySelectorAll('[data-action="leave-interrupted-turn"]').forEach((button) => {
      replaceClickHandler(button, () => {
        if (!activity?.retryBasis?.interruption_id || activityIsWorking(activity)) return;
        activity.interruptChoice = { kind: 'left', interruptionId: activity.retryBasis.interruption_id };
        refreshSessionInputAdmission();
        void renderPlayerProjection(campaignId, activity.sessionId, { loadPanels: false }).then(() => {
          if (!selectedActivityMatches(activity)) return;
          // The panels' reason names this choice: repaint them from what is loaded.
          refreshQueuePresentation();
          $('player-input').focus();
        });
      });
    });
    container.querySelectorAll('[data-action="discard-and-send"]').forEach((button) => {
      replaceClickHandler(button, () => {
        const held = activity?.interruptChoice;
        if (held?.kind !== 'held' || activityIsWorking(activity)) return;
        activity.interruptChoice = null;
        void submitInput(held.text, { discardInterruption: true });
      });
    });
  }
  /** @param {JsonRecord} question */
  function questionKey({ actionId, choiceSequence }) {
    return `${actionId}/${choiceSequence}`;
  }
  /**
   * What setting an open question aside does, said before the click. `goesOnWith` is the "no" an
   * offer declares, which the action goes on with.
   * @param {unknown} goesOnWith
   */
  function setAsideMeans(goesOnWith) {
    return typeof goesOnWith === 'string' && goesOnWith
      ? `Go on without this offer, as with “${goesOnWith}”.`
      : 'Go on without answering. The action that asked does not happen, and nothing is spent.';
  }
  /** What an open question waits for before it can be answered, or '' while the player is in play. */
  function questionWaits() {
    const lifecycle = state.activeSnapshot?.lifecycle?.value || state.activeSnapshot?.lifecycle || 'active';
    if (lifecycle !== 'active') return 'The question is saved: restore the campaign to answer it.';
    if (selectedSessionEntry()?.status === 'stopped')
      return 'Session stopped. The question is saved: press Resume Session to answer it.';
    return '';
  }
  /** @param {JsonRecord} p */
  function renderProjection(p, activity = selectedActivity()) {
    // p is a PlayerProjection-shaped object: {kind, sequence, text,
    // safe_payload, collapsed_by_default, provisional, action_id, attempt_id}
    const kind = String(p.kind);
    const provisional = p.provisional ? ' provisional' : '';
    const payload = p.safe_payload || {};
    const projectionIdentity = narrationProjectionIdentity(p);
    const key = chronologyKeyAttribute(projectionIdentity);

    if (kind === 'talk') {
      return (
        `<div class="story-card talk${provisional}"${key}>` +
        renderResponseBlocks(payload.response_blocks, p.text || '') +
        `</div>`
      );
    }
    if (kind === 'think') {
      // Older saved text has no provider-inspection ID, but uses the same closed disclosure.
      return (
        `<details class="agent-thinking"${key} ` +
        `data-disclosure-key="${escapeHtml(projectionIdentity)}">` +
        '<summary>Thinking <span class="thinking-warning">May contain spoilers</span></summary>' +
        `<div class="thinking-body">${escapeHtml(p.text || '')}</div></details>`
      );
    }
    if (kind === 'tool_card') {
      // Shared campaign writes already appear in GM activity; their internal bookkeeping
      // receipt adds no player outcome. Preserve failures and authored result cards.
      const result = payload.result || {};
      if (
        payload.routine_activity === 'character_update' &&
        payload.status === 'committed' &&
        result.status === 'committed' &&
        result.success !== false &&
        result.result_card == null &&
        !partNotWorkedOut(payload)
      )
        return '';
      return storyResultMarkup(p.safe_payload || {}, key);
    }
    if (kind === 'mechanics_choice') {
      const options = Array.isArray(payload.options) ? payload.options : [];
      const question =
        `data-action-id="${escapeHtml(payload.action_id || p.action_id || '')}" ` +
        `data-basis-revision="${escapeHtml(String(payload.basis_revision ?? ''))}" ` +
        `data-choice-id="${escapeHtml(payload.choice_id || '')}" ` +
        `data-choice-sequence="${escapeHtml(String(payload.choice_sequence ?? 0))}"`;
      // Out of play, no Game Master could tell what the answer does.
      const waits = questionWaits();
      const held = waits ? 'disabled ' : '';
      // Dice the player has seen are not taken back: an answer is the way on, unless none works.
      const asked = { actionId: payload.action_id || p.action_id, choiceSequence: payload.choice_sequence ?? 0 };
      const rollStands = payload.roll_stands === true && state.refusedQuestion !== questionKey(asked);
      const stands = 'The dice are already rolled, so the roll stands. Choose one of the answers to go on.';
      const aside = rollStands
        ? `<span>${escapeHtml(waits || stands)}</span>`
        : `<button class="btn btn-secondary btn-sm" data-action="set-mechanics-choice-aside" ${held}${question}>` +
          `Set aside</button><span>${escapeHtml(waits || setAsideMeans(payload.goes_on_with))}</span>`;
      const buttons = options
        .map(
          (/** @type {JsonRecord} */ option) =>
            `<button class="btn btn-primary btn-sm" data-action="resolve-mechanics-choice" ${held}${question} ` +
            `data-option-id="${escapeHtml(option.option_id || '')}">` +
            `${escapeHtml(option.label || option.option_id || '')}</button>`,
        )
        .join('');
      return (
        `<div class="story-card mechanics-choice-card"${key}>` +
        `<div class="story-header">Choice required</div>` +
        `<div class="story-text">${escapeHtml(payload.prompt || '')}</div>` +
        `<div class="mechanics-choice-options">${buttons}</div>` +
        `<div class="mechanics-choice-aside">${aside}</div></div>`
      );
    }
    if (kind === 'unsaved_records') {
      return `<div class="story-card" role="status"${key}>${escapeHtml(p.text || '')}</div>`;
    }
    if (kind === 'retry') {
      const working = activityIsWorking(activity);
      if (activity)
        activity.retryBasis = {
          interruption_id: p.safe_payload && p.safe_payload.interruption_id,
          failed_attempt_id: (p.safe_payload && p.safe_payload.failed_attempt_id) || p.attempt_id,
          resolving_retry_id: payload.resolving_retry_id || null,
          can_redirect: payload.can_redirect === true,
          needs_player: payload.failure_category === 'provider_turn_needs_player',
        };
      const interruptionId = p.safe_payload && p.safe_payload.interruption_id;
      const { message, buttons } = retryCardContent(payload, interruptionId, activity);
      const controls = working ? buttons.replaceAll('<button ', '<button disabled ') : buttons;
      return (
        `<div class="story-card retry-card"${key}>` +
        `<div>${escapeHtml(message)}</div>` +
        `<div class="retry-card-choices">${controls}</div>` +
        `</div>`
      );
    }
    return '';
  }

  // ---- The level-up card ----
  // A player character's earned, unapplied level, chosen in the story. Every option comes from the
  // Ruleset (`level_up_offers` on the history page). The card sends only the player's picks as
  // `level_up_choice`; the app checks them and writes the turn, and the engine's own confirmation
  // follows. The words the card shows are the Ruleset's too (the offer's `labels`). Its look lives in
  // app.css under "The level-up card", in one place.

  /**
   * The Ruleset's wording for `key`, with its `{field}`s filled in; empty when it gives none.
   * @param {JsonRecord} offer @param {string} key @param {Record<string, unknown>} [fields]
   */
  function levelUpWords(offer, key, fields = {}) {
    const text = offer.labels && typeof offer.labels[key] === 'string' ? offer.labels[key] : '';
    return text.replace(/\{(\w+)\}/g, (/** @type {string} */ whole, /** @type {string} */ name) =>
      name in fields ? String(fields[name]) : whole,
    );
  }

  /** @param {unknown} value @returns {JsonRecord[]} */
  function levelUpList(value) {
    return Array.isArray(value) ? value.filter((item) => item && typeof item === 'object') : [];
  }
  /** @param {unknown} value @returns {string[]} */
  function levelUpStrings(value) {
    return Array.isArray(value) ? value.filter((item) => typeof item === 'string') : [];
  }
  /** `snake_case` as words: `blessed_warrior` is `Blessed Warrior`. @param {unknown} identifier */
  function levelUpTitle(identifier) {
    return String(identifier || '')
      .split('_')
      .map((word, index) =>
        index > 0 && ['of', 'the', 'and', 'with'].includes(word) ? word : word.charAt(0).toUpperCase() + word.slice(1),
      )
      .join(' ');
  }
  /** Spells by level, then name, so the list reads the same each time and none looks suggested. @param {JsonRecord[]} options */
  function levelUpSpellOrder(options) {
    const name = (/** @type {JsonRecord} */ item) => String(item.name || levelUpTitle(item.id));
    return [...options].sort(
      (left, right) =>
        Number(left.level || 0) - Number(right.level || 0) || name(left).localeCompare(name(right), 'en'),
    );
  }
  /** @param {number} value */
  function levelUpSigned(value) {
    return value < 0 ? `− ${-value}` : `+ ${value}`;
  }
  /** @param {string} sessionId @param {JsonRecord} offer */
  function levelUpDraftKey(sessionId, offer) {
    return JSON.stringify([sessionId, offer.character, offer.next_level]);
  }
  /** @param {string} classId @returns {JsonRecord} */
  function levelUpFreshDraft(classId) {
    return {
      class_id: classId,
      hp_method: 'fixed',
      subclass: '',
      subclass_choices: {},
      fighting_style: '',
      feat: '',
      feat_choices: {},
      increases: {},
      choices: {},
      spells: {},
    };
  }
  /** The page's unsent picks for this card, kept for the session. @param {string} sessionId @param {JsonRecord} offer */
  function levelUpDraft(sessionId, offer) {
    const key = levelUpDraftKey(sessionId, offer);
    let draft = state.levelUpDrafts.get(key);
    if (!draft) {
      const continuing = levelUpList(offer.classes).find((item) => item.eligible === true && !item.multiclass);
      draft = levelUpFreshDraft(continuing ? String(continuing.id) : '');
      state.levelUpDrafts.set(key, draft);
    }
    return draft;
  }
  /** @param {JsonRecord} offer @param {JsonRecord} draft */
  function levelUpClass(offer, draft) {
    return levelUpList(offer.classes).find((item) => item.id === draft.class_id && item.eligible === true) || null;
  }
  /** The spell sources this class level grows, given the picks so far. @param {JsonRecord} level @param {JsonRecord} draft */
  function levelUpSources(level, draft) {
    const style = level.fighting_style && typeof level.fighting_style === 'object' ? level.fighting_style : null;
    return levelUpList(level.spells).filter((source) => {
      const gate = String(source.choice || '');
      if (!gate) return true;
      if (gate === 'fighting_style')
        return (
          Boolean(style?.alternative) &&
          draft.fighting_style === style?.alternative &&
          style?.alternative === source.source
        );
      return levelUpStrings(draft.choices[gate]).includes(String(source.source));
    });
  }
  /** @param {JsonRecord} source @param {JsonRecord} picks */
  function levelUpPreparable(source, picks) {
    const options = levelUpList(source.spell_options);
    const added = [...levelUpStrings(picks.spellbook), ...levelUpStrings(picks.savant)];
    return [...levelUpList(source.prepare_options), ...options.filter((item) => added.includes(String(item.id)))];
  }
  /** Whether a feat's ability increases follow its rule. @param {JsonRecord} offer @param {JsonRecord} level @param {JsonRecord} feat @param {JsonRecord} draft */
  function levelUpIncreasesDone(offer, level, feat, draft) {
    const rule = feat.increase && typeof feat.increase === 'object' ? feat.increase : {};
    const amount = Number(rule.amount || 0);
    if (!amount) return true;
    const picked = Object.entries(draft.increases).filter(([, value]) => Number(value) > 0);
    const total = picked.reduce((sum, [, value]) => sum + Number(value), 0);
    const fits = picked.every(
      ([ability, value]) => Number(offer.abilities?.[ability] ?? 0) + Number(value) <= Number(rule.maximum || 20),
    );
    return (
      total === amount && total <= Number(level.ability_budget || amount) && (rule.split || picked.length <= 1) && fits
    );
  }
  /** @param {JsonRecord} source @param {JsonRecord} picks */
  function levelUpSpellsDone(source, picks) {
    const count = (/** @type {string} */ key) => levelUpStrings(picks[key]).length;
    if (count('cantrips') !== Number(source.cantrips || 0)) return false;
    if (source.book === true)
      return (
        count('spellbook') === Number(source.spellbook || 0) &&
        count('savant') === Number(source.savant || 0) &&
        count('prepare') === Number(source.spells || 0)
      );
    return count('spells') === Number(source.spells || 0);
  }

  /**
   * What the card sends: the player's picks for exactly the sections this level has.
   * @param {JsonRecord} offer @param {JsonRecord} draft @returns {JsonRecord | null}
   */
  function levelUpChoice(offer, draft) {
    const level = levelUpClass(offer, draft);
    if (!level) return null;
    /** @type {JsonRecord} */
    const choice = {
      character: offer.character,
      level: offer.next_level,
      class_id: level.id,
      hp_method: draft.hp_method === 'roll' ? 'roll' : 'fixed',
    };
    const subclasses = levelUpList(level.subclasses);
    if (subclasses.length) {
      choice.subclass = draft.subclass || null;
      const chosen = subclasses.find((item) => item.id === draft.subclass);
      const ids = levelUpList(chosen?.choices).map((item) => item.id);
      choice.subclass_choices = Object.fromEntries(ids.map((id) => [id, levelUpStrings(draft.subclass_choices[id])]));
    }
    if (level.fighting_style && typeof level.fighting_style === 'object')
      choice.fighting_style = draft.fighting_style || null;
    const feats = levelUpList(level.feats);
    if (feats.length) {
      const feat = feats.find((item) => item.id === draft.feat);
      const ids = levelUpList(feat?.choices).map((item) => item.id);
      choice.feat = draft.feat
        ? { id: draft.feat, choices: Object.fromEntries(ids.map((id) => [id, levelUpStrings(draft.feat_choices[id])])) }
        : null;
      const increases = Object.fromEntries(
        Object.entries(draft.increases).filter(
          ([ability, value]) => levelUpStrings(feat?.increase?.abilities).includes(ability) && Number(value) > 0,
        ),
      );
      if (Object.keys(increases).length) choice.increases = increases;
    }
    const descriptors = levelUpList(level.choices);
    if (descriptors.length)
      choice.choices = Object.fromEntries(
        descriptors.map((item) => [item.id, levelUpStrings(draft.choices[item.id]).map((text) => text.trim())]),
      );
    const spells = levelUpSources(level, draft).map((source) => {
      const picks = draft.spells[source.source] || {};
      /** @type {JsonRecord} */
      const answer = { source: source.source };
      for (const key of ['cantrips', 'spells', 'spellbook', 'savant', 'prepare']) {
        const list = levelUpStrings(picks[key]);
        if (list.length) answer[key] = list;
      }
      const replace = ['cantrip', 'spell']
        .map((kind) => picks[`swap_${kind}`])
        .filter((swap) => swap && swap.from && swap.to)
        .map((swap) => ({ from: swap.from, to: swap.to }));
      if (replace.length) answer.replace = replace;
      return answer;
    });
    if (spells.length) choice.spells = spells;
    return choice;
  }

  /**
   * The card's sections and whether each is complete, for the selected class level.
   * @param {JsonRecord} offer @param {JsonRecord} draft
   * @returns {{ sections: string[], complete: boolean }}
   */
  function levelUpSections(offer, draft) {
    const name = String(offer.name || 'This character');
    const classes = levelUpList(offer.classes);
    const level = levelUpClass(offer, draft);
    const say = (/** @type {string} */ key, /** @type {Record<string, unknown>} */ fields = {}) =>
      levelUpWords(offer, key, fields);
    /** @type {string[]} */
    const sections = [];
    let complete = true;
    /** @param {string} title @param {boolean} done @param {string} body @param {string} [progress] */
    const section = (title, done, body, progress = '') => {
      complete = complete && done;
      sections.push(
        `<div class="lu-section"><div class="lu-section-head"><b>${escapeHtml(title)}</b>` +
          `<span class="lu-state ${done ? 'done' : 'need'}">${escapeHtml(progress || (done ? 'Done' : 'Needed'))}</span></div>` +
          `${body}</div>`,
      );
    };
    /** @param {string} field @param {string} value @param {boolean} selected @param {string} label @param {string} small @param {string} number */
    const option = (field, value, selected, label, small, number) =>
      `<button type="button" class="lu-option${selected ? ' selected' : ''}" aria-pressed="${selected}" ` +
      `data-lu-pick="${escapeHtml(field)}" data-lu-value="${escapeHtml(value)}"><span class="dot" aria-hidden="true"></span>` +
      `<span>${escapeHtml(label)}${small ? `<small>${escapeHtml(small)}</small>` : ''}</span>` +
      (number ? `<span class="lu-num">${escapeHtml(number)}</span>` : '') +
      '</button>';
    /**
     * @param {string} path @param {JsonRecord[]} options @param {string[]} picked @param {number} limit
     * @param {Record<string, unknown>} [lines] a one-line summary by option id, shown under its name
     */
    const chips = (path, options, picked, limit, lines = {}) => {
      const described = options.some((item) => typeof lines[String(item.id)] === 'string');
      return (
        `<div class="lu-chips${described ? ' lu-described' : ''}">` +
        options
          .map((item) => {
            const selected = picked.includes(String(item.id));
            const note = item.note ? ` title="${escapeHtml(item.note)}"` : '';
            const line = lines[String(item.id)];
            return (
              `<button type="button" class="lu-chip${selected ? ' selected' : ''}" aria-pressed="${selected}"${note} ` +
              `data-lu-toggle="${escapeHtml(path)}" data-lu-value="${escapeHtml(item.id)}" data-lu-limit="${limit}">` +
              `${escapeHtml(item.name || levelUpTitle(item.id))}` +
              (typeof line === 'string' && line.trim() ? `<small>${escapeHtml(line.trim())}</small>` : '') +
              '</button>'
            );
          })
          .join('') +
        '</div>'
      );
    };
    /** @param {string} path @param {JsonRecord[]} descriptors @param {JsonRecord} answers */
    const descriptorSections = (path, descriptors, answers) => {
      for (const descriptor of descriptors) {
        const choose = Number(descriptor.choose || 0);
        const picked = levelUpStrings(answers[descriptor.id]);
        const filled = picked.filter((item) => item.trim()).length;
        const options = levelUpList(descriptor.options);
        let body;
        let progress = `${filled} of ${choose}`;
        if (descriptor.kind !== 'language' && !options.length) {
          body = `<p class="lu-note">There's nothing left on this list for ${escapeHtml(name)}. The level goes ahead without it.</p>`;
          progress = 'Nothing left';
        } else if (descriptor.kind === 'language') {
          body =
            '<div class="lu-texts">' +
            Array.from(
              { length: choose },
              (_, index) =>
                `<input type="text" class="lu-text" maxlength="80" aria-label="${escapeHtml(descriptor.label)} ${index + 1}" ` +
                `data-lu-text="${escapeHtml(`${path}:${descriptor.id}`)}" data-lu-index="${index}" ` +
                `value="${escapeHtml(picked[index] || '')}">`,
            ).join('') +
            '</div>';
        } else {
          body = chips(`${path}:${descriptor.id}`, options, picked, choose);
        }
        section(String(descriptor.label || levelUpTitle(descriptor.id)), filled === choose, body, progress);
      }
    };

    // Class: continue a class, or multiclass; locked classes fold away with the Ruleset's reasons.
    const open = classes.filter((item) => item.eligible === true);
    const locked = classes.filter((item) => item.eligible !== true);
    const classOptions = open
      .map((item) =>
        option(
          'class_id',
          String(item.id),
          item.id === draft.class_id,
          `${item.name} ${item.class_level}`,
          item.multiclass ? say('multiclass') : levelUpStrings(item.features).join(' · '),
          item.hit_die ? `d${item.hit_die}` : '',
        ),
      )
      .join('');
    const lockedMarkup = locked.length
      ? `<details class="lu-locked" data-disclosure-key="${escapeHtml(`level-up-locked-${offer.character}`)}">` +
        `<summary>${escapeHtml(say(locked.length === 1 ? 'locked_one' : 'locked_many', { count: locked.length, name }))}</summary><ul>` +
        locked
          .map(
            (item) => `<li>${escapeHtml(item.name)}: <span>${escapeHtml(item.reason || 'Not available')}</span></li>`,
          )
          .join('') +
        '</ul></details>'
      : '';
    section(say('class'), Boolean(level), `<div class="lu-options">${classOptions}</div>${lockedMarkup}`);
    if (!level) return { sections, complete: false };

    // The gain at this level: fixed, or a roll the engine makes when the level is applied.
    const constitution = Number(offer.constitution_modifier || 0);
    const fixed = Number(level.hp_fixed || 0);
    section(
      say('hit_points'),
      true,
      '<div class="lu-options">' +
        option(
          'hp_method',
          'fixed',
          draft.hp_method !== 'roll',
          say('fixed'),
          `${fixed} ${levelUpSigned(constitution).replace(' ', ` ${say('bonus')} `)}`,
          `+${Math.max(1, fixed + constitution)}`,
        ) +
        option(
          'hp_method',
          'roll',
          draft.hp_method === 'roll',
          say('roll'),
          say('roll_note'),
          `1d${level.hit_die} ${levelUpSigned(constitution)}`,
        ) +
        '</div>',
    );

    const subclasses = levelUpList(level.subclasses);
    if (subclasses.length) {
      section(
        say('subclass'),
        subclasses.some((item) => item.id === draft.subclass),
        `<div class="lu-options">${subclasses
          .map((item) => option('subclass', String(item.id), item.id === draft.subclass, String(item.name), '', ''))
          .join('')}</div>`,
      );
      const chosen = subclasses.find((item) => item.id === draft.subclass);
      if (chosen) descriptorSections('subclass_choices', levelUpList(chosen.choices), draft.subclass_choices);
    }

    const style = level.fighting_style && typeof level.fighting_style === 'object' ? level.fighting_style : null;
    if (style) {
      const styles = levelUpList(style.options);
      const alternative = String(style.alternative || '');
      const body =
        '<div class="lu-options">' +
        styles
          .map((item) =>
            option('fighting_style', String(item.id), item.id === draft.fighting_style, String(item.name), '', ''),
          )
          .join('') +
        (alternative
          ? option(
              'fighting_style',
              alternative,
              draft.fighting_style === alternative,
              levelUpTitle(alternative),
              say('style_alternative'),
              '',
            )
          : '') +
        '</div>';
      const done =
        styles.some((item) => item.id === draft.fighting_style) ||
        (Boolean(alternative) && draft.fighting_style === alternative);
      section(say('fighting_style'), done, body);
    }

    const feats = levelUpList(level.feats);
    if (feats.length) {
      const feat = feats.find((item) => item.id === draft.feat) || null;
      let body = chips('feat', feats, draft.feat ? [String(draft.feat)] : [], 1);
      const rule = feat?.increase && typeof feat.increase === 'object' ? feat.increase : null;
      const amount = Number(rule?.amount || 0);
      if (feat && rule && amount) {
        const allowed = levelUpStrings(rule.abilities);
        body +=
          `<p class="lu-note">${escapeHtml(
            `${say(rule.split ? 'increase_split' : 'increase_one', { amount })} ${say('increase_maximum', { maximum: rule.maximum })}`,
          )}</p><div class="lu-chips">` +
          allowed
            .map((ability) => {
              const raised = Number(draft.increases[ability] || 0);
              const score = Number(offer.abilities?.[ability] ?? 0);
              return (
                `<button type="button" class="lu-chip${raised ? ' selected' : ''}" aria-pressed="${raised > 0}" ` +
                `data-lu-increase="${ability}" data-lu-amount="${amount}">` +
                `${escapeHtml(levelUpTitle(ability))} ${score}${raised ? ` → ${score + raised}` : ''}</button>`
              );
            })
            .join('') +
          '</div>';
      }
      section(say('feat'), Boolean(feat) && levelUpIncreasesDone(offer, level, feat || {}, draft), body);
      if (feat) descriptorSections('feat_choices', levelUpList(feat.choices), draft.feat_choices);
    }

    descriptorSections('choices', levelUpList(level.choices), draft.choices);

    // The Ruleset's one-line spell summaries, from the character panel, by spell id.
    const summaries = projectedSpellSummaries(null);
    /** @type {Record<string, unknown>} */
    const spellLines = summaries && typeof summaries === 'object' && !Array.isArray(summaries) ? summaries : {};
    for (const source of levelUpSources(level, draft)) {
      const id = String(source.source);
      const picks = draft.spells[id] || {};
      const label = say('spells', { source: source.name || levelUpTitle(id) });
      /** @type {string[]} */
      const parts = [];
      let wanted = 0;
      let chosen = 0;
      /** @param {string} key @param {string} title @param {JsonRecord[]} options @param {number} count */
      const group = (key, title, options, count) => {
        if (!count) return;
        const picked = levelUpStrings(picks[key]);
        wanted += count;
        chosen += Math.min(count, picked.length);
        parts.push(
          `<p class="lu-note">${escapeHtml(title)}: choose ${count}.</p>` +
            chips(`spells:${id}:${key}`, levelUpSpellOrder(options), picked, count, spellLines),
        );
      };
      group('cantrips', say('cantrips'), levelUpList(source.cantrip_options), Number(source.cantrips || 0));
      if (source.book === true) {
        const options = levelUpList(source.spell_options);
        group('spellbook', say('spellbook'), options, Number(source.spellbook || 0));
        group(
          'savant',
          say('savant'),
          options.filter((item) => item.school === 'evocation'),
          Number(source.savant || 0),
        );
        group('prepare', say('prepare'), levelUpPreparable(source, picks), Number(source.spells || 0));
      } else {
        group(
          'spells',
          say('new_spells', { max_level: source.max_level || 1 }),
          levelUpList(source.spell_options),
          Number(source.spells || 0),
        );
      }
      const knownNames = new Map(levelUpList(source.known_names).map((item) => [String(item.id), String(item.name)]));
      const known = levelUpStrings(source.known);
      for (const [kind, count, options] of /** @type {[string, number, JsonRecord[]][]} */ ([
        ['cantrip', Number(source.cantrip_swaps || 0), levelUpList(source.cantrip_options)],
        ['spell', Number(source.spell_swaps || 0), levelUpList(source.spell_options)],
      ])) {
        if (!count || !known.length || !options.length) continue;
        const swap = picks[`swap_${kind}`] || {};
        const select = (
          /** @type {string} */ end,
          /** @type {[string, string][]} */ items,
          /** @type {string} */ empty,
        ) =>
          `<select class="lu-select" data-lu-swap="${escapeHtml(`${id}:${kind}:${end}`)}" aria-label="${escapeHtml(`${say(`swap_${kind}`)}: ${end}`)}">` +
          `<option value="">${escapeHtml(empty)}</option>` +
          items
            .map(
              ([value, text]) =>
                `<option value="${escapeHtml(value)}"${swap[end] === value ? ' selected' : ''}>${escapeHtml(text)}</option>`,
            )
            .join('') +
          '</select>';
        parts.push(
          `<div class="lu-swap"><span>${escapeHtml(say(`swap_${kind}`))}</span>` +
            select(
              'from',
              known.map((item) => [item, knownNames.get(item) || levelUpTitle(item)]),
              say('keep_all'),
            ) +
            '<span aria-hidden="true">→</span>' +
            select(
              'to',
              levelUpSpellOrder(options).map((item) => [String(item.id), String(item.name || levelUpTitle(item.id))]),
              say('choose'),
            ) +
            '</div>',
        );
      }
      if (!parts.length) continue;
      section(label, levelUpSpellsDone(source, picks), parts.join(''), wanted ? `${chosen} of ${wanted}` : '');
    }
    return { sections, complete };
  }

  /**
   * One open card: the level's choices and the button that sends them.
   * @param {string} sessionId @param {JsonRecord} offer @param {boolean} busy
   */
  function levelUpCardMarkup(sessionId, offer, busy) {
    const draft = levelUpDraft(sessionId, offer);
    const level = levelUpClass(offer, draft);
    const name = String(offer.name || 'This character');
    const { sections, complete } = levelUpSections(offer, draft);
    const fighting = offer.blocked === 'combat';
    // Before the opening, the card's choices start the adventure.
    const starting = !busy && Boolean(pendingCampaignStart(sessionId));
    const reason = fighting
      ? 'Finish the fight before choosing the new level.'
      : busy
        ? 'Sylvia is working. You can send these when the turn ends.'
        : complete
          ? starting
            ? 'Sylvia applies these as the adventure starts. You confirm the result before anything changes.'
            : 'Sylvia applies these. You confirm the result before anything changes.'
          : starting
            ? 'Make each needed choice to start.'
            : 'Make each needed choice to send.';
    const disabled = fighting || busy || !complete ? ' disabled' : '';
    const kicker = starting
      ? levelUpWords(offer, 'starting_level_kicker', { level: offer.next_level }) ||
        `Starts at level ${offer.next_level}`
      : `Level ${offer.next_level} earned`;
    return (
      `<section class="level-up-card" data-chronology-key="${escapeHtml(`level-up-${offer.character}-${offer.next_level}`)}" ` +
      `data-level-up-card="${escapeHtml(offer.character)}" data-level-up-key="${escapeHtml(levelUpDraftKey(sessionId, offer))}" ` +
      `aria-label="${escapeHtml(`Level up ${name}`)}">` +
      `<div class="level-up-kicker">✦ ${escapeHtml(kicker)}</div>` +
      `<div class="level-up-head"><h3>${escapeHtml(name)}: level ${escapeHtml(offer.level)} → ${escapeHtml(offer.next_level)}</h3>` +
      `<span>${level ? escapeHtml(`${level.name} ${level.class_level}`) : ''}</span></div>` +
      sections.join('') +
      `<div class="lu-footer"><p data-lu-reason>${escapeHtml(reason)}</p>` +
      `<button type="button" class="btn btn-primary" data-level-up-send data-busy="${busy}"${disabled}>${starting ? 'Start the adventure' : 'Send to Sylvia'}</button></div>` +
      '</section>'
    );
  }

  /** The card's choices a message sent: the player's own, or the campaign start's. @param {JsonRecord} message */
  function levelUpSent(message) {
    const sending = message.kind === 'user' || message.content?.kind === 'campaign_start';
    return sending ? message.content?.level_up_choice : null;
  }
  /** @param {JsonRecord} message */
  function levelUpResultCard(message) {
    const card = message.kind === 'evidence' ? message.content?.result?.result_card : null;
    return card && typeof card === 'object' ? card : null;
  }
  /** @param {JsonRecord} card @param {string} label */
  function levelUpRow(card, label) {
    return levelUpList(card.summary).find((row) => row.label === label)?.value;
  }

  /**
   * The level-up cards in the story, each after the award that earned it (or the choices last sent
   * for it), or at the end; with a marker where choices were sent and where a sent level applied.
   * @param {JsonRecord[]} messages @param {string[]} cards @param {unknown} offers
   * @param {{ sessionId?: string, busy?: boolean, choicePending?: boolean }} [options]
   * @returns {string[]}
   */
  function withLevelUpCards(messages, cards, offers, { sessionId = '', busy = false, choicePending = false } = {}) {
    const result = [...cards];
    const smallWindow = busy ? null : waitingSmallWindow(sessionId);
    if (smallWindow) return [...result, smallWindowCardMarkup(smallWindow)];
    const list = levelUpList(offers).filter(
      (offer) => typeof offer.character === 'string' && Number.isInteger(offer.next_level),
    );
    messages.forEach((message, index) => {
      const sent = levelUpSent(message);
      if (!sent || typeof sent !== 'object') return;
      const offer = list.find((item) => item.character === sent.character);
      const match = /^Level-up choices for (.+), character level (\d+):/.exec(
        String(message.content?.ooc_text || message.content?.starting_level_text || ''),
      );
      const name = String(offer?.name || match?.[1] || 'The character');
      result[index] =
        `<div class="level-up-marker" data-chronology-key="${escapeHtml(`level-up-sent-${message.message_id}`)}">` +
        `✦ ${escapeHtml(name)}'s level ${escapeHtml(sent.level ?? match?.[2] ?? '')} choices sent</div>` +
        (result[index] || '');
    });
    /** @type {string[]} */
    const atEnd = [];
    // Before the opening, one card starts the adventure: the first open offer, which the start waits on.
    // Any other character's offer stays and shows in play once the adventure has started.
    const startCard = !busy && pendingCampaignStart(sessionId) ? list.find((offer) => !offer.blocked) : null;
    for (const offer of startCard ? [startCard] : list) {
      const awardTitle = levelUpWords(offer, 'award_title');
      let sentAt = -1;
      let awardAt = -1;
      messages.forEach((message, index) => {
        const sent = levelUpSent(message);
        if (sent && sent.character === offer.character && sent.level === offer.next_level) sentAt = index;
        const card = levelUpResultCard(message);
        if (card && card.title === awardTitle && levelUpRow(card, 'Character') === offer.name) awardAt = index;
      });
      // Sent: the turn applies them, or the engine's confirmation is waiting; Keep opens the card again.
      if (sentAt >= 0 && (busy || choicePending)) continue;
      const markup = levelUpCardMarkup(sessionId, offer, busy);
      const anchor = Math.max(sentAt, awardAt);
      if (anchor >= 0) result[anchor] = (result[anchor] || '') + markup;
      else atEnd.push(markup);
    }
    return [...result, ...atEnd];
  }

  /**
   * The card a start waits on when its opening is larger than the model's context window. It has
   * the level-up card's look, and always both ways on.
   * @param {{ sentence: string, unread?: boolean }} smallWindow
   */
  function smallWindowCardMarkup(smallWindow) {
    const title = smallWindow.unread
      ? "This model's context window couldn't be read"
      : 'This model is too small for this campaign';
    return (
      '<section class="level-up-card" data-chronology-key="small-window" data-small-window-card ' +
      `aria-label="${title}">` +
      '<div class="level-up-kicker">Before the adventure starts</div>' +
      '<div class="level-up-head"><h3>' +
      `${title}</h3></div>` +
      `<p>${escapeHtml(smallWindow.sentence)}</p>` +
      '<div class="lu-footer"><p>Your campaign is saved. Nothing has been sent to the model.</p>' +
      '<button type="button" class="btn btn-secondary" data-small-window-check>Check again</button>' +
      '<button type="button" class="btn btn-secondary" data-small-window-start>Start anyway</button>' +
      '<button type="button" class="btn btn-primary" data-small-window-model>Choose another model</button></div>' +
      '</section>'
    );
  }
  /** @param {SessionElement} container */
  function wireSmallWindowCard(container) {
    const card = container.querySelector('[data-small-window-card]');
    if (!card) return;
    // Its first line says what the choice is about, so Story starts there on a small window too.
    if (!card.dataset.shown) {
      card.dataset.shown = 'true';
      readStoryFrom(/** @type {HTMLElement} */ (card));
    }
    replaceClickHandler(card, (/** @type {MouseEvent} */ event) => {
      const target = /** @type {HTMLElement} */ (event.target);
      const sessionId = state.activeSessionId || '';
      const check = /** @type {HTMLButtonElement | null} */ (target.closest('[data-small-window-check]'));
      if (check && !check.disabled) {
        check.disabled = true;
        check.textContent = 'Checking…';
        void Promise.resolve(checkWaitingStart(sessionId)).finally(() => {
          check.disabled = false;
          check.textContent = 'Check again';
        });
      }
      const start = /** @type {HTMLButtonElement | null} */ (target.closest('[data-small-window-start]'));
      if (start && !start.disabled) {
        start.disabled = true;
        const choice = pendingCampaignStart(sessionId)?.levelUpChoice || null;
        void Promise.resolve(startPendingCampaign(sessionId, choice, { anyway: true })).finally(() => {
          start.disabled = false;
        });
      } else if (target.closest('[data-small-window-model]')) {
        // The page closes an open picker on a click outside it, this one included.
        setTimeout(() => {
          const picker = $('chat-model-picker-btn');
          if ($('chat-model-popover').hidden) picker.click();
          picker.focus();
        });
      }
    });
  }

  /** Wire the level-up cards and the jump back to one scrolled past. @param {SessionElement} container */
  function wireLevelUpCards(container) {
    const rerender = (/** @type {SessionElement} */ card) => {
      const offers = levelUpList(state.displayHistory?.context?.level_up_offers);
      const key = card.dataset.levelUpKey;
      const offer = offers.find((item) => levelUpDraftKey(state.activeSessionId || '', item) === key);
      if (!offer) return;
      const template = document.createElement('template');
      const busy = card.querySelector('[data-level-up-send]')?.dataset.busy === 'true';
      template.innerHTML = levelUpCardMarkup(state.activeSessionId || '', offer, busy);
      const next = /** @type {SessionElement | null} */ (template.content.firstElementChild);
      if (!next) return;
      const open = card.querySelector('details')?.open;
      card.innerHTML = next.innerHTML;
      const details = card.querySelector('details');
      if (details && open) details.open = true;
      // The page's own redraw rebuilds the story from the drafts; its cached markup is stale now.
      delete container.dataset.chronologyHtml;
      forgetDrawnMarkup(card);
    };
    container.querySelectorAll('[data-level-up-card]').forEach((/** @type {SessionElement} */ card) => {
      const draft = state.levelUpDrafts.get(card.dataset.levelUpKey);
      if (!draft) return;
      const offer = () =>
        levelUpList(state.displayHistory?.context?.level_up_offers).find(
          (item) => levelUpDraftKey(state.activeSessionId || '', item) === card.dataset.levelUpKey,
        );
      replaceClickHandler(card, (/** @type {MouseEvent} */ event) => {
        const target = /** @type {SessionElement | null} */ (
          /** @type {HTMLElement} */ (event.target).closest(
            '[data-lu-pick],[data-lu-toggle],[data-lu-increase],[data-level-up-send]',
          )
        );
        if (!target || /** @type {HTMLButtonElement} */ (/** @type {unknown} */ (target)).disabled) return;
        if (target.matches('[data-level-up-send]')) {
          const current = offer();
          const choice = current ? levelUpChoice(current, draft) : null;
          const sessionId = state.activeSessionId || '';
          if (choice && pendingCampaignStart(sessionId)) {
            const send = /** @type {HTMLButtonElement} */ (/** @type {unknown} */ (target));
            // Held while the opening runs; a card the opening didn't change gets its button back.
            send.disabled = true;
            void Promise.resolve(startPendingCampaign(sessionId, choice)).finally(() => {
              send.disabled = false;
            });
          } else if (choice) void submitInput('', { levelUpChoice: choice });
          return;
        }
        if (target.dataset.luPick) {
          const field = target.dataset.luPick;
          const value = target.dataset.luValue || '';
          if (field === 'class_id' && draft.class_id !== value) {
            Object.assign(draft, levelUpFreshDraft(value), { hp_method: draft.hp_method });
          } else if (field === 'subclass' && draft.subclass !== value) {
            draft.subclass = value;
            draft.subclass_choices = {};
          } else {
            draft[field] = value;
          }
        } else if (target.dataset.luIncrease) {
          const ability = target.dataset.luIncrease;
          const amount = Number(target.dataset.luAmount || 0);
          const now = Number(draft.increases[ability] || 0);
          const next = now >= Math.min(2, amount) ? 0 : now + 1;
          draft.increases = { ...draft.increases, [ability]: next };
          if (!next) delete draft.increases[ability];
        } else if (target.dataset.luToggle) {
          const [group, ...rest] = target.dataset.luToggle.split(':');
          const value = target.dataset.luValue || '';
          const limit = Number(target.dataset.luLimit || 1);
          if (group === 'feat') {
            draft.feat = draft.feat === value ? '' : value;
            draft.feat_choices = {};
            draft.increases = {};
          } else {
            const holder =
              group === 'spells'
                ? (draft.spells[rest[0]] = draft.spells[rest[0]] || {})
                : /** @type {JsonRecord} */ (draft[group]);
            const field = group === 'spells' ? rest[1] : rest[0];
            const picked = levelUpStrings(holder[field]);
            holder[field] = picked.includes(value)
              ? picked.filter((item) => item !== value)
              : limit === 1
                ? [value]
                : picked.length < limit
                  ? [...picked, value]
                  : picked;
            if (group === 'choices') {
              // A choice that gates a spell source (a Pact Boon's book) drops that source's picks.
              Object.keys(draft.spells).forEach((source) => {
                if (!levelUpStrings(draft.choices[field]).includes(source) && picked.includes(source))
                  delete draft.spells[source];
              });
            }
          }
        } else return;
        rerender(card);
      });
      // Selects and text fields are wired on the card, so a redraw of its contents keeps them.
      card.onchange = (event) => {
        const field = /** @type {HTMLInputElement} */ (event.target);
        if (field.dataset.luSwap) {
          const [source, kind, end] = field.dataset.luSwap.split(':');
          const picks = (draft.spells[source] = draft.spells[source] || {});
          picks[`swap_${kind}`] = { ...(picks[`swap_${kind}`] || {}), [end]: field.value };
          rerender(card);
        } else if (field.dataset.luText) rerender(card);
      };
      // Typing keeps focus: only the button follows each key; the card redraws on leaving the field.
      card.oninput = (event) => {
        const input = /** @type {HTMLInputElement} */ (event.target);
        if (!input.dataset.luText) return;
        const [group, id] = input.dataset.luText.split(':');
        const answers = /** @type {JsonRecord} */ (draft[group]);
        const list = [...levelUpStrings(answers[id])];
        list[Number(input.dataset.luIndex || 0)] = input.value;
        answers[id] = Array.from(list, (item) => item || '');
        const current = offer();
        if (!current) return;
        const ready = levelUpSections(current, draft).complete;
        const send = /** @type {HTMLButtonElement | null} */ (card.querySelector('[data-level-up-send]'));
        if (send && current.blocked !== 'combat' && send.dataset.busy !== 'true') send.disabled = !ready;
      };
    });
    wireLevelUpJump(container);
  }

  // ---- What the player can do now ----
  // The story has left the player no turn of their own to take (`whats_next` on the history page).
  /** What the page says once every character the player controls is out of play. What became of them is the
   * Ruleset's to say. @param {string[]} names @param {string} says */
  const outOfPlayWords = (names, says) => ({
    lead: `${[names.slice(0, -1).join(', '), ...names.slice(-1)].filter(Boolean).join(' and ')} ${says}.`,
    rest: 'The story can still go on: tell the Game Master what happens next. Your campaign is saved, and you can start another from Home.',
  });
  const NEXT_TURN_WAITS = 'The next turn waits for you.';
  const SAY_OR_BEGIN = 'Say something, or let it begin.';
  /** What letting the next turn begin says in the story, as the player's own message. */
  const GO_ON = 'Go on.';

  /** A host with no Game Master has nobody to write to, so there only the next turn can begin.
   * @param {JsonRecord | null | undefined} next */
  function whatsNextMarkup(next) {
    const alone = Boolean(state.applicationInfo?.no_game_master_note);
    /** @type {(action: string, label: string, primary?: boolean) => string} */
    const button = (action, label, primary = false) =>
      `<button type="button" class="btn ${primary ? 'btn-primary' : 'btn-secondary'} btn-sm" data-whats-next="${action}">${label}</button>`;
    /** @type {(kind: string, words: string, buttons: string) => string} */
    const card = (kind, words, buttons) =>
      `<div class="story-card whats-next-card" data-chronology-key="whats-next-${kind}" role="status">` +
      `<div>${words}</div><div class="retry-card-choices">${buttons}</div></div>`;
    if (next?.kind === 'out_of_play' && !alone) {
      const { lead, rest } = outOfPlayWords((next.names || []).map(String), String(next.says));
      return card(
        'out-of-play',
        `<strong>${escapeHtml(lead)}</strong> ${escapeHtml(rest)}`,
        button('write', 'Write to the Game Master', true) + button('home', 'Go to Home'),
      );
    }
    if (next?.kind !== 'next_turn') return '';
    const words = alone ? NEXT_TURN_WAITS : `${NEXT_TURN_WAITS} ${SAY_OR_BEGIN}`;
    return card('next-turn', words, button('go-on', 'Go on', true));
  }
  /** @param {SessionElement} container */
  function wireWhatsNext(container) {
    /** @type {Record<string, () => void>} */
    const does = {
      write: () => $('player-input').focus(),
      home: () => showHome(),
      // One press, one message: a second would wait its turn and let another turn begin unasked. A
      // note the player is still writing stays in its box.
      'go-on': () => {
        const activity = selectedActivity();
        if (!activityIsWorking(activity) && !activity?.queuedSend) void submitInput(GO_ON, { withNote: false });
      },
    };
    container.querySelectorAll('[data-whats-next]').forEach((button) => {
      replaceClickHandler(button, () => does[button.dataset.whatsNext]?.());
    });
    // A card just drawn shows only while the message box is open.
    refreshSessionInputAdmission();
  }

  /** The jump pill's place at the top of the story, shown while an open card is scrolled past. */
  function levelUpJumpMarkup() {
    return (
      '<div class="level-up-jump-wrap" data-chronology-key="level-up-jump">' +
      '<button type="button" class="level-up-jump" data-level-up-jump hidden></button></div>'
    );
  }
  /** A small "Level n earned" pill at the top of the story while an open card is scrolled past. @param {SessionElement} container */
  function wireLevelUpJump(container) {
    const previous = /** @type {{ sylviaLevelUpObserver?: IntersectionObserver }} */ (container).sylviaLevelUpObserver;
    previous?.disconnect();
    const pill = /** @type {HTMLButtonElement | null} */ (container.querySelector('[data-level-up-jump]'));
    const cards = Array.from(container.querySelectorAll('[data-level-up-card]'));
    if (!pill) return;
    if (!cards.length || typeof IntersectionObserver !== 'function') {
      pill.hidden = true;
      return;
    }
    /** @type {Set<Element>} */
    const above = new Set();
    const observer = new IntersectionObserver(
      (entries) => {
        for (const entry of entries) {
          const passed = !entry.isIntersecting && entry.boundingClientRect.bottom <= (entry.rootBounds?.top ?? 0);
          if (passed) above.add(entry.target);
          else above.delete(entry.target);
        }
        const target = /** @type {SessionElement | undefined} */ (cards.filter((card) => above.has(card)).pop());
        pill.hidden = !target;
        if (target) {
          pill.textContent = `↑ ${target.querySelector('.level-up-kicker')?.textContent?.replace('✦ ', '') || 'Level earned'}`;
          pill.onclick = () => target.scrollIntoView({ block: 'start', behavior: 'smooth' });
        }
      },
      { root: container },
    );
    cards.forEach((card) => observer.observe(card));
    /** @type {{ sylviaLevelUpObserver?: IntersectionObserver }} */ (container).sylviaLevelUpObserver = observer;
  }

  // ---- Public API ----
  /**
   * Move a running turn's time on between reads, so a slow or skipped read never stops the clock.
   * @param {JsonRecord | null | undefined} activity
   */
  function tickActivityTime(activity) {
    if (!activityIsWorking(activity) || typeof activity?.startedAt !== 'number') return;
    const time = $('chronology')?.querySelector?.(`[data-activity-started="${activity.startedAt}"]`);
    if (!time) return;
    const shown = activityDuration(Date.now() - activity.startedAt);
    if (time.textContent !== shown) time.textContent = shown;
  }
  window.SylviaSessionRender = {
    groupedAgentActivity,
    mergeResultCardRuns,
    narrationNoticeKey,
    narrationNotices,
    renderBuilderSession,
    renderChangedPlayerProjection,
    renderPlayerProjection,
    tickActivityTime,
    wireThinkingInspection,
    withActMarkers,
    whatsNextMarkup,
    withCampaignEnding,
    withLevelUpCards,
  };
})();
