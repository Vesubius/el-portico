import test from 'node:test';
import assert from 'node:assert/strict';
import { DraftController } from '../js/draft.js';

function createScheduler() {
  let now = 0;
  let nextId = 1;
  const timers = new Map();
  return {
    setTimeoutFn(fn, ms) {
      const id = nextId;
      nextId += 1;
      timers.set(id, { fn, at: now + ms });
      return id;
    },
    clearTimeoutFn(id) {
      timers.delete(id);
    },
    advance(ms) {
      const target = now + ms;
      for (;;) {
        let foundId = null;
        let found = null;
        for (const [id, timer] of timers) {
          if (timer.at <= target && (!found || timer.at < found.at)) {
            foundId = id;
            found = timer;
          }
        }
        if (!found) break;
        timers.delete(foundId);
        now = found.at;
        found.fn();
      }
      now = target;
    },
    pending() {
      return timers.size;
    },
  };
}

function createDeferredStash() {
  const calls = [];
  const attempts = [];
  return {
    calls,
    attempts,
    stash(payload) {
      calls.push(payload);
      return new Promise((resolve, reject) => {
        attempts.push({ resolve, reject });
      });
    },
  };
}

function createIds(...ids) {
  const queue = [...ids];
  return () => queue.shift();
}

const flushAsync = () => new Promise((resolve) => setImmediate(resolve));

test('the stash fires only after the configured pause and moves captured text to pending', () => {
  const scheduler = createScheduler();
  const deferred = createDeferredStash();
  const controller = new DraftController({
    bookId: 'sombra',
    stash: deferred.stash,
    pauseSeconds: 30,
    newFragmentId: createIds('f1'),
    setTimeoutFn: scheduler.setTimeoutFn,
    clearTimeoutFn: scheduler.clearTimeoutFn,
  });

  controller.setField('outside', 'texto');
  controller.setField('inside', 'respuesta');
  scheduler.advance(29999);
  assert.equal(deferred.calls.length, 0);
  assert.equal(controller.getState().visible.outside, 'texto');
  scheduler.advance(1);
  assert.equal(deferred.calls.length, 1);
  assert.deepEqual(deferred.calls[0], {
    bookId: 'sombra',
    fragmentId: 'f1',
    outside: 'texto',
    inside: 'respuesta',
  });

  const state = controller.getState();
  assert.deepEqual(state.visible, { outside: '', inside: '' });
  assert.deepEqual(state.pending, { outside: 'texto', inside: 'respuesta', failed: false });
  assert.equal(state.hasDraft, false);
});

test('captured text cannot be edited while pending; fresh input stays a separate suffix and no stale duplicate is sent', async () => {
  const scheduler = createScheduler();
  const deferred = createDeferredStash();
  const controller = new DraftController({
    bookId: 'virtud',
    stash: deferred.stash,
    pauseSeconds: 5,
    newFragmentId: createIds('f1'),
    setTimeoutFn: scheduler.setTimeoutFn,
    clearTimeoutFn: scheduler.clearTimeoutFn,
  });

  controller.setField('outside', 'red blue');
  scheduler.advance(5000);
  assert.equal(deferred.calls.length, 1);
  assert.deepEqual(deferred.calls[0], {
    bookId: 'virtud',
    fragmentId: 'f1',
    outside: 'red blue',
    inside: '',
  });

  // The captured field is now a read-only pending view; only the fresh suffix is editable.
  assert.deepEqual(controller.getState().visible, { outside: '', inside: '' });
  assert.deepEqual(controller.getState().pending, {
    outside: 'red blue',
    inside: '',
    failed: false,
  });

  controller.setField('outside', 'red green blue');
  const during = controller.getState();
  assert.deepEqual(during.pending, { outside: 'red blue', inside: '', failed: false });
  assert.deepEqual(during.visible, { outside: 'red green blue', inside: '' });
  assert.equal(during.hasDraft, false);

  deferred.attempts[0].resolve();
  await flushAsync();
  const settled = controller.getState();
  assert.equal(settled.pending, null);
  assert.deepEqual(settled.visible, { outside: 'red green blue', inside: '' });
  assert.equal(settled.hasDraft, true);
  // The original stash is sent exactly once with its original immutable capture.
  assert.equal(deferred.calls.length, 1);
  assert.equal(deferred.calls[0].outside, 'red blue');
});

test('a failed stash exposes the uncommitted pending text, preserves fresh typing and retries with the same fragment id', async () => {
  const scheduler = createScheduler();
  const deferred = createDeferredStash();
  const errors = [];
  const controller = new DraftController({
    bookId: 'superyo',
    stash: deferred.stash,
    pauseSeconds: 30,
    newFragmentId: createIds('f1', 'f2'),
    setTimeoutFn: scheduler.setTimeoutFn,
    clearTimeoutFn: scheduler.clearTimeoutFn,
    onError: (error, phase) => errors.push({ error, phase }),
  });

  controller.setField('outside', 'hola');
  scheduler.advance(30000);
  assert.equal(deferred.calls.length, 1);
  controller.setField('outside', 'nuevo');

  deferred.attempts[0].reject(new Error('sin conexión'));
  await flushAsync();
  assert.equal(errors.length, 1);
  assert.equal(errors[0].phase, 'stash');
  let state = controller.getState();
  assert.deepEqual(state.pending, { outside: 'hola', inside: '', failed: true });
  assert.deepEqual(state.visible, { outside: 'nuevo', inside: '' });
  assert.equal(state.hasDraft, false);

  const retry = controller.retryStash();
  assert.equal(deferred.calls.length, 2);
  assert.equal(deferred.calls[1].fragmentId, 'f1');
  assert.equal(deferred.calls[1].outside, 'hola');
  deferred.attempts[1].resolve();
  assert.equal(await retry, true);
  state = controller.getState();
  assert.equal(state.pending, null);
  assert.deepEqual(state.visible, { outside: 'nuevo', inside: '' });
  assert.equal(state.hasDraft, true);
});

