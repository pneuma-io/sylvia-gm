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

  // A character's checks and saves, by what they check: a draft or file, or a character profile.
  const CHARACTER_CHECKS = [
    [
      'check_participant_draft',
      'check_participant_draft_file',
      'publish_participant_artifact',
      'publish_participant_artifact_file',
    ],
    ['check_character_profile_draft', 'publish_character_profile'],
  ];
  /**
   * Whether a saved character check refused the draft (-1), passed it (1), or neither (0), and
   * which kind of check it was.
   * @param {ToolContent | null | undefined} content
   * @returns {{ kind: number, outcome: number }}
   */
  function characterCheckOutcome(content) {
    const toolName = String((content && content.tool_name) || '');
    const kind = CHARACTER_CHECKS.findIndex((tools) => tools.includes(toolName));
    const result = content && content.result && typeof content.result === 'object' ? content.result : content || {};
    if (kind < 0) return { kind, outcome: 0 };
    const status = String(result.status || (content && content.status) || '');
    const failed = ['failed', 'error'].includes(status);
    if (status === 'rejected' || (!failed && result.success === false)) return { kind, outcome: -1 };
    const passed =
      kind === 0 ? ['valid_draft', 'published'].includes(status) : result.valid === true || result.published === true;
    return { kind, outcome: passed ? 1 : 0 };
  }
  /**
   * The character draft a check names: the character's name (inside an inline draft, or as the
   * owner reads it from a checked file) and the draft's file in the Builder workspace.
   * @param {ToolContent | null | undefined} content
   * @returns {{ name: string, path: string }}
   */
  function checkedDraft(content) {
    let args = content && content.arguments;
    if (typeof args === 'string') {
      try {
        args = JSON.parse(args);
      } catch {
        args = null;
      }
    }
    const result = content && content.result && typeof content.result === 'object' ? content.result : {};
    const first = (/** @type {unknown[]} */ values) =>
      String(values.find((value) => typeof value === 'string' && value.trim()) || '').trim();
    const participant = args && args.participant && typeof args.participant === 'object' ? args.participant : {};
    return {
      name: first([participant.name, result.character_name]).toLowerCase(),
      path: first([args && args.path, result.draft_path])
        .replace(/\\/g, '/')
        .replace(/^(\.\/)+/, ''),
    };
  }
  /**
   * The places of refused character checks that a later check of the same kind passed for the same
   * draft: the Builder has fixed what they asked for, so the chat hides them. A Builder chat makes
   * several characters, so the draft is matched by its character's name when both checks name one,
   * by its file otherwise; a refusal that names neither stays.
   * @param {Array<ToolContent | null | undefined>} contents
   * @returns {Set<number>}
   */
  function supersededCheckFailures(contents) {
    /** @type {Set<number>} */
    const superseded = new Set();
    /** @type {Array<{ index: number, kind: number, name: string, path: string }>} */
    let open = [];
    const same = (/** @type {{ name: string, path: string }} */ a, /** @type {{ name: string, path: string }} */ b) =>
      a.name && b.name ? a.name === b.name : Boolean(a.path && b.path && a.path === b.path);
    contents.forEach((content, index) => {
      const { kind, outcome } = characterCheckOutcome(content);
      if (!outcome) return;
      const draft = checkedDraft(content);
      if (outcome < 0) {
        if (draft.name || draft.path) open.push({ index, kind, ...draft });
        return;
      }
      open = open.filter((refusal) => {
        const fixed = refusal.kind === kind && same(refusal, draft);
        if (fixed) superseded.add(refusal.index);
        return !fixed;
      });
    });
    return superseded;
  }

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
          detail: 'Its starting numbers are worked out, and it is ready to save.',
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
  const UNREADABLE_CARD = 'The saved Ruleset result cannot be displayed.';
  const PART_NOT_WORKED_OUT = 'Part of this rule couldn’t be worked out. The action went ahead.';
  /**
   * Whether an action went ahead with part of its rule left out.
   * @param {ToolContent | null | undefined} content
   */
  const partNotWorkedOut = (content) => Boolean(content?.result?.part_not_worked_out);
  /**
   * @param {ToolContent | null | undefined} content
   * @param {string} key  the card's chronology attributes
   */
  function toolResultMarkup(content, key) {
    const aside = questionsSetAsideMarkup(content?.result, key);
    // An action that did not happen has no result of its own to show.
    if (content?.result?.set_aside?.action === 'dropped') return aside;
    const result = content?.result;
    return (
      aside +
      finishedStepsMarkup(result?.resolved_first, key) +
      actionResultMarkup(content, key) +
      finishedStepsMarkup(result?.resolved_after, key) +
      stepsLeftOpenMarkup(result?.left_open, key)
    );
  }
  /**
   * The steps the rules finished by themselves around an action, such as an attack still waiting when
   * its turn ended: each one's own card, as the rules wrote it. A step without a card shows nothing,
   * since its rules had nothing to tell the player. Buttons are left out: a pressed button is looked up on the
   * action's own card.
   * @param {unknown} steps
   * @param {string} key
   */
  function finishedStepsMarkup(steps, key) {
    return (Array.isArray(steps) ? steps : [])
      .map((/** @type {JsonRecord} */ step) => step?.result_card)
      .filter((card) => card !== null && card !== undefined)
      .map(
        (card) =>
          rulesetCardMarkup({ ...card, actions: [] }, key) ??
          applicationResultMarkup({ feedback: true, summary: UNREADABLE_CARD }, key),
      )
      .join('');
  }
  /**
   * The steps an action began that wait for the player's choice. What they are is the Game Master's to say.
   * One the rules refused is not told at all: it may be a creature's that the player can't see.
   * @param {unknown} steps
   * @param {string} key
   */
  function stepsLeftOpenMarkup(steps, key) {
    const count = waitingForChoice(steps).length;
    if (!count) return '';
    const summary =
      count === 1
        ? 'Something that began here is still to be finished.'
        : `${count} things that began here are still to be finished.`;
    return applicationResultMarkup({ feedback: true, summary }, key);
  }
  /**
   * The steps left open that wait for the player's choice.
   * @param {unknown} steps
   */
  const waitingForChoice = (steps) =>
    (Array.isArray(steps) ? steps : []).filter((/** @type {JsonRecord} */ step) => step?.waits_for_choice === true);
  /**
   * Whether a saved result has something of its own to show in the Story: a card, a step the rules
   * finished around it, or one that waits for the player's choice.
   * @param {JsonRecord | null | undefined} result
   */
  const showsResult = (result) => result?.result_card != null || showsSteps(result);
  /** @param {JsonRecord | null | undefined} result */
  const showsSteps = (result) =>
    [result?.resolved_first, result?.resolved_after].some(
      (steps) => Array.isArray(steps) && steps.some((/** @type {JsonRecord} */ step) => step?.result_card != null),
    ) || waitingForChoice(result?.left_open).length > 0;
  /**
   * The Story's own entry for each question of an action the player set aside, never worded as an
   * answer. The saved result keeps the question, what became of the action and any dice that no
   * longer count.
   * @param {JsonRecord | null | undefined} result
   * @param {string} key
   */
  function questionsSetAsideMarkup(result, key) {
    const last = result?.set_aside;
    // Nothing of a dropped action happened, so what its earlier questions led to is not told.
    if (last?.action === 'dropped') return questionSetAsideMarkup(last, key);
    const answers = Array.isArray(result?.mechanics_choice_answers) ? result.mechanics_choice_answers : [];
    const entries = answers
      .filter((/** @type {JsonRecord} */ answer) => answer?.set_aside === true)
      .map((/** @type {JsonRecord} */ answer) => ({ question: answer.request, went_on_with: answer.option_id }));
    if (last && typeof last === 'object') entries.push({ ...last, went_on_with: last.question?.decline });
    return entries.map((/** @type {JsonRecord} */ entry) => questionSetAsideMarkup(entry, key)).join('');
  }
  /**
   * @param {JsonRecord} entry
   * @param {string} key
   */
  function questionSetAsideMarkup(entry, key) {
    const options = Array.isArray(entry.question?.options) ? entry.question.options : [];
    const chosen = options.find((/** @type {JsonRecord} */ option) => option?.option_id === entry.went_on_with);
    const dice = (Array.isArray(entry.dice) ? entry.dice : [])
      .map((/** @type {JsonRecord} */ die) => `d${die?.sides}: ${die?.value}`)
      .join(', ');
    const lines = entry.went_on_with
      ? [`The action went on without this offer${chosen?.label ? `, as with “${chosen.label}”` : ''}.`]
      : ['The action that asked did not happen, and nothing was spent.'];
    if (entry.decline_refused) lines.push(`The rules would not go on without it: ${entry.decline_refused}.`);
    if (dice) lines.push(`Rolled, and no longer counts: ${dice}.`);
    return (
      `<div class="story-card labelled-entry question-set-aside" role="note"${key}>` +
      `<div class="labelled-entry-header"><span>Question set aside</span></div>` +
      `<div class="labelled-entry-reason">${escapeHtml(entry.question?.prompt || '')}</div>` +
      lines.map((line) => `<div class="labelled-entry-detail">${escapeHtml(line)}</div>`).join('') +
      `</div>`
    );
  }
  /**
   * @param {ToolContent | null | undefined} content
   * @param {string} key
   */
  function actionResultMarkup(content, key) {
    // Context upkeep is Sylvia's housekeeping, not part of the story: nothing to show.
    if (
      content?.kind === 'working_context_checkpoint' ||
      content?.kind === 'context_compaction_requested' ||
      content?.kind === 'context_compaction_terminal'
    )
      return '';
    const savedCard = content && content.result && content.result.result_card;
    const cardMarkup = rulesetCardMarkup(
      savedCard,
      key,
      content && content.action_id,
      content && content.result_card_action_availability,
      content && content.result_card_action_reasons,
      partNotWorkedOut(content) ? `<p class="result-card-note">${PART_NOT_WORKED_OUT}</p>` : '',
    );
    if (cardMarkup !== null) return cardMarkup;
    if (partNotWorkedOut(content))
      return applicationResultMarkup({ feedback: true, summary: PART_NOT_WORKED_OUT }, key);
    if (
      ['d20_test', 'unbound_d20_test'].includes(String((content && content.tool_name) || '')) &&
      !Object.hasOwn((content && content.result) || {}, 'result_card')
    ) {
      return rulesetCardMarkup(recordedCheckPresentation(content), key);
    }
    const presentation = toolPresentation(content || {});
    if (presentation) return applicationResultMarkup(presentation, key);
    if (savedCard !== undefined && savedCard !== null)
      return applicationResultMarkup({ feedback: true, summary: UNREADABLE_CARD }, key);
    return '';
  }
  /**
   * A result in the story of a campaign. An action that was not carried out is the Game Master's to
   * put right, so it says nothing here, unless the player pressed for it: then it says what was not
   * done, by the label of the button they pressed (`pressed_label`) when it is known. A result with a
   * card of its own shows that card.
   * @param {ToolContent | null | undefined} content
   * @param {string} key
   */
  function storyResultMarkup(content, key) {
    const result = content?.result && typeof content.result === 'object' ? content.result : {};
    const refused = ['failed', 'error', 'rejected'];
    const undone =
      refused.includes(String(content?.status || '')) ||
      refused.includes(String(result.status || '')) ||
      result.success === false;
    if (!undone || (result.result_card !== undefined && result.result_card !== null))
      return toolResultMarkup(content, key);
    // A question set aside is told with the dice rolled for it, whoever asked for the action.
    if (result.set_aside?.action === 'dropped') return toolResultMarkup(content, key);
    if (!content?.player_action) return '';
    if (content.status !== 'failed') return toolResultMarkup(content, key);
    const action = content.pressed_label ? `“${content.pressed_label}”` : 'Your action';
    return applicationResultMarkup(
      { feedback: true, summary: `${action} wasn’t done: the rules couldn’t carry it out. Nothing has changed.` },
      key,
    );
  }
  /**
   * A saved record card that can share one card with its neighbours: the same kind of record about
   * a named creature, with no roll and no buttons. Returns what must match, and whom it is about.
   * @param {ToolContent | null | undefined} content
   * @returns {{ kind: string, name: string } | null}
   */
  function resultCardGroupMember(content) {
    if (partNotWorkedOut(content) || showsSteps(content?.result)) return null;
    const card = content?.result?.result_card;
    if (!resultCardValid(card) || card.equation || card.equations || card.actions.length) return null;
    if (['rejected', 'failed', 'error', 'pending'].includes(String(content?.status || ''))) return null;
    if (questionsSetAsideMarkup(content?.result, '')) return null;
    const subject = card.summary.find(
      (/** @type {JsonRecord} */ row) =>
        typeof row.label === 'string' && SUBJECT_LABEL.test(row.label.trim()) && typeof row.value === 'string',
    );
    if (!subject || card.summary.some((/** @type {JsonRecord} */ row) => row.equation)) return null;
    return {
      kind: JSON.stringify([
        card.title ?? null,
        card.subtitle ?? null,
        card.footprint || 'compact',
        card.details_label ?? null,
        subject.label.trim(),
      ]),
      name: subject.value,
    };
  }
  /**
   * One card for a run of same-kind records about different creatures (a party's rest): what they
   * share shows once, and each creature gets a line with what differs for it.
   * @param {ToolContent[]} contents  members that resultCardGroupMember accepted, all of one kind
   * @param {string} key
   */
  function groupedResultCardMarkup(contents, key) {
    const cards = contents.map((content) => content.result.result_card);
    const first = cards[0];
    const isSubject = (/** @type {JsonRecord} */ row) =>
      typeof row.label === 'string' && SUBJECT_LABEL.test(row.label.trim()) && typeof row.value === 'string';
    const same = (/** @type {unknown} */ a, /** @type {unknown} */ b) => JSON.stringify(a) === JSON.stringify(b);
    // Rows match by label: a row one member leaves out (a zero it omits) is that member's own.
    const valueOf = (/** @type {JsonRecord} */ card, /** @type {unknown} */ label) =>
      card.summary.find((/** @type {JsonRecord} */ row) => row.label === label);
    const shared = new Set(
      first.summary
        .filter(
          (/** @type {JsonRecord} */ row) =>
            !isSubject(row) &&
            cards.every((card) => {
              const match = valueOf(card, row.label);
              return Boolean(match) && same(match.value, row.value) && same(match.unit, row.unit);
            }),
        )
        .map((/** @type {JsonRecord} */ row) => row.label),
    );
    const members = cards.map((card) => ({
      name: card.summary.find(isSubject).value,
      rows: card.summary.filter((/** @type {JsonRecord} */ row) => !isSubject(row) && !shared.has(row.label)),
      details: card.details,
    }));
    const summary = first.summary.filter((/** @type {JsonRecord} */ row) => shared.has(row.label));
    return rulesetCardMarkup({ ...first, summary, details: [], members }, key);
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
  /**
   * @param {number} sides
   * @param {unknown} face
   */
  function resultDieMarkup(sides, face) {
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
    const label = `D${sides} roll: ${face}`;
    return (
      `<svg class="result-die" viewBox="0 0 48 48" role="img" aria-label="${escapeHtml(label)}">` +
      `<title>${escapeHtml(label)}</title><g class="result-die-shape">` +
      `${shapes[sides] || '<circle cx="24" cy="24" r="21"/>'}</g>` +
      `<text x="24" y="30">${escapeHtml(String(face))}</text></svg>`
    );
  }
  /**
   * @param {JsonRecord | null | undefined} equation
   * @param {string} [versusMarkup]  what the total was rolled against, after it
   */
  function resultEquationMarkup(equation, versusMarkup = '') {
    if (!equation) return '';
    const { die_sides: sides, roll, modifier, total } = equation;
    const die = (/** @type {unknown} */ face) => resultDieMarkup(sides, face);
    const pool = Array.isArray(equation.rolls);
    const dice = pool ? `<div class="result-dice-pool">${equation.rolls.map(die).join('')}</div>` : die(roll);
    const rollLabel = pool ? `${equation.rolls.length}d${sides} · Rolled ${roll}` : `D${sides} roll`;
    return (
      `<div class="result-equation"><div class="result-roll">` +
      `${dice}<div class="result-equation-label">${escapeHtml(rollLabel)}</div></div>` +
      `<div class="result-equation-math">` +
      `<div class="result-modifier">${escapeHtml(signedNumber(modifier))}<div class="result-equation-label">Modifiers</div></div>` +
      `<div class="result-equals" aria-hidden="true">=</div>` +
      `<div class="result-total">${escapeHtml(String(total))}<div class="result-equation-label">Total</div></div>` +
      `${versusMarkup}</div></div>`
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
    if (!resultCardValid(card)) return null;
    const valueText = cardValueText;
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
          const { label } = cardLabelUnit(row.label === 'Actor' ? 'Character' : row.label);
          const value = cardRowValueText(row);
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
          .map((/** @type {JsonRecord} */ action, /** @type {number} */ index) => {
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
    // The card's look comes from its own structure, never its title, so every Ruleset's cards share
    // it. Who acted and against whom, the outcome, what the roll was against and the
    // emphasised numbers are drawn apart from the other facts.
    const rows = [...card.summary];
    const take = (/** @type {(row: JsonRecord) => boolean} */ test) => {
      const index = rows.findIndex((row) => !row.equation && test(row));
      return index < 0 ? null : rows.splice(index, 1)[0];
    };
    const named = (/** @type {JsonRecord} */ row, /** @type {RegExp} */ pattern) =>
      typeof row.label === 'string' && pattern.test(row.label.trim());
    const subject = take((row) => named(row, SUBJECT_LABEL) && typeof row.value === 'string');
    const target = take((row) => named(row, /^target$/i) && typeof row.value === 'string');
    const outcome = take((row) => row.emphasis && named(row, /^(outcome|result)$/i));
    const versusRow = (/** @type {JsonRecord} */ row) =>
      named(row, /^((target )?ac|armou?r class|dc)$/i) && typeof row.value === 'number';
    // A card whose one d20 sits on a summary row, beside what it was rolled against, shows that
    // roll as its own: a begun attack completed later.
    const rolledRows = rows.filter((row) => row.equation);
    const rowRoll =
      !card.equation &&
      card.footprint !== 'inline' &&
      rolledRows.length === 1 &&
      rolledRows[0].equation.die_sides === 20 &&
      rows.some(versusRow)
        ? rows.splice(rows.indexOf(rolledRows[0]), 1)[0]
        : null;
    const mainEquation = card.equation || (rowRoll && rowRoll.equation);
    const versus = mainEquation ? take(versusRow) : null;
    const stats = rows.filter((row) => row.emphasis && !row.equation && typeof row.value === 'number');
    const facts = rows.filter((row) => !stats.includes(row));
    const outcomeText = outcome ? valueText(outcome.value).toLowerCase() : '';
    const tone = /critical/.test(outcomeText)
      ? 'critical'
      : /^(hit|success|succeeded|passed)/.test(outcomeText)
        ? 'up'
        : /^(miss|fail)/.test(outcomeText)
          ? 'down'
          : 'neutral';
    const hidden = (/** @type {string} */ text) =>
      `<span class="result-card-label visually-hidden">${escapeHtml(text)}</span>`;
    const outcomeMarkup = outcome
      ? `<span class="result-card-outcome">${hidden('Outcome')}` +
        `<span class="result-card-value">${escapeHtml(valueText(outcome.value))}</span></span>`
      : '';
    const name = (/** @type {JsonRecord} */ row, /** @type {string} */ label) =>
      `${hidden(label)}<span class="result-card-value result-card-name">${escapeHtml(valueText(row.value))}</span>`;
    const subjectMarkup =
      subject || target
        ? `<div class="result-card-subject">` +
          (subject ? name(subject, 'Character') : '') +
          (subject && target ? '<span class="result-card-arrow" aria-hidden="true">→</span>' : '') +
          (target ? name(target, 'Target') : '') +
          `</div>`
        : '';
    const titleMarkup =
      (card.title ? `<div class="story-header">${escapeHtml(card.title)}</div>` : '') +
      (card.subtitle ? `<div class="result-card-subtitle">${escapeHtml(card.subtitle)}</div>` : '');
    const root = (/** @type {string} */ layout, /** @type {string} */ body, /** @type {string} */ extra = '') =>
      `<div class="story-card result-card result-card-${card.footprint || 'compact'}" ` +
      `data-card-layout="${layout}" data-card-tone="${tone}"${extra}${key}>${body}</div>`;
    const tail = `${details}${actions}${extraMarkup}`;

    // A ranking, one total for each named creature with its roll: a turn order.
    const ranked =
      !card.equation &&
      card.summary.length >= 2 &&
      card.summary.every(
        (/** @type {JsonRecord} */ row) =>
          typeof row.value === 'number' &&
          typeof row.label === 'string' &&
          (card.equations || []).some((/** @type {JsonRecord} */ item) => item.label === row.label),
      );
    if (ranked) {
      const ranks = card.summary
        .map((/** @type {JsonRecord} */ row, /** @type {number} */ index) => {
          const equation = card.equations.find((/** @type {JsonRecord} */ item) => item.label === row.label).equation;
          return (
            `<li><span class="result-card-rank">${index + 1}</span>` +
            `<span class="result-card-label">${escapeHtml(row.label)}</span>` +
            `<span class="result-card-rank-roll">${resultDieMarkup(equation.die_sides, equation.roll)}` +
            `${escapeHtml(signedNumber(equation.modifier))}</span>` +
            `<span class="result-card-value">${escapeHtml(valueText(row.value))}</span></li>`
          );
        })
        .join('');
      return root(
        'order',
        `<div class="result-card-band"><span class="result-card-rule"></span><div>${titleMarkup}</div>` +
          `<span class="result-card-rule"></span></div><ol class="result-card-ranks">${ranks}</ol>${tail}`,
      );
    }
    // Several creatures with the same kind of record in a row: one card, a line for each.
    if (Array.isArray(card.members) && card.members.length >= 2) {
      const members = card.members
        .map(
          (/** @type {JsonRecord} */ member) =>
            `<li>${hidden('Character')}<span class="result-card-value result-card-name">${escapeHtml(valueText(member.name))}</span>` +
            (member.rows.length ? `<div class="result-card-member-facts">${rowsMarkup(member.rows)}</div>` : '') +
            '</li>',
        )
        .join('');
      const memberDetails = card.members
        .filter((/** @type {JsonRecord} */ member) => member.details.length)
        .map(
          (/** @type {JsonRecord} */ member) =>
            `<div class="result-card-member-details"><div class="result-card-name">${escapeHtml(valueText(member.name))}</div>` +
            `${rowsMarkup(member.details)}</div>`,
        )
        .join('');
      return root(
        'group',
        `<div class="result-card-top"><div class="result-card-titles">${titleMarkup}</div>${outcomeMarkup}</div>` +
          (facts.length || stats.length
            ? `<div class="result-card-facts">${rowsMarkup([...stats, ...facts])}</div>`
            : '') +
          `<ul class="result-card-members">${members}</ul>` +
          (memberDetails
            ? `<details class="result-card-details"><summary>${escapeHtml(card.details_label || 'Details')}</summary>` +
              `${memberDetails}</details>`
            : '') +
          `${actions}${extraMarkup}`,
      );
    }
    // An inline card about no one: something that happened to the scene itself.
    if (card.footprint === 'inline' && !subject && !target) {
      return root(
        'scene',
        `<div class="result-card-band"><span class="result-card-rule"></span><div>${titleMarkup}` +
          `${outcomeMarkup}${rowsMarkup([...stats, ...facts])}</div><span class="result-card-rule"></span></div>` +
          `${rowsMarkup(card.equations || [])}${tail}`,
        ' role="note"',
      );
    }
    // An inline card about a creature: one line, with longer text under it.
    if (card.footprint === 'inline') {
      const long = (/** @type {JsonRecord} */ row) => typeof row.value === 'string' && row.value.length > 34;
      return root(
        'event',
        `<div class="result-card-line">${titleMarkup}${subjectMarkup}${outcomeMarkup}` +
          `${rowsMarkup([...stats, ...facts].filter((row) => !long(row)))}</div>` +
          `${rowsMarkup(facts.filter(long))}${rowsMarkup(card.equations || [])}${tail}`,
      );
    }
    // A roll, or a record of what changed.
    const versusMarkup = versus
      ? `<div class="result-versus">vs ${escapeHtml(/^dc$/i.test(versus.label.trim()) ? 'DC' : 'AC')} ` +
        `<span class="result-card-value">${escapeHtml(valueText(versus.value))}</span></div>`
      : '';
    const statsMarkup = stats
      .map(
        (row) =>
          `<div class="result-card-stat${row.value === 0 ? ' result-card-stat-zero' : ''}">` +
          `<span class="result-card-label">${escapeHtml(cardLabelUnit(row.label).label)}</span>` +
          `<span class="result-card-value">${escapeHtml(cardRowValueText(row, false))}</span></div>`,
      )
      .join('');
    const numbers =
      mainEquation || stats.length
        ? `<div class="result-card-numbers">${resultEquationMarkup(mainEquation, versusMarkup)}${statsMarkup}</div>`
        : '';
    const factsMarkup = facts.length ? `<div class="result-card-facts">${rowsMarkup(facts)}</div>` : '';
    return root(
      mainEquation ? 'roll' : 'record',
      `<div class="result-card-top"><div class="result-card-titles">${titleMarkup}</div>${outcomeMarkup}</div>` +
        `${subjectMarkup}${numbers}${factsMarkup}${rowsMarkup(card.equations || [])}${tail}`,
    );
  }
  // Who a card is about, when its first such row names them.
  const SUBJECT_LABEL = /^(actor|character|creature)$/i;
  /**
   * The checks a saved Ruleset card must pass before anything renders it.
   * @param {JsonRecord | null | undefined} card  unvalidated
   * @returns {card is JsonRecord}
   */
  function resultCardValid(card) {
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
    return !(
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
    );
  }
  /**
   * A card value as the player reads it. A bare engine identifier ("long", "all_enemies_fled")
   * reads as words.
   * @param {unknown} value
   */
  function cardValueText(value) {
    if (value === null) return '—';
    if (value === true) return 'Yes';
    if (value === false) return 'No';
    if (typeof value === 'number') return String(presentNumber(value));
    const text = String(value);
    return /^[a-z][a-z0-9]*(?:_[a-z0-9]+)*$/.test(text)
      ? (text.charAt(0).toUpperCase() + text.slice(1)).replaceAll('_', ' ')
      : text;
  }
  /**
   * A row's value with its unit. Feet read to a tenth, as on the Combat map; what is left never reads as
   * more than there is.
   * @param {JsonRecord} row
   */
  function cardRowValueText(row, withUnit = true) {
    const { unit } = cardLabelUnit(row.label);
    const rounded = (/** @type {unknown} */ value) =>
      unit === 'ft' && typeof value === 'number' && Number.isFinite(value)
        ? /remaining|left/i.test(String(row.label))
          ? Math.floor(value * 10 + 1e-6) / 10
          : Math.round(value * 10) / 10
        : value;
    const value = Array.isArray(row.value)
      ? row.value.map((item) => cardValueText(rounded(item))).join(', ')
      : cardValueText(rounded(row.value));
    return value + (withUnit && unit && typeof row.value === 'number' ? ` ${unit}` : '');
  }
  /**
   * "Moved (feet)" reads as "Moved", with "ft" after its number.
   * @param {any} label
   * @returns {{ label: any, unit: string }}
   */
  function cardLabelUnit(label) {
    if (typeof label !== 'string') return { label, unit: '' };
    const match = /^(.*\S)\s*\((feet|foot|ft|metres|meters|miles)\)$/i.exec(label);
    if (!match) return { label, unit: '' };
    /** @type {Record<string, string>} */
    const units = { feet: 'ft', foot: 'ft', ft: 'ft', metres: 'm', meters: 'm', miles: 'mi' };
    return { label: match[1], unit: units[match[2].toLowerCase()] };
  }
  /** @param {number} value */
  function signedNumber(value) {
    return value >= 0 ? `+${value}` : String(value);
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

  // ---- Public API ----
  window.SylviaResultCards = {
    applicationResultMarkup,
    groupedResultCardMarkup,
    packageActivityLabel,
    partNotWorkedOut,
    resultCardGroupMember,
    showsResult,
    rulesetCardMarkup,
    supersededCheckFailures,
    storyResultMarkup,
    toolResultMarkup,
    wireBuilderResultActions,
    wireResultCardActions,
  };
})();
