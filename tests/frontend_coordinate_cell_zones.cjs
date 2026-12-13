const assert = require('node:assert/strict');
const { runFrontend } = require('./frontend_sources.cjs');

// A zone made of grid cells (#934) draws one tile per cell, named once, and joins the legend.
const sandbox = {window: {}, document: {addEventListener() {}}};
runFrontend(sandbox, { expose: { cellZoneQA: ['tacticalCellZoneMarkup', 'tacticalZoneLegend'] } });
const draw = sandbox.window.cellZoneQA.tacticalCellZoneMarkup;
const legend = sandbox.window.cellZoneQA.tacticalZoneLegend;
const dimensions = {width: 10, height: 10, lower: [0, 0, 0], upper: [50, 50, 20], cellSize: 5};
const web = {shape: {kind: 'cells', cells: [[2, 2], [3, 2], [3, 3]], elevation: 0, height: 10},
  display: {label: 'Web', state: 'intact'}};

const markup = draw(web, dimensions);
assert.equal((markup.match(/<span\b/g) || []).length, 3);
assert.equal((markup.match(/aria-label="Web · intact"/g) || []).length, 1);
assert.equal((markup.match(/aria-hidden="true"/g) || []).length, 2);
assert(markup.includes('left:64px;top:64px;width:32px;height:32px'));
assert(markup.includes('left:96px;top:96px;width:32px;height:32px'));
assert(markup.includes('tactical-zone tactical-zone-cell'));

// Malformed cells are skipped; labels are escaped.
assert.equal(draw({...web, shape: {kind: 'cells', cells: [[1.5, 2], 'x', [1]]}}, dimensions), '');
const escaped = draw({...web, display: {label: '<img src=x>', state: ''}}, dimensions);
assert(!escaped.includes('<img') && escaped.includes('&lt;img'));

assert.equal((legend([web]).match(/<li\b/g) || []).length, 1);
process.stdout.write('Cell-set zones draw one tile per cell, named once, escaped, and join the map legend.\n');
