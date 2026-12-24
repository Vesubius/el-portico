import {
  FIELD_ORDER,
  emptyVisible,
  hasVisibleContent,
  normalizePauseSeconds,
  stripCapturedField,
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
    this._stashTimer = null;
    this._stashPromise = null;
    this._failedStash = null;
    this._disposed = false;
  }

  getState() {
    return {
      visible: { outside: this.visible.outside, inside: this.visible.inside },
      hasDraft: this.hasDraft,
    };
  }

  hasVisibleContent() {
    return hasVisibleContent(this.visible);
  }

  hasAnyContent() {
    return this.hasVisibleContent() || this.hasDraft;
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

    let fragmentId;
    let captured;
    if (this._failedStash) {
      fragmentId = this._failedStash.fragmentId;
      captured = { ...this._failedStash.captured };
    } else {
      captured = { outside: this.visible.outside, inside: this.visible.inside };
      if (!hasVisibleContent(captured)) return Promise.resolve(true);
      fragmentId = this._newFragmentId();
    }

    this._clearStashTimer();
    const promise = this._runStash(fragmentId, captured).finally(() => {
      if (this._stashPromise === promise) {
        this._stashPromise = null;
      }
    });
    this._stashPromise = promise;
    return promise;
  }

  async _runStash(fragmentId, captured) {
    try {
      await this._stash({
        bookId: this.bookId,
        fragmentId,
        outside: captured.outside,
        inside: captured.inside,
      });
    } catch (error) {
      if (!this._disposed) {
        this._failedStash = { fragmentId, captured: { ...captured } };
        this._onError(error, 'stash');
      }
      return false;
    }

    this._failedStash = null;
    this.hasDraft = true;
    const nextVisible = emptyVisible();
    for (const field of FIELD_ORDER) {
      nextVisible[field] = stripCapturedField(this.visible[field], captured[field]);
    }
    this.visible = nextVisible;
    this._emitUpdate();
    this._onStashSaved(this.getState());

    if (!this._disposed && this.hasVisibleContent() && this._stashTimer === null) {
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
    if (!this._failedStash) {
      return true;
    }
    return this.stashNow();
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
      if (!this.hasVisibleContent()) {
        return true;
      }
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
    if (this._failedStash) {
      const ok = await this.stashNow();
      if (!ok) return false;
    }
    this._clearStashTimer();
    return true;
  }

  clearAfterSeal() {
    this._clearStashTimer();
    this.visible = emptyVisible();
    this.hasDraft = false;
    this._failedStash = null;
    this._emitUpdate();
  }

  dispose() {
    this._disposed = true;
    this._clearStashTimer();
  }

  _scheduleStashTimer() {
    this._clearStashTimer();
    if (this._disposed) return;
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
