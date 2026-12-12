// The page scripts that type-check under TypeScript's full strict mode (jsconfig.strict.json) stay
// clean. check.sh's tsc run uses jsconfig.json, which every script passes; strict mode is taken up
// one script at a time, and a script joins STRICT once it has no strict errors.
'use strict';
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const ts = require('typescript');

const frontend = path.join(__dirname, '../src-tauri/frontend');
const STRICT = [
  'action-queue.js',
  'app-state.js',
  'app.js',
  'audit.js',
  'campaign-actions.js',
  'campaign-construction.js',
  'campaign-index.js',
  'campaign-plan-browser.js',
  'campaign-records.js',
  'campaign-rules-update.js',
  'character-chat.js',
  'chat-start.js',
  'desktop-drafts.js',
  'desktop-updates.js',
  'dictation-controls.js',
  'dictation.js',
  'dom.js',
  'game-panels.js',
  'host-commands.js',
  'local-diagnostics.js',
  'network-graph.js',
  'one-prompt.js',
  'panel-cards.js',
  'panel-host.js',
  'panel-looks.js',
  'panel-workspace.js',
  'piece-table.js',
  'play-loop.js',
  'ready-campaigns.js',
  'result-cards.js',
  'rig-motion.js',
  'ruleset-browser.js',
  'session-activity.js',
  'session-render.js',
  'session-view.js',
  'settings-models.js',
  'settings-providers.js',
  'shell.js',
  'shot-playback.js',
  'support-report.js',
  'tactical-map.js',
  'tile-faces.js',
  'tile-table.js',
  'tutorials.js',
  'update-recovery.js',
  'webui-bridge.js',
  'webui-mobile.js',
];

function strictErrors() {
  const configPath = path.join(frontend, 'jsconfig.strict.json');
  const { config, error } = ts.readConfigFile(configPath, ts.sys.readFile);
  assert.equal(error, undefined);
  const parsed = ts.parseJsonConfigFileContent(config, ts.sys, frontend, undefined, configPath);
  assert.deepEqual(parsed.errors, []);
  const program = ts.createProgram(parsed.fileNames, parsed.options);
  const errors = new Map();
  for (const diagnostic of ts.getPreEmitDiagnostics(program)) {
    const name = diagnostic.file ? path.basename(diagnostic.file.fileName) : '(config)';
    const { line } = diagnostic.file ? diagnostic.file.getLineAndCharacterOfPosition(diagnostic.start) : { line: -1 };
    const lines = errors.get(name) || [];
    lines.push(`${name}:${line + 1} ${ts.flattenDiagnosticMessageText(diagnostic.messageText, '\n')}`);
    errors.set(name, lines);
  }
  return errors;
}

test('the strict page scripts have no strict type errors, and a clean script is listed', () => {
  const errors = strictErrors();
  const listed = STRICT.flatMap((name) => errors.get(name) || []);
  assert.deepEqual(listed, [], 'a STRICT script has strict errors');
  assert.deepEqual(errors.get('(config)') || [], []);
  const scripts = fs.readdirSync(frontend).filter((name) => name.endsWith('.js'));
  for (const name of STRICT) assert.ok(scripts.includes(name), `${name} is not a page script`);
  const clean = scripts.filter((name) => !STRICT.includes(name) && !errors.has(name));
  assert.deepEqual(clean, [], 'these scripts are strict-clean: add them to STRICT');
});
