export const FIELD_ORDER = Object.freeze(['outside', 'inside']);

export const MIN_PAUSE_SECONDS = 1;
export const MAX_PAUSE_SECONDS = 30;
export const DEFAULT_PAUSE_SECONDS = 30;
export const MAX_BOOK_NAME_LENGTH = 60;

export const DEFAULT_BOOKS = Object.freeze([
  { id: 'sombra', name: 'Mi Sombra', roman: 'I', desc: 'Lo que me cuesta mirar' },
  { id: 'virtud', name: 'Mi Virtud', roman: 'II', desc: 'Lo que quiero reconocer en mí' },
  { id: 'superyo', name: 'Mi Super Yo', roman: 'III', desc: 'Quien elijo llegar a ser' },
]);

export function normalizeBooks(rawBooks) {
  const source = Array.isArray(rawBooks) ? rawBooks : [];
  const byId = new Map();
  for (const book of source) {
    if (book && typeof book.id === 'string' && typeof book.name === 'string') {
      const name = book.name.trim();
      if (name) byId.set(book.id, name);
    }
  }
  return DEFAULT_BOOKS.map((book) => ({
    ...book,
    name: byId.get(book.id) || book.name,
  }));
}

export function validateBookName(raw) {
  const name = typeof raw === 'string' ? raw.trim() : '';
  if (!name) {
    return { ok: false, name: '', error: 'El nombre del libro no puede estar vacío.' };
  }
  if (name.length > MAX_BOOK_NAME_LENGTH) {
    return {
      ok: false,
      name,
      error: `El nombre admite hasta ${MAX_BOOK_NAME_LENGTH} caracteres.`,
    };
  }
  return { ok: true, name, error: '' };
}

export function parsePauseInput(raw) {
  const text = String(raw ?? '').trim();
  if (!/^\d+$/.test(text)) {
    return { ok: false, value: null, error: 'Ingresá un entero de 1 a 30.' };
  }
  const value = Number(text);
  if (value < MIN_PAUSE_SECONDS || value > MAX_PAUSE_SECONDS) {
    return { ok: false, value: null, error: 'El tiempo debe ser un entero de 1 a 30 s.' };
  }
  return { ok: true, value, error: '' };
}

export function resolvePauseCommit(raw, previous) {
  const fallback = normalizePauseSeconds(previous);
  const text = String(raw ?? '').trim();
  const parsed = text === '' ? Number.NaN : Number(text);
  if (!Number.isFinite(parsed)) {
    return { value: fallback, message: `Valor inválido: se usó ${fallback} s.`, adjusted: false };
  }
  const whole = Math.round(parsed);
  const value = Math.min(MAX_PAUSE_SECONDS, Math.max(MIN_PAUSE_SECONDS, whole));
  const adjusted = value !== parsed || !Number.isInteger(parsed);
  return {
    value,
    message: adjusted
      ? `Ajustado a ${value} s (entero de ${MIN_PAUSE_SECONDS} a ${MAX_PAUSE_SECONDS}).`
      : '',
    adjusted,
  };
}

export function normalizePauseSeconds(value) {
  const number = Number(value);
  if (!Number.isFinite(number)) return DEFAULT_PAUSE_SECONDS;
  const whole = Math.round(number);
  return Math.min(MAX_PAUSE_SECONDS, Math.max(MIN_PAUSE_SECONDS, whole));
}

export function emptyVisible() {
  return { outside: '', inside: '' };
}

export function hasVisibleContent(visible) {
  if (!visible) return false;
  return FIELD_ORDER.some((field) => typeof visible[field] === 'string' && visible[field].trim() !== '');
}

export function hasFragmentContent(outside, inside) {
  return String(outside ?? '').trim() !== '' || String(inside ?? '').trim() !== '';
}

export function stripCapturedField(current, captured) {
  const live = typeof current === 'string' ? current : '';
  const sent = typeof captured === 'string' ? captured : '';
  if (live === sent) return '';
  if (!sent) return live;
  if (live.startsWith(sent)) return live.slice(sent.length);
  return live;
}
