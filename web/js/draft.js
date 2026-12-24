import {
  FIELD_ORDER,
  emptyVisible,
  hasVisibleContent,
  normalizePauseSeconds,
} from './model.js';

export function createFragmentId() {
  const cryptoObj = typeof globalThis !== 'undefined' ? globalThis.crypto : null;
  if (cryptoObj && typeof cryptoObj.randomUUID === 'function') {
    return cryptoObj.randomUUID();
  }
  const bytes = new Uint8Array(16);
  if (cryptoObj && typeof cryptoObj.getRandomValues === 'function') {
    cryptoObj.getRandomValues(bytes);
  } else {
    for (let index = 0; index < bytes.length; index += 1) {
      bytes[index] = Math.floor(Math.random() * 256);
    }
  }
  return Array.from(bytes, (byte) => byte.toString(16).padStart(2, '0')).join('');
}

function copyPending(pending) {
  if (!pending) return null;
  return {
    outside: pending.captured.outside,
    inside: pending.captured.inside,
    failed: Boolean(pending.failed),
  };
}

export class DraftController {
  constructor({
    bookId,
    stash,
    pauseSeconds = 30,
    newFragmentId = createFragmentId,
    onUpdate = () => {},
    onStashSaved = () => {},
    onError = () => {},
    setTimeoutFn = (fn, ms) => globalThis.setTimeout(fn, ms),
    clearTimeoutFn = (id) => globalThis.clearTimeout(id),
  }) {
    if (!bookId) throw new Error('bookId is required');
    if (typeof stash !== 'function') throw new Error('stash callback is required');
    this.bookId = bookId;
    this._stash = stash;
    this._newFragmentId = newFragmentId;
    this._onUpdate = onUpdate;
    this._onStashSaved = onStashSaved;
    this._onError = onError;
    this._setTimeout = setTimeoutFn;
    this._clearTimeout = clearTimeoutFn;

    this.pauseSeconds = normalizePauseSeconds(pauseSeconds);
    this.visible = emptyVisible();
    this.hasDraft = false;
    this.pending = null;
    this._stashTimer = null;
    this._stashPromise = null;
    this._disposed = false;
  }

  getState() {
    return {
      visible: { outside: this.visible.outside, inside: this.visible.inside },
      pending: copyPending(this.pending),
      hasDraft: this.hasDraft,
    };
  }

  hasVisibleContent() {
    return hasVisibleContent(this.visible);
  }

  hasPending() {
    return Boolean(this.pending);
  }

  hasAnyContent() {
    return this.hasVisibleContent() || this.hasPending() || this.hasDraft;
  }

  isStashing() {
    return Boolean(this._stashPromise);
  }

  setPauseSeconds(seconds) {
    this.pauseSeconds = normalizePauseSeconds(seconds);
    if (this._stashTimer !== null && this.hasVisibleContent()) {
      this._scheduleStashTimer();
    }
  }

  setHasDraft(hasDraft) {
    const next = Boolean(hasDraft);
    if (this.hasDraft === next) return;
    this.hasDraft = next;
    this._emitUpdate();
  }

  setField(field, value) {
    if (this._disposed) return;
    if (!FIELD_ORDER.includes(field)) return;
    const next = String(value ?? '');
    if (this.visible[field] === next) return;
    this.visible[field] = next;
    this._emitUpdate();
    this._scheduleStashTimer();
  }

  cancelTimer() {
    this._clearStashTimer();
  }

  stashNow() {
    if (this._stashPromise) return this._stashPromise;
    if (this._disposed) return Promise.resolve(true);

    if (this.pending) {
      return this._attemptPending();
    }

    const captured = Object.freeze({
      outside: this.visible.outside,
      inside: this.visible.inside,
    });
    if (!hasVisibleContent(captured)) return Promise.resolve(true);

    this._clearStashTimer();
    this.pending = {
      fragmentId: this._newFragmentId(),
      captured,
      failed: false,
    };
    this.visible = emptyVisible();
    this._emitUpdate();
    return this._attemptPending();
  }

  _attemptPending() {
    if (this._stashPromise) return this._stashPromise;
    const pending = this.pending;
    if (!pending) return Promise.resolve(true);
    if (this._disposed) return Promise.resolve(true);

    pending.failed = false;
    this._emitUpdate();
    const promise = this._runStash(pending).finally(() => {
      if (this._stashPromise === promise) {
        this._stashPromise = null;
      }
    });
    this._stashPromise = promise;
    return promise;
  }

  async _runStash(pending) {
    try {
      await this._stash({
        bookId: this.bookId,
        fragmentId: pending.fragmentId,
        outside: pending.captured.outside,
        inside: pending.captured.inside,
      });
    } catch (error) {
      if (!this._disposed) {
        if (this.pending === pending) {
          pending.failed = true;
          this._emitUpdate();
        }
        this._onError(error, 'stash');
      }
      return false;
    }

    if (this._disposed) return true;
    if (this.pending === pending) this.pending = null;
    this.hasDraft = true;
    this._emitUpdate();
    this._onStashSaved(this.getState());

    if (this.hasVisibleContent() && this._stashTimer === null) {
      this._scheduleStashTimer();
    }
    return true;
  }

  async retryStash() {
    if (this._disposed) return true;
    if (this._stashPromise) {
      const ok = await this._stashPromise;
      if (!ok) return false;
    }
    if (!this.pending) return true;
    return this._attemptPending();
  }

  async flushStash() {
    if (this._disposed) return true;
    this._clearStashTimer();
    for (;;) {
      if (this._stashPromise) {
        const ok = await this._stashPromise;
        if (!ok) return false;
        continue;
      }
      if (this.pending) {
        const ok = await this._attemptPending();
        if (!ok) return false;
        continue;
      }
      if (!this.hasVisibleContent()) return true;
      const ok = await this.stashNow();
      if (!ok) return false;
    }
  }

  async settleForSeal() {
    if (this._disposed) return true;
    this._clearStashTimer();
    if (this._stashPromise) {
      const ok = await this._stashPromise;
      if (!ok) return false;
    }
    if (this.pending) {
      const ok = await this._attemptPending();
      if (!ok) return false;
    }
    this._clearStashTimer();
    return true;
  }

  clearAfterSeal() {
    this._clearStashTimer();
    this.visible = emptyVisible();
    this.pending = null;
    this.hasDraft = false;
    this._emitUpdate();
  }

  dispose() {
    this._disposed = true;
    this._clearStashTimer();
  }

  _scheduleStashTimer() {
    this._clearStashTimer();
    if (this._disposed) return;
    if (this.pending) return;
    if (!this.hasVisibleContent()) return;
    this._stashTimer = this._setTimeout(() => {
      this._stashTimer = null;
      if (this._disposed) return;
      this.stashNow().catch(() => {});
    }, this.pauseSeconds * 1000);
  }

  _clearStashTimer() {
    if (this._stashTimer !== null) {
      this._clearTimeout(this._stashTimer);
      this._stashTimer = null;
    }
  }

  _emitUpdate() {
    if (!this._disposed) {
      this._onUpdate(this.getState());
    }
  }
}
