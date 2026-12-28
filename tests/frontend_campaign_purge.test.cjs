// Delete permanently asks the player to type DELETE; the owner still receives its exact
// confirmation, `permanently purge <campaign id>`.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const vm = require('node:vm');
const { section } = require('./frontend_sources.cjs');

const CAMPAIGN = 'a91c3b93-0a9b-4533-aadd-df20a88fba31';

function purgeContext(answer, { switchTo = null } = {}) {
  const asked = [], purged = [], status = [];
  const starts = { dm: { campaignId: CAMPAIGN }, other: { campaignId: 'another-campaign' } };
  const campaign = { campaign_id: CAMPAIGN, display_name: 'A Debt in Iron' };
  const context = {
    asked, purged, status, starts,
    pendingCampaignStarts: () => context.starts,
    savePendingCampaignStarts: (left) => { context.starts = left; },
    state: {
      activeCampaignId: CAMPAIGN, activeSessionId: 'dm', activeSessionRole: 'dm',
      activeSnapshot: { revision: 7 }, campaigns: [campaign],
      bridge: { purge_campaign: async (...args) => { purged.push(args); } },
    },
    $: () => ({ innerHTML: '' }),
    askInApp: async (request) => {
      asked.push(request);
      if (switchTo) context.state.activeCampaignId = switchTo;
      return answer;
    },
    selectedIndexEntry: () => context.state.campaigns.find(
      (entry) => entry.campaign_id === context.state.activeCampaignId) || null,
    setInlineStatus: (text, target) => status.push([text, target]),
    updateModelSwitchButtons() {}, refreshCampaignIndex: async () => {}, updateLifecycleControls() {},
    clearCampaignFrame() {}, hideConstructionPanel() {},
  };
  vm.runInNewContext(section('  async function purgeSelectedCampaign() {',
    '  // ---- Start a no-rules campaign'), context);
  return context;
}

test('Delete permanently asks for DELETE and sends the owner its own phrase', async () => {
  const context = purgeContext('DELETE');
  await context.purgeSelectedCampaign();
  assert.equal(context.asked.length, 1);
  const request = context.asked[0];
  assert.equal(request.field.match, 'DELETE');
  assert.match(request.message, /“A Debt in Iron”/);
  assert.match(request.message, /Type DELETE to continue/);
  assert.doesNotMatch(request.message, new RegExp(CAMPAIGN));
  assert.equal(context.purged.length, 1);
  const [, campaignId, revision, confirmation] = context.purged[0];
  assert.equal(campaignId, CAMPAIGN);
  assert.equal(revision, 7);
  assert.equal(confirmation, `permanently purge ${CAMPAIGN}`);
  assert.deepEqual(context.status.at(-1), ['Campaign permanently deleted', 'campaign-deletion']);
  assert.deepEqual(Object.keys(context.starts), ['other'], 'its waiting start goes with it');
});

for (const answer of [null, 'delete', `permanently purge ${CAMPAIGN}`]) {
  test(`Delete permanently does nothing for the answer ${JSON.stringify(answer)}`, async () => {
    const context = purgeContext(answer);
    await context.purgeSelectedCampaign();
    assert.deepEqual(context.purged, []);
    assert.deepEqual(Object.keys(context.starts), ['dm', 'other']);
    assert.deepEqual(context.status, [['Permanent deletion cancelled', 'campaign-deletion']]);
  });
}

test('Delete permanently does nothing when another campaign was opened meanwhile', async () => {
  const context = purgeContext('DELETE', { switchTo: 'another-campaign' });
  await context.purgeSelectedCampaign();
  assert.deepEqual(context.purged, []);
});
