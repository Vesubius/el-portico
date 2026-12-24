import test from 'node:test';
import assert from 'node:assert/strict';
import {
  DEFAULT_BOOKS,
  MAX_PAUSE_SECONDS,
  MAX_BOOK_NAME_LENGTH,
  normalizeBooks,
  normalizePauseSeconds,
  parsePauseInput,
  resolvePauseCommit,
  stripCapturedField,
  validateBookName,
} from '../js/model.js';

test('default books keep the required Spanish names and fixed ids', () => {
  assert.deepEqual(
    DEFAULT_BOOKS.map((book) => [book.id, book.name]),
    [
      ['sombra', 'Mi Sombra'],
      ['virtud', 'Mi Virtud'],
      ['superyo', 'Mi Super Yo'],
    ],
  );
});

test('normalizeBooks accepts renamed books and falls back per fixed id', () => {
  const books = normalizeBooks([
    { id: 'virtud', name: '  Mi Medida  ' },
    { id: 'desconocido', name: 'No existe' },
  ]);
  assert.deepEqual(
    books.map((book) => [book.id, book.name]),
    [
      ['sombra', 'Mi Sombra'],
      ['virtud', 'Mi Medida'],
      ['superyo', 'Mi Super Yo'],
    ],
  );
});

test('validateBookName trims, rejects blank names and enforces the 60 character limit', () => {
  assert.deepEqual(validateBookName('  Mi Super Yo  '), { ok: true, name: 'Mi Super Yo', error: '' });
  assert.equal(validateBookName('   ').ok, false);
  assert.equal(validateBookName('x'.repeat(MAX_BOOK_NAME_LENGTH)).ok, true);
  assert.equal(validateBookName('x'.repeat(MAX_BOOK_NAME_LENGTH + 1)).ok, false);
});

test('pause preference accepts whole seconds from 1 to 30 only', () => {
  assert.equal(MAX_PAUSE_SECONDS, 30);
  assert.deepEqual(parsePauseInput('1'), { ok: true, value: 1, error: '' });
  assert.deepEqual(parsePauseInput('30'), { ok: true, value: 30, error: '' });
  assert.equal(parsePauseInput('0').ok, false);
  assert.equal(parsePauseInput('31').ok, false);
  assert.equal(parsePauseInput('2.5').ok, false);
  assert.equal(parsePauseInput('abc').ok, false);
  assert.equal(parsePauseInput('').ok, false);
});

test('resolvePauseCommit clamps out of range values and reverts invalid input', () => {
  assert.deepEqual(resolvePauseCommit('15', 30), { value: 15, message: '', adjusted: false });
  assert.equal(resolvePauseCommit('31', 30).value, 30);
  assert.match(resolvePauseCommit('31', 30).message, /Ajustado a 30 s/);
  assert.equal(resolvePauseCommit('0', 30).value, 1);
  assert.match(resolvePauseCommit('0', 30).message, /Ajustado a 1 s/);
  assert.equal(resolvePauseCommit('2.6', 30).value, 3);
  assert.equal(resolvePauseCommit('', 12).value, 12);
  assert.match(resolvePauseCommit('', 12).message, /Valor inválido/);
  assert.equal(normalizePauseSeconds(99), 30);
  assert.equal(normalizePauseSeconds(0), 1);
  assert.equal(normalizePauseSeconds('nope'), 30);
});

test('stripCapturedField clears only the durable captured prefix and preserves racing text', () => {
  assert.equal(stripCapturedField('texto', 'texto'), '');
  assert.equal(stripCapturedField('texto nuevo', 'texto'), ' nuevo');
  assert.equal(stripCapturedField('texto editado', 'texto'), ' editado');
  assert.equal(stripCapturedField('otra versión', 'texto'), 'otra versión');
  assert.equal(stripCapturedField('nuevo', ''), 'nuevo');
  assert.equal(stripCapturedField('', 'texto'), '');
});
