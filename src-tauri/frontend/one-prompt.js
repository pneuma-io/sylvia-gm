// @ts-check
/* Sylvia GM — one-prompt No Ruleset campaigns: the prompt, the build and the setup to confirm (window.SylviaOnePrompt). */
(() => {
  'use strict';
  // ---- Imports ----
  const { lateBound, state } = window.SylviaState;
  const { $, escapeHtml, friendlyCommandError, problem, say } = window.SylviaDom;
  const { setInlineStatus } = window.SylviaSessionActivity;
  const { chooseChatStart, newChatModelChoice, selectedModelChoice } = window.SylviaSettingsModels;
  const { openBuilderChat, refreshBuilderChats } = window.SylviaCampaignIndex;
  const {
    advanceConstructionInterview,
    currentConstructionStepId,
    isNoRuleset,
    navigateConstructionInterview,
    renderCharacterProfiles,
    renderNoRulesetPartyOptions,
    renderNoRulesetPlanChoices,
    showConstructionStepId,
  } = window.SylviaCampaignConstruction;
  // Defined in scripts that load after this one: looked up when called.
  const { beginConstruction } = lateBound('SylviaCampaignActions', ['beginConstruction']);
  const { submitInput } = lateBound('SylviaPlayLoop', ['submitInput']);
  // ---- End of imports ----

  // ---- One-prompt campaigns ----
  // The player gives one prompt; the Interview's No Ruleset Plan chat builds the whole
  // campaign from it and proposes a setup; the player confirms it here, and Begin answers the rest
  // of the Interview through its ordinary steps (docs/design/one-prompt-campaigns.md).

  /** Builds this window started, by Plan chat: whether its turn is still streaming here, and when it began. */
  /** @type {Map<string, {live: boolean, startedAt: number}>} */
  const builds = new Map();
  /** The build on screen: the Draft, its Interview, its Plan chat and the latest status read. */
  /** @type {{campaignId: string, interviewId: string, sessionId: string | null, status: any} | null} */
  let shown = null;
  /** @type {ReturnType<typeof setInterval> | null} */
  let poll = null;
  const POLL_MS = 3000;
  const BUILD_STOPPED = 'The build stopped. Builder keeps its files, so it carries on from them.';
  const STAGES = {
    not_started: 'Builder is starting…',
    researching: 'Researching the source',
    building_world: 'Building the world',
    writing_plan: 'Writing the Plan',
    proposed: 'Proposing your party',
  };
  const CONTINUE_TEXT = 'Carry on building the campaign from your files, then check it and propose the setup.';

  // Drafts the player chose to set up step by step after a one-prompt build: a per-device convenience.
  const STEPWISE_KEY = 'sylvia-gm-one-prompt-stepwise-v1';
  /** @returns {Record<string, boolean>} */
  function stepwiseDrafts() {
    try {
      const saved = JSON.parse(localStorage.getItem(STEPWISE_KEY) || '{}');
      return saved && typeof saved === 'object' ? saved : {};
    } catch {
      return {};
    }
  }
  /** @param {string} campaignId */
  function rememberStepwise(campaignId) {
    try {
      localStorage.setItem(STEPWISE_KEY, JSON.stringify({ ...stepwiseDrafts(), [campaignId]: true }));
    } catch {
      /* the Draft then reopens on its build screen, which offers the same choice */
    }
  }

  /** Show the prompt box on a new No Ruleset Interview's Ruleset step. */
  function updateOnePromptStart() {
    const box = $('one-prompt-start');
    if (!box) return;
    box.hidden = !(
      isNoRuleset() &&
      state.constructionDraftId &&
      currentConstructionStepId() === 'ruleset' &&
      !state.constructionAnswers.plan
    );
  }

  /** @param {boolean} visible */
  function setPanelVisible(visible) {
    const panel = $('construction-panel');
    if (!panel || !$('one-prompt-panel')) return;
    $('one-prompt-panel').hidden = !visible;
    if (visible) {
      panel.querySelectorAll('[data-construction-step]').forEach((/** @type {HTMLElement} */ section) => {
        section.hidden = true;
      });
    }
    const actions = /** @type {HTMLElement | null} */ (panel.querySelector('.construction-actions'));
    if (actions) actions.hidden = visible;
    $('construction-progress').hidden = visible;
  }
  function stopPolling() {
    if (poll) clearInterval(poll);
    poll = null;
  }
  function stillShown(campaignId = shown?.campaignId, interviewId = shown?.interviewId) {
    return Boolean(
      shown &&
      shown.campaignId === campaignId &&
      shown.interviewId === interviewId &&
      state.activeSessionId === interviewId &&
      !$('one-prompt-panel').hidden,
    );
  }
  /**
   * Show a Draft's one-prompt build in its Interview and keep it current.
   * @param {string} campaignId
   * @param {string} interviewId
   */
  function showBuild(campaignId, interviewId) {
    shown = {
      campaignId,
      interviewId,
      sessionId: shown?.campaignId === campaignId ? shown.sessionId : null,
      status: null,
    };
    setPanelVisible(true);
    $('one-prompt-building').hidden = false;
    $('one-prompt-review').hidden = true;
    stopPolling();
    poll = setInterval(() => {
      void refreshBuildStatus();
    }, POLL_MS);
    setInlineStatus(
      'Builder is building your campaign. You can leave; reopening this Draft comes back here.',
      'construction',
    );
    void refreshBuildStatus();
  }
  /** Leave the build screen for the Interview at `stepId`. */
  function leaveBuild(stepId = 'plan') {
    stopPolling();
    shown = null;
    setPanelVisible(false);
    showConstructionStepId(stepId);
  }

  async function refreshBuildStatus() {
    if (!shown || !state.bridge?.one_prompt_build_status) return;
    const { campaignId, interviewId } = shown;
    let status;
    try {
      status = await state.bridge.one_prompt_build_status(campaignId, interviewId);
    } catch (e) {
      if (stillShown(campaignId, interviewId)) {
        setInlineStatus(friendlyCommandError('Build progress unavailable', e), 'construction');
      }
      return;
    }
    if (!stillShown(campaignId, interviewId) || !shown) return;
    shown.sessionId = status.session_id || null;
    const previous = shown.status;
    shown.status = status;
    const build = status.session_id ? builds.get(status.session_id) : null;
    const running = status.turn?.status === 'running';
    const live = Boolean(build?.live);
    if (status.proposal && !(running && live)) {
      stopPolling();
      // Keep what the player has typed unless Builder proposed again.
      if (
        !previous?.proposal ||
        JSON.stringify(previous.proposal) !== JSON.stringify(status.proposal) ||
        $('one-prompt-review').hidden
      ) {
        renderReview(status.proposal);
      }
      return;
    }
    renderBuilding(status, live, build);
  }

  /**
   * @param {any} status
   * @param {boolean} live
   * @param {{live: boolean, startedAt: number} | null | undefined} build
   */
  function renderBuilding(status, live, build) {
    $('one-prompt-building').hidden = false;
    $('one-prompt-review').hidden = true;
    const running = status.turn?.status === 'running';
    const starting = live && !status.turn;
    $('one-prompt-stage').textContent = /** @type {Record<string, string>} */ (STAGES)[status.stage] || 'Building';
    const counts = [];
    if (status.sources) counts.push(`${status.sources} source${status.sources === 1 ? '' : 's'}`);
    if (status.world_entities || status.world_notes) {
      const records = (status.world_entities || 0) + (status.world_notes || 0);
      counts.push(`${records} world record${records === 1 ? '' : 's'}`);
    }
    if (status.acts) counts.push(`${status.acts} act${status.acts === 1 ? '' : 's'} written`);
    $('one-prompt-counts').textContent = counts.join(' · ');
    const minutes = build ? Math.floor((Date.now() - build.startedAt) / 60000) : null;
    $('one-prompt-elapsed').textContent =
      minutes === null ? '' : minutes < 1 ? 'Started less than a minute ago' : `Building for ${minutes} min`;
    /** @type {string | ReturnType<typeof problem>} */
    let note = '';
    if (!status.session_id) note = 'This build has not started.';
    else if (running && !live)
      note = problem('The build was interrupted. Builder keeps its files, so it carries on from them.');
    else if (!running && !starting && status.turn) {
      note =
        status.turn.status === 'completed'
          ? 'Builder stopped before proposing a setup. Open its work to see why, or ask it to carry on.'
          : status.turn.status === 'stopped'
            ? BUILD_STOPPED
            : problem(BUILD_STOPPED);
    }
    // The status is read every few seconds: the same note keeps its link, and the link its focus.
    if ($('one-prompt-note').textContent !== String(note)) say($('one-prompt-note'), note);
    $('one-prompt-note').hidden = !note;
    $('one-prompt-stop').hidden = !(running && live);
    $('one-prompt-continue').hidden = !status.session_id || (running && live) || starting;
    $('one-prompt-show-work').hidden = !status.session_id;
  }

  /** @param {any} card */
  function cardLabel(card) {
    const name = escapeHtml(card?.name || 'Unnamed');
    // A character's own lorebook comes into the campaign with them.
    const line = [
      card ? window.SylviaGamePanels.characterSummary(card) : '',
      card?.lorebook_entry_count ? 'Comes with a lorebook.' : '',
    ]
      .filter(Boolean)
      .join(' ');
    const summary = line ? `<small>${escapeHtml(line)}</small>` : '';
    const face =
      card?.kind === 'character_profile' ? window.SylviaGamePanels.characterFace(card.name, card.portrait) : '';
    return `${face}<strong>${name}</strong>${summary}`;
  }
  /** @typedef {{ id: string, kind: string, name?: string, summary?: string, portrait?: string,
   *   persona?: boolean }} CatalogCard */
  /** The player's cards, their own personas first. @returns {CatalogCard[]} */
  function ownCards() {
    const cards = /** @type {CatalogCard[]} */ (state.campaignCreationCatalog || []).filter(
      (item) => item.kind === 'character_profile',
    );
    return [...cards.filter((card) => card.persona), ...cards.filter((card) => !card.persona)];
  }
  /** @param {any} proposal */
  function renderReview(proposal) {
    $('one-prompt-building').hidden = true;
    $('one-prompt-review').hidden = false;
    $('one-prompt-name').value = proposal.name || '';
    $('one-prompt-pitch').textContent = proposal.pitch || '';
    /** @type {CatalogCard[]} */
    const alternatives = Array.isArray(proposal.alternatives) ? proposal.alternatives : [];
    /** @type {CatalogCard[]} */
    const companions = Array.isArray(proposal.companions) ? proposal.companions : [];
    const players = [
      ['proposal:player_character', proposal.player_character, 'Proposed'],
      ...alternatives.map((card, index) => [`proposal:alternatives/${index}`, card, 'Alternative']),
      ...ownCards().map((card) => [`card:${card.id}`, card, card.persona ? 'You' : 'Your card']),
    ];
    $('one-prompt-player').innerHTML =
      players
        .map(
          ([value, card, label], index) =>
            `<label class="companion-choice"><input type="radio" name="one-prompt-player" value="${escapeHtml(value)}"` +
            `${index === 0 ? ' checked' : ''}>${cardLabel(card)}<small>${escapeHtml(label)}</small></label>`,
        )
        .join('') +
      '<label class="companion-choice"><input type="radio" name="one-prompt-player" value="typed">' +
      '<strong>Describe a new character here…</strong></label>';
    $('one-prompt-typed-player').hidden = true;
    $('one-prompt-companions').innerHTML = [
      ...companions.map((card, index) => [`proposal:companions/${index}`, card, true]),
      ...ownCards().map((card) => [`card:${card.id}`, card, false]),
    ]
      .map(
        ([value, card, checked]) =>
          `<label class="companion-choice"><input type="checkbox" ` +
          `value="${escapeHtml(value)}"${checked ? ' checked' : ''}>${cardLabel(card)}</label>`,
      )
      .join('');
    window.SylviaGamePanels.offerFinder($('one-prompt-player'));
    $('one-prompt-companion-policy').textContent = '(optional)';
    /** @type {string[]} */
    const notes = Array.isArray(proposal.content_notes) ? proposal.content_notes : [];
    $('one-prompt-notes').innerHTML = notes.map((note) => `<li>${escapeHtml(note)}</li>`).join('');
    $('one-prompt-notes-block').hidden = notes.length === 0;
    keepPlayerOutOfCompanions();
    // The screen's own intro says what to do; the status line stays for errors.
    setInlineStatus('', 'construction');
  }

  /** Take a deleted character off the review's lists. @param {string} id */
  function dropOwnCard(id) {
    const panel = $('one-prompt-panel');
    for (const input of panel.querySelectorAll('.companion-choice input')) {
      if (/** @type {HTMLInputElement} */ (input).value === `card:${id}`) input.closest('.companion-choice')?.remove();
    }
    const players = panel.querySelectorAll('input[name="one-prompt-player"]');
    if (players.length && ![...players].some((input) => /** @type {HTMLInputElement} */ (input).checked)) {
      /** @type {HTMLInputElement} */ (players[0]).checked = true;
    }
    window.SylviaGamePanels.offerFinder($('one-prompt-player'));
    keepPlayerOutOfCompanions();
  }

  /** The Player Character's card is hidden from the companions, as the party step does. */
  function keepPlayerOutOfCompanions() {
    const player = reviewSelection().player;
    $('one-prompt-typed-player').hidden = player !== 'typed';
    $('one-prompt-companions')
      .querySelectorAll('input[type="checkbox"]')
      .forEach((/** @type {HTMLInputElement} */ box) => {
        const chosen = box.value === player;
        if (chosen) box.checked = false;
        box.disabled = chosen;
        const choice = /** @type {HTMLElement | null} */ (box.closest('.companion-choice'));
        if (choice) choice.hidden = chosen;
      });
    window.SylviaGamePanels.offerFinder($('one-prompt-companions'));
  }

  /** The setup the review screen shows: the Player Character and companions as choices, and the typed fields. */
  function reviewSelection() {
    const player = /** @type {HTMLInputElement | null} */ (
      $('one-prompt-panel').querySelector('input[name="one-prompt-player"]:checked')
    );
    const companions = /** @type {HTMLInputElement[]} */ ([
      ...$('one-prompt-companions').querySelectorAll('input[type="checkbox"]:checked'),
    ]).map((input) => input.value);
    return {
      name: $('one-prompt-name').value.trim(),
      player: player?.value || '',
      typed: {
        name: $('one-prompt-player-name').value.trim(),
        description: $('one-prompt-player-description').value.trim(),
      },
      companions: companions.filter((value) => value !== player?.value),
      boundaries: $('one-prompt-boundaries').value.trim(),
      preferences: $('one-prompt-preferences').value.trim(),
      requests: $('one-prompt-requests').value.trim(),
    };
  }
  /** @param {ReturnType<typeof reviewSelection>} selection */
  function selectionProblem(selection) {
    if (!selection.name) return 'Give your campaign a name';
    if (!selection.player) return 'Choose your Player Character';
    if (selection.player === 'typed' && !selection.typed.name) return 'Give your Player Character a name';
    return null;
  }
  /** A short stable digest, so the same proposal's cards are saved by the same operation. */
  /** @param {string} text */
  function digest(text) {
    let hash = 5381;
    for (let index = 0; index < text.length; index += 1) hash = ((hash * 33) ^ text.charCodeAt(index)) >>> 0;
    return hash.toString(16);
  }
  /**
   * Save the proposal cards the player kept as character cards, and fill the Interview's form with
   * the setup, so Begin and Edit step by step both continue through the ordinary Interview.
   * @param {ReturnType<typeof reviewSelection>} selection
   */
  async function fillInterview(selection) {
    if (!shown) return false;
    const { campaignId, interviewId, status } = shown;
    const proposalChoices = [selection.player, ...selection.companions]
      .filter((value) => value.startsWith('proposal:'))
      .map((value) => value.slice('proposal:'.length));
    /** @type {Record<string, string>} */
    const adopted = {};
    if (proposalChoices.length) {
      const result = await state.bridge.adopt_proposed_characters({
        operation_id: `one-prompt-adopt-${interviewId}-${digest(JSON.stringify(status?.proposal || {}))}`,
        campaign_id: campaignId,
        builder_session_id: interviewId,
        choices: proposalChoices,
      });
      for (const item of result.adopted || []) adopted[item.choice] = item.artifact_id;
      state.campaignCreationCatalog = (await state.bridge.campaign_creation_catalog(false)) || [];
      renderCharacterProfiles();
    }
    /** @param {string} value */
    const cardId = (value) =>
      value.startsWith('proposal:')
        ? adopted[value.slice('proposal:'.length)]
        : value.startsWith('card:')
          ? value.slice('card:'.length)
          : null;
    // The No Ruleset Plan step always offers the Plan made in Builder; the owner checks it.
    renderNoRulesetPlanChoices();
    $('construction-template').value = 'builder-plan';
    $('construction-name').value = selection.name;
    state.constructionNameSuggested = true;
    renderNoRulesetPartyOptions({
      player_character_id: selection.player === 'typed' ? null : cardId(selection.player),
      player_character: selection.player === 'typed' ? selection.typed : null,
      companion_ids: selection.companions.map(cardId).filter(Boolean),
    });
    $('construction-boundaries').value = selection.boundaries;
    $('construction-preferences').value = selection.preferences;
    $('construction-no-requests').checked = !selection.requests;
    $('construction-premise').disabled = !selection.requests;
    $('construction-premise').value = selection.requests;
    return true;
  }

  const BEGIN_STEPS = ['plan', 'name', 'participants', 'boundaries_preferences', 'specific_requests'];
  /** Begin: answer the Interview's remaining steps from the review, then start as the review step does. */
  async function beginFromProposal() {
    if (!shown || !state.bridge?.adopt_proposed_characters) return;
    const selection = reviewSelection();
    const problem = selectionProblem(selection);
    if (problem) {
      setInlineStatus(problem, 'construction');
      return;
    }
    const button = $('one-prompt-begin');
    button.disabled = true;
    const interviewId = shown.interviewId;
    try {
      setInlineStatus('Saving your setup…', 'construction');
      if (!(await fillInterview(selection))) return;
      leaveBuild(currentConstructionStepId());
      if (currentConstructionStepId() !== 'plan' && currentConstructionStepId() !== 'review') {
        await navigateConstructionInterview('plan');
      }
      for (let guard = 0; guard < BEGIN_STEPS.length + 1; guard += 1) {
        const step = currentConstructionStepId();
        if (state.activeSessionId !== interviewId || !BEGIN_STEPS.includes(step)) break;
        await advanceConstructionInterview();
        // A refused answer stays on its step with the owner's reason shown.
        if (currentConstructionStepId() === step) return;
      }
      if (state.activeSessionId === interviewId && currentConstructionStepId() === 'review') {
        await beginConstruction();
      }
    } catch (e) {
      setInlineStatus(friendlyCommandError('Your setup could not be saved', e), 'construction');
    } finally {
      button.disabled = false;
    }
  }

  /** Edit step by step: the ordinary Interview, filled in from the review when Builder has proposed. */
  async function editStepByStep() {
    if (!shown) return;
    const { campaignId } = shown;
    rememberStepwise(campaignId);
    try {
      if (!$('one-prompt-review').hidden) {
        const selection = reviewSelection();
        if (!selectionProblem(selection)) await fillInterview(selection);
      } else {
        renderNoRulesetPlanChoices();
      }
    } catch (e) {
      setInlineStatus(friendlyCommandError('Your choices could not be carried over', e), 'construction');
    }
    leaveBuild(currentConstructionStepId() === 'ruleset' ? 'plan' : currentConstructionStepId());
  }

  /**
   * Send Builder a message in its chat: carry on, or change the proposal. The chat opens so the
   * player sees Builder work; reopening the Draft comes back to this screen.
   * @param {string} text
   */
  async function messageBuilder(text) {
    const sessionId = shown?.sessionId;
    if (!sessionId || !text.trim()) return;
    stopPolling();
    shown = null;
    await openBuilderChat(sessionId);
    if (state.activeSessionId !== sessionId) return;
    const build = builds.get(sessionId) || { live: false, startedAt: Date.now() };
    build.live = true;
    builds.set(sessionId, build);
    try {
      await submitInput(text.trim());
    } finally {
      build.live = false;
    }
  }

  async function stopBuild() {
    const sessionId = shown?.sessionId;
    if (!sessionId || !state.bridge?.stop_agent_session) return;
    try {
      await state.bridge.stop_agent_session(sessionId);
      setInlineStatus('Builder stopped. Its files are kept.', 'construction');
    } catch (e) {
      setInlineStatus(friendlyCommandError('Builder could not be stopped', e), 'construction');
    }
    void refreshBuildStatus();
  }

  /** Build my campaign: answer the Ruleset step, launch the Plan chat with the prompt, and start it. */
  async function buildFromPrompt() {
    const text = $('one-prompt-text').value.trim();
    if (!text) {
      setInlineStatus('Write what campaign you want first', 'construction');
      return;
    }
    const campaignId = state.constructionDraftId;
    const interviewId = state.activeSessionId;
    if (!campaignId || !interviewId || !state.bridge?.start_guided_creation_subflow) return;
    if (state.builderLaunchPending.has(interviewId)) return;
    const start = await chooseChatStart({
      role: 'builder',
      title: 'Start Builder',
      action: 'Build my campaign',
      model: selectedModelChoice() || newChatModelChoice(),
    });
    if (!start) {
      setInlineStatus('Not started. Nothing was sent to the model.', 'construction');
      return;
    }
    if (state.activeSessionId !== interviewId) return;
    state.builderLaunchPending.add(interviewId);
    const button = $('one-prompt-build-btn');
    button.disabled = true;
    try {
      setInlineStatus('Starting your campaign…', 'construction');
      if (currentConstructionStepId() === 'ruleset') {
        // The structured No Ruleset Interview: its Plan comes from the chat launched next.
        await advanceConstructionInterview();
        if (currentConstructionStepId() !== 'plan') return;
      }
      const result = await state.bridge.start_guided_creation_subflow({
        operation_id: `one-prompt-${crypto.randomUUID()}`,
        campaign_id: campaignId,
        parent_session_id: interviewId,
        expected_construction_revision: state.constructionRevision,
        purpose: 'plan',
        visible_answer: 'Build from one prompt',
        one_prompt: { text, research: $('one-prompt-research').checked },
        ...(start.provider_id
          ? {
              provider_id: start.provider_id,
              model_id: start.model_id,
              reasoning_effort: start.reasoning_effort,
              speed: start.speed,
            }
          : {}),
      });
      if (state.activeSessionId === interviewId) state.constructionRevision = result.construction_revision;
      const build = { live: true, startedAt: Date.now() };
      builds.set(result.child_session_id, build);
      void refreshBuilderChats();
      // Builder starts on the prompt the launch saved; this window streams it in the background.
      void Promise.resolve(submitInput('', { builderStart: true, builderSessionId: result.child_session_id })).finally(
        () => {
          build.live = false;
          if (shown?.sessionId === result.child_session_id) void refreshBuildStatus();
        },
      );
      if (state.activeSessionId === interviewId) showBuild(campaignId, interviewId);
    } catch (e) {
      if (state.activeSessionId === interviewId) {
        setInlineStatus(friendlyCommandError('Your campaign could not start building', e), 'construction');
      }
    } finally {
      state.builderLaunchPending.delete(interviewId);
      button.disabled = false;
    }
  }

  /**
   * A reopened No Ruleset Draft whose Plan step is open: show its one-prompt build, if it has one
   * and the player didn't choose to set it up step by step. Returns whether it is shown.
   * @param {string} campaignId
   * @param {string} interviewId
   */
  async function resumeOnePrompt(campaignId, interviewId) {
    if (!isNoRuleset() || !state.bridge?.one_prompt_build_status || stepwiseDrafts()[campaignId]) return false;
    if (state.constructionAnswers.plan || currentConstructionStepId() !== 'plan') return false;
    let status;
    try {
      status = await state.bridge.one_prompt_build_status(campaignId, interviewId);
    } catch {
      return false;
    }
    if (!status?.one_prompt || state.activeSessionId !== interviewId) return false;
    showBuild(campaignId, interviewId);
    return true;
  }

  /** Leave the build screen when the Interview closes or another session opens. */
  function hideOnePrompt() {
    stopPolling();
    shown = null;
    if ($('one-prompt-panel')) setPanelVisible(false);
  }

  function initOnePromptControls() {
    if (!$('one-prompt-panel')) return;
    $('construction-package').addEventListener('change', updateOnePromptStart);
    $('one-prompt-build-btn').addEventListener('click', () => {
      void buildFromPrompt();
    });
    $('one-prompt-show-work').addEventListener('click', () => {
      const sessionId = shown?.sessionId;
      if (!sessionId) return;
      stopPolling();
      shown = null;
      void openBuilderChat(sessionId);
    });
    $('one-prompt-stop').addEventListener('click', () => {
      void stopBuild();
    });
    $('one-prompt-continue').addEventListener('click', () => {
      void messageBuilder(CONTINUE_TEXT);
    });
    $('one-prompt-stepwise').addEventListener('click', () => {
      void editStepByStep();
    });
    $('one-prompt-edit').addEventListener('click', () => {
      void editStepByStep();
    });
    $('one-prompt-begin').addEventListener('click', () => {
      void beginFromProposal();
    });
    $('one-prompt-change-btn').addEventListener('click', () => {
      void messageBuilder($('one-prompt-change-text').value);
    });
    $('one-prompt-player').addEventListener('change', keepPlayerOutOfCompanions);
  }

  // ---- Public API ----
  window.SylviaOnePrompt = {
    dropOwnCard,
    hideOnePrompt,
    initOnePromptControls,
    resumeOnePrompt,
    updateOnePromptStart,
  };
})();
