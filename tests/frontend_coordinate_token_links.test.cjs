const assert = require('node:assert/strict');
const { runFrontend } = require('./frontend_sources.cjs');

// Links between tokens draw one line per link that ends at another token on the map.
const sandbox = {window: {}, document: {addEventListener() {}}};
runFrontend(sandbox, { expose: { tokenLinkQA: ['tacticalLinkMarkup', 'tacticalEntityLinks'] } });
const draw = sandbox.window.tokenLinkQA.tacticalLinkMarkup;
const linksOf = sandbox.window.tokenLinkQA.tacticalEntityLinks;
const dimensions = {width: 10, height: 10, lower: [0, 0, 0], upper: [50, 50, 20], cellSize: 5};
const wizard = {id: 'wizard', position: [2.5, 2.5, 0], display: {label: 'Wizard', kind: 'unit', links: [
  {to: 'goblin', kind: 'hex', state: 'steady'},
  {to: 'wizard', kind: 'self'},
  {to: 'elsewhere', kind: 'tether'},
]}};
const goblin = {id: 'goblin', position: [12.5, 7.5, 0], display: {label: 'Goblin', kind: 'unit'}};

const markup = draw({entities: [wizard, goblin]}, dimensions);
assert.equal((markup.match(/<line\b/g) || []).length, 1);
assert(markup.includes('data-link-from="wizard" data-link-to="goblin" data-link-kind="hex" data-link-state="steady"'));
assert(markup.includes('x1="16.0" y1="16.0" x2="80.0" y2="48.0"'));
assert(markup.includes('aria-hidden="true"'));

// No links, no layer; names and kinds are escaped.
assert.equal(draw({entities: [goblin]}, dimensions), '');
assert.equal(draw({}, dimensions), '');
const hostile = {...wizard, display: {...wizard.display, links: [{to: 'goblin', kind: '"><img src=x>'}]}};
const escaped = draw({entities: [hostile, goblin]}, dimensions);
assert(!escaped.includes('<img') && escaped.includes('&lt;img'));

// The screen-reader label names each drawn link's other end.
assert.deepEqual(linksOf(wizard, [wizard, goblin]).map(({link, other}) => [link.kind, other.id]), [['hex', 'goblin']]);
process.stdout.write('Token links draw one line between known tokens, skip the rest, and are escaped.\n');
