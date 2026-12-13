// @ts-check
/* Sylvia GM — tool results and Ruleset result cards in the chronology (window.SylviaResultCards). */
(() => {
  'use strict';
  // ---- Imports ----
  const { lateBound, state } = window.SylviaState;
  const { escapeHtml, friendlyCommandError } = window.SylviaDom;
  const { selectedActivity, selectedActivityMatches, selectedSessionIsWorking, selectedStatus } =
    window.SylviaSessionActivity;
  const { confirmPlayerAction, presentNumber } = window.SylviaGamePanels;
  const { appendQueuedAction, sequenceModeActive } = window.SylviaActionQueue;
  const { campaignDisplayPending, participantRejectionDetail, replaceClickHandler } = window.SylviaSessionView;
  // Defined in scripts that load after this one: looked up when called.
  const { renderPlayerProjection } = lateBound('SylviaSessionRender', ['renderPlayerProjection']);
  const { savedPlanCopyLabel, showConstructionPanel } = lateBound('SylviaCampaignConstruction', [
    'savedPlanCopyLabel',
    'showConstructionPanel',
  ]);
  const { finalizeSelectedConstruction, refreshSelectedCampaign, startCampaignBuilder } = lateBound(
    'SylviaCampaignActions',
    ['finalizeSelectedConstruction', 'refreshSelectedCampaign', 'startCampaignBuilder'],
  );
  const { respondToPlayerAction } = lateBound('SylviaPlayLoop', ['respondToPlayerAction']);
  // ---- End of imports ----

  /** A saved tool result as the owner projects it; each reader checks the fields it uses. */
  /** @typedef {JsonRecord} ToolContent */
  /**
   * How an application result shows in the chronology.
   * @typedef {object} ResultPresentation
   * @property {boolean} [feedback]  a one-line notice instead of a card
   * @property {string} [title]
   * @property {string} [summary]
   * @property {string} [detail]
   * @property {string} [preview]
   * @property {string[]} [actions]
   * @property {string} [campaignPlanId]
   * @property {string} [setupId]
   * @property {string} [testDetails]
   */

  /**
   * @param {ToolContent | null | undefined} content
   * @returns {ResultPresentation | null}
   */
  function toolPresentation(content) {
    const toolName = String((content && content.tool_name) || '');
    const result = content && content.result && typeof content.result === 'object' ? content.result : content || {};
    const tests =
      toolName === 'test_ruleset_draft' ? result : toolName === 'publish_ruleset_candidate' ? result.tests : null;
    // Failed assertions are a completed test report, not a failed tool execution.
    const failedTests = tests?.status === 'failed' && Array.isArray(tests.scenarios);
    if (['failed', 'error'].includes(result.status || (content && content.status)) && !failedTests) {
      return {
        feedback: true,
        summary: 'Sylvia could not complete this action. Try again.',
      };
    }
    if (tests && typeof tests === 'object') {
      const scenarios = Array.isArray(tests.scenarios) ? tests.scenarios : [];
      const passed = scenarios.filter((/** @type {ToolContent} */ item) => item.status === 'passed').length;
      const status = String(tests.status || 'error');
      /** @type {Record<string, string>} */
      const labels = {
        passed: 'Ruleset tests passed',
        failed: 'Ruleset tests failed',
        incomplete_coverage: 'More Ruleset tests needed',
        missing_tests: 'No saved Ruleset tests',
        cancelled: 'Ruleset tests cancelled',
        timed_out: 'Ruleset tests timed out',
      };
      const lines = [];
      const value = (/** @type {unknown} */ item) => JSON.stringify(item)?.slice(0, 2000) ?? 'unavailable';
      for (const scenario of scenarios) {
        for (const step of scenario.steps || []) {
          for (const failure of step.failures || []) {
            lines.push(
              `${scenario.id} · Step ${Number(step.step) + 1}: ` +
                (failure.message ||
                  `${failure.subject} ${value(failure.path)}\n` +
                    `Expected: ${value(failure.expected)}\nActual: ` +
                    (failure.missing ? 'missing' : value(failure.actual))),
            );
          }
        }
        for (const failure of scenario.failures || []) {
          lines.push(`${scenario.id}: ${failure.message || 'Scenario failed'}`);
        }
      }
      const coverage = tests.coverage || {};
      for (const [field, label] of [
        ['missing_actions', 'Actions needing outcome checks'],
        ['missing_rejections', 'Actions needing rejection checks'],
        ['missing_preconditions', 'Actions needing precondition checks'],
        ['unproven_claims', 'Unproven coverage claims'],
      ]) {
        if (coverage[field]?.length) lines.push(`${label}: ${coverage[field].join(', ')}`);
      }
      if (coverage.missing_interaction) lines.push('Add a scenario checking actions used together.');
      if (coverage.missing_handoff) lines.push('Check narration being held and released across a GM handoff.');
      if (tests.message) lines.push(String(tests.message));
      return {
        title: labels[status] || 'Ruleset tests unavailable',
        summary: `${passed}/${scenarios.length} scenarios passed`,
        detail:
          toolName === 'publish_ruleset_candidate' && result.success === true
            ? 'The tested Ruleset was saved to the library.'
            : 'The draft is preserved. Builder can correct it and run the tests again.',
        testDetails:
          lines.slice(0, 50).join('\n\n') + (lines.length > 50 ? '\n\nFurther details are available to Builder.' : ''),
      };
    }
    if (content && content.kind === 'gm_turn_activity') {
      const opening = content.activity === 'campaign_opened';
      return {
        title: opening ? 'Campaign opened' : 'Game Master',
        summary: opening ? 'Starting scene prepared' : 'Turn resolved',
        detail: opening
          ? 'Sylvia checked campaign context and continuity. Private GM notes remain hidden.'
          : 'Sylvia resolved the turn and checked campaign continuity. Private GM notes remain hidden; Ruleset outcomes appear separately.',
      };
    }
    if (toolName === 'publish_campaign_plan') {
      const rejected = result.success === false || result.status === 'rejected';
      const savedCopy = savedPlanCopyLabel(result.library_artifact);
      return {
        title: rejected ? 'Campaign Plan rejected' : 'Campaign Plan ready',
        summary: rejected
          ? result.message || result.code || 'The draft did not pass validation'
          : [result.title || 'Structured Campaign Plan validated and saved', savedCopy].filter(Boolean).join(' · '),
        detail: rejected
          ? 'Builder can correct the retained draft and try again.'
          : 'The readable plan and its structured artifact are ready to use.',
        preview: rejected ? '' : String(result.readable_preview || ''),
        actions: rejected ? [] : ['preview_campaign_plan', 'use_campaign_plan'],
        campaignPlanId: String(result.library_artifact?.id || ''),
      };
    }
    if (toolName === 'discover_campaign_content') {
      const items = Array.isArray(result.items) ? result.items : [];
      const plans = items.filter((/** @type {ToolContent | null} */ item) => item && item.kind === 'campaign_plan');
      const directSetup = plans.length === 1 ? plans[0] : null;
      return {
        title: 'Campaign content searched',
        summary: plans.length
          ? plans.map((/** @type {ToolContent} */ item) => item.title || item.id).join(', ')
          : items.length
            ? `${items.length} matching artifacts`
            : 'No matching content',
        detail: directSetup
          ? 'This Campaign Plan is ready for deterministic app setup.'
          : 'Builder searched the content available in this Sylvia GM installation.',
        actions: directSetup ? ['configure_campaign'] : [],
        campaignPlanId: directSetup ? String(directSetup.id || '') : '',
        setupId: directSetup ? String(directSetup.setup_id || '') : '',
      };
    }
    if (toolName === 'prepare_campaign_setup') {
      const rejected = result.success === false || result.status === 'rejected';
      return {
        title: rejected ? 'Campaign setup unavailable' : 'Campaign setup ready',
        summary: rejected
          ? result.code || 'The selected Campaign Plan is unavailable'
          : result.title || result.campaign_plan_id || 'Selected Campaign Plan',
        detail: rejected
          ? 'Choose a Campaign Plan returned by content discovery.'
          : 'Confirm the player choices in app setup. Gameplay has not started.',
        actions: rejected ? [] : ['configure_campaign'],
        campaignPlanId: rejected ? '' : String(result.campaign_plan_id || ''),
        setupId: rejected ? '' : String(result.setup_id || ''),
      };
    }
    // Application-owned Builder results use the same presentation as Ruleset cards.
    // Read only explicit saved receipt fields; source/profile bodies remain private.
    if (
      toolName === 'complete_creation_subflow' &&
      ['ready', 'blocked'].includes(result.status) &&
      Array.isArray(result.boundary_conflicts)
    ) {
      const ready = result.success === true && result.status === 'ready' && result.boundary_conflicts.length === 0;
      return {
        title: ready ? 'Creation ready for review' : 'Creation needs changes',
        summary: typeof result.summary === 'string' ? result.summary : '',
        detail: ready
          ? 'Review and select the saved artifact to continue.'
          : result.boundary_conflicts
              .filter((/** @type {unknown} */ item) => typeof item === 'string')
              .slice(0, 16)
              .join('\n'),
      };
    }
    if (result.success === true) {
      if (toolName === 'check_character_profile_draft' && result.valid === true && result.published === false)
        return {
          title: 'Character Profile checked',
          summary: 'Draft is valid',
          detail: 'Ready to save as an unbound source.',
        };
      if (['publish_character_profile', 'import_character_card'].includes(toolName) && result.published === true)
        return {
          title: toolName === 'import_character_card' ? 'Character Card imported' : 'Character Profile saved',
          summary: result.title || result.name || 'Reusable source saved',
          detail: 'Adapt this source to the selected Ruleset before campaign use.',
        };
      if (['open_character_profile', 'open_character_draft'].includes(toolName) && result.published === false)
        return {
          title: toolName === 'open_character_profile' ? 'Character Profile draft opened' : 'Character draft opened',
          summary: result.path || 'Workspace copy opened',
          detail: 'The saved source was copied to this Builder workspace.',
        };
      if (
        toolName === 'preview_character_card_import' &&
        result.published === false &&
        result.conversion_preview &&
        typeof result.conversion_preview === 'object'
      )
        return {
          title: 'Character Card preview',
          summary: result.profile_preview?.name || 'Source inspected',
          detail:
            ['imported', 'transformed', 'preserved_only', 'unsupported', 'omitted']
              .filter((category) => Array.isArray(result.conversion_preview[category]))
              .map((category) => `${category.replaceAll('_', ' ')}: ${result.conversion_preview[category].length}`)
              .join(' · ') + '. Review the conversion before importing.',
        };
      if (
        ['check_participant_draft', 'check_participant_draft_file'].includes(toolName) &&
        result.status === 'valid_draft' &&
        result.published === false
      )
        return {
          title: 'Character draft checked',
          summary: 'Draft is valid for the selected Ruleset',
          detail: 'The computed starting values are ready for publication.',
        };
      if (
        ['publish_participant_artifact', 'publish_participant_artifact_file'].includes(toolName) &&
        result.status === 'published' &&
        ['companion', 'player_character'].includes(result.kind)
      )
        return {
          title: result.kind === 'companion' ? 'Companion saved' : 'Player Character saved',
          summary: result.title || result.name || 'Reusable character saved',
          detail:
            result.campaign_ready === false
              ? 'Saved source needs adaptation before campaign use.'
              : 'Available for selection in campaign setup.',
        };
      if (toolName === 'check_campaign_setting_draft' && result.status === 'valid_draft')
        return {
          title: 'Setting draft checked',
          summary: result.title || 'Draft is valid',
          detail: 'Ready to publish as a reusable Setting.',
        };
      if (toolName === 'publish_campaign_setting')
        return {
          title: 'Setting saved',
          summary: result.title || 'Reusable Setting saved',
          detail: 'Available for selection in campaign setup.',
        };
    }
    // File and package summaries must not turn a rejected operation into a success claim.
    if (
      (result.success === false || result.status === 'rejected') &&
      ['read_file', 'write_file', 'search_files', 'publish_ruleset_candidate'].includes(toolName)
    ) {
      return {
        feedback: true,
        summary: 'Builder could not use this request. Check it and try again.',
      };
    }
    if (toolName === 'publish_ruleset_candidate') {
      return {
        title: 'Ruleset package ready',
        summary: 'Ruleset candidate validated',
        detail: 'The package is available for selection. It was not activated automatically.',
      };
    }
    if (toolName === 'write_file') {
      return {
        title: 'File saved',
        summary: result.path || 'Builder workspace updated',
        detail: 'The file remains available in this Builder chat workspace.',
      };
    }
    if (toolName === 'read_file') {
      return {
        title: 'File reviewed',
        summary: result.path || 'Builder source read',
        detail: 'Source text is omitted from ordinary chat history for privacy.',
      };
    }
    if (toolName === 'search_files') {
      return {
        title: 'Files searched',
        summary: 'Builder workspace search completed',
        detail: 'Matched source text is omitted from ordinary chat history for privacy.',
      };
    }
    if (
      toolName === 'attached_local_sources' &&
      result.status === 'ingested' &&
      Number.isInteger(result.source_count) &&
      result.source_count > 0
    ) {
      return {
        title: 'Sources attached',
        summary: `${result.source_count} local source${result.source_count === 1 ? '' : 's'} attached`,
        detail: 'Available to the Builder in this chat.',
      };
    }
    const status = String(result.status || (content && content.status) || '');
    const failed = ['failed', 'error'].includes(status);
    const rejected = status === 'rejected' || (!failed && result.success === false);
    if (
      result.success === false &&
      result.code === 'not_executed' &&
      ['required_reference_unavailable', 'repeated_reference_failure'].includes(result.reason)
    ) {
      return {
        feedback: true,
        summary: 'This action did not run because a selected source could not be read. Saved work is kept.',
      };
    }
    if (
      rejected &&
      [
        'check_participant_draft',
        'publish_participant_artifact',
        'check_participant_draft_file',
        'publish_participant_artifact_file',
        'check_character_profile_draft',
        'publish_character_profile',
      ].includes(toolName)
    ) {
      return { feedback: true, summary: participantRejectionDetail(result) };
    }
    if (
      result.success === false &&
      ['inspect_builder_references', 'copy_builder_reference'].includes(toolName) &&
      ['reference_unavailable', 'reference_copy_unavailable'].includes(result.code)
    ) {
      return {
        feedback: true,
        summary:
          result.reason === 'package_file_oversized'
            ? 'The selected source file exceeds Builder’s supported size. Saved work is kept. Check the selected content before continuing.'
            : `Builder could not ${toolName === 'copy_builder_reference' ? 'copy' : 'read'} a selected reference. Saved work is kept. Check the selected source${toolName === 'copy_builder_reference' ? ' and draft workspace' : ''} before continuing.`,
      };
    }
    // A draft that fails its check is work in progress the Builder goes on to correct, not a refused action.
    if (
      rejected &&
      ['check_ruleset_draft', 'check_campaign_setting_draft', 'check_campaign_plan_draft'].includes(toolName)
    ) {
      return {
        feedback: true,
        summary: 'The draft hasn’t passed its check yet. Builder can correct it. Saved work is kept.',
      };
    }
    if (failed || rejected) {
      return {
        feedback: true,
        summary: failed
          ? 'Sylvia could not complete this action. Try again.'
          : 'This action was rejected. It is unavailable with these choices. Check them and try again.',
      };
    }
    // A persisted status is not a player-facing outcome. The declared Ruleset card,
    // pending choice and narration have their own renderers; keep this receipt silent.
    return null;
  }
  /**
   * @param {unknown} value
   * @returns {number | null}
   */
  function finiteProjectedNumber(value) {
    return typeof value === 'number' && Number.isFinite(value) ? value : null;
  }
  // Render a committed player-safe d20 result without reinterpreting the Ruleset outcome.

  // Display saved Ruleset fields without reading current entities or calculating an outcome.
  // Show only the recorded equation; the renderer never rolls, sums modifiers or judges success.
  /** @param {ToolContent | null | undefined} content */
  function recordedCheckPresentation(content) {
    const parameters =
      content && content.parameters && typeof content.parameters === 'object' ? content.parameters : {};
    const result = content && content.result && typeof content.result === 'object' ? content.result : {};
    const context = result.context && typeof result.context === 'object' ? result.context : {};
    const dice = context._d20_test && typeof context._d20_test === 'object' ? context._d20_test : {};
    const rawSkill = typeof parameters.skill === 'string' ? parameters.skill : '';
    const displayName = (/** @type {string} */ value) =>
      value.replaceAll('_', ' ').replace(/\b\w/g, (letter) => letter.toUpperCase());
    const skill = displayName(rawSkill);
    const ability = typeof parameters.ability === 'string' ? displayName(parameters.ability) : '';
    const actorData =
      context.actor && typeof context.actor === 'object' && context.actor.data && typeof context.actor.data === 'object'
        ? context.actor.data
        : {};
    const actor = typeof actorData.name === 'string' ? actorData.name.trim() : '';
    const rawOutcome = String(context._outcome || '').toLowerCase();
    const rejected =
      result.status === 'rejected' || result.success === false || (content && content.status === 'rejected');
    const checkResolved = !rejected && ['success', 'failure'].includes(rawOutcome);
    const outcome = !checkResolved ? 'Check not resolved' : rawOutcome === 'success' ? 'Success' : 'Failure';
    const adjustedTotal = finiteProjectedNumber(context._adjusted_total);
    const dieTotal = finiteProjectedNumber(dice.total);
    const dc = finiteProjectedNumber(parameters.target_number);
    const results = Array.isArray(dice.results)
      ? dice.results.map(finiteProjectedNumber).filter((/** @type {number | null} */ value) => value !== null)
      : [];
    const modifier = finiteProjectedNumber(dice.modifier);
    const guidance = finiteProjectedNumber(context._guidance_bonus);
    const lasting = finiteProjectedNumber(context._lasting_d20_modifier);
    const exhaustion = finiteProjectedNumber(context._exhaustion_penalty);
    const advantage = context._effective_advantage === true;
    const disadvantage = context._effective_disadvantage === true;
    const selection =
      advantage && disadvantage
        ? 'Advantage and disadvantage cancel'
        : advantage
          ? 'Advantage'
          : disadvantage
            ? 'Disadvantage'
            : 'Normal';
    const row = (/** @type {unknown} */ label, /** @type {unknown} */ value, emphasis = false) => ({
      label,
      value,
      emphasis,
    });
    const summary = [row('Outcome', outcome, true)];
    if (actor) summary.push(row('Actor', actor));
    if (ability) summary.push(row('Ability', ability));
    if (checkResolved && dieTotal !== null) summary.push(row('Roll', dieTotal));
    if (checkResolved && adjustedTotal !== null) summary.push(row('Total', adjustedTotal, true));
    if (dc !== null) summary.push(row('DC', dc));
    const details = [];
    if (checkResolved) {
      if (results.length) details.push(row('D20 results', results));
      details.push(row('Roll mode', selection));
      for (const [label, value] of [
        ['Modifier', modifier],
        ['Guidance', guidance],
        ['Ongoing effects', lasting],
        ['Exhaustion penalty', exhaustion],
      ]) {
        if (value !== null && value !== 0) details.push(row(label, value));
      }
      if (dieTotal === null)
        details.push(
          row(
            'Resolution',
            rawOutcome === 'failure' && String(context._automatic_failure_reason || 'none') !== 'none'
              ? 'Automatic failure'
              : 'No selected die was recorded',
          ),
        );
    }
    const title =
      parameters.kind === 'attack_roll'
        ? 'Attack roll'
        : parameters.kind === 'saving_throw'
          ? 'Saving throw'
          : `${skill || ability || 'D20'} check`;
    return { version: 1, footprint: 'compact', title, summary, details, details_label: 'Calculation', actions: [] };
  }
  /**
   * @param {ToolContent | null | undefined} content
   * @param {string} key  the card's chronology attributes
   */
  function toolResultMarkup(content, key) {
    if (content?.kind === 'working_context_checkpoint') {
      return applicationResultMarkup(
        {
          title: 'Context compacted',
          summary: 'The saved conversation is kept.',
          detail: 'Sylvia will continue with a shorter working context.',
        },
        key,
      );
    }
    if (content?.kind === 'context_compaction_requested') return '';
    if (content?.kind === 'context_compaction_terminal') {
      return content.status === 'completed'
        ? ''
        : applicationResultMarkup(
            {
              title: 'Compaction interrupted',
              summary: 'Saved conversation and the previous continuation note were kept.',
            },
            key,
          );
    }
    const savedCard = content && content.result && content.result.result_card;
    const cardMarkup = rulesetCardMarkup(
      savedCard,
      key,
      content && content.action_id,
      content && content.result_card_action_availability,
      content && content.result_card_action_reasons,
    );
    if (cardMarkup !== null) return cardMarkup;
    if (
      ['d20_test', 'unbound_d20_test'].includes(String((content && content.tool_name) || '')) &&
      !Object.hasOwn((content && content.result) || {}, 'result_card')
    ) {
      return rulesetCardMarkup(recordedCheckPresentation(content), key);
    }
    const presentation = toolPresentation(content || {});
    if (presentation) return applicationResultMarkup(presentation, key);
    if (savedCard !== undefined && savedCard !== null)
      return applicationResultMarkup({ feedback: true, summary: 'The saved Ruleset result cannot be displayed.' }, key);
    return '';
  }
  /**
   * @param {ResultPresentation | null} presentation
   * @param {string} key
   */
  function applicationResultMarkup(presentation, key) {
    if (!presentation) return '';
    if (presentation.feedback) {
      return `<div class="inline-feedback" role="status"${key}>` + `${escapeHtml(presentation.summary || '')}</div>`;
    }
    const actions = Array.isArray(presentation.actions) ? presentation.actions : [];
    const actionMarkup = actions.length
      ? `<div class="result-actions">` +
        actions
          .map((action) => {
            const label =
              action === 'preview_campaign_plan'
                ? 'Preview'
                : action === 'configure_campaign'
                  ? 'Configure Campaign'
                  : 'Use for Campaign';
            const setup = ['configure_campaign', 'use_campaign_plan'].includes(action)
              ? ` data-campaign-plan-id="${escapeHtml(presentation.campaignPlanId || '')}"` +
                ` data-campaign-setup-id="${escapeHtml(presentation.setupId || '')}"`
              : '';
            return (
              `<button type="button" class="btn btn-secondary btn-sm" ` +
              `data-builder-result-action="${escapeHtml(action)}"${setup}>${label}</button>`
            );
          })
          .join('') +
        `</div>`
      : '';
    const preview = presentation.preview
      ? `<div class="campaign-plan-preview" hidden>${escapeHtml(presentation.preview)}</div>`
      : '';
    const testDetails = presentation.testDetails
      ? `<details class="result-card-details"><summary>Test details</summary>` +
        `<pre>${escapeHtml(presentation.testDetails)}</pre></details>`
      : '';
    return rulesetCardMarkup(
      {
        version: 1,
        footprint: actions.length || presentation.testDetails ? 'compact' : 'inline',
        title: presentation.title,
        summary: [presentation.summary, presentation.detail]
          .filter(Boolean)
          .map((value) => ({ value, emphasis: false })),
        details: [],
        actions: [],
      },
      key,
      null,
      null,
      null,
      actionMarkup + preview + testDetails,
    );
  }
  /** @param {any} container  the chronology, whose result cards this file rendered */
  function wireBuilderResultActions(container) {
    container
      .querySelectorAll('[data-builder-result-action="preview_campaign_plan"]')
      .forEach((/** @type {HTMLButtonElement} */ button) =>
        replaceClickHandler(button, () => {
          const preview = /** @type {Element} */ (button.closest('.result-card')).querySelector(
            '.campaign-plan-preview',
          );
          if (!preview) return;
          preview.hidden = !preview.hidden;
          button.textContent = preview.hidden ? 'Preview' : 'Hide preview';
        }),
      );
    for (const action of ['configure_campaign', 'use_campaign_plan']) {
      container
        .querySelectorAll(`[data-builder-result-action="${action}"]`)
        .forEach((/** @type {HTMLButtonElement} */ button) =>
          replaceClickHandler(button, async () => {
            const planId = button.dataset.campaignPlanId;
            if (button.disabled) return;
            if (!planId) {
              if (action === 'use_campaign_plan') await finalizeSelectedConstruction();
              return;
            }
            button.disabled = true;
            try {
              if (!state.activeCampaignId || state.constructionDraftId !== state.activeCampaignId) {
                const draft = await startCampaignBuilder();
                if (!draft) return;
              }
              await showConstructionPanel(planId);
            } finally {
              button.disabled = false;
            }
          }),
        );
    }
  }
  /** @param {ToolContent} content */
  function packageActivityLabel(content) {
    const result = content.result || {};
    const label = result.activity_label;
    if (
      result.status !== 'committed' ||
      result.success === false ||
      result.result_card != null ||
      ['rejected', 'error', 'failed', 'pending'].includes(content.status)
    )
      return null;
    return typeof label === 'string' && label.trim() && label.length <= 80 ? label : null;
  }
  /** @param {JsonRecord | null | undefined} equation */
  function resultEquationMarkup(equation) {
    if (!equation) return '';
    const { die_sides: sides, roll, modifier, total } = equation;
    /** @type {Record<number, string>} */
    const shapes = {
      4: '<polygon points="24,3 45,43 3,43"/>',
      6: '<rect x="5" y="5" width="38" height="38" rx="5"/>',
      8: '<polygon points="24,2 45,24 24,46 3,24"/>',
      10: '<polygon points="24,2 44,17 37,40 11,40 4,17"/>',
      12: '<polygon points="14,3 34,3 46,19 39,40 24,46 9,40 2,19"/>',
      20:
        '<polygon points="24,2 44,12 44,35 24,46 4,35 4,12"/>' +
        '<path class="result-die-facets" d="M24 2L24 9L4 12L8 35L24 46L40 35L44 12L24 9L8 35L40 35L24 9M4 35L8 35M40 35L44 35"/>',
    };
    const signed = modifier >= 0 ? `+${modifier}` : String(modifier);
    const die = (/** @type {unknown} */ face) => {
      const label = `D${sides} roll: ${face}`;
      return (
        `<svg class="result-die" viewBox="0 0 48 48" role="img" aria-label="${escapeHtml(label)}">` +
        `<title>${escapeHtml(label)}</title><g class="result-die-shape">` +
        `${shapes[sides] || '<circle cx="24" cy="24" r="21"/>'}</g>` +
        `<text x="24" y="30">${escapeHtml(String(face))}</text></svg>`
      );
    };
    const pool = Array.isArray(equation.rolls);
    const dice = pool ? `<div class="result-dice-pool">${equation.rolls.map(die).join('')}</div>` : die(roll);
    const rollLabel = pool ? `${equation.rolls.length}d${sides} · Rolled ${roll}` : `D${sides} roll`;
    return (
      `<div class="result-equation"><div class="result-roll">` +
      `${dice}<div class="result-equation-label">${escapeHtml(rollLabel)}</div></div>` +
      `<div class="result-equation-math">` +
      `<div class="result-modifier">${escapeHtml(signed)}<div class="result-equation-label">Modifiers</div></div>` +
      `<div class="result-equals" aria-hidden="true">=</div>` +
      `<div class="result-total">${escapeHtml(String(total))}<div class="result-equation-label">Total</div></div></div></div>`
    );
  }
  /**
   * Validate a saved Ruleset card and render it, or return null when it does not validate.
   * @param {JsonRecord | null | undefined} card  unvalidated until the checks below
   * @param {string} key
   * @param {string | null} [sourceActionId]
   * @param {unknown[] | null} [actionAvailability]
   * @param {unknown[] | null} [actionReasons]
   * @param {string} [extraMarkup]
   */
  function rulesetCardMarkup(
    card,
    key,
    sourceActionId = null,
    actionAvailability = null,
    actionReasons = null,
    extraMarkup = '',
  ) {
    const scalar = (/** @type {unknown} */ value) =>
      value === null ||
      typeof value === 'string' ||
      typeof value === 'boolean' ||
      (typeof value === 'number' && Number.isFinite(value));
    const equationValid = (/** @type {JsonRecord | null | undefined} */ equation) =>
      equation &&
      Number.isInteger(equation.die_sides) &&
      equation.die_sides >= 2 &&
      equation.die_sides <= 1000 &&
      ['roll', 'modifier', 'total'].every(
        (field) => typeof equation[field] === 'number' && Number.isFinite(equation[field]),
      ) &&
      (equation.rolls === undefined ||
        (Array.isArray(equation.rolls) &&
          equation.rolls.length >= 1 &&
          equation.rolls.length <= 64 &&
          equation.rolls.every(
            (/** @type {number} */ face) => Number.isInteger(face) && face >= 1 && face <= equation.die_sides,
          )));
    const rowsValid = (/** @type {unknown} */ rows) =>
      Array.isArray(rows) &&
      rows.every(
        (row) =>
          row &&
          typeof row === 'object' &&
          Object.hasOwn(row, 'value') &&
          (row.label === undefined || typeof row.label === 'string') &&
          typeof row.emphasis === 'boolean' &&
          (row.equation === undefined || equationValid(row.equation)) &&
          (scalar(row.value) || (Array.isArray(row.value) && row.value.every(scalar))),
      );
    if (
      !card ||
      card.version !== 1 ||
      (card.title !== undefined && typeof card.title !== 'string') ||
      (card.footprint !== undefined && !['inline', 'compact'].includes(card.footprint)) ||
      (card.details_label !== undefined && typeof card.details_label !== 'string') ||
      (card.subtitle !== undefined && typeof card.subtitle !== 'string') ||
      (card.equation !== undefined && !equationValid(card.equation)) ||
      (card.equations !== undefined &&
        (!rowsValid(card.equations) ||
          card.equations.length > 16 ||
          card.equations.some((/** @type {ToolContent} */ row) => !row.equation))) ||
      !rowsValid(card.summary) ||
      !rowsValid(card.details) ||
      !Array.isArray(card.actions) ||
      !card.actions.every(
        (action) =>
          action &&
          typeof action.label === 'string' &&
          typeof action.tool === 'string' &&
          action.parameters &&
          typeof action.parameters === 'object' &&
          !Array.isArray(action.parameters),
      )
    )
      return null;
    const valueText = (/** @type {unknown} */ value) =>
      value === null ? '—' : String(typeof value === 'number' ? presentNumber(value) : value);
    const equationRowKey = (/** @type {JsonRecord} */ row) =>
      JSON.stringify([
        row.label,
        row.value,
        row.equation.die_sides,
        row.equation.roll,
        row.equation.modifier,
        row.equation.total,
        row.equation.rolls || null,
      ]);
    // Suppress one featured copy per detail occurrence; equal independent rolls remain visible.
    const promotedEquations = new Map();
    [...card.summary, ...(card.equations || [])]
      .filter((row) => row.equation)
      .forEach((row) => {
        const identity = equationRowKey(row);
        promotedEquations.set(identity, (promotedEquations.get(identity) || 0) + 1);
      });
    const rowsMarkup = (
      /** @type {JsonRecord[]} */ rows,
      /** @type {Map<string, number> | null} */ textOnlyEquations = null,
    ) =>
      rows
        .map((row) => {
          const value = Array.isArray(row.value) ? row.value.map(valueText).join(', ') : valueText(row.value);
          const label = row.label === 'Actor' ? 'Character' : row.label;
          const valueIncludesLabel =
            label &&
            typeof row.value === 'string' &&
            row.value
              .trimStart()
              .toLowerCase()
              .startsWith(label.toLowerCase() + ' ');
          const labelMarkup =
            label === undefined || valueIncludesLabel
              ? ''
              : `<span class="result-card-label">${escapeHtml(label)}</span>`;
          const identity = row.equation && textOnlyEquations ? equationRowKey(row) : null;
          const remaining =
            identity === null ? 0 : /** @type {Map<string, number>} */ (textOnlyEquations).get(identity) || 0;
          if (remaining)
            /** @type {Map<string, number>} */ (textOnlyEquations).set(/** @type {string} */ (identity), remaining - 1);
          if (row.equation && !remaining) {
            return (
              `<div class="result-card-roll-row${row.emphasis ? ' result-card-emphasis' : ''}">` +
              `<div class="result-card-roll-heading">` +
              labelMarkup +
              `<span class="result-card-value">${escapeHtml(value)}</span></div>` +
              `${resultEquationMarkup(row.equation)}</div>`
            );
          }
          return (
            `<div class="result-card-row${row.emphasis ? ' result-card-emphasis' : ''}">` +
            labelMarkup +
            `<span class="result-card-value">${escapeHtml(value)}</span></div>`
          );
        })
        .join('');
    const details = card.details.length
      ? `<details class="result-card-details"><summary>${escapeHtml(card.details_label || 'Details')}</summary>` +
        `${rowsMarkup(card.details, promotedEquations)}</details>`
      : '';
    const authoritativeActions =
      typeof sourceActionId === 'string' &&
      sourceActionId.length > 0 &&
      Array.isArray(actionAvailability) &&
      actionAvailability.length === card.actions.length;
    const actions = card.actions.length
      ? `<div class="result-actions">` +
        card.actions
          .map((action, index) => {
            const available =
              authoritativeActions &&
              actionAvailability[index] === true &&
              !selectedSessionIsWorking() &&
              !campaignDisplayPending();
            const reason = campaignDisplayPending()
              ? 'Game state is still loading'
              : selectedSessionIsWorking()
                ? 'Sylvia is responding'
                : typeof actionReasons?.[index] === 'string'
                  ? actionReasons[index]
                  : 'This action is unavailable.';
            return (
              `<button type="button" class="btn btn-secondary btn-sm" ` +
              `data-result-card-source-action-id="${escapeHtml(sourceActionId || '')}" ` +
              `data-result-card-button-index="${index}" ` +
              `${available ? '' : `disabled title="${escapeHtml(reason)}" aria-description="${escapeHtml(reason)}"`}>` +
              `${escapeHtml(action.label)}</button>`
            );
          })
          .join('') +
        `</div>`
      : '';
    return (
      `<div class="story-card result-card result-card-${card.footprint || 'compact'}"${key}>` +
      `<div class="result-card-top"><div>` +
      (card.title ? `<div class="story-header">${escapeHtml(card.title)}</div>` : '') +
      (card.subtitle ? `<div class="result-card-subtitle">${escapeHtml(card.subtitle)}</div>` : '') +
      `</div>${resultEquationMarkup(card.equation)}</div>` +
      `${rowsMarkup(card.summary)}${rowsMarkup(card.equations || [])}${details}${actions}${extraMarkup}</div>`
    );
  }
  // Execute saved card requests through current owner admission, never through DOM tool arguments.
  /** @param {any} container  the chronology, whose result cards this file rendered */
  function wireResultCardActions(container) {
    container.querySelectorAll('[data-result-card-button-index]').forEach((/** @type {HTMLButtonElement} */ button) => {
      replaceClickHandler(button, async () => {
        const sourceActionId = button.dataset.resultCardSourceActionId;
        const buttonIndex = Number(button.dataset.resultCardButtonIndex);
        const activity = selectedActivity();
        const campaignId = state.activeCampaignId;
        const sessionId = state.activeSessionId;
        if (
          button.disabled ||
          !sourceActionId ||
          !Number.isSafeInteger(buttonIndex) ||
          buttonIndex < 0 ||
          !campaignId ||
          !sessionId ||
          selectedSessionIsWorking() ||
          campaignDisplayPending() ||
          !state.bridge?.snapshot ||
          !state.bridge.preview_player_action ||
          !state.bridge.execute_player_action
        )
          return;
        button.disabled = true;
        try {
          if (sequenceModeActive()) {
            await appendQueuedAction({
              operation_id: `result-card-${crypto.randomUUID()}`,
              source: { kind: 'result_card', action_id: sourceActionId, button_index: buttonIndex },
              selection: null,
            });
            return;
          }
          const actionSnapshot = await state.bridge.snapshot(campaignId);
          if (!selectedActivityMatches(activity) || selectedSessionIsWorking()) return;
          state.activeSnapshot = actionSnapshot;
          const command = {
            campaign_id: campaignId,
            session_id: sessionId,
            operation_id: `result-card-${crypto.randomUUID()}`,
            expected_revision: actionSnapshot.revision,
            source: {
              kind: 'result_card',
              action_id: sourceActionId,
              button_index: buttonIndex,
            },
            selection: null,
          };
          const proposal = await state.bridge.preview_player_action(command);
          if (!selectedActivityMatches(activity) || !(await confirmPlayerAction(proposal))) return;
          if (!selectedActivityMatches(activity) || selectedSessionIsWorking()) return;
          await state.bridge.execute_player_action({
            ...command,
            confirmation: proposal.confirmation,
          });
          selectedStatus(activity, 'Action completed');
          if (selectedActivityMatches(activity)) {
            try {
              await refreshSelectedCampaign();
            } catch {
              selectedStatus(activity, 'Action saved; refresh the campaign display');
            }
          }
          await respondToPlayerAction(campaignId, sessionId, command.operation_id);
        } catch (error) {
          selectedStatus(activity, friendlyCommandError('Action could not be completed', error));
        } finally {
          button.disabled = false;
          if (selectedActivityMatches(activity)) await renderPlayerProjection(campaignId, sessionId);
        }
      });
    });
  }

  const WRENCH_MARK =
    '<svg class="labelled-entry-mark" viewBox="0 0 16 16" aria-hidden="true" focusable="false">' +
    '<path fill="currentColor" d="M11 1a4 4 0 0 0-3.9 4.9L1.6 11.4a1.4 1.4 0 0 0 2 2l5.5-5.5A4 4 0 0 0 ' +
    '15 4l-2.2 2.2-2-.6-.6-2L12.4 1.4A4 4 0 0 0 11 1z"/></svg>';

  /**
   * A labelled entry in the chat: a GM admin override (applied or refused), a Builder repair, or a
   * campaign restored from the backup made before a Builder repair.
   * The words come from the saved entry, so the card says only what the change did.
   * @param {JsonRecord} content
   * @param {string} key
   */
  function labelledEntryMarkup(content, key) {
    if (content?.label === 'builder_repair') {
      return (
        `<div class="story-card labelled-entry builder-repair" role="note"${key}>` +
        `<div class="labelled-entry-header">${WRENCH_MARK}<span>Repaired with Builder</span></div>` +
        `<div class="labelled-entry-reason">${escapeHtml(content.summary || '')}</div></div>`
      );
    }
    if (content?.label === 'repair_restored') {
      return (
        `<div class="story-card labelled-entry builder-repair" role="note"${key}>` +
        `<div class="labelled-entry-header">${WRENCH_MARK}` +
        `<span>Restored from the backup made before a Builder repair</span></div></div>`
      );
    }
    if (content?.label !== 'admin_override') return '';
    const kind = content.reason_kind === 'player_request' ? 'Player request' : 'Correction';
    const refused = content.outcome === 'refused';
    const title = refused ? 'GM admin override refused · nothing changed' : 'GM admin override';
    const changes = Array.isArray(content.changes) ? content.changes : [];
    const lines = refused
      ? `<div class="labelled-entry-detail">${escapeHtml(content.refusal || '')}</div>`
      : `<ul class="labelled-entry-changes">` +
        changes.map((change) => `<li>${escapeHtml(change?.text || '')}</li>`).join('') +
        `</ul>`;
    return (
      `<div class="story-card labelled-entry admin-override${refused ? ' refused' : ''}" role="note"${key}>` +
      `<div class="labelled-entry-header">${WRENCH_MARK}<span>${title}</span></div>` +
      `<div class="labelled-entry-reason"><span class="labelled-entry-kind">${kind}:</span> ` +
      `${escapeHtml(content.reason || '')}</div>` +
      lines +
      `</div>`
    );
  }

  // ---- Public API ----
  window.SylviaResultCards = {
    applicationResultMarkup,
    labelledEntryMarkup,
    packageActivityLabel,
    rulesetCardMarkup,
    toolResultMarkup,
    wireBuilderResultActions,
    wireResultCardActions,
  };
})();
