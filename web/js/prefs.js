import { safeErrorMessage } from './bridge.js';

export function buildCredentialsPayload(email, password, rememberEmail) {
  return {
    email: String(email ?? '').trim(),
    password: String(password ?? ''),
    rememberEmail: Boolean(rememberEmail),
  };
}

function emptyRecoveryState(accountKey = null) {
  return {
    accountKey,
    recoveryFileName: null,
    recoveryFileLoading: false,
    recoveryFileLoaded: false,
    optIn: false,
    busy: false,
    feedback: '',
    feedbackIsError: false,
  };
}

function emptyEmailState() {
  return {
    rememberedEmail: '',
    rememberedEmailLoaded: false,
  };
}

export class AuthPreferences {
  constructor({ bridge, onState = () => {} }) {
    this.bridge = bridge;
    this.onState = onState;
    this.emailState = emptyEmailState();
    this.recoveryState = emptyRecoveryState();
    this._emailSeq = 0;
    this._recoverySeq = 0;
  }

  getRememberedEmailState() {
    return { ...this.emailState };
  }

  getRecoveryState() {
    return { ...this.recoveryState };
  }

  resetAll() {
    this._emailSeq += 1;
    this._recoverySeq += 1;
    this.emailState = emptyEmailState();
    this.recoveryState = emptyRecoveryState();
    this._emit();
  }

  resetRecoveryFile(accountKey = null) {
    this._recoverySeq += 1;
    this.recoveryState = emptyRecoveryState(accountKey);
    this._emit();
  }

  async loadRememberedEmail() {
    const seq = this._emailSeq + 1;
    this._emailSeq = seq;
    try {
      const result = await this.bridge.call('remembered_email', {});
      if (seq !== this._emailSeq) return this.emailState.rememberedEmail;
      const email =
        result && typeof result.email === 'string' && result.email.trim() ? result.email.trim() : '';
      this.emailState = { rememberedEmail: email, rememberedEmailLoaded: true };
      this._emit();
      return email;
    } catch {
      if (seq === this._emailSeq) {
        this.emailState = { rememberedEmail: '', rememberedEmailLoaded: true };
        this._emit();
      }
      return '';
    }
  }

  async loadRecoveryFile(accountKey = null) {
    const seq = this._recoverySeq + 1;
    this._recoverySeq = seq;
    this.recoveryState = {
      ...emptyRecoveryState(accountKey),
      recoveryFileLoading: true,
    };
    this._emit();
    try {
      const result = await this.bridge.call('recovery_file', {});
      if (seq !== this._recoverySeq) return this.recoveryState;
      const name =
        result && typeof result.name === 'string' && result.name.trim() ? result.name.trim() : null;
      this.recoveryState = {
        ...emptyRecoveryState(accountKey),
        recoveryFileName: name,
        recoveryFileLoaded: true,
        optIn: Boolean(name),
      };
      this._emit();
    } catch (error) {
      if (seq !== this._recoverySeq) return this.recoveryState;
      this.recoveryState = {
        ...emptyRecoveryState(accountKey),
        recoveryFileLoaded: true,
        feedback: `No se pudo consultar el archivo recordado: ${safeErrorMessage(error)}`,
        feedbackIsError: true,
      };
      this._emit();
    }
    return this.recoveryState;
  }

  setOptIn(optIn) {
    const next = Boolean(optIn);
    if (this.recoveryState.optIn === next) return;
    this.recoveryState = { ...this.recoveryState, optIn: next };
    this._emit();
  }

  async chooseRecoveryFile() {
    if (this.recoveryState.busy) return { ok: false, reason: 'busy' };
    if (!this.recoveryState.optIn) return { ok: false, reason: 'opt_in_required' };
    const seq = this._recoverySeq;
    this.recoveryState = {
      ...this.recoveryState,
      busy: true,
      feedback: '',
      feedbackIsError: false,
    };
    this._emit();
    try {
      const result = await this.bridge.call('choose_recovery_file', {});
      if (seq !== this._recoverySeq) return { ok: false, reason: 'session_changed' };
      const name =
        result && typeof result.name === 'string' && result.name.trim() ? result.name.trim() : null;
      const previous = this.recoveryState.recoveryFileName;
      const nextName = name || previous;
      let feedback;
      if (name) feedback = `Archivo recordado: ${name}.`;
      else if (previous) feedback = `No se eligió un archivo; se mantiene ${previous}.`;
      else feedback = 'No se eligió ningún archivo.';
      this.recoveryState = {
        ...this.recoveryState,
        recoveryFileName: nextName,
        recoveryFileLoaded: true,
        busy: false,
        feedback,
        feedbackIsError: false,
      };
      this._emit();
      return { ok: true, name: nextName, cancelled: !name };
    } catch (error) {
      if (seq !== this._recoverySeq) return { ok: false, reason: 'session_changed' };
      this.recoveryState = {
        ...this.recoveryState,
        busy: false,
        feedback: `No se pudo elegir el archivo: ${safeErrorMessage(error)}`,
        feedbackIsError: true,
      };
      this._emit();
      return { ok: false, reason: 'error', error };
    }
  }

  async unlockWithRecoveryFile() {
    if (this.recoveryState.busy) return { ok: false, reason: 'busy' };
    if (!this.recoveryState.recoveryFileName) return { ok: false, reason: 'no_file' };
    const seq = this._recoverySeq;
    this.recoveryState = {
      ...this.recoveryState,
      busy: true,
      feedback: '',
      feedbackIsError: false,
    };
    this._emit();
    try {
      await this.bridge.call('unlock_recovery_file', {});
      if (seq !== this._recoverySeq) return { ok: false, reason: 'session_changed' };
      this.recoveryState = {
        ...this.recoveryState,
        busy: false,
      };
      this._emit();
      return { ok: true };
    } catch (error) {
      if (seq !== this._recoverySeq) return { ok: false, reason: 'session_changed' };
      this.recoveryState = {
        ...this.recoveryState,
        busy: false,
        feedback: `No se pudo desbloquear con el archivo: ${safeErrorMessage(error)}`,
        feedbackIsError: true,
      };
      this._emit();
      return { ok: false, reason: 'error', error };
    }
  }

  async forgetRecoveryFile() {
    if (this.recoveryState.busy) return { ok: false, reason: 'busy' };
    const seq = this._recoverySeq;
    this.recoveryState = {
      ...this.recoveryState,
      busy: true,
      feedback: '',
      feedbackIsError: false,
    };
    this._emit();
    try {
      await this.bridge.call('forget_recovery_file', {});
      if (seq !== this._recoverySeq) return { ok: false, reason: 'session_changed' };
      this.recoveryState = {
        ...emptyRecoveryState(this.recoveryState.accountKey),
        recoveryFileLoaded: true,
        feedback: 'Archivo olvidado.',
      };
      this._emit();
      return { ok: true };
    } catch (error) {
      if (seq !== this._recoverySeq) return { ok: false, reason: 'session_changed' };
      this.recoveryState = {
        ...this.recoveryState,
        busy: false,
        feedback: `No se pudo olvidar el archivo: ${safeErrorMessage(error)}`,
        feedbackIsError: true,
      };
      this._emit();
      return { ok: false, reason: 'error', error };
    }
  }

  _emit() {
    this.onState({
      rememberedEmail: this.getRememberedEmailState(),
      recovery: this.getRecoveryState(),
    });
  }
}
