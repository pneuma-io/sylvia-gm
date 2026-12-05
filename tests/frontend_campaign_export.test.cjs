// #603: while the desktop host writes a campaign export, the page says it is in progress.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const vm = require('node:vm');
const { section } = require('./frontend_sources.cjs');

function exportContext({ tauri = true, emit = 'own', outcome = { status: 'exported', file_name: 'A Debt in Iron.sylvia-gm-campaign' } } = {}) {
  const statuses = [], listeners = [], unlistened = [];
  const context = {
    statuses, listeners, unlistened,
    state: { activeCampaignId: 'campaign-a', campaigns: [{ campaign_id: 'campaign-a', display_name: 'A Debt in Iron' }] },
    $: () => null,
    selectedIndexEntry: () => context.state.campaigns[0],
    setCampaignDataStatus: (text) => statuses.push(text),
    friendlyCommandError: (label, error) => `${label}: ${error.message}`,
    window: tauri ? { __TAURI__: { event: { listen: async (name, handler) => {
      listeners.push(name);
      context.handler = handler;
      return () => unlistened.push(name);
    } } } } : {},
  };
  context.state.bridge = { export_campaign_file: async (exportId) => {
    // The host emits after the save dialog and before the slow write.
    if (emit === 'own') context.handler?.({ payload: { export_id: exportId } });
    if (emit === 'other') context.handler?.({ payload: { export_id: 'export-file-other' } });
    if (outcome instanceof Error) throw outcome;
    return outcome;
  } };
  vm.runInNewContext(section('  async function exportSelectedCampaign() {', '  async function recoverCampaignFile() {'), context);
  return context;
}

test('an export shows that it is being written, then that it finished', async () => {
  const context = exportContext();
  await context.exportSelectedCampaign();
  assert.deepEqual(context.listeners, ['campaign-export-writing']);
  assert.equal(context.statuses[0], 'Choose export destination…');
  assert.match(context.statuses[1], /^Exporting “A Debt in Iron”… This can take a few minutes on a slow disk\. Keep Sylvia open/);
  assert.equal(context.statuses.at(-1), 'Exported A Debt in Iron.sylvia-gm-campaign');
  assert.deepEqual(context.unlistened, ['campaign-export-writing'], 'the listener is removed afterwards');
});

test('another export\'s event does not change this one\'s status', async () => {
  const context = exportContext({ emit: 'other', outcome: { status: 'cancelled' } });
  await context.exportSelectedCampaign();
  assert.deepEqual(context.statuses, ['Choose export destination…', 'Export cancelled']);
});

test('a failed export still removes its listener and says it failed', async () => {
  const context = exportContext({ outcome: new Error('not enough space') });
  await context.exportSelectedCampaign();
  assert.equal(context.statuses.at(-1), 'Export failed: not enough space');
  assert.deepEqual(context.unlistened, ['campaign-export-writing']);
});

test('without the desktop host\'s events the export works as before', async () => {
  const context = exportContext({ tauri: false });
  await context.exportSelectedCampaign();
  assert.deepEqual(context.statuses, ['Choose export destination…', 'Exported A Debt in Iron.sylvia-gm-campaign']);
});
