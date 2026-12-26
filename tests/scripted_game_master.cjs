// A Game Master for page tests that play a story: a stand-in model that makes the calls a test gives it.
// The page only ever shows what the player wrote.
const assert = require('node:assert/strict');
const http = require('node:http');

const standin = process.env.SYLVIA_TEST_STANDIN_URL;
const SEAL = /^\[host-seal [0-9a-f]{12}\] /;

/** @typedef {[string, Record<string, unknown>]} Call One of the Game Master's calls: a tool and its arguments. */

/** The Game Master. Its calls reach the stand-in model as `[call:...]` markers, added to the player's
 * newest message on its way there, so the page only ever shows what the player wrote. `think` gives
 * each next call from what has happened so far, or nothing once the reply can end. */
async function gameMaster() {
  /** @type {() => Promise<Call | null | undefined>} */ let think = async () => null;
  /** @type {Map<string, Call[]>} */ const told = new Map();
  /** @type {string[]} */ const missed = [];
  const text = (content) =>
    typeof content === 'string' ? content : (content || []).map((part) => part.text || '').join('');
  /** @param {http.IncomingMessage} request @param {any} body */
  const ask = (request, body) => {
    const { host: _host, 'content-length': _length, ...headers } = request.headers;
    return fetch(`${standin}${request.url}`, {
      method: request.method,
      headers: /** @type {Record<string, string>} */ (headers),
      ...(body ? { body: JSON.stringify(body) } : {}),
    });
  };
  const server = http.createServer(async (request, response) => {
    const chunks = [];
    for await (const chunk of request) chunks.push(chunk);
    const body = request.method === 'POST' ? JSON.parse(Buffer.concat(chunks).toString('utf8')) : null;
    const messages = body?.messages || [];
    const index = messages.findLastIndex((item) => item.role === 'user' && !SEAL.test(text(item.content)));
    let answer, reply;
    if (index < 0) {
      answer = await ask(request, body);
      reply = Buffer.from(await answer.arrayBuffer());
    } else {
      const said = text(messages[index].content);
      const key = `${messages.slice(0, index).filter((item) => item.role === 'user').length} ${said}`;
      const calls = told.get(key) || [];
      told.set(key, calls);
      const play = async () => {
        messages[index].content = `${said} ${calls
          .map(([tool, parameters]) => `[call:${tool} ${JSON.stringify(parameters)}]`)
          .join(' ')}`;
        answer = await ask(request, body);
        reply = Buffer.from(await answer.arrayBuffer());
        return reply.includes('standin-mechanic-');
      };
      const waiting =
        messages.at(-1).role === 'tool' && !String(messages.at(-1).tool_call_id).startsWith('standin-mechanic-');
      if (!(await play()) && !waiting) {
        const call = await think();
        if (call) {
          calls.push(call);
          if (!(await play())) {
            missed.push(call[0]);
            calls.pop();
          }
        }
      }
    }
    response.writeHead(answer.status, { 'content-type': answer.headers.get('content-type') || '' });
    response.end(reply);
  });
  await new Promise((resolve) => server.listen(0, '127.0.0.1', () => resolve(undefined)));
  const address = /** @type {import('node:net').AddressInfo} */ (server.address());
  return {
    url: `http://127.0.0.1:${address.port}`,
    missed,
    /** @param {Call[] | (() => Promise<Call | null | undefined>)} calls */
    plays(calls) {
      const list = Array.isArray(calls) ? [...calls] : null;
      think = list ? async () => list.shift() : /** @type {any} */ (calls);
    },
    close: () => server.close(),
  };
}

/** One owner command, as the page sends it. @param {import('playwright').Page} page */
async function command(page, method, params = {}) {
  const reply = await page.evaluate(
    async ([method, params]) => {
      const response = await fetch('/api/command', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json', 'X-Sylvia-WebUI': '1' },
        body: JSON.stringify({ id: `play-${Date.now()}`, method, params }),
      });
      return response.json();
    },
    [method, params],
  );
  assert.ok(reply.ok !== false, `${method}: ${JSON.stringify(reply).slice(0, 600)}`);
  return reply.result;
}

/** The reply has ended and the page has drawn what it saved. @param {import('playwright').Page} page */
async function settled(page) {
  await page.waitForFunction(
    () => {
      const quiet =
        !document.getElementById('player-input').disabled &&
        !/Sylvia is responding\.|Streaming(?:…|\.\.\.)/.test(document.body.innerText);
      const now = Date.now();
      if (!quiet) window.__quietSince = 0;
      else window.__quietSince ||= now;
      return quiet && now - window.__quietSince >= 2000;
    },
    null,
    { timeout: 120000, polling: 250 },
  );
}

/** The player's own model: the Game Master above, saved and chosen the way the page does it. */
async function useModel(page, gm) {
  await command(page, 'save_provider_settings', {
    provider_id: 'player-model',
    preset_id: 'custom',
    display_name: 'A model',
    base_url: gm.url + new URL(standin).pathname.replace(/\/$/, ''),
    credential: process.env.SYLVIA_TEST_STANDIN_KEY,
    model_id: process.env.SYLVIA_TEST_STANDIN_MODEL,
    model_name: 'A model',
    context_window: 4000000,
    configured_context_window: 1000000,
    max_output_tokens: 4096,
    transport: 'chat_completions',
  });
  const [{ provider_id, model_id }] = await command(page, 'model_choices');
  await command(page, 'set_default_model', { provider_id, model_id });
}

module.exports = { command, gameMaster, settled, useModel };
