import test from 'node:test';
import assert from 'node:assert/strict';
import { BridgeError, createBridge, safeErrorMessage } from '../js/bridge.js';

test('bridge sends the single journal command with action and payload', async () => {
  const calls = [];
  const bridge = createBridge(async (...args) => {
    calls.push(args);
    return { saved: true };
  });

  const result = await bridge.call('stash', {
    bookId: 'sombra',
    fragmentId: 'f1',
    outside: 'texto',
    inside: '',
  });

  assert.deepEqual(result, { saved: true });
  assert.equal(calls.length, 1);
  assert.deepEqual(calls[0], [
    'journal',
    {
      action: 'stash',
      payload: { bookId: 'sombra', fragmentId: 'f1', outside: 'texto', inside: '' },
    },
  ]);
});

test('bridge defaults missing payloads to an object and rejects when native invoke is absent', async () => {
  const calls = [];
  const bridge = createBridge(async (...args) => {
    calls.push(args);
    return {};
  });
  await bridge.call('state');
  assert.deepEqual(calls[0], ['journal', { action: 'state', payload: {} }]);

  const unavailable = createBridge(null);
  await assert.rejects(() => unavailable.call('state', {}), (error) => {
    assert.ok(error instanceof BridgeError);
    assert.match(error.message, /aplicación nativa/);
    return true;
  });
});

test('safeErrorMessage extracts only user-safe strings and falls back generically', () => {
  assert.equal(safeErrorMessage('La clave no es válida.'), 'La clave no es válida.');
  assert.equal(safeErrorMessage({ message: 'No se pudo guardar.' }), 'No se pudo guardar.');
  assert.equal(safeErrorMessage(new Error('Fallo de red.')), 'Fallo de red.');
  assert.equal(safeErrorMessage(''), 'No se pudo completar la operación.');
  assert.equal(safeErrorMessage(null), 'No se pudo completar la operación.');
});
