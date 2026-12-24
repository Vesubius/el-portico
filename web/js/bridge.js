export class BridgeError extends Error {
  constructor(message) {
    super(message);
    this.name = 'BridgeError';
  }
}

export function safeErrorMessage(error) {
  if (typeof error === 'string' && error.trim()) return error.trim();
  if (error && typeof error === 'object' && typeof error.message === 'string' && error.message.trim()) {
    return error.message.trim();
  }
  return 'No se pudo completar la operación.';
}

export function createBridge(invokeOverride) {
  function resolveInvoke() {
    if (typeof invokeOverride === 'function') return invokeOverride;
    const tauri = typeof window !== 'undefined' ? window.__TAURI__ : null;
    if (tauri && tauri.core && typeof tauri.core.invoke === 'function') {
      return tauri.core.invoke.bind(tauri.core);
    }
    return null;
  }

  return {
    async call(action, payload = {}) {
      if (typeof action !== 'string' || !action) {
        throw new BridgeError('Acción nativa inválida.');
      }
      const invoke = resolveInvoke();
      if (!invoke) {
        throw new BridgeError('No se pudo conectar con la aplicación nativa de El pórtico.');
      }
      const body = payload && typeof payload === 'object' ? payload : {};
      return invoke('journal', { action, payload: body });
    },
  };
}
