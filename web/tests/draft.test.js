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

test('no visible countdown is shown and the stash fires only after the configured pause', () => {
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
});

test('stashed text is cleared only after the durable stash resolves and racing typed text survives', async () => {
  const scheduler = createScheduler();
  const deferred = createDeferredStash();
  let stashedEvents = 0;
  const controller = new DraftController({
    bookId: 'virtud',
    stash: deferred.stash,
    pauseSeconds: 5,
    newFragmentId: createIds('f1'),
    setTimeoutFn: scheduler.setTimeoutFn,
    clearTimeoutFn: scheduler.clearTimeoutFn,
    onStashSaved: () => {
      stashedEvents += 1;
    },
  });

  controller.setField('outside', 'texto');
  controller.setField('inside', 'respuesta');
  scheduler.advance(5000);
  assert.equal(deferred.calls.length, 1);

  controller.setField('outside', 'texto con más');
  assert.equal(controller.getState().visible.outside, 'texto con más');
  assert.equal(controller.getState().visible.inside, 'respuesta');
  assert.equal(controller.hasDraft, false);
  assert.equal(stashedEvents, 0);

  deferred.attempts[0].resolve();
  await flushAsync();

  const state = controller.getState();
  assert.equal(state.visible.outside, ' con más');
  assert.equal(state.visible.inside, '');
  assert.equal(state.hasDraft, true);
  assert.equal(stashedEvents, 1);
});

test('a failed stash keeps the text and retries with the same fragment id without losing new input', async () => {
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
  assert.deepEqual(deferred.calls[0], {
    bookId: 'superyo',
    fragmentId: 'f1',
    outside: 'hola',
    inside: '',
  });

  deferred.attempts[0].reject(new Error('sin conexión'));
  await flushAsync();
  assert.equal(errors.length, 1);
  assert.equal(errors[0].phase, 'stash');
  assert.equal(controller.getState().visible.outside, 'hola');
  assert.equal(controller.hasDraft, false);

  controller.setField('outside', 'hola nuevo');
  const retry = controller.retryStash();
  assert.equal(deferred.calls.length, 2);
  assert.equal(deferred.calls[1].fragmentId, 'f1');
  assert.equal(deferred.calls[1].outside, 'hola');
  deferred.attempts[1].resolve();
  assert.equal(await retry, true);
  assert.equal(controller.getState().visible.outside, ' nuevo');
  assert.equal(controller.hasDraft, true);
});

test('leaving a book flushes every stashed fragment including text typed during an in-flight save', async () => {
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

  controller.setField('outside', 'abcdef');
  const flush = controller.flushStash();
  deferred.attempts[0].resolve();
  await flushAsync();
  assert.equal(deferred.calls.length, 2);
  assert.equal(deferred.calls[1].outside, 'def');
  deferred.attempts[1].resolve();
  assert.equal(await flush, true);
  assert.equal(controller.getState().visible.outside, '');
  assert.equal(controller.hasDraft, true);
  assert.equal(scheduler.pending(), 0);
});

test('settleForSeal waits for an in-flight stash and does not stash the final suffix again', async () => {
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
  controller.setField('outside', 'uno dos');
  const settle = controller.settleForSeal();
  deferred.attempts[0].resolve();
  assert.equal(await settle, true);
  assert.equal(deferred.calls.length, 1);
  assert.equal(controller.getState().visible.outside, ' dos');
  assert.equal(controller.getState().hasDraft, true);
  assert.equal(scheduler.pending(), 0);
});

test('settleForSeal refuses to seal when a pending stash retry fails and preserves the sheet', async () => {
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
  deferred.attempts[0].reject(new Error('disk full'));
  await flushAsync();
  assert.equal(controller.getState().visible.inside, 'quiero');

  const settle = controller.settleForSeal();
  assert.equal(deferred.calls.length, 2);
  assert.equal(deferred.calls[1].fragmentId, 'f1');
  deferred.attempts[1].reject(new Error('disk full'));
  assert.equal(await settle, false);
  assert.equal(controller.getState().visible.inside, 'quiero');
  assert.equal(controller.hasDraft, false);
});

test('clearAfterSeal clears the sheet, draft flag and pending timer only after a durable seal', async () => {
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
  assert.equal(state.visible.outside, '');
  assert.equal(state.visible.inside, '');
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
