import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { dirname, join } from 'node:path';
import { DEFAULT_BOOKS } from '../js/model.js';

const here = dirname(fileURLToPath(import.meta.url));
const webRoot = join(here, '..');
const read = (...parts) => readFileSync(join(webRoot, ...parts), 'utf8');

test('writer heading is the dynamic book label and not a secondary sentence', () => {
  const index = read('index.html');
  const headingMatch = index.match(/<h2 id="writer-heading"[^>]*>([\s\S]*?)<\/h2>/);
  assert.ok(headingMatch, 'writer heading must exist');
  const heading = headingMatch[1];
  assert.match(heading, /Escribiendo en:/);
  assert.match(heading, /id="writer-book"/);

  const chamberSub = index.match(/<p class="chamber-sub">([\s\S]*?)<\/p>/);
  assert.ok(chamberSub, 'writer subtitle must exist');
  assert.doesNotMatch(chamberSub[1], /Escribís en|id="writer-book"/);
});

test('all default book names are sourced from state and the writer label has one overwrite path', () => {
  const app = read('js', 'app.js');
  assert.match(app, /writerBook\.textContent = book\.name;/);
  const assignments = [...app.matchAll(/writerBook\.textContent\s*=/g)];
  assert.equal(assignments.length, 1, 'writer book label must have one update path');

  const updateStart = app.indexOf('function updateWriterBookLabel()');
  assert.ok(updateStart > 0);
  const updateEnd = app.indexOf('}', updateStart);
  const updateBody = app.slice(updateStart, updateEnd);
  assert.match(updateBody, /const book = getBook\(currentBookId\);/);
  assert.match(updateBody, /writerBook\.textContent = book\.name;/);

  for (const functionName of ['function handleState', 'function renderReader', 'async function enterWriter']) {
    const start = app.indexOf(functionName);
    assert.ok(start > 0, `${functionName} must exist`);
    const body = app.slice(start, start + 4000);
    assert.match(body, /updateWriterBookLabel\(\)/, `${functionName} must refresh the writer book label`);
  }

  const renameStart = app.indexOf('async function handleRenameSubmit');
  assert.ok(renameStart > 0);
  const renameBody = app.slice(renameStart, renameStart + 1800);
  assert.match(renameBody, /handleState\(raw\)/, 'rename must refresh state and writer label');
});

test('all default names and a renamed name are valid labels with no hardcoded writer fallback after boot', () => {
  const names = [...DEFAULT_BOOKS.map((book) => book.name), 'Cuaderno de la tarde'];
  assert.deepEqual(names.slice(0, 3), ['Mi Sombra', 'Mi Virtud', 'Mi Super Yo']);
  for (const name of names) {
    assert.ok(name.trim().length > 0 && name.length <= 60);
  }
  const app = read('js', 'app.js');
  assert.doesNotMatch(app, /writerBook\.textContent\s*=\s*['"`]/);
});
