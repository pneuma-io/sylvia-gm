// ESLint for the page scripts (src-tauri/frontend/*.js): ESLint's recommended core rules.
// Run from the checkout: node tests/node_modules/eslint/bin/eslint.js -c tests/eslint.config.mjs
// check.sh's frontend part runs it. Undefined names are tsc's to report (every page script is
// under @ts-check), so `no-undef` is off.
import js from '@eslint/js';

export default [
  js.configs.recommended,
  {
    files: ['src-tauri/frontend/*.js'],
    languageOptions: { ecmaVersion: 2022, sourceType: 'script' },
    linterOptions: { reportUnusedDisableDirectives: 'error' },
    rules: { 'no-undef': 'off' },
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
