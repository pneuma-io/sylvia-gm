// @ts-check
/* Sylvia GM — the player's saved characters in Settings, and deleting one (window.SylviaSavedCharacters). */
(() => {
  'use strict';
  // ---- Imports ----
  const { lateBound, state } = window.SylviaState;
  const { $, escapeHtml, friendlyCommandError } = window.SylviaDom;
  // Defined in scripts that load after this one: looked up when called.
  const { askInApp, characterFace, characterSummary, offerFinder, pictureButton } = lateBound('SylviaGamePanels', [
    'askInApp',
    'characterFace',
    'characterSummary',
    'pictureButton',
    'offerFinder',
  ]);
  const { checkPartyIsSaved, renderCharacterProfiles, updateCampaignLorebooks } = lateBound(
    'SylviaCampaignConstruction',
    ['checkPartyIsSaved', 'renderCharacterProfiles', 'updateCampaignLorebooks'],
  );
  const { setLibraryStatus } = lateBound('SylviaLorebooks', ['setLibraryStatus']);
  const { dropOwnCard } = lateBound('SylviaOnePrompt', ['dropOwnCard']);
  // ---- End of imports ----

  /** @returns {JsonRecord[]} */
  function savedCharacters() {
    return (state.campaignCreationCatalog || []).filter(
      (/** @type {JsonRecord} */ item) => item.kind === 'character_profile',
    );
  }
  function renderSavedCharacters() {
    const list = $('saved-characters-list');
    $('saved-characters').hidden = !savedCharacters().length;
    list.innerHTML = savedCharacters()
      .map((card) => {
        const summary = characterSummary(card);
        return (
          `<li class="companion-choice" data-character="${escapeHtml(card.id)}">` +
          characterFace(card.name, card.portrait) +
          `<strong>${escapeHtml(card.name)}${card.persona ? ' (you)' : ''}</strong>` +
          (summary ? `<small>${escapeHtml(summary)}</small>` : '') +
          `<div class="saved-character-actions">${pictureButton(card, card.id)}` +
          `<button type="button" class="btn btn-secondary btn-sm" data-delete-character ` +
          `aria-label="Delete ${escapeHtml(card.name)}">Delete</button></div></li>`
        );
      })
      .join('');
    offerFinder(list);
  }
  /** @param {JsonRecord} card */
  async function deleteSavedCharacter(card) {
    const confirmed = await askInApp({
      title: 'Delete Saved Character',
      message:
        `Permanently delete “${card.name}” from your library? Campaigns with this character keep their own copy. ` +
        'You can still read your chats with this character, but not continue them.',
      confirmLabel: 'Delete',
      danger: true,
    });
    if (!confirmed) return;
    try {
      await state.bridge.delete_reusable_library_entry({
        kind: 'character_profile',
        artifact_id: card.id,
        expected_content_sha256: card.content_sha256,
        confirmation: `permanently delete ${card.id}`,
      });
      state.campaignCreationCatalog = state.campaignCreationCatalog.filter(
        (/** @type {JsonRecord} */ item) => item.id !== card.id,
      );
      renderSavedCharacters();
      dropOwnCard(card.id);
      renderCharacterProfiles();
      updateCampaignLorebooks();
      setLibraryStatus(`Deleted ${card.name}.`);
      await checkPartyIsSaved();
    } catch (error) {
      setLibraryStatus(friendlyCommandError('This character could not be deleted', error));
    }
  }
  /** Show a character as the player's choice about its picture leaves it. @param {JsonRecord} looks */
  function redrawPicture(looks) {
    const card = savedCharacters().find((item) => item.id === looks.artifact_id);
    if (!card) return;
    card.portrait = looks.portrait;
    card.picture_removed = looks.picture_removed;
    renderSavedCharacters();
    renderCharacterProfiles();
  }
  function initSavedCharacterControls() {
    document.addEventListener('sylvia-character-picture', (event) =>
      redrawPicture(/** @type {CustomEvent<JsonRecord>} */ (event).detail),
    );
    $('saved-characters-list').addEventListener('click', (/** @type {Event} */ event) => {
      const button = /** @type {Element} */ (event.target).closest('[data-delete-character]');
      const row = /** @type {HTMLElement | null} */ (button?.closest('[data-character]') || null);
      const card = savedCharacters().find((item) => item.id === row?.dataset.character);
      if (card) void deleteSavedCharacter(card);
    });
  }

  // ---- Public API ----
  window.SylviaSavedCharacters = { initSavedCharacterControls, renderSavedCharacters };
})();
