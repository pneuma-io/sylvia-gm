// ESLint for the page scripts (src-tauri/frontend/*.js): ESLint's recommended core rules.
// Run from the checkout: node tests/node_modules/eslint/bin/eslint.js -c tests/eslint.config.mjs
// check.sh's frontend part runs it. Undefined names are tsc's to report (every page script is
// under @ts-check), so `no-undef` is off.
import js from '@eslint/js';

// An error on the page comes with "Report a problem" (`say`, `problem` and `reportMarkup` in dom.js).
// The scripts don't see each other's types, so these rules refuse one shown as plain text: an error
// given to `textContent`, and a sentence of the page's own where something was caught.
const ERRORS = '/^(friendlyCommandError|uploadCommandError|ownerErrorText|ownerWords|problem)$/';
const LINES =
  '/^(say|setInlineStatus|selectedStatus|status|setCampaignDataStatus|setPackageInstallStatus|setCharacterCardOutcome|resetRulesetBrowser)$/';
const message = 'Show an error with say() or a status line and problem(), so the player can report it (dom.js).';
const errorsWithoutALink = [
  `AssignmentExpression[left.property.name='textContent'] CallExpression[callee.name=${ERRORS}]`,
  ...['CatchClause', "CallExpression[callee.property.name='catch'] > :function"].flatMap((caught) => [
    `${caught} AssignmentExpression[left.property.name='textContent']`,
    `${caught} CallExpression[callee.name=${LINES}] > :matches(Literal[value=/ /], TemplateLiteral, ConditionalExpression:not(:has(CallExpression[callee.name=${ERRORS}])))`,
  ]),
].map((selector) => ({ selector, message }));

export default [
  js.configs.recommended,
  {
    files: ['src-tauri/frontend/*.js'],
    languageOptions: { ecmaVersion: 2022, sourceType: 'script' },
    linterOptions: { reportUnusedDisableDirectives: 'error' },
    rules: { 'no-undef': 'off', 'no-restricted-syntax': ['error', ...errorsWithoutALink] },
  },
  {
    // Read by browsers too old for the rest.
    files: ['lab/page/can-run.js'],
    languageOptions: { ecmaVersion: 5, sourceType: 'script' },
    linterOptions: { reportUnusedDisableDirectives: 'error' },
    rules: { 'no-undef': 'off' },
  },
  {
    files: ['lab/page/lab.js'],
    languageOptions: { ecmaVersion: 2022, sourceType: 'script' },
    linterOptions: { reportUnusedDisableDirectives: 'error' },
    rules: { 'no-undef': 'off' },
  },
  {
    files: ['lab/page/worker.js'],
    languageOptions: { ecmaVersion: 2022, sourceType: 'module' },
    linterOptions: { reportUnusedDisableDirectives: 'error' },
    rules: { 'no-undef': 'off' },
  },
];
