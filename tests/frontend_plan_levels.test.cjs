// The level or levels an adventure is written for, from its public listing or from the Plan itself.
'use strict';

const { test } = require('node:test');
const assert = require('node:assert/strict');
const { writtenFor, writtenForLevels } = require('../src-tauri/frontend/campaign-plan-browser.js');

test('a Plan says its level, or the levels it runs between, wherever they were read', () => {
  const listed = (recommended_level, more = {}) => ({ browsing: { recommended_level }, ...more });
  for (const [what, plan, words, numbers] of [
    ['a listed level', listed('2'), 'level 2', [2]],
    ['a listed span', listed('1–12 (milestones)', { starting_level: 1 }), 'levels 1–12 (milestones)', [1, 12]],
    ['a saved adventure that stays at its level', { starting_level: 2 }, 'level 2', [2]],
    ['a saved adventure whose party rises', { starting_level: 1, maximum_level: 8 }, 'levels 1–8', [1, 8]],
    ['a highest level that is no higher', { starting_level: 3, maximum_level: 3 }, 'level 3', [3]],
    ['a highest level alone', { maximum_level: 8 }, '', []],
    ['neither', { browsing: {} }, '', []],
    ['no Plan', null, '', []],
  ]) {
    assert.equal(writtenFor(plan), words, what);
    assert.deepEqual(writtenForLevels(plan), numbers, what);
  }
});