test('leaving a book flushes pending and fresh text as ordered fragments', async () => {
  const scheduler = createScheduler();
  const deferred = createDeferredStash();
  const controller = new DraftController({
    bookId: 'sombra',
    stash: deferred.stash,
    pauseSeconds: 10,
    newFragmentId: createIds('f1', 'f2', 'f3'),
    setTimeoutFn: scheduler.setTimeoutFn,
    clearTimeoutFn: scheduler.clearTimeoutFn,
  });

  controller.setField('outside', 'abc');
  scheduler.advance(10000);
  assert.equal(deferred.calls.length, 1);
  assert.equal(deferred.calls[0].outside, 'abc');

  controller.setField('outside', 'def');
  const flush = controller.flushStash();
  deferred.attempts[0].resolve();
  await flushAsync();
  assert.equal(deferred.calls.length, 2);
  assert.equal(deferred.calls[1].fragmentId, 'f2');
  assert.equal(deferred.calls[1].outside, 'def');
  deferred.attempts[1].resolve();
  assert.equal(await flush, true);
  const state = controller.getState();
  assert.equal(state.pending, null);
  assert.deepEqual(state.visible, { outside: '', inside: '' });
  assert.equal(state.hasDraft, true);
  assert.equal(scheduler.pending(), 0);
});

test('settleForSeal waits for pending stash and keeps fresh suffix only for the final fragment', async () => {
  const scheduler = createScheduler();
  const deferred = createDeferredStash();
  const controller = new DraftController({
    bookId: 'virtud',
    stash: deferred.stash,
    pauseSeconds: 2,
    newFragmentId: createIds('f1', 'f2'),
    setTimeoutFn: scheduler.setTimeoutFn,
    clearTimeoutFn: scheduler.clearTimeoutFn,
  });

  controller.setField('outside', 'uno');
  scheduler.advance(2000);
  controller.setField('outside', 'dos');
  const settle = controller.settleForSeal();
  deferred.attempts[0].resolve();
  assert.equal(await settle, true);
  assert.equal(deferred.calls.length, 1);
  assert.equal(deferred.calls[0].outside, 'uno');
  const state = controller.getState();
  assert.equal(state.pending, null);
  assert.deepEqual(state.visible, { outside: 'dos', inside: '' });
  assert.equal(state.hasDraft, true);
  assert.equal(scheduler.pending(), 0);
});

test('settleForSeal refuses to seal when a failed pending stash cannot be retried and preserves both texts', async () => {
  const scheduler = createScheduler();
  const deferred = createDeferredStash();
  const controller = new DraftController({
    bookId: 'sombra',
    stash: deferred.stash,
    pauseSeconds: 2,
    newFragmentId: createIds('f1'),
    setTimeoutFn: scheduler.setTimeoutFn,
    clearTimeoutFn: scheduler.clearTimeoutFn,
  });

  controller.setField('inside', 'quiero');
  scheduler.advance(2000);
  controller.setField('inside', 'quiero más');
  deferred.attempts[0].reject(new Error('disk full'));
  await flushAsync();

  const settle = controller.settleForSeal();
  assert.equal(deferred.calls.length, 2);
  assert.equal(deferred.calls[1].fragmentId, 'f1');
  assert.equal(deferred.calls[1].inside, 'quiero');
  deferred.attempts[1].reject(new Error('disk full'));
  assert.equal(await settle, false);
  const state = controller.getState();
  assert.deepEqual(state.pending, { outside: '', inside: 'quiero', failed: true });
  assert.deepEqual(state.visible, { outside: '', inside: 'quiero más' });
  assert.equal(state.hasDraft, false);
});

test('clearAfterSeal clears the sheet, pending state, draft flag and pending timer only after a durable seal', () => {
  const scheduler = createScheduler();
  const deferred = createDeferredStash();
  const controller = new DraftController({
    bookId: 'sombra',
    stash: deferred.stash,
    pauseSeconds: 30,
    newFragmentId: createIds('f1'),
    setTimeoutFn: scheduler.setTimeoutFn,
    clearTimeoutFn: scheduler.clearTimeoutFn,
  });

  controller.setField('outside', 'algo');
  controller.setHasDraft(true);
  assert.equal(scheduler.pending(), 1);
  controller.clearAfterSeal();
  const state = controller.getState();
  assert.deepEqual(state.visible, { outside: '', inside: '' });
  assert.equal(state.pending, null);
  assert.equal(state.hasDraft, false);
  assert.equal(scheduler.pending(), 0);
  assert.equal(deferred.calls.length, 0);
});

test('changing the pause preference reschedules an active hidden-save timer', () => {
  const scheduler = createScheduler();
  const deferred = createDeferredStash();
  const controller = new DraftController({
    bookId: 'sombra',
    stash: deferred.stash,
    pauseSeconds: 30,
    newFragmentId: createIds('f1'),
    setTimeoutFn: scheduler.setTimeoutFn,
    clearTimeoutFn: scheduler.clearTimeoutFn,
  });

  controller.setField('outside', 'pausa');
  scheduler.advance(29000);
  controller.setPauseSeconds(10);
  scheduler.advance(9999);
  assert.equal(deferred.calls.length, 0);
  scheduler.advance(1);
  assert.equal(deferred.calls.length, 1);
  assert.equal(deferred.calls[0].outside, 'pausa');
});
