const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');

function harness({ files = [{ name: 'selected.txt' }], failure, reply, results = [] } = {}) {
  const calls = [], inputs = [];
  const document = {
    addEventListener() {},
    body: { appendChild() {} },
    createElement(kind) {
      assert.equal(kind, 'input');
      const events = {};
      const input = {
        files, removed: false,
        addEventListener(name, callback) { events[name] = callback; },
        click() { events.change(); },
        remove() { input.removed = true; },
      };
      inputs.push(input);
      return input;
    },
  };
  class SelectedFormData {
    constructor() { this.fields = []; }
    append(name, value) { this.fields.push([name, value]); }
  }
  const context = {
    window: {}, document, TypeError, FormData: SelectedFormData,
    crypto: { randomUUID: () => 'one-request' },
    async fetch(url, options) {
      calls.push({ url, options });
      if (failure) throw failure;
      return reply || { ok: true, async json() { return { ok: true, result: results.shift() || { status: 'done' } }; } };
    },
  };
  vm.runInNewContext(fs.readFileSync(require.resolve('../src-tauri/frontend/webui-bridge.js'), 'utf8'), context);
  return { invoke: context.window.__sylviaBrowserInvoke, calls, inputs };
}

test('lost upload response explains uncertain saved work without retry or false cancellation', async () => {
  const h = harness({ failure: new TypeError('Failed to fetch') });
  await assert.rejects(h.invoke('ingest_builder_sources', { sessionId: 'chosen', ingestionId: 'same-import' }),
    /local connection was interrupted.*request was not repeated/i);
  assert.equal(h.calls.length, 1);
  assert.equal(h.calls[0].url, '/api/upload/builder');
  assert.equal(h.inputs[0].removed, true);
});

test('lost RPC response keeps the existing one-request uncertainty message', async () => {
  const h = harness({ failure: new TypeError('Failed to fetch') });
  await assert.rejects(h.invoke('campaign_index'), /request was not repeated/i);
  assert.equal(h.calls.length, 1);
});

test('cancelled file selection does not send a request and releases the input', async () => {
  const h = harness({ files: [] });
  assert.equal((await h.invoke('install_package_file', { operationId: 'chosen' })).status, 'cancelled');
  assert.equal(h.calls.length, 0);
  assert.equal(h.inputs[0].removed, true);
});

test('selected upload preserves bytes, operation inputs and same-origin transport', async () => {
  const files = [{ name: 'one.md' }, { name: 'two.md' }];
  const params = { sessionId: 'selected-session', ingestionId: 'selected-ingestion' };
  const h = harness({ files });
  assert.equal((await h.invoke('ingest_builder_sources', params)).status, 'done');
  const { options } = h.calls[0];
  assert.equal(options.method, 'POST');
  assert.equal(options.credentials, 'same-origin');
  assert.equal(options.headers['X-Sylvia-WebUI'], '1');
  assert.deepEqual(JSON.parse(options.body.fields[0][1]), params);
  assert.equal(options.body.fields[1][1], files[0]);
  assert.equal(options.body.fields[2][1], files[1]);
  assert.equal(h.calls.length, 1);
});

test('owner rejection stays distinct from a lost upload response', async () => {
  const h = harness({ reply: { ok: false, async json() {
    return { ok: false, error: { message: 'Selected package rejected.' } };
  } } });
  await assert.rejects(h.invoke('install_package_file'), /Selected package rejected\./);
  assert.equal(h.calls.length, 1);
});

test('expired authentication requests sign-in without retrying a command', async () => {
  const h = harness({ reply: { ok: false, status: 401, async json() {
    throw new Error('Unauthorized responses may be plain text');
  } } });
  await assert.rejects(h.invoke('execute_panel_action'), error =>
    error.code === 'authentication_required' && /request was not repeated/.test(error.message));
  assert.equal(h.calls.length, 1);
});

for (const code of ['outcome_unknown', 'webui_unavailable', 'command_rejected']) {
  test(`HTTP bridge retains ${code} without retrying`, async () => {
    const h = harness({ reply: { ok: false, status: 400, async json() {
      return { ok: false, error: { code, message: 'Actual host category' } };
    } } });
    await assert.rejects(h.invoke('save_provider_settings'), error =>
      error.code === code && error.message === 'Actual host category');
    assert.equal(h.calls.length, 1);
  });
}

test('a chosen folder sends its names, then only the files Sylvia wants, a group at a time', async () => {
  const files = ['secrets.json', 'tamsin.png', 'notes.txt', 'corin.json'].map((name) => ({
    name, size: 5, webkitRelativePath: `mine/${name}`,
  }));
  const h = harness({ files, results: [
    { status: 'reading', review_id: 'review-1', items: [], wanted: [[1], [3]] },
    { status: 'reading', items: [{ name: 'Tamsin Rook' }] },
    { status: 'ready', items: [] },
    { status: 'closed' },
  ] });
  const listed = await h.invoke('open_import_review', { folder: true });
  assert.equal(h.inputs[0].webkitdirectory, true);
  assert.equal(listed.review_id, 'review-1');
  assert.equal('wanted' in listed, false);
  const asked = JSON.parse(h.calls[0].options.body);
  assert.equal(asked.method, 'list_import_folder');
  assert.deepEqual(asked.params, { names: files.map((file) => file.webkitRelativePath), sizes: [5, 5, 5, 5] });
  assert.equal((await h.invoke('read_import_review', { reviewId: 'review-1' })).items[0].name, 'Tamsin Rook');
  await h.invoke('read_import_review', { reviewId: 'review-1' });
  for (const [call, index] of [[h.calls[1], 1], [h.calls[2], 3]]) {
    assert.equal(call.url, '/api/upload/import');
    const [params, file, ...more] = call.options.body.fields;
    assert.deepEqual(JSON.parse(params[1]), { reviewId: 'review-1', files: [index] });
    assert.equal(file[1], files[index]);
    assert.equal(more.length, 0);
  }
  // Nothing is left to send: the next request goes to the review itself.
  await h.invoke('read_import_review', { reviewId: 'review-1' });
  assert.equal(h.calls[3].url, '/api/command');
});

test('a folder that is not chosen, or holds nothing to send, sends no file', async () => {
  const none = harness({ files: [] });
  assert.equal((await none.invoke('open_import_review', { folder: true })).status, 'cancelled');
  assert.equal(none.calls.length, 0);
  const h = harness({ files: [{ name: 'notes.txt', size: 5, webkitRelativePath: 'mine/notes.txt' }], results: [
    { status: 'ready', review_id: 'review-2', items: [], wanted: [] },
  ] });
  assert.equal((await h.invoke('open_import_review', { folder: true })).status, 'ready');
  assert.equal(h.calls.length, 1);
});
