// @ts-check
/* Sylvia GM — installing packages and character cards, and the Ruleset browser (window.SylviaRulesetBrowser). */
(() => {
  'use strict';
  // ---- Imports ----
  const { lateBound, state } = window.SylviaState;
  const { $, escapeHtml, friendlyCommandError, uploadCommandError } = window.SylviaDom;
  const { closeSettings, openSettings } = window.SylviaSettingsProviders;
  const { chooseChatStart, newChatModelChoice } = window.SylviaSettingsModels;
  // Defined in scripts that load after this one: looked up when called.
  const { openBuilderChat, refreshBuilderChats } = lateBound('SylviaCampaignIndex', [
    'openBuilderChat',
    'refreshBuilderChats',
  ]);
  const { panelIdentifierLabel } = lateBound('SylviaGamePanels', ['panelIdentifierLabel']);
  const { renderSavedCharacters } = lateBound('SylviaSavedCharacters', ['renderSavedCharacters']);
  const { refreshLorebookLibrary, renderLorebookLibrary, showLorebookPreview } = lateBound('SylviaLorebooks', [
    'refreshLorebookLibrary',
    'renderLorebookLibrary',
    'showLorebookPreview',
  ]);
  const {
    renderCharacterProfiles,
    resolveCampaignCreationOptions,
    showConstructionPanel,
    updateConstructionCompatibility,
    updateConstructionPlans,
  } = lateBound('SylviaCampaignConstruction', [
    'renderCharacterProfiles',
    'resolveCampaignCreationOptions',
    'showConstructionPanel',
    'updateConstructionCompatibility',
    'updateConstructionPlans',
  ]);
  const { startCampaignBuilder } = lateBound('SylviaCampaignActions', ['startCampaignBuilder']);
  const { submitInput } = lateBound('SylviaPlayLoop', ['submitInput']);
  // ---- End of imports ----

  /**
   * @typedef {object} LockEntry
   * @property {string} package_id
   * @property {string} [label]
   * @property {string} version
   * @property {string} role
   */
  /**
   * An installed ruleset candidate, as package_candidates lists it.
   * @typedef {object} PackageCandidate
   * @property {string} candidate_id
   * @property {{ entries?: LockEntry[] }} [package_lock]
   */
  /**
   * One package of an inspected candidate.
   * @typedef {object} InspectedPackage
   * @property {string} id
   * @property {string} [label]
   * @property {string} version
   * @property {string} role
   * @property {string} publisher
   * @property {string} archive_format
   * @property {string} content_sha256
   * @property {{ host_contract?: string, runtime_format?: string }} [compatibility]
   * @property {{ name: string }[]} [public_actions]
   * @property {string[]} [private_mechanics]
   * @property {Record<string, number>} [support_counts]
   * @property {{ path: string, bytes: number }[]} [files]
   */
  /**
   * @typedef {object} PackageChange
   * @property {string} package_id
   * @property {string} change
   * @property {string[]} [changed_files]
   */

  /** @returns {InspectedPackage[]} */
  function inspectedPackages() {
    return (state.rulesetInspection && state.rulesetInspection.packages) || [];
  }

  // Keep import outcomes visible in Settings, including when opened from Home.
  /** @param {string} message */
  function setPackageInstallStatus(message) {
    $('package-install-status').textContent = message;
  }
  /**
   * How a character card's import went, brought into view.
   * @param {string} message
   */
  function setCharacterCardOutcome(message) {
    $('character-card-outcome').textContent = message;
    $('character-card-outcome').scrollIntoView({ block: 'nearest' });
  }
  /** @param {boolean} busy */
  function setCharacterCardBusy(busy) {
    state.characterCardBusy = busy;
    for (const id of [
      'import-character-card-btn',
      'confirm-character-card-btn',
      'cancel-character-card-btn',
      'confirm-lorebook-btn',
      'cancel-lorebook-btn',
    ])
      $(id).disabled = busy;
  }
  /** The previewed file's characters: more than one only when it holds several personas. */
  function previewedCharacters() {
    const preview = state.pendingCharacterCard;
    return preview ? preview.items || [preview] : [];
  }
  /** @returns {JsonRecord} */
  function previewedCharacter() {
    const items = previewedCharacters();
    return items[Number($('character-card-preview-item').value) || 0] || items[0];
  }
  /** Offer the file's personas that aren't saved yet, by name. */
  function renderCharacterCardChoice() {
    const waiting = previewedCharacters().flatMap((/** @type {JsonRecord} */ item, /** @type {number} */ index) =>
      item.saved ? [] : [{ item, index }],
    );
    $('character-card-preview-item').replaceChildren(
      ...waiting.map(
        (/** @type {{ item: JsonRecord, index: number }} */ { item, index }) => new Option(item.name, String(index)),
      ),
    );
    $('character-card-preview-choice').hidden = waiting.length < 2;
    return waiting.length;
  }
  /** Show the chosen character: its picture, its words, and what came over. */
  function renderCharacterCardPreview() {
    const result = previewedCharacter();
    const persona = result.persona === true;
    const report = result.conversion_preview || {};
    $('character-card-preview-face').innerHTML = window.SylviaGamePanels.characterFace(result.name, result.portrait);
    $('character-card-preview-no-picture').hidden = Boolean(
      result.portrait || (report.left_out || []).some((/** @type {string} */ part) => part.startsWith('Portrait (')),
    );
    $('character-card-preview-title').textContent =
      `${result.name} \u2014 ${persona ? 'Your persona' : 'Universal character card'}`;
    $('character-card-preview-status').textContent = persona ? 'The character you play' : 'Needs ruleset adaptations';
    $('character-card-preview-text').textContent =
      result.summary || (persona ? 'This persona has no description.' : 'This character has no description.');
    $('character-card-preview-note').hidden = result.character_note === undefined;
    $('character-card-preview-note-text').value = result.character_note || '';
    const lore =
      (report.imported || []).some((/** @type {string} */ part) => part.startsWith('character_book:')) ||
      (report.left_out || []).some(
        (/** @type {string} */ part) => part.startsWith('Lorebook (') && part.includes('too large'),
      );
    $('character-card-preview-next').textContent = [
      persona
        ? 'Sylvia offers this character first when you choose who to play. Adapt it before play in a campaign with a ruleset.'
        : 'Sylvia keeps a copy of your card. Adapt this character to your chosen ruleset before play.',
      lore ? 'Its lorebook comes too: New Campaign offers it with your party.' : '',
    ]
      .filter(Boolean)
      .join(' ');
    $('confirm-character-card-btn').textContent = persona ? 'Save persona' : 'Save Universal character card';
    const details = [];
    for (const key of ['imported', 'transformed', 'preserved_only', 'unsupported', 'omitted']) {
      details.push(`${key.replaceAll('_', ' ')}: ${(report[key] || []).join('; ') || 'None'}`);
    }
    $('character-card-preview-detail-text').textContent = details.join('\n');
    $('character-card-preview-details').open = false;
    $('character-card-preview-warnings').textContent = (report.warnings || []).join(' ');
    $('character-card-preview-warnings').hidden = !report.warnings?.length;
    for (const [id, label, items] of [
      ['character-card-preview-missing', 'Not in this file', report.missing],
      ['character-card-preview-left-out', 'Left out', report.left_out],
    ]) {
      $(id).textContent = `${label}: ${(items || []).join('; ')}.`;
      $(id).hidden = !items?.length;
    }
    const notices = [...(report.unsupported || []), ...(report.omitted || [])].filter(
      (notice) => notice !== 'No source bytes discarded; unsupported behavior is not activated.',
    );
    $('character-card-preview-notices').textContent = notices
      .map((notice) =>
        notice === 'foreign prompt precedence, macros, scripts, automatic lore activation, external asset loading'
          ? 'Imported instructions and scripts stay inactive. External assets are not loaded.'
          : notice,
      )
      .join('; ');
    $('character-card-preview-notices').hidden = !notices.length;
    $('character-card-preview').hidden = false;
  }
  /** Keep what the player makes of the character's note, which is saved as it stands. */
  function editCharacterNote() {
    previewedCharacter().character_note = $('character-card-preview-note-text').value;
  }
  async function previewSelectedCharacterCard() {
    if (state.characterCardBusy || !state.bridge?.preview_character_card_file) return;
    state.pendingCharacterCard = null;
    state.pendingLorebook = null;
    $('character-card-preview').hidden = true;
    $('lorebook-preview').hidden = true;
    $('character-card-outcome').textContent = '';
    setCharacterCardBusy(true);
    try {
      const result = await state.bridge.preview_character_card_file();
      if (result.status === 'cancelled') return;
      if (result.status !== 'preview' || !/^[0-9a-f]{64}$/.test(result.source_sha256))
        throw new Error('Invalid character-card preview');
      if (result.kind === 'lorebook') {
        showLorebookPreview(result);
        return;
      }
      state.pendingCharacterCard = result;
      renderCharacterCardChoice();
      renderCharacterCardPreview();
    } catch (error) {
      setCharacterCardOutcome(friendlyCommandError('This file could not be read', error));
    } finally {
      setCharacterCardBusy(false);
    }
  }
  async function confirmSelectedCharacterCard() {
    if (state.characterCardBusy || !state.pendingCharacterCard || !state.bridge?.confirm_character_card_import) return;
    const preview = state.pendingCharacterCard;
    setCharacterCardBusy(true);
    try {
      const several = preview.items ? Number($('character-card-preview-item').value) : null;
      const chosen = previewedCharacter();
      const result = await state.bridge.confirm_character_card_import(
        preview.source_sha256,
        several,
        chosen.character_note,
      );
      if (result.status !== 'imported' || !result.profile?.id)
        throw new Error('Character-card import was not confirmed');
      chosen.saved = true;
      // A file with more personas stays open for the next one.
      if (preview.items && renderCharacterCardChoice()) {
        renderCharacterCardPreview();
      } else {
        state.pendingCharacterCard = null;
        $('character-card-preview').hidden = true;
      }
      setCharacterCardOutcome(
        chosen.persona
          ? `Saved ${result.profile.name} as your persona. It comes first when you choose who to play.`
          : `Saved ${result.profile.name} as a Universal character card. Needs ruleset adaptations. Choose it during campaign setup and adapt it to your selected ruleset.`,
      );
      if (state.bridge.campaign_creation_catalog) {
        state.campaignCreationCatalog = await state.bridge.campaign_creation_catalog();
        renderCharacterProfiles();
        renderSavedCharacters();
        renderLorebookLibrary();
      }
    } catch (error) {
      setCharacterCardOutcome(friendlyCommandError('Character-card import failed', error));
    } finally {
      setCharacterCardBusy(false);
    }
  }
  async function installSelectedPackage() {
    if (!state.bridge || !state.bridge.install_package_file) return;
    state.pendingImportRepair = null;
    $('repair-import-btn').hidden = true;
    setPackageInstallStatus('Choose package archive…');
    try {
      const result = await state.bridge.install_package_file(`install-file-${Date.now()}`);
      if (result.status === 'cancelled') {
        setPackageInstallStatus('Package installation cancelled');
        return;
      }
      if (result.status === 'repairable') {
        state.pendingImportRepair = result;
        const errors = (result.validation_errors || []).map(
          (/** @type {{ file?: string, path?: string, message?: string }} */ error) =>
            [error.file, error.path, error.message].filter(Boolean).join(' · '),
        );
        setPackageInstallStatus([result.message || 'This content needs corrections.', ...errors].join('\n'));
        $('repair-import-btn').hidden = false;
        return;
      }
      const importedPlan = result.candidate?.kind === 'campaign_plan' ? result.candidate : null;
      const draft = await startCampaignBuilder();
      if (!draft) return;
      await showConstructionPanel(importedPlan?.id || 'custom');
      const candidateId = result.candidate && result.candidate.candidate_id;
      if (candidateId) {
        const choice = resolveCampaignCreationOptions(state.campaignCreationCatalog, candidateId);
        $('construction-package').value = choice.rulesetChoice?.selection_id || '';
        updateConstructionCompatibility();
        const setting = choice.settings.find(
          (/** @type {{ id: string, candidate_id?: string }} */ item) => item.candidate_id === candidateId,
        );
        if (setting) {
          $('construction-setting').value = setting.id;
          updateConstructionPlans();
        }
      }
      setPackageInstallStatus(`Installed ${result.file_name || 'package archive'} · available for campaign setup`);
      void refreshRulesetBrowser(candidateId || null);
    } catch (e) {
      setPackageInstallStatus(uploadCommandError('Package installation', e));
    }
  }
  // The owner copies the selected failed import only after this explicit repair request.
  async function startImportRepair() {
    const repair = state.pendingImportRepair;
    if (!repair || !state.bridge?.start_import_repair) return;
    const selected = newChatModelChoice();
    if (!selected) {
      setPackageInstallStatus('Configure a provider before starting Builder');
      openSettings('models');
      return;
    }
    // The repair Builder's first call starts by itself, so its settings are chosen first.
    const start = await chooseChatStart({
      role: 'builder',
      title: 'Start repair Builder',
      action: 'Start repair',
      model: selected,
    });
    if (!start) {
      setPackageInstallStatus('Repair not started. Nothing was sent to the model.');
      return;
    }
    $('repair-import-btn').disabled = true;
    try {
      const chat = await state.bridge.start_import_repair({
        repair_id: repair.repair_id,
        operation_id: `repair-${crypto.randomUUID()}`,
        provider_id: start.provider_id,
        model_id: start.model_id,
        reasoning_effort: start.reasoning_effort,
        speed: start.speed,
      });
      state.pendingImportRepair = null;
      $('repair-import-btn').hidden = true;
      closeSettings();
      await refreshBuilderChats();
      await openBuilderChat(chat.session.session_id);
      await submitInput('', { builderStart: true, builderSessionId: chat.session.session_id });
    } catch (error) {
      setPackageInstallStatus(friendlyCommandError('Repair chat could not start', error));
    } finally {
      $('repair-import-btn').disabled = false;
    }
  }
  /**
   * @param {string} packageId
   * @param {string} [label]
   */
  function rulesetPackageName(packageId, label = '') {
    // This saved package identity predates the current product name. Keep its
    // value for imports and saves while presenting the established display name.
    return packageId === 'sylvia.srd-lite.bg3' ? 'SRD Lite' : label || packageId;
  }
  /** @param {PackageCandidate | null | undefined} candidate */
  function rulesetCandidateLabel(candidate) {
    const entries = (candidate && candidate.package_lock && candidate.package_lock.entries) || [];
    const primary = entries.find((entry) => entry.role === 'primary') || entries[0];
    if (!primary) return String((candidate && candidate.candidate_id) || 'Installed ruleset');
    return `${rulesetPackageName(primary.package_id, primary.label)} ${primary.version}`;
  }
  /** @param {string} message */
  function resetRulesetBrowser(message) {
    state.rulesetInspection = null;
    state.rulesetPackageIndex = 0;
    $('ruleset-inspection-status').textContent = message;
    $('ruleset-identity').hidden = true;
    $('ruleset-support-counts').parentElement.hidden = true;
    $('ruleset-browser-grid').hidden = true;
    $('ruleset-preview').hidden = true;
    $('ruleset-compare-result').hidden = true;
    $('ruleset-export-btn').disabled = true;
  }
  /** @param {string | null} [preferredCandidateId] */
  async function refreshRulesetBrowser(preferredCandidateId = null) {
    // The player's characters and lorebooks are on the same page, read once for both. Without the
    // library, those already read stay listed.
    void refreshLorebookLibrary().catch(renderLorebookLibrary).finally(renderSavedCharacters);
    if (!state.bridge || typeof state.bridge.package_candidates !== 'function') return;
    resetRulesetBrowser('Loading installed rulesets…');
    const candidateSelect = $('ruleset-candidate-select');
    const compareSelect = $('ruleset-compare-select');
    candidateSelect.disabled = true;
    compareSelect.disabled = true;
    try {
      const candidates = await state.bridge.package_candidates();
      /** @type {PackageCandidate[]} */
      const installed = Array.isArray(candidates) ? candidates : [];
      state.rulesetCandidates = installed;
      candidateSelect.innerHTML = installed.length
        ? installed
            .map(
              (candidate) =>
                `<option value="${escapeHtml(candidate.candidate_id)}">` +
                `${escapeHtml(rulesetCandidateLabel(candidate))}</option>`,
            )
            .join('')
        : '<option value="">No installed rulesets</option>';
      candidateSelect.disabled = installed.length === 0;
      const requested = preferredCandidateId || candidateSelect.value;
      if (requested && installed.some((item) => item.candidate_id === requested)) {
        candidateSelect.value = requested;
      }
      renderRulesetCompareOptions();
      if (!installed.length) {
        resetRulesetBrowser('No installed rulesets are available.');
        return;
      }
      await inspectSelectedRulesetCandidate();
    } catch (error) {
      state.rulesetCandidates = [];
      candidateSelect.innerHTML = '<option value="">Installed rulesets unavailable</option>';
      resetRulesetBrowser(friendlyCommandError('Installed rulesets are unavailable', error));
    }
  }
  function renderRulesetCompareOptions() {
    const selected = $('ruleset-candidate-select').value;
    /** @type {PackageCandidate[]} */
    const installed = state.rulesetCandidates;
    const alternatives = installed.filter((candidate) => candidate.candidate_id !== selected);
    $('ruleset-compare-select').innerHTML =
      '<option value="">Compare with…</option>' +
      alternatives
        .map(
          (candidate) =>
            `<option value="${escapeHtml(candidate.candidate_id)}">` +
            `${escapeHtml(rulesetCandidateLabel(candidate))}</option>`,
        )
        .join('');
    $('ruleset-compare-select').disabled = alternatives.length === 0;
    updateRulesetCompareButton();
  }
  function updateRulesetCompareButton() {
    $('ruleset-compare-btn').disabled = !$('ruleset-candidate-select').value || !$('ruleset-compare-select').value;
  }
  async function inspectSelectedRulesetCandidate() {
    const candidateId = $('ruleset-candidate-select').value;
    if (!candidateId || !state.bridge || !state.bridge.inspect_package_candidate) return;
    resetRulesetBrowser('Loading package details…');
    renderRulesetCompareOptions();
    try {
      state.rulesetInspection = await state.bridge.inspect_package_candidate(candidateId);
      state.rulesetPackageIndex = 0;
      const packages = inspectedPackages();
      $('ruleset-inspection-status').textContent = packages.length
        ? `${packages.length} package${packages.length === 1 ? '' : 's'} included in this ruleset.`
        : 'No package files are available to view.';
      $('ruleset-export-btn').disabled = packages.length === 0;
      $('ruleset-browser-grid').hidden = packages.length === 0;
      $('ruleset-package-list').innerHTML = packages
        .map(
          (item, index) =>
            `<button type="button" data-ruleset-package-index="${index}">` +
            `${escapeHtml(rulesetPackageName(item.id, item.label))}<small>${escapeHtml(rulesetPackageName(item.id))} ` +
            `${escapeHtml(item.version)} · ${escapeHtml(item.role)}</small></button>`,
        )
        .join('');
      if (packages.length) selectRulesetPackage(0);
    } catch (error) {
      resetRulesetBrowser(friendlyCommandError('Ruleset inspection failed', error));
    }
  }
  /** @param {string} path */
  function plainTextNoticePath(path) {
    return /(?:^|\/)(?:LICENSE|COPYRIGHT)$/i.test(String(path || ''));
  }
  /** @param {string} path */
  function previewableRulesetPath(path) {
    return plainTextNoticePath(path) || /\.(?:ya?ml|json|md|txt)$/i.test(String(path || ''));
  }
  /** @param {number} index */
  function selectRulesetPackage(index) {
    const packages = inspectedPackages();
    if (!Number.isInteger(index) || index < 0 || index >= packages.length) return;
    state.rulesetPackageIndex = index;
    const item = packages[index];
    document.querySelectorAll('[data-ruleset-package-index]').forEach((button) => {
      button.classList.toggle('active', Number(button.dataset.rulesetPackageIndex) === index);
    });
    const compatibility = item.compatibility || {};
    const actionNames = (item.public_actions || []).map((action) => action.name);
    const privateNames = item.private_mechanics || [];
    // An identity card: name and version, the publisher, format facts, then the long name lists folded.
    const nameList = (/** @type {string} */ label, /** @type {string[]} */ names) =>
      names.length
        ? `<details class="ruleset-identity-list"><summary>${label} <span>${names.length}</span></summary>` +
          `<div>${names.map((name) => `<code>${escapeHtml(name)}</code>`).join('')}</div></details>`
        : `<p class="ruleset-identity-none">${label} none</p>`;
    $('ruleset-identity').innerHTML =
      '<div class="ruleset-identity-head"><div>' +
      `<strong>${escapeHtml(rulesetPackageName(item.id, item.label))}</strong>` +
      `<span class="ruleset-identity-version">${escapeHtml(rulesetPackageName(item.id))}@${escapeHtml(item.version)}</span>` +
      `</div><span class="ruleset-identity-publisher">Publisher: ${escapeHtml(item.publisher)}</span></div>` +
      '<dl class="ruleset-identity-facts">' +
      `<div><dt>archive</dt><dd>${escapeHtml(item.archive_format)}</dd></div>` +
      `<div><dt>host</dt><dd>${escapeHtml(compatibility.host_contract)}</dd></div>` +
      `<div><dt>runtime</dt><dd>${escapeHtml(compatibility.runtime_format)}</dd></div>` +
      `<div class="ruleset-identity-hash"><dt>content</dt><dd>${escapeHtml(item.content_sha256)}</dd></div></dl>` +
      nameList('public actions', actionNames) +
      nameList('private mechanics', privateNames);
    $('ruleset-identity').hidden = false;
    const support = item.support_counts || {};
    const supportEntries = Object.entries(support).sort(([left], [right]) => left.localeCompare(right));
    $('ruleset-support-counts').innerHTML = supportEntries.length
      ? supportEntries
          .map(
            ([resolution, count]) =>
              `<span class="ruleset-support-count">${escapeHtml(rulesetSupportLabel(resolution))} · ` +
              `${escapeHtml(count)}</span>`,
          )
          .join('')
      : '<span class="ruleset-support-count">No gameplay support information provided</span>';
    $('ruleset-support-counts').parentElement.hidden = false;
    $('ruleset-file-list').innerHTML = (item.files || [])
      .map((file) => {
        const previewable = previewableRulesetPath(file.path);
        return (
          `<button type="button" data-ruleset-file-path="${escapeHtml(file.path)}" ` +
          `${previewable ? '' : 'disabled '}>${escapeHtml(file.path)}` +
          `<small>${escapeHtml(file.bytes)} bytes · ` +
          `${previewable ? 'read-only preview' : 'export-only'}</small></button>`
        );
      })
      .join('');
    $('ruleset-preview').hidden = true;
  }
  /** @param {string} resolution */
  function rulesetSupportLabel(resolution) {
    return (
      /** @type {Record<string, string>} */ ({
        not_applicable: 'Not applicable',
        engine_family: 'Shared game rules',
        engine_specialized: 'Specific game rules',
        hybrid: 'Game rules with GM judgement',
        gm_adjudicated: 'GM judgement',
        unsupported: 'Not supported',
      })[resolution] || panelIdentifierLabel(resolution)
    );
  }
  /** @param {string} path */
  async function previewRulesetFile(path) {
    const candidateId = $('ruleset-candidate-select').value;
    const packages = inspectedPackages();
    const item = packages[state.rulesetPackageIndex];
    if (!candidateId || !item || !state.bridge || !state.bridge.package_candidate_text) return;
    $('ruleset-inspection-status').textContent = `Reading ${path}…`;
    try {
      const preview = await state.bridge.package_candidate_text(candidateId, item.id, path);
      $('ruleset-preview-title').textContent = preview.path;
      $('ruleset-preview-meta').textContent = `${preview.bytes} bytes · ${preview.sha256}`;
      $('ruleset-file-preview').textContent = preview.content;
      $('ruleset-file-preview').classList.toggle(
        'wrap-prose',
        plainTextNoticePath(path) || /\.(?:md|txt)$/i.test(path),
      );
      $('ruleset-preview').hidden = false;
      $('ruleset-inspection-status').textContent = 'Read-only installed file preview.';
      document.querySelectorAll('[data-ruleset-file-path]').forEach((button) => {
        button.classList.toggle('active', button.dataset.rulesetFilePath === path);
      });
    } catch (error) {
      $('ruleset-inspection-status').textContent = friendlyCommandError('Installed file preview failed', error);
    }
  }
  async function compareRulesetCandidates() {
    const left = $('ruleset-candidate-select').value;
    const right = $('ruleset-compare-select').value;
    if (!left || !right || !state.bridge || !state.bridge.compare_package_candidates) return;
    try {
      const comparison = await state.bridge.compare_package_candidates(left, right);
      /** @type {PackageChange[]} */
      const changes = comparison.changes || [];
      $('ruleset-compare-result').innerHTML = changes.length
        ? `<strong>${changes.length} package change${changes.length === 1 ? '' : 's'}</strong>` +
          changes
            .map(
              (change) =>
                `<div>${escapeHtml(change.package_id)} · ` +
                `${escapeHtml(change.change)}${
                  change.changed_files && change.changed_files.length
                    ? ` · ${escapeHtml(change.changed_files.join(', '))}`
                    : ''
                }</div>`,
            )
            .join('')
        : '<strong>The installed packages are identical.</strong>';
      $('ruleset-compare-result').hidden = false;
    } catch (error) {
      $('ruleset-compare-result').textContent = friendlyCommandError('Ruleset comparison failed', error);
      $('ruleset-compare-result').hidden = false;
    }
  }
  async function exportRulesetCandidate() {
    const candidateId = $('ruleset-candidate-select').value;
    if (!candidateId || !state.bridge || !state.bridge.export_package_candidate_file) return;
    $('ruleset-inspection-status').textContent = 'Choose where to save the package…';
    try {
      const result = await state.bridge.export_package_candidate_file(`ruleset-export-${Date.now()}`, candidateId);
      $('ruleset-inspection-status').textContent =
        result.status === 'cancelled'
          ? 'Package export cancelled.'
          : `Exported ${result.file_name || 'ruleset package'}.`;
    } catch (error) {
      $('ruleset-inspection-status').textContent = friendlyCommandError('Package export failed', error);
    }
  }

  // ---- Public API ----
  window.SylviaRulesetBrowser = {
    compareRulesetCandidates,
    confirmSelectedCharacterCard,
    exportRulesetCandidate,
    inspectSelectedRulesetCandidate,
    installSelectedPackage,
    previewRulesetFile,
    previewSelectedCharacterCard,
    editCharacterNote,
    renderCharacterCardPreview,
    refreshRulesetBrowser,
    rulesetPackageName,
    selectRulesetPackage,
    setCharacterCardBusy,
    setCharacterCardOutcome,
    startImportRepair,
    updateRulesetCompareButton,
  };
})();
