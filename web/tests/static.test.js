import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { dirname, join } from 'node:path';

const here = dirname(fileURLToPath(import.meta.url));
const webRoot = join(here, '..');
const read = (...parts) => readFileSync(join(webRoot, ...parts), 'utf8');

const ALLOWED_ACTIONS = new Set([
  'state',
  'sign_up',
  'sign_in',
  'create_key',
  'unlock',
  'sign_out',
  'set_pause',
  'rename_book',
  'stash',
  'has_draft',
  'seal_now',
  'list_entries',
  'sync',
]);

test('frontend source uses only the documented journal actions', () => {
  const app = read('js', 'app.js');
  const used = new Set();
  for (const match of app.matchAll(/bridge\.call\(\s*['"]([a-z_]+)['"]/g)) {
    used.add(match[1]);
  }
  assert.ok(used.size > 0);
  for (const action of used) {
    assert.ok(ALLOWED_ACTIONS.has(action), `unexpected action ${action}`);
  }

  const contract = read('bridge.md');
  for (const action of ALLOWED_ACTIONS) {
    assert.match(contract, new RegExp('`' + action + '`'), `bridge.md must document ${action}`);
  }
});

test('frontend code never logs secrets or keeps data in browser storage', () => {
  for (const file of ['js/app.js', 'js/bridge.js', 'js/draft.js', 'js/model.js']) {
    const source = read(file);
    assert.doesNotMatch(source, /console\s*\./, `${file} must not log`);
    assert.doesNotMatch(source, /\blocalStorage\b|\bsessionStorage\b/, `${file} must not use browser storage`);
  }
});

test('production UI keeps real data only and has no demo pages or simulated close', () => {
  const index = read('index.html');
  const app = read('js', 'app.js');
  const combined = `${index}\n${app}`;
  assert.doesNotMatch(combined, /demostraci[oó]n/i);
  assert.doesNotMatch(combined, /Reabrir/i);
  assert.doesNotMatch(combined, /página de muestra|hoja de muestra|Muestra/i);
  assert.doesNotMatch(combined, /close_app/);
  assert.match(index, /id="reader-empty"/);
  assert.match(app, /Todavía no hay hojas selladas/);
});

test('static assets stay local and unbundled', () => {
  const index = read('index.html');
  assert.match(index, /href="\.\/styles\.css"/);
  assert.match(index, /src="\.\/js\/app\.js"/);
  assert.doesNotMatch(index, /https?:\/\//);
  assert.doesNotMatch(read('styles.css'), /url\(\s*['"]?https?:/);
});

test('pending captured text is rendered as a read-only view separate from fresh editable fields', () => {
  const index = read('index.html');
  const app = read('js', 'app.js');
  const start = index.indexOf('id="pending-draft"');
  const end = index.indexOf('class="chamber-fields"');
  assert.ok(start > 0 && end > start, 'pending view must precede editable fields');
  const pendingMarkup = index.slice(start, end);
  assert.match(pendingMarkup, /id="pending-outside"/);
  assert.match(pendingMarkup, /id="pending-inside"/);
  assert.doesNotMatch(pendingMarkup, /<(input|textarea)\b/, 'pending captured text must not be editable');
  assert.match(app, /Guardando detrás de la hoja/);
  assert.match(app, /No se pudo guardar este texto/);
});

test('user account and independent key recovery UX are present', () => {
  const index = read('index.html');
  for (const id of [
    'auth-screen',
    'signin-form',
    'signup-form',
    'create-key-screen',
    'create-key-button',
    'recovery-kit-screen',
    'recovery-key-output',
    'unlock-screen',
    'unlock-form',
    'unlock-create-key',
  ]) {
    assert.match(index, new RegExp(`id="${id}"`), `missing #${id}`);
  }
  const app = read('js', 'app.js');
  assert.doesNotMatch(app, /console\./);
});
