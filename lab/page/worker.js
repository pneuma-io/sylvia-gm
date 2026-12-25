/* The Combat Lab's engine: Sylvia's own code compiled to WebAssembly, in a worker so the page never
   waits on it. The page posts a command; the worker answers it. Nothing leaves the browser.

   From the page: {start: manifest, dice?}, then {id, method, params}.
   To the page: {progress, stage}, {ready}, {failed, why}, and {id, ok, result | error, ending?};
   `why` is one of the reasons in body.html. */
import { WASI, File, Directory, OpenFile, ConsoleStdout, PreopenDirectory } from './wasi/index.js';

// Between two of an enemy's calls, so each is seen: the page reads what changed every 750 ms.
const BETWEEN_CALLS_MS = 900;
// After these the fight may be over.
const PLAYS = new Set([
  'execute_action_sequence',
  'execute_panel_action',
  'execute_player_action',
  'resolve_mechanics_choice',
  'set_mechanics_choice_aside',
  'submit_session_input',
]);

/** The files the engine reads, in its in-memory folder. */
const files = new Map();
let engine = null;
let campaignId = null;
/** What it means for the visitor if the step being taken now fails. */
let why = 'download';

/** How much room is added at a time to a file that outgrows its own. */
const ROOM = 16 * 1024 * 1024;

/** An open saved campaign. The library's own file is copied whole for each page added to its end: 50 MB
    for 4 KB, hundreds of times in a fight. This one grows into room it already has. */
class OpenSaved extends OpenFile {
  fd_pwrite(data, offset) {
    this.file.reach(Number(offset) + data.byteLength);
    return super.fd_pwrite(data, offset);
  }
  fd_write(data) {
    this.file.reach(Number(this.file_pos) + data.byteLength);
    return super.fd_write(data);
  }
  fd_filestat_set_size(size) {
    this.file.reach(Number(size));
    this.file.data = this.file.data.subarray(0, Number(size));
    return 0;
  }
}

class Saved extends File {
  /** Makes the file at least `size` bytes long. */
  reach(size) {
    const { buffer, byteLength } = this.data;
    if (size <= byteLength) return;
    if (size <= buffer.byteLength) {
      this.data = new Uint8Array(buffer, 0, size);
      // What the file held before it was cut shorter.
      this.data.fill(0, byteLength);
      return;
    }
    const roomier = new Uint8Array(new ArrayBuffer(size + ROOM), 0, size);
    roomier.set(this.data);
    this.data = roomier;
  }
  path_open(...how) {
    const opened = super.path_open(...how);
    if (opened.fd_obj) opened.fd_obj = new OpenSaved(this);
    return opened;
  }
}

/** One call into the engine: a request file in, a reply file out. */
function call(method, params = {}) {
  files.set('request.json', new File(new TextEncoder().encode(JSON.stringify({ method, params }))));
  files.delete('reply.json');
  engine.lab_call();
  return JSON.parse(new TextDecoder().decode(files.get('reply.json').data));
}

function result(reply) {
  if (reply.ok) return reply.result;
  throw Object.assign(new Error(reply.error.message), { code: reply.error.code });
}

/** Fetches the manifest's files, reporting how much of them has arrived. */
function downloads(manifest) {
  const total = manifest.files.reduce((sum, file) => sum + file.bytes, 0);
  let arrived = 0;
  let shown = -1;
  const counting = () =>
    new TransformStream({
      transform(chunk, controller) {
        arrived += chunk.byteLength;
        const share = Math.min(99, Math.floor((100 * arrived) / total));
        if (share !== shown) postMessage({ progress: share, stage: 'download' });
        shown = share;
        controller.enqueue(chunk);
      },
    });
  return async (name) => {
    const { url, packed } = manifest.files.find((file) => file.name === name);
    const response = await fetch(url);
    if (!response.ok || !response.body) throw new Error(`${url} answered ${response.status}`);
    const arriving = response.body.pipeThrough(counting());
    return packed ? arriving.pipeThrough(new DecompressionStream('gzip')) : arriving;
  };
}

async function start(manifest, dice) {
  const download = downloads(manifest);
  const bytes = async (name) => new Uint8Array(await new Response(await download(name)).arrayBuffer());
  const compiled = download('engine').then((stream) =>
    WebAssembly.compileStreaming(new Response(stream, { headers: { 'Content-Type': 'application/wasm' } })),
  );
  why = 'download';
  const [module, saved, fight, rules] = await Promise.all([compiled, bytes('saved'), bytes('fight'), bytes('rules')]);
  why = 'memory';
  postMessage({ progress: 100, stage: 'start' });
  files.set('fight.sqlite3', new Saved(saved));
  files.set('fight.json', new File(fight));
  files.set('rules.bin', new File(rules));
  files.set('files', new Directory(new Map()));
  const said = [];
  const line = (text) => said.push(text);
  const wasi = new WASI(
    [],
    ['HOME=/lab'],
    [
      new OpenFile(new File([])),
      ConsoleStdout.lineBuffered(line),
      ConsoleStdout.lineBuffered(line),
      new PreopenDirectory('/lab', files),
      new PreopenDirectory('/tmp', new Map()),
    ],
    { debug: false },
  );
  const instance = await WebAssembly.instantiate(module, { wasi_snapshot_preview1: wasi.wasiImport });
  why = 'stopped';
  engine = instance.exports;
  try {
    wasi.initialize(instance);
    result(call('open', { dice }));
    result(call('rules'));
    files.delete('rules.bin');
    campaignId = result(call('campaign_index'))[0].campaign_id;
  } catch (error) {
    // A stopped module says why on its standard error.
    throw said.length ? new Error(`${error.message}: ${said.join(' ')}`) : error;
  }
}

/** The fight's answer to the player's action, one call at a time so the page can draw each. */
async function respond(params) {
  let reply = result(call('submit_session_input', params));
  while (reply.running) {
    await new Promise((resolve) => setTimeout(resolve, BETWEEN_CALLS_MS));
    reply = result(call('response_step'));
  }
  return reply;
}

async function answer({ id, method, params }) {
  const reply = { id };
  try {
    reply.result = method === 'submit_session_input' ? await respond(params) : result(call(method, params));
    reply.ok = true;
  } catch (error) {
    reply.ok = false;
    reply.error = { code: error.code || 'lab', message: error.message };
  }
  if (PLAYS.has(method)) reply.ending = result(call('fight_ending', { campaignId }));
  postMessage(reply);
}

addEventListener('message', ({ data }) => {
  if (data.start) {
    start(data.start, data.dice).then(
      () => postMessage({ ready: { campaignId } }),
      // The browser couldn't compile what it was given.
      (error) =>
        postMessage({ failed: error.message, why: error instanceof WebAssembly.CompileError ? 'browser' : why }),
    );
    return;
  }
  answer(data).catch((error) => postMessage({ failed: error.message, why }));
});
